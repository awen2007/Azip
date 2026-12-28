#[path = "../../src-tauri/src/archive.rs"]
mod archive;
#[path = "../../src-tauri/src/compress.rs"]
mod compress;
#[path = "../../src-tauri/src/file_associations.rs"]
mod file_associations;
#[path = "../../src-tauri/src/progress.rs"]
mod progress;
mod single_instance;

use archive::{ArchiveInfo, ConflictPolicy, DirectoryPolicy, ExtractSummary};
use compress::{CompressSummary, CompressionFormat};
use progress::ProgressChannel;
use serde::Serialize;
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::Manager;

#[derive(Debug, Clone, Serialize)]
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

struct CliRequests {
    opened: Vec<String>,
    finder: Vec<FinderRequest>,
}

fn resolve_existing_argument(raw: &str) -> Option<PathBuf> {
    let candidate = match url::Url::parse(raw) {
        Ok(url) => {
            if url.scheme() != "file" {
                return None;
            }
            url.to_file_path().ok()?
        }
        Err(_) => PathBuf::from(raw),
    };
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir().ok()?.join(candidate)
    };
    absolute.exists().then_some(absolute)
}

fn parse_cli_requests<I, S>(arguments: I) -> CliRequests
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut opened = Vec::new();
    let mut compress_paths = Vec::new();
    let mut extract_paths = Vec::new();
    let mut mode = "open";
    for argument in arguments.into_iter().skip(1) {
        let text = argument.into().to_string_lossy().into_owned();
        match text.as_str() {
            "--compress" => {
                mode = "compress";
                continue;
            }
            "--extract" => {
                mode = "extract";
                continue;
            }
            _ if text.starts_with('-') => continue,
            _ => {}
        }
        let Some(path) = resolve_existing_argument(&text) else {
            continue;
        };
        let path_string = path.to_string_lossy().into_owned();
        match mode {
            "compress" => compress_paths.push(path_string),
            "extract" => extract_paths.push(path_string),
            _ => {
                if path.is_file() {
                    opened.push(path_string);
                }
            }
        }
    }
    let mut finder = Vec::new();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    for (index, (action, paths)) in [("compress", compress_paths), ("extract", extract_paths)]
        .into_iter()
        .enumerate()
    {
        if !paths.is_empty() {
            finder.push(FinderRequest {
                id: format!("linux-{action}-{stamp}-{index}"),
                action: action.to_string(),
                paths,
            });
        }
    }
    CliRequests { opened, finder }
}

#[cfg(test)]
fn opened_paths_from_arguments<I, S>(arguments: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    parse_cli_requests(arguments).opened
}

fn queue_opened_archives(app: &tauri::AppHandle, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    if let Ok(mut opened) = app.state::<AppState>().opened_archives.lock() {
        opened.extend(paths.clone());
    }
    let _ = app.emit_all("azip:opened", paths);
}

