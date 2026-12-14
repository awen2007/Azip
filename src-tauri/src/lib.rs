mod archive;
mod compress;
mod file_associations;
mod progress;

use archive::{ArchiveInfo, ConflictPolicy, DirectoryPolicy, ExtractProgress, ExtractSummary};
use compress::{CompressProgress, CompressSummary, CompressionFormat};
use progress::ProgressChannel;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, ffi::OsString, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};
use tauri::{ipc::Channel, Emitter, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderRequest {
    pub id: String,
    pub action: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderExtensionStatus {
    pub supported: bool,
    pub installed: bool,
    pub enabled: bool,
    pub matches_current_app: bool,
    pub registered_path: Option<String>,
    pub expected_path: Option<String>,
}

#[derive(Default)]
struct AppState {
    tasks: Mutex<HashMap<String, Arc<AtomicBool>>>,
    opened_archives: Mutex<Vec<String>>,
    finder_requests: Mutex<Vec<FinderRequest>>,
    preview_directories: Mutex<Vec<PathBuf>>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn opened_paths_from_arguments<I, S>(arguments: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    arguments.into_iter().skip(1).filter_map(|argument| {
        let argument = argument.into();
        if argument.to_string_lossy().starts_with('-') {
            return None;
        }
        let path = PathBuf::from(argument);
        if path.is_absolute() && path.is_file() {
            Some(path.to_string_lossy().into_owned())
        } else {
            None
        }
    }).collect()
}

fn queue_opened_archives(app: &tauri::AppHandle, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    if let Ok(mut opened) = app.state::<AppState>().opened_archives.lock() {
        opened.extend(paths.clone());
    }
    let _ = app.emit("azip:opened", paths);
}

fn read_finder_request(url: &tauri::Url) -> Option<FinderRequest> {
    if url.scheme() != "azip" || url.host_str() != Some("request") {
        return None;
    }
    let mut id = None;
    let mut action = None;
    let mut paths = Vec::new();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "id" => id = Some(value.into_owned()),
            "action" => action = Some(value.into_owned()),
            "path" => paths.push(value.into_owned()),
            _ => {}
        }
    }
    let request = FinderRequest { id: id?, action: action?, paths };
    if request.id.is_empty()
        || !request.id.chars().all(|character| character.is_ascii_alphanumeric() || character == '-')
        || !matches!(request.action.as_str(), "extract" | "compress")
        || request.paths.is_empty()
        || request.paths.iter().any(|path| !PathBuf::from(path).is_absolute())
    {
        return None;
    }
    Some(request)
}

#[tauri::command]
async fn open_archive(path: String, password: Option<String>) -> Result<ArchiveInfo, String> {
    tokio::task::spawn_blocking(move || archive::open_archive(PathBuf::from(path), password.as_deref()))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn extract_archive(
    task_id: String,
    path: String,
    destination: String,
    smart_extract: bool,
    entry_ids: Option<Vec<String>>,
    password: Option<String>,
    conflict_policy: ConflictPolicy,
    directory_policy: DirectoryPolicy,
    state: tauri::State<'_, AppState>,
    on_progress: Channel<ExtractProgress>,
) -> Result<ExtractSummary, String> {
    let on_progress = ProgressChannel::new(move |progress| {
        on_progress.send(progress).map_err(|error| error.to_string())
    });
    let cancelled = Arc::new(AtomicBool::new(false));
    state.tasks.lock().map_err(|_| "任务状态不可用".to_string())?
        .insert(task_id.clone(), Arc::clone(&cancelled));
    let task_state = Arc::clone(&cancelled);
    let result = tokio::task::spawn_blocking(move || {
        archive::extract_archive(
            PathBuf::from(path),
            PathBuf::from(destination),
            smart_extract,
            entry_ids,
            password.as_deref(),
            conflict_policy,
            directory_policy,
            task_state,
            on_progress,
        )
    })
    .await
    .map_err(|error| error.to_string())?;
    state.tasks.lock().map_err(|_| "任务状态不可用".to_string())?.remove(&task_id);
    result.map_err(|error| error.to_string())
}

#[tauri::command]
async fn compress_paths(
    paths: Vec<String>,
    destination: String,
    format: CompressionFormat,
    password: Option<String>,
    volume_size: Option<u64>,
    on_progress: Channel<CompressProgress>,
) -> Result<CompressSummary, String> {
    let on_progress = ProgressChannel::new(move |progress| {
        on_progress.send(progress).map_err(|error| error.to_string())
    });
    tokio::task::spawn_blocking(move || {
        compress::compress_paths(
            paths.into_iter().map(PathBuf::from).collect(),
            PathBuf::from(destination),
            format,
            password.as_deref(),
            volume_size,
            on_progress,
        )
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
fn cancel_extract(task_id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    if let Some(cancelled) = state.tasks.lock().map_err(|_| "任务状态不可用".to_string())?.get(&task_id) {
        cancelled.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn open_with_default_application(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(path).status();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(path).status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let status = std::process::Command::new("xdg-open").arg(path).status();
    let status = status.map_err(|error| format!("无法调用系统默认应用：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("没有可用于打开“{}”的默认应用", path.file_name().unwrap_or_default().to_string_lossy()))
    }
}

#[cfg(target_os = "linux")]
fn show_in_linux_file_manager(path: &Path) -> Result<(), String> {
    if path.is_file() {
        if let Ok(url) = tauri::Url::from_file_path(path) {
            let status = std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--reply-timeout=2000",
                    "--dest=org.freedesktop.FileManager1",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                ])
                .arg(format!("array:string:{url}"))
                .arg("string:")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if status.is_ok_and(|status| status.success()) {
                return Ok(());
            }
        }
    }
    let destination = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    open_with_default_application(destination)
}

#[tauri::command]
async fn open_archive_entry(
    path: String,
    entry_id: String,
    password: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let (preview_path, preview_directory) = tokio::task::spawn_blocking(move || {
        let (preview_path, preview_directory) = archive::preview_archive_entry(
            PathBuf::from(path),
            &entry_id,
            password.as_deref(),
        ).map_err(|error| error.to_string())?;
        if let Err(error) = open_with_default_application(&preview_path) {
            let _ = std::fs::remove_dir_all(&preview_directory);
            return Err(error);
        }
        Ok::<_, String>((preview_path, preview_directory))
    })
    .await
    .map_err(|error| error.to_string())??;
    state.preview_directories.lock().map_err(|_| "预览状态不可用".to_string())?
        .push(preview_directory);
    Ok(preview_path.to_string_lossy().into_owned())
}

#[tauri::command]
fn show_in_finder(path: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg("-R").arg(&path).status()
        .map_err(|error| error.to_string())?;
    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer").arg(&path).status()
        .map_err(|error| error.to_string())?;
    #[cfg(target_os = "linux")]
    show_in_linux_file_manager(&path)?;
    Ok(())
}

#[tauri::command]
fn open_destination(path: String) -> Result<(), String> {
    open_with_default_application(Path::new(&path))
}

#[tauri::command]
fn take_opened_archives(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    let mut opened = state.opened_archives.lock().map_err(|_| "文件打开状态不可用".to_string())?;
    Ok(std::mem::take(&mut *opened))
}

#[tauri::command]
fn take_finder_requests(state: tauri::State<'_, AppState>) -> Result<Vec<FinderRequest>, String> {
    let mut requests = state.finder_requests.lock().map_err(|_| "Finder 请求状态不可用".to_string())?;
    Ok(std::mem::take(&mut *requests))
}

#[cfg(target_os = "macos")]
const FINDER_EXTENSION_ID: &str = "app.azip.desktop.finder";

#[cfg(target_os = "macos")]
fn current_finder_extension() -> Option<PathBuf> {
    std::env::current_exe().ok()
        .and_then(|path| path.parent().and_then(Path::parent).map(|contents| contents.join("PlugIns/AZipFinderSync.appex")))
        .and_then(|path| path.canonicalize().ok())
}

#[cfg(target_os = "macos")]
fn query_finder_extension_status() -> Result<FinderExtensionStatus, String> {
    let expected = current_finder_extension();
    let output = std::process::Command::new("/usr/bin/pluginkit")
        .args(["-m", "-v", "-i", FINDER_EXTENSION_ID])
        .output()
        .map_err(|error| format!("无法读取 Finder 扩展状态：{error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let registrations: Vec<(bool, PathBuf)> = String::from_utf8_lossy(&output.stdout).lines()
        .filter(|line| line.contains(&format!(" {FINDER_EXTENSION_ID}(")))
        .filter_map(|line| {
            let path = line.split('\t').next_back().map(str::trim).filter(|path| !path.is_empty())?;
            Some((line.trim_start().starts_with('+'), PathBuf::from(path)))
        })
        .collect();
    let current = expected.as_ref().and_then(|expected_path| {
        registrations.iter().find(|(_, path)| path == expected_path)
    });
    let registered = current.or_else(|| registrations.first());
    Ok(FinderExtensionStatus {
        supported: true,
        installed: !registrations.is_empty(),
        enabled: current.is_some_and(|(enabled, _)| *enabled),
        matches_current_app: current.is_some(),
        registered_path: registered.map(|(_, path)| path.to_string_lossy().into_owned()),
        expected_path: expected.map(|path| path.to_string_lossy().into_owned()),
    })
}

#[cfg(not(target_os = "macos"))]
fn query_finder_extension_status() -> Result<FinderExtensionStatus, String> {
    Ok(FinderExtensionStatus {
        supported: false,
        installed: false,
        enabled: false,
        matches_current_app: false,
        registered_path: None,
        expected_path: None,
    })
}

#[cfg(target_os = "macos")]
fn register_current_finder_extension() {
    let Some(extension) = current_finder_extension() else { return; };
    let Some(app_bundle) = extension.ancestors().nth(3) else { return; };
    let valid_bundle = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app_bundle)
        .status()
        .is_ok_and(|status| status.success());
    if !valid_bundle {
        return;
    }
    let entitlements = std::process::Command::new("/usr/bin/codesign")
        .args(["-d", "--entitlements", ":-"])
        .arg(&extension)
        .output();
    let sandboxed = entitlements.ok().is_some_and(|output| {
        let xml = String::from_utf8_lossy(&output.stdout).split_whitespace().collect::<String>();
        output.status.success() && xml.contains("<key>com.apple.security.app-sandbox</key><true/>")
    });
    if !sandboxed {
        return;
    }

    if let Ok(output) = std::process::Command::new("/usr/bin/pluginkit")
        .args(["-m", "-v", "-i", FINDER_EXTENSION_ID])
        .output()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if !line.contains(&format!(" {FINDER_EXTENSION_ID}(")) {
                continue;
            }
            let Some(path) = line.split('\t').next_back().map(str::trim) else { continue; };
            if !path.is_empty() && Path::new(path) != extension {
                let _ = std::process::Command::new("/usr/bin/pluginkit").arg("-r").arg(path).status();
            }
        }
    }
    let _ = std::process::Command::new("/usr/bin/pluginkit").arg("-a").arg(extension).status();
}

#[tauri::command]
fn finder_extension_status() -> Result<FinderExtensionStatus, String> {
    query_finder_extension_status()
}

#[tauri::command]
async fn repair_finder_extension() -> Result<FinderExtensionStatus, String> {
    #[cfg(target_os = "macos")]
    {
        return tokio::task::spawn_blocking(|| {
            register_current_finder_extension();
            query_finder_extension_status()
        }).await.map_err(|error| format!("Finder 扩展修复任务失败：{error}"))?;
    }
    #[cfg(not(target_os = "macos"))]
    query_finder_extension_status()
}

#[tauri::command]
async fn file_associations() -> Result<file_associations::FileAssociationCatalog, String> {
    tokio::task::spawn_blocking(file_associations::catalog)
        .await
        .map_err(|error| format!("文件关联检测任务失败：{error}"))?
}

#[tauri::command]
async fn apply_file_associations(extensions: Vec<String>) -> Result<file_associations::FileAssociationCatalog, String> {
    tokio::task::spawn_blocking(move || file_associations::apply(extensions))
        .await
        .map_err(|error| format!("文件关联设置任务失败：{error}"))?
}

#[tauri::command]
async fn restore_file_associations() -> Result<file_associations::FileAssociationCatalog, String> {
    tokio::task::spawn_blocking(file_associations::restore)
        .await
        .map_err(|error| format!("默认应用恢复任务失败：{error}"))?
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let parsed = tauri::Url::parse(&url).map_err(|_| "无效的下载地址".to_string())?;
    if parsed.scheme() != "https" {
        return Err("仅允许打开 HTTPS 下载地址".into());
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(&url);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", "", &url]);
        command
    };
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&url);
        command
    };
    command.status()
        .map_err(|error| format!("无法打开下载页面：{error}"))
        .and_then(|status| if status.success() { Ok(()) } else { Err("无法打开下载页面".into()) })
}

#[tauri::command]
fn open_finder_extension_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
            .status()
            .map_err(|error| format!("无法打开系统设置：{error}"))?;
        if status.success() { return Ok(()); }
        return Err("无法打开系统设置，请手动前往“通用 → 登录项与扩展”".into());
    }
    #[cfg(not(target_os = "macos"))]
    Err("当前平台不需要 Finder 扩展设置".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "linux")]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, arguments, _cwd| {
        queue_opened_archives(app, opened_paths_from_arguments(arguments));
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    }));
    builder
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            #[cfg(target_os = "macos")]
            std::thread::spawn(register_current_finder_extension);
            #[cfg(target_os = "linux")]
            queue_opened_archives(_app.handle(), opened_paths_from_arguments(std::env::args_os()));
            Ok(())
        })
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![open_archive, extract_archive, compress_paths, cancel_extract, open_archive_entry, show_in_finder, open_destination, take_opened_archives, take_finder_requests, finder_extension_status, repair_finder_extension, open_finder_extension_settings, file_associations, apply_file_associations, restore_file_associations, open_external_url])
        .build(tauri::generate_context!())
        .expect("error while building AZip")
        .run(|app, event| {
            match event {
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
                tauri::RunEvent::Opened { urls } => {
                    let mut paths = Vec::new();
                    let mut requests = Vec::new();
                    for url in urls {
                        if let Some(request) = read_finder_request(&url) {
                            requests.push(request);
                        } else if let Ok(path) = url.to_file_path() {
                            paths.push(path.to_string_lossy().into_owned());
                        }
                    }
                    queue_opened_archives(app, paths);
                    if !requests.is_empty() {
                        if let Ok(mut pending) = app.state::<AppState>().finder_requests.lock() {
                            pending.extend(requests.clone());
                        }
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                        let _ = app.emit("azip:finder-request", requests);
                    }
                }
                tauri::RunEvent::Exit => {
                    if let Ok(mut directories) = app.state::<AppState>().preview_directories.lock() {
                        for directory in directories.drain(..) {
                            let _ = std::fs::remove_dir_all(directory);
                        }
                    }
                }
                _ => {}
            }
        });
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_real_absolute_files_from_desktop_arguments() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let directory = std::env::temp_dir().join(format!("azip-open-arguments-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let archive = directory.join("测试.zip");
        std::fs::write(&archive, "test").unwrap();
        let paths = opened_paths_from_arguments(vec![
            OsString::from("azip"),
            OsString::from("--no-startup-window"),
            archive.clone().into_os_string(),
            directory.clone().into_os_string(),
            OsString::from("relative.zip"),
        ]);
        assert_eq!(paths, vec![archive.to_string_lossy()]);
        let paths_from_strings = opened_paths_from_arguments(vec![
            "azip".to_string(),
            archive.to_string_lossy().into_owned(),
        ]);
        assert_eq!(paths_from_strings, vec![archive.to_string_lossy()]);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
