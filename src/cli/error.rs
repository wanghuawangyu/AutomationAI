// CLI 统一错误：格式固定为 `错误 [CODE]: message`，并映射退出码。
#[derive(Debug)]
pub struct CliError {
    pub code: i32,
    pub kind: String,
    pub message: String,
}

pub type CliResult<T> = Result<T, CliError>;

impl CliError {
    pub fn new(code: i32, kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code, kind: kind.into(), message: message.into() }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(2, "USAGE", message)
    }

    pub fn general(message: impl Into<String>) -> Self {
        Self::new(1, "ERROR", message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new(1, "IO_ERROR", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(7, "NOT_FOUND", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(8, "CONFLICT", message)
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(8, "VALIDATION_ERROR", message)
    }

    pub fn no_daemon(message: impl Into<String>) -> Self {
        Self::new(3, "DAEMON_NOT_FOUND", message)
    }

    pub fn start_failed(message: impl Into<String>) -> Self {
        Self::new(5, "START_FAILED", message)
    }

    pub fn service_failed(message: impl Into<String>) -> Self {
        Self::new(6, "SERVICE_ERROR", message)
    }

    pub fn wait_failed(message: impl Into<String>) -> Self {
        Self::new(4, "RUN_FAILED", message)
    }

    pub fn snapshot_missing(message: impl Into<String>) -> Self {
        Self::new(2, "SNAPSHOT_MISSING", message)
    }

    pub fn snapshot_corrupt(message: impl Into<String>) -> Self {
        Self::new(1, "SNAPSHOT_CORRUPT", message)
    }

    pub fn render(&self) -> String {
        format!("错误 [{}]: {}", self.kind, self.message)
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        CliError::io(e.to_string())
    }
}
