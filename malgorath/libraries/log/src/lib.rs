use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

impl LogLevel {
    fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "debug" => Some(LogLevel::Debug),
            "info" => Some(LogLevel::Info),
            "warn" | "warning" => Some(LogLevel::Warn),
            "error" | "err" => Some(LogLevel::Error),
            _ => None,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            LogLevel::Debug => "DEBUG",
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

pub struct LogRegistry {
    pub level: LogLevel,
    pub log_file: Option<String>,
    pub max_bytes: u64,
    pub console_enabled: bool,
}

impl Default for LogRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl LogRegistry {
    pub fn new() -> Self {
        let env_level = std::env::var("MALGORATH_LOG")
            .ok()
            .and_then(|s| LogLevel::from_str(&s))
            .unwrap_or(LogLevel::Info);
        Self {
            level: env_level,
            log_file: None,
            max_bytes: 5 * 1024 * 1024,
            console_enabled: true,
        }
    }

    fn write_record(&self, level: LogLevel, msg: &str) {
        if level < self.level {
            return;
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("[{}][{}] {}", secs, level.label(), msg);
        if self.console_enabled {
            eprintln!("{}", line);
        }
        if let Some(ref path) = self.log_file {
            if let Ok(meta) = fs::metadata(path) {
                if self.max_bytes > 0 && meta.len() >= self.max_bytes {
                    let rotated = format!("{}.1", path);
                    let _ = fs::remove_file(&rotated);
                    let _ = fs::rename(path, &rotated);
                }
            }
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{}", line);
            }
        }
    }
}

/// Диспетчер вызовов модуля `Log->>...`.
pub fn call_log(
    reg: &mut LogRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "set_level" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Log->>set_level ожидает 1 аргумент (debug|info|warn|error)", span));
            }
            let raw = args[0].as_string(span)?;
            let Some(lvl) = LogLevel::from_str(&raw) else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Неизвестный уровень логирования '{}': допустимы debug, info, warn, error", raw),
                    span,
                ));
            };
            reg.level = lvl;
            Ok(Value::Void)
        }
        "init_file" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Log->>init_file ожидает (path [, max_bytes])", span));
            }
            let path = args[0].as_string(span)?;
            if let Some(sz) = args.get(1) {
                reg.max_bytes = sz.as_i64(span)?.max(1024) as u64;
            }
            reg.log_file = Some(path);
            Ok(Value::Void)
        }
        "set_console" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Log->>set_console ожидает (bool)", span));
            }
            reg.console_enabled = args[0].as_bool(span)?;
            Ok(Value::Void)
        }
        "debug" | "info" | "warn" | "error" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Log->>{} ожидает сообщение", method), span));
            }
            let lvl = match method {
                "debug" => LogLevel::Debug,
                "info" => LogLevel::Info,
                "warn" => LogLevel::Warn,
                "error" => LogLevel::Error,
                _ => LogLevel::Info,
            };
            let msg = args.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ");
            reg.write_record(lvl, &msg);
            Ok(Value::Void)
        }
        _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Log->>{}'", method), span)),
    }
}
