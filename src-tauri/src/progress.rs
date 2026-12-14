/// 与桌面外壳无关的进度发送器。
///
/// Tauri 2 使用 IPC Channel，麒麟兼容外壳使用事件；压缩核心只依赖此接口。
pub struct ProgressChannel<T> {
    sender: Box<dyn Fn(T) -> Result<(), String> + Send + Sync>,
}

impl<T> ProgressChannel<T> {
    pub fn new<F>(sender: F) -> Self
    where
        F: Fn(T) -> Result<(), String> + Send + Sync + 'static,
    {
        Self {
            sender: Box::new(sender),
        }
    }

    pub fn send(&self, value: T) -> Result<(), String> {
        (self.sender)(value)
    }
}
