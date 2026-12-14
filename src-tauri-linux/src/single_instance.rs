use std::{
    fs,
    os::unix::fs::PermissionsExt,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
};

pub enum Launch {
    Primary(UnixListener),
    Secondary,
}

fn socket_path() -> Result<PathBuf, String> {
    let base = dirs::runtime_dir()
        .or_else(dirs::cache_dir)
        .ok_or_else(|| "无法定位当前用户的运行目录".to_string())?;
    let directory = base.join("azip");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建单实例运行目录：{error}"))?;
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("无法保护单实例运行目录：{error}"))?;
    Ok(directory.join("desktop.sock"))
}

fn forward(stream: &mut UnixStream, arguments: &[String]) -> Result<(), String> {
    serde_json::to_writer(stream, arguments)
        .map_err(|error| format!("无法向已运行的 AZip 发送文件：{error}"))
}

/// 使用仅当前用户可访问的 Unix Socket，避免依赖旧版 Tauri 单实例插件。
pub fn launch(arguments: &[String]) -> Result<Launch, String> {
    let socket = socket_path()?;
    match UnixStream::connect(&socket) {
        Ok(mut stream) => {
            forward(&mut stream, arguments)?;
            return Ok(Launch::Secondary);
        }
        Err(error)
            if !matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(format!("无法连接已运行的 AZip：{error}"));
        }
        _ => {}
    }

    if socket.exists() {
        fs::remove_file(&socket).map_err(|error| format!("无法清理失效的实例套接字：{error}"))?;
    }
    match UnixListener::bind(&socket) {
        Ok(listener) => {
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("无法保护实例套接字：{error}"))?;
            Ok(Launch::Primary(listener))
        }
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            let mut stream = UnixStream::connect(&socket)
                .map_err(|connect_error| format!("无法启动单实例服务：{connect_error}"))?;
            forward(&mut stream, arguments)?;
            Ok(Launch::Secondary)
        }
        Err(error) => Err(format!("无法创建单实例服务：{error}")),
    }
}
