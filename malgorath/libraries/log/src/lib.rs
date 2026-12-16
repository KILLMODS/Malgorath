use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::rc::Rc;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Text,
    Json,
}

pub struct LogRegistry {
    pub level: LogLevel,
    pub log_file: Option<String>,
    pub extra_files: Vec<String>,
    pub max_bytes: u64,
    pub console_enabled: bool,
    pub format: LogFormat,
    pub records: Vec<String>,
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
            extra_files: Vec::new(),
            max_bytes: 5 * 1024 * 1024,
            console_enabled: true,
            format: LogFormat::Text,
            records: Vec::new(),
        }
    }

    fn write_to_path(&self, path: &str, line: &str) {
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

    fn write_record(&mut self, level: LogLevel, msg: &str) {
        if level < self.level {
            return;
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = match self.format {
            LogFormat::Text => format!("[{}][{}] {}", secs, level.label(), msg),
            LogFormat::Json => {
                let esc = msg.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
                format!(
                    "{{\"ts\":{},\"level\":\"{}\",\"message\":\"{}\"}}",
                    secs,
                    level.label(),
                    esc
                )
            }
        };
        if self.records.len() >= 10_000 {
            self.records.remove(0);
        }
        self.records.push(line.clone());
        if self.console_enabled {
            eprintln!("{}", line);
        }
        if let Some(ref path) = self.log_file {
            self.write_to_path(path, &line);
        }
        for path in &self.extra_files {
            self.write_to_path(path, &line);
        }
    }
}

/// Диспетчер вызовов модуля `Log. ...`.
pub fn call_log(
    reg: &mut LogRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "set_level" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Log.set_level ожидает 1 аргумент (debug|info|warn|error)",
                    span,
                ));
            }
            let raw = args[0].as_string(span)?;
            let Some(lvl) = LogLevel::from_str(&raw) else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Неизвестный уровень логирования '{}': допустимы debug, info, warn, error",
                        raw
                    ),
                    span,
                ));
            };
            reg.level = lvl;
            Ok(Value::Void)
        }
        "set_format" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Log.set_format ожидает 1 аргумент (\"text\" | \"json\")",
                    span,
                ));
            }
            let fmt = args[0].as_string(span)?.to_lowercase();
            reg.format = match fmt.as_str() {
                "json" => LogFormat::Json,
                "text" => LogFormat::Text,
                other => {
                    return Err(Diagnostic::error(
                        ErrorKind::FormatError,
                        format!("Неизвестный формат Log '{}': используйте text или json", other),
                        span,
                    ))
                }
            };
            Ok(Value::Void)
        }
        "init_file" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Log.init_file ожидает (path [, max_bytes])",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            if let Some(sz) = args.get(1) {
                reg.max_bytes = sz.as_i64(span)?.max(1024) as u64;
            }
            reg.log_file = Some(path);
            Ok(Value::Void)
        }
        "add_target" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Log.add_target ожидает 1 аргумент (path)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            if !reg.extra_files.contains(&path) {
                reg.extra_files.push(path);
            }
            Ok(Value::Void)
        }
        "set_console" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Log.set_console ожидает (bool)",
                    span,
                ));
            }
            reg.console_enabled = args[0].as_bool(span)?;
            Ok(Value::Void)
        }
        "get_records" => {
            let items: Vec<Value> = reg.records.iter().map(|s| Value::String(s.clone())).collect();
            Ok(Value::Array(Rc::new(RefCell::new(items))))
        }
        "clear_records" => {
            reg.records.clear();
            Ok(Value::Void)
        }
        "debug" | "info" | "warn" | "error" => {
            if args.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Log.{} ожидает сообщение", method),
                    span,
                ));
            }
            let lvl = match method {
                "debug" => LogLevel::Debug,
                "info" => LogLevel::Info,
                "warn" => LogLevel::Warn,
                "error" => LogLevel::Error,
                _ => LogLevel::Info,
            };
            let msg = args
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            reg.write_record(lvl, &msg);
            Ok(Value::Void)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Log.{}'", method),
            span,
        )),
    }
}
