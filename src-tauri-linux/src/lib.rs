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
    preview_directories: Mutex<Vec<PathBuf>>,
}

fn opened_paths_from_arguments<I, S>(arguments: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    arguments
        .into_iter()
        .skip(1)
        .filter_map(|argument| {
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
        })
        .collect()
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
fn take_finder_requests() -> Vec<FinderRequest> {
    Vec::new()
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
                            queue_opened_archives(
                                &app_handle,
                                opened_paths_from_arguments(arguments),
                            );
                            focus_main_window(&app_handle);
                        }
                        Err(error) => eprintln!("无法读取双击打开请求：{error}"),
                    }
                }
            });
            queue_opened_archives(&app.handle(), opened_paths_from_arguments(arguments));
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
}