#[tauri::command]
async fn open_archive(path: String, password: Option<String>) -> Result<ArchiveInfo, String> {
    tokio::task::spawn_blocking(move || {
        archive::open_archive(PathBuf::from(path), password.as_deref())
    })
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
    on_progress: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<ExtractSummary, String> {
    let on_progress = ProgressChannel::new(move |progress| {
        app.emit_all(&on_progress, progress)
            .map_err(|error| error.to_string())
    });
    let cancelled = Arc::new(AtomicBool::new(false));
    state
        .tasks
        .lock()
        .map_err(|_| "任务状态不可用".to_string())?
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
    state
        .tasks
        .lock()
        .map_err(|_| "任务状态不可用".to_string())?
        .remove(&task_id);
    result.map_err(|error| error.to_string())
}

#[tauri::command]
async fn compress_paths(
    paths: Vec<String>,
    destination: String,
    format: CompressionFormat,
    password: Option<String>,
    volume_size: Option<u64>,
    on_progress: String,
    app: tauri::AppHandle,
) -> Result<CompressSummary, String> {
    let on_progress = ProgressChannel::new(move |progress| {
        app.emit_all(&on_progress, progress)
            .map_err(|error| error.to_string())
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
    if let Some(cancelled) = state
        .tasks
        .lock()
        .map_err(|_| "任务状态不可用".to_string())?
        .get(&task_id)
    {
        cancelled.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn open_with_default_application(path: &Path) -> Result<(), String> {
    let status = std::process::Command::new("xdg-open")
        .arg(path)
        .status()
        .map_err(|error| format!("无法调用系统默认应用：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "没有可用于打开“{}”的默认应用",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    }
}

fn show_in_linux_file_manager(path: &Path) -> Result<(), String> {
    if path.is_file() {
        if let Ok(url) = url::Url::from_file_path(path) {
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
    let destination = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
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
        )
        .map_err(|error| error.to_string())?;
        if let Err(error) = open_with_default_application(&preview_path) {
            let _ = std::fs::remove_dir_all(&preview_directory);
            return Err(error);
        }
        Ok::<_, String>((preview_path, preview_directory))
    })
    .await
    .map_err(|error| error.to_string())??;
    state
        .preview_directories
        .lock()
        .map_err(|_| "预览状态不可用".to_string())?
        .push(preview_directory);
    Ok(preview_path.to_string_lossy().into_owned())
}

#[tauri::command]
fn show_in_finder(path: String) -> Result<(), String> {
    show_in_linux_file_manager(&PathBuf::from(path))
}

#[tauri::command]
fn open_destination(path: String) -> Result<(), String> {
    open_with_default_application(Path::new(&path))
}

#[tauri::command]
fn take_opened_archives(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    let mut opened = state
        .opened_archives
        .lock()
        .map_err(|_| "文件打开状态不可用".to_string())?;
    Ok(std::mem::take(&mut *opened))
}

#[tauri::command]
fn take_finder_requests(state: tauri::State<'_, AppState>) -> Result<Vec<FinderRequest>, String> {
    let mut requests = state
        .finder_requests
        .lock()
        .map_err(|_| "右键请求状态不可用".to_string())?;
    Ok(std::mem::take(&mut *requests))
}

fn unsupported_finder_status() -> FinderExtensionStatus {
    FinderExtensionStatus {
        supported: false,
        installed: false,
        enabled: false,
        matches_current_app: false,
        registered_path: None,
        expected_path: None,
    }
}

#[tauri::command]
fn finder_extension_status() -> FinderExtensionStatus {
    unsupported_finder_status()
}

#[tauri::command]
fn repair_finder_extension() -> FinderExtensionStatus {
    unsupported_finder_status()
}

#[tauri::command]
fn open_finder_extension_settings() -> Result<(), String> {
    Err("当前平台不需要 Finder 扩展设置".into())
}

#[tauri::command]
async fn file_associations() -> Result<file_associations::FileAssociationCatalog, String> {
    tokio::task::spawn_blocking(file_associations::catalog)
        .await
        .map_err(|error| format!("文件关联检测任务失败：{error}"))?
}

#[tauri::command]
async fn apply_file_associations(
    extensions: Vec<String>,
) -> Result<file_associations::FileAssociationCatalog, String> {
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
    let parsed = url::Url::parse(&url).map_err(|_| "无效的下载地址".to_string())?;
    if parsed.scheme() != "https" {
        return Err("仅允许打开 HTTPS 下载地址".into());
    }
    std::process::Command::new("xdg-open")
        .arg(&url)
        .status()
        .map_err(|error| format!("无法打开下载页面：{error}"))
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err("无法打开下载页面".into())
            }
        })
}

fn queue_finder_requests(app: &tauri::AppHandle, requests: Vec<FinderRequest>) {
    if requests.is_empty() {
        return;
    }
    if let Ok(mut pending) = app.state::<AppState>().finder_requests.lock() {
        pending.extend(requests.clone());
    }
    let _ = app.emit_all("azip:finder-request", requests);
}

fn handle_cli_arguments(app: &tauri::AppHandle, arguments: &[String]) {
    let parsed = parse_cli_requests(arguments.iter().cloned());
    queue_opened_archives(app, parsed.opened);
    queue_finder_requests(app, parsed.finder);
}

fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn run() {
    let arguments: Vec<String> = std::env::args().collect();
    let listener = match single_instance::launch(&arguments) {
        Ok(single_instance::Launch::Primary(listener)) => listener,
        Ok(single_instance::Launch::Secondary) => return,
        Err(error) => {
            eprintln!("AZip 单实例初始化失败：{error}");
            return;
        }
    };

    tauri::Builder::default()
        .manage(AppState::default())
        .setup(move |app| {
            let app_handle = app.handle();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    match serde_json::from_reader::<_, Vec<String>>(stream) {
                        Ok(arguments) => {
                            handle_cli_arguments(&app_handle, &arguments);
                            focus_main_window(&app_handle);
                        }
                        Err(error) => eprintln!("无法读取外部请求：{error}"),
                    }
                }
            });
            handle_cli_arguments(&app.handle(), &arguments);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_archive,
            extract_archive,
            compress_paths,
            cancel_extract,
            open_archive_entry,
            show_in_finder,
            open_destination,
            take_opened_archives,
            take_finder_requests,
            finder_extension_status,
            repair_finder_extension,
            open_finder_extension_settings,
            file_associations,
            apply_file_associations,
            restore_file_associations,
            open_external_url
        ])
        .build(tauri::generate_context!())
        .expect("error while building AZip for Kylin Linux")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Ok(mut directories) = app.state::<AppState>().preview_directories.lock() {
                    for directory in directories.drain(..) {
                        let _ = std::fs::remove_dir_all(directory);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_string_arguments_from_single_instance_callback() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "azip-linux-open-arguments-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let archive = directory.join("测试.zip");
        std::fs::write(&archive, "test").unwrap();
        let paths = opened_paths_from_arguments(vec![
            "azip".to_string(),
            archive.to_string_lossy().into_owned(),
        ]);
        assert_eq!(paths, vec![archive.to_string_lossy()]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn separates_compress_extract_and_open_arguments() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("azip-cli-test-{unique}"));
        std::fs::create_dir_all(&directory).unwrap();
        let folder = directory.join("待压缩目录");
        std::fs::create_dir_all(&folder).unwrap();
        let archive = directory.join("测试.zip");
        std::fs::write(&archive, "zip").unwrap();

        let compress = parse_cli_requests(vec![
            "azip".to_string(),
            "--compress".to_string(),
            folder.to_string_lossy().into_owned(),
            archive.to_string_lossy().into_owned(),
        ]);
        assert!(compress.opened.is_empty());
        assert_eq!(compress.finder.len(), 1);
        assert_eq!(compress.finder[0].action, "compress");
        assert_eq!(compress.finder[0].paths.len(), 2);

        let extract = parse_cli_requests(vec![
            "azip".to_string(),
            "--extract".to_string(),
            archive.to_string_lossy().into_owned(),
        ]);
        assert!(extract.opened.is_empty());
        assert_eq!(extract.finder.len(), 1);
        assert_eq!(extract.finder[0].action, "extract");

        let plain = parse_cli_requests(vec![
            "azip".to_string(),
            archive.to_string_lossy().into_owned(),
        ]);
        assert_eq!(plain.opened, vec![archive.to_string_lossy()]);
        assert!(plain.finder.is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
