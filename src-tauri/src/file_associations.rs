use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

pub const AZIP_BUNDLE_ID: &str = "app.azip.desktop";
pub const SUPPORTED_EXTENSIONS: [&str; 18] = [
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst",
    "jar", "ipa", "apk", "cbz", "001",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociationCatalog {
    pub supported: bool,
    pub items: Vec<FileAssociationItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociationItem {
    pub extension: String,
    pub uti: String,
    pub default_handler: Option<String>,
    pub default_app_name: Option<String>,
    pub associated: bool,
    pub can_restore: bool,
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct AssociationHistory {
    #[serde(default)]
    previous_handlers: HashMap<String, String>,
}

fn validate_extensions(extensions: Vec<String>) -> Result<BTreeSet<String>, String> {
    let selected: BTreeSet<String> = extensions.into_iter().collect();
    if let Some(extension) = selected
        .iter()
        .find(|extension| !SUPPORTED_EXTENSIONS.contains(&extension.as_str()))
    {
        return Err(format!("不支持的文件格式：{extension}"));
    }
    Ok(selected)
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    use std::{
        collections::HashMap,
        ffi::{CStr, CString},
        fs::File,
        io::Write,
        path::{Path, PathBuf},
        process::Command,
        sync::Mutex,
    };

    type OSStatus = i32;
    type LSRolesMask = u32;
    const K_LS_ROLES_VIEWER: LSRolesMask = 2;

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        static kUTTagClassFilenameExtension: CFStringRef;
        fn UTTypeCreatePreferredIdentifierForTag(
            tag_class: CFStringRef,
            tag: CFStringRef,
            conforming_to_uti: CFStringRef,
        ) -> CFStringRef;
        fn LSCopyDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: LSRolesMask,
        ) -> CFStringRef;
        fn AZipSetDefaultHandler(
            uti_identifier: *const std::ffi::c_char,
            bundle_identifier: *const std::ffi::c_char,
            error_output: *mut std::ffi::c_char,
            error_capacity: usize,
        ) -> OSStatus;
    }

    static OPERATION_LOCK: Mutex<()> = Mutex::new(());

    fn take_created_string(value: CFStringRef) -> Option<CFString> {
        if value.is_null() {
            None
        } else {
            // Core Foundation Create Rule: the caller owns the returned reference.
            Some(unsafe { CFString::wrap_under_create_rule(value) })
        }
    }

    fn uti_for(extension: &str) -> Option<String> {
        let extension = CFString::new(extension);
        let value = unsafe {
            UTTypeCreatePreferredIdentifierForTag(
                kUTTagClassFilenameExtension,
                extension.as_concrete_TypeRef(),
                std::ptr::null(),
            )
        };
        take_created_string(value).map(|value| value.to_string())
    }

    fn default_handler(uti: &str) -> Option<String> {
        let uti = CFString::new(uti);
        let value = unsafe {
            LSCopyDefaultRoleHandlerForContentType(uti.as_concrete_TypeRef(), K_LS_ROLES_VIEWER)
        };
        take_created_string(value).map(|value| value.to_string())
    }

    fn set_default_handler(uti: &str, bundle_id: &str) -> Result<(), String> {
        let uti_value = CString::new(uti).map_err(|_| "文件类型包含无效字符".to_string())?;
        let bundle_value =
            CString::new(bundle_id).map_err(|_| "应用标识包含无效字符".to_string())?;
        let mut error_output = vec![0_i8; 512];
        let status = unsafe {
            AZipSetDefaultHandler(
                uti_value.as_ptr(),
                bundle_value.as_ptr(),
                error_output.as_mut_ptr(),
                error_output.len(),
            )
        };
        if status != 0 {
            let message = unsafe { CStr::from_ptr(error_output.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            return Err(if message.is_empty() {
                format!("无法修改默认应用（错误 {status}）")
            } else {
                message
            });
        }
        match default_handler(uti).as_deref() {
            Some(actual) if actual == bundle_id => Ok(()),
            actual => Err(format!(
                "系统未接受默认应用修改（当前仍为 {}）",
                actual.unwrap_or("未设置")
            )),
        }
    }

    fn history_path() -> Result<PathBuf, String> {
        dirs::config_dir()
            .map(|path| path.join(AZIP_BUNDLE_ID).join("file-associations.json"))
            .ok_or_else(|| "无法定位文件关联设置目录".to_string())
    }

    fn load_history() -> Result<AssociationHistory, String> {
        let path = history_path()?;
        if !path.exists() {
            return Ok(AssociationHistory::default());
        }
        let data = std::fs::read(&path)
            .map_err(|error| format!("无法读取原默认应用记录 {}：{error}", path.display()))?;
        serde_json::from_slice(&data).map_err(|error| {
            format!(
                "原默认应用记录已损坏，请修复或备份后移除 {}：{error}",
                path.display()
            )
        })
    }

    fn save_history(history: &AssociationHistory) -> Result<(), String> {
        let path = history_path()?;
        let parent = path
            .parent()
            .ok_or_else(|| "无法定位文件关联设置目录".to_string())?;
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建文件关联设置目录：{error}"))?;
        let temporary = path.with_extension("json.tmp");
        let result = (|| -> Result<(), String> {
            let mut file = File::create(&temporary)
                .map_err(|error| format!("无法写入原默认应用记录：{error}"))?;
            serde_json::to_writer_pretty(&mut file, history)
                .map_err(|error| format!("无法序列化原默认应用记录：{error}"))?;
            file.write_all(b"\n")
                .and_then(|_| file.sync_all())
                .map_err(|error| format!("无法保存原默认应用记录：{error}"))?;
            std::fs::rename(&temporary, &path)
                .map_err(|error| format!("无法替换原默认应用记录：{error}"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result
    }

    fn app_name(bundle_id: &str, cache: &mut HashMap<String, Option<String>>) -> Option<String> {
        if bundle_id == AZIP_BUNDLE_ID {
            return Some("AZip".to_string());
        }
        cache
            .entry(bundle_id.to_string())
            .or_insert_with(|| {
                let escaped = bundle_id.replace('\\', "\\\\").replace('\'', "\\'");
                let output = Command::new("/usr/bin/mdfind")
                    .arg(format!("kMDItemCFBundleIdentifier == '{escaped}'"))
                    .output()
                    .ok()?;
                if !output.status.success() {
                    return None;
                }
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|path| path.ends_with(".app"))
                    .find_map(|path| {
                        Path::new(path)
                            .file_stem()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
            })
            .clone()
    }

    pub fn catalog() -> Result<FileAssociationCatalog, String> {
        let history = load_history()?;
        let mut name_cache = HashMap::new();
        let mut items = Vec::with_capacity(SUPPORTED_EXTENSIONS.len());
        for extension in SUPPORTED_EXTENSIONS {
            let uti =
                uti_for(extension).ok_or_else(|| format!("无法识别 .{extension} 的文件类型"))?;
            let handler = default_handler(&uti);
            let associated = handler.as_deref() == Some(AZIP_BUNDLE_ID);
            let default_app_name = handler
                .as_deref()
                .and_then(|bundle_id| app_name(bundle_id, &mut name_cache));
            items.push(FileAssociationItem {
                extension: extension.to_string(),
                uti,
                default_handler: handler,
                default_app_name,
                associated,
                can_restore: associated && history.previous_handlers.contains_key(extension),
            });
        }
        Ok(FileAssociationCatalog {
            supported: true,
            items,
        })
    }

    pub fn apply(extensions: Vec<String>) -> Result<FileAssociationCatalog, String> {
        let selected = validate_extensions(extensions)?;
        let _guard = OPERATION_LOCK
            .lock()
            .map_err(|_| "文件关联操作状态不可用".to_string())?;
        let mut history = load_history()?;
        let current = catalog()?;
        let mut history_changed = false;
        let mut errors = Vec::new();

        for item in &current.items {
            if selected.contains(&item.extension) {
                if item.associated {
                    continue;
                }
                if !history.previous_handlers.contains_key(&item.extension) {
                    if let Some(handler) = &item.default_handler {
                        history
                            .previous_handlers
                            .insert(item.extension.clone(), handler.clone());
                        history_changed = true;
                    }
                }
                // Save the previous handler before changing LaunchServices so an
                // interrupted operation cannot make the original choice unrecoverable.
                if history_changed {
                    save_history(&history)?;
                    history_changed = false;
                }
                if let Err(error) = set_default_handler(&item.uti, AZIP_BUNDLE_ID) {
                    errors.push(format!(".{}：{error}", item.extension));
                    break;
                }
            } else if item.associated {
                if let Some(previous) = history.previous_handlers.get(&item.extension).cloned() {
                    if previous != AZIP_BUNDLE_ID {
                        match set_default_handler(&item.uti, &previous) {
                            Ok(()) => {
                                history.previous_handlers.remove(&item.extension);
                                history_changed = true;
                            }
                            Err(error) => {
                                errors.push(format!(".{}：{error}", item.extension));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if history_changed {
            save_history(&history)?;
        }
        if !errors.is_empty() {
            return Err(format!("部分文件关联未能应用：{}", errors.join("；")));
        }
        catalog()
    }

    pub fn restore() -> Result<FileAssociationCatalog, String> {
        let _guard = OPERATION_LOCK
            .lock()
            .map_err(|_| "文件关联操作状态不可用".to_string())?;
        let mut history = load_history()?;
        let current = catalog()?;
        let mut changed = false;
        let mut errors = Vec::new();
        for item in current.items.iter().filter(|item| item.associated) {
            if let Some(previous) = history.previous_handlers.get(&item.extension).cloned() {
                if previous == AZIP_BUNDLE_ID {
                    continue;
                }
                match set_default_handler(&item.uti, &previous) {
                    Ok(()) => {
                        history.previous_handlers.remove(&item.extension);
                        changed = true;
                    }
                    Err(error) => {
                        errors.push(format!(".{}：{error}", item.extension));
                        break;
                    }
                }
            }
        }
        if changed {
            save_history(&history)?;
        }
        if !errors.is_empty() {
            return Err(format!("部分默认应用未能恢复：{}", errors.join("；")));
        }
        catalog()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn maps_supported_extensions_to_utis() {
            let zip = uti_for("zip").expect("zip UTI");
            assert!(!zip.is_empty());
            assert_eq!(zip, uti_for("zip").expect("zip UTI again"));
            assert!(uti_for("tar").is_some());
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        fs::File,
        io::Write,
        path::PathBuf,
        process::Command,
        sync::Mutex,
    };

    const DESKTOP_ID: &str = "AZip.desktop";
    static OPERATION_LOCK: Mutex<()> = Mutex::new(());

    fn mime_for(extension: &str) -> Option<&'static str> {
        Some(match extension {
            "zip" => "application/zip",
            "7z" => "application/x-7z-compressed",
            "rar" => "application/vnd.rar",
            "tar" => "application/x-tar",
            "gz" => "application/gzip",
            "tgz" => "application/x-compressed-tar",
            "bz2" => "application/x-bzip2",
            "tbz" | "tbz2" => "application/x-bzip-compressed-tar",
            "xz" => "application/x-xz",
            "txz" => "application/x-xz-compressed-tar",
            "zst" => "application/zstd",
            "tzst" => "application/x-zstd-compressed-tar",
            "jar" => "application/java-archive",
            "ipa" => "application/x-azip-ipa",
            "apk" => "application/vnd.android.package-archive",
            "cbz" => "application/vnd.comicbook+zip",
            "001" => "application/x-azip-split",
            _ => return None,
        })
    }

    fn history_path() -> Result<PathBuf, String> {
        dirs::config_dir()
            .map(|path| path.join(AZIP_BUNDLE_ID).join("file-associations.json"))
            .ok_or_else(|| "无法定位文件关联设置目录".to_string())
    }

    fn load_history() -> Result<AssociationHistory, String> {
        let path = history_path()?;
        if !path.exists() {
            return Ok(AssociationHistory::default());
        }
        let data = std::fs::read(&path)
            .map_err(|error| format!("无法读取原默认应用记录 {}：{error}", path.display()))?;
        serde_json::from_slice(&data).map_err(|error| format!("原默认应用记录已损坏：{error}"))
    }

    fn save_history(history: &AssociationHistory) -> Result<(), String> {
        let path = history_path()?;
        let parent = path.parent().ok_or_else(|| "无法定位文件关联设置目录".to_string())?;
        std::fs::create_dir_all(parent).map_err(|error| format!("无法创建文件关联设置目录：{error}"))?;
        let temporary = path.with_extension("json.tmp");
        let result = (|| -> Result<(), String> {
            let mut file = File::create(&temporary).map_err(|error| format!("无法写入原默认应用记录：{error}"))?;
            serde_json::to_writer_pretty(&mut file, history).map_err(|error| error.to_string())?;
            file.write_all(b"\n").and_then(|_| file.sync_all()).map_err(|error| error.to_string())?;
            std::fs::rename(&temporary, &path).map_err(|error| format!("无法替换原默认应用记录：{error}"))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result
    }

    fn default_handler(mime: &str) -> Result<Option<String>, String> {
        let output = Command::new("xdg-mime")
            .args(["query", "default", mime])
            .output()
            .map_err(|error| format!("无法调用 xdg-mime，请安装 xdg-utils：{error}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        let handler = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!handler.is_empty()).then_some(handler))
    }

    fn set_default_handler(mime: &str, desktop_id: &str) -> Result<(), String> {
        let status = Command::new("xdg-mime")
            .args(["default", desktop_id, mime])
            .status()
            .map_err(|error| format!("无法修改默认应用：{error}"))?;
        if !status.success() {
            return Err(format!("xdg-mime 未能设置 {mime} 的默认应用"));
        }
        match default_handler(mime)? {
            Some(actual) if actual == desktop_id => Ok(()),
            actual => Err(format!("系统未接受默认应用修改（当前仍为 {}）", actual.unwrap_or("未设置".into()))),
        }
    }

    fn app_name(handler: &str) -> String {
        if handler == DESKTOP_ID {
            "AZip".into()
        } else {
            handler.strip_suffix(".desktop").unwrap_or(handler).into()
        }
    }

    pub fn catalog() -> Result<FileAssociationCatalog, String> {
        let history = load_history()?;
        let mut items = Vec::with_capacity(SUPPORTED_EXTENSIONS.len());
        for extension in SUPPORTED_EXTENSIONS {
            let mime = mime_for(extension).ok_or_else(|| format!("无法识别 .{extension} 的文件类型"))?;
            let handler = default_handler(mime)?;
            let associated = handler.as_deref() == Some(DESKTOP_ID);
            items.push(FileAssociationItem {
                extension: extension.into(),
                uti: mime.into(),
                default_app_name: handler.as_deref().map(app_name),
                default_handler: handler,
                associated,
                can_restore: associated && history.previous_handlers.contains_key(extension),
            });
        }
        Ok(FileAssociationCatalog { supported: true, items })
    }

    pub fn apply(extensions: Vec<String>) -> Result<FileAssociationCatalog, String> {
        let selected = validate_extensions(extensions)?;
        let _guard = OPERATION_LOCK.lock().map_err(|_| "文件关联操作状态不可用".to_string())?;
        let mut history = load_history()?;
        let current = catalog()?;
        let mut history_changed = false;
        for item in &current.items {
            if selected.contains(&item.extension) {
                if item.associated {
                    continue;
                }
                if !history.previous_handlers.contains_key(&item.extension) {
                    if let Some(handler) = &item.default_handler {
                        history.previous_handlers.insert(item.extension.clone(), handler.clone());
                        history_changed = true;
                    }
                }
                if history_changed {
                    save_history(&history)?;
                    history_changed = false;
                }
                set_default_handler(&item.uti, DESKTOP_ID)
                    .map_err(|error| format!(".{}：{error}", item.extension))?;
            } else if item.associated {
                if let Some(previous) = history.previous_handlers.get(&item.extension).cloned() {
                    if previous != DESKTOP_ID {
                        set_default_handler(&item.uti, &previous)
                            .map_err(|error| format!(".{}：{error}", item.extension))?;
                        history.previous_handlers.remove(&item.extension);
                        history_changed = true;
                    }
                }
            }
        }
        if history_changed {
            save_history(&history)?;
        }
        catalog()
    }

    pub fn restore() -> Result<FileAssociationCatalog, String> {
        let _guard = OPERATION_LOCK.lock().map_err(|_| "文件关联操作状态不可用".to_string())?;
        let mut history = load_history()?;
        let current = catalog()?;
        let mut changed = false;
        for item in current.items.iter().filter(|item| item.associated) {
            if let Some(previous) = history.previous_handlers.get(&item.extension).cloned() {
                if previous != DESKTOP_ID {
                    set_default_handler(&item.uti, &previous)
                        .map_err(|error| format!(".{}：{error}", item.extension))?;
                    history.previous_handlers.remove(&item.extension);
                    changed = true;
                }
            }
        }
        if changed {
            save_history(&history)?;
        }
        catalog()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_supported_extension_has_a_specific_mime_type() {
            for extension in SUPPORTED_EXTENSIONS {
                assert!(mime_for(extension).is_some(), "missing MIME for {extension}");
            }
            assert_eq!(mime_for("001"), Some("application/x-azip-split"));
            assert_eq!(mime_for("ipa"), Some("application/x-azip-ipa"));
            assert_ne!(mime_for("ipa"), Some("application/octet-stream"));
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn catalog() -> Result<FileAssociationCatalog, String> {
    Ok(FileAssociationCatalog {
        supported: false,
        items: Vec::new(),
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn apply(extensions: Vec<String>) -> Result<FileAssociationCatalog, String> {
    validate_extensions(extensions)?;
    catalog()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn restore() -> Result<FileAssociationCatalog, String> {
    catalog()
}

#[cfg(target_os = "macos")]
pub use macos::{apply, catalog, restore};
#[cfg(target_os = "linux")]
pub use linux::{apply, catalog, restore};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions_are_unique() {
        let unique: BTreeSet<_> = SUPPORTED_EXTENSIONS.into_iter().collect();
        assert_eq!(unique.len(), SUPPORTED_EXTENSIONS.len());
    }

    #[test]
    fn selection_is_validated_and_deduplicated() {
        let selected = validate_extensions(vec![
            "zip".to_string(),
            "7z".to_string(),
            "zip".to_string(),
            "001".to_string(),
        ])
        .expect("valid selection");
        assert_eq!(
            selected.into_iter().collect::<Vec<_>>(),
            ["001", "7z", "zip"]
        );
        for invalid in [".zip", "ZIP", "exe", "../zip", ""] {
            assert!(validate_extensions(vec![invalid.to_string()]).is_err());
        }
    }

    #[test]
    fn association_history_round_trips() {
        let history = AssociationHistory {
            previous_handlers: HashMap::from([
                ("zip".to_string(), "com.apple.archiveutility".to_string()),
                ("7z".to_string(), "com.example.Unarchiver".to_string()),
            ]),
        };
        let json = serde_json::to_string(&history).expect("serialize history");
        assert_eq!(
            serde_json::from_str::<AssociationHistory>(&json).expect("deserialize history"),
            history
        );
    }

    #[test]
    fn missing_history_defaults_to_empty() {
        let history: AssociationHistory = serde_json::from_str("{}").expect("empty history");
        assert!(history.previous_handlers.is_empty());
    }
}
