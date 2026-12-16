use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};

static CTRLC_FLAG: AtomicBool = AtomicBool::new(false);
static CTRLC_INIT: Once = Once::new();

fn ensure_ctrlc_handler() {
    CTRLC_INIT.call_once(|| {
        let _ = ctrlc::set_handler(|| {
            CTRLC_FLAG.store(true, Ordering::SeqCst);
        });
    });
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn proc_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "ProcessError".to_string(),
        message: msg.into(),
    })))
}

/// Диспетчер вызовов модуля `Process. ...`.
pub fn call_process(
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if matches!(
        method,
        "env_set" | "env_remove" | "set_cwd" | "run_capture" | "run_timeout" | "pipe" | "kill"
    ) && clearance < ClearanceLevel::Root
    {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            format!(
                "Метод 'Process.{}' изменяет окружение или управляет внешними процессами и требует #[clearance(root)]",
                method
            ),
            span,
        ));
    }

    match method {
        "args" => {
            let items: Vec<Value> = std::env::args().map(Value::String).collect();
            Ok(Value::Array(Rc::new(RefCell::new(items))))
        }
        "pid" => Ok(Value::Int(std::process::id() as i64)),
        "os_name" => Ok(Value::String(std::env::consts::OS.to_string())),
        "arch" => Ok(Value::String(std::env::consts::ARCH.to_string())),
        "cwd" => match std::env::current_dir() {
            Ok(p) => Ok(ok_val(Value::String(p.to_string_lossy().to_string()))),
            Err(e) => Ok(proc_err(format!("Не удалось определить рабочий каталог: {}", e))),
        },
        "set_cwd" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.set_cwd ожидает 1 аргумент (path)",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            match std::env::set_current_dir(&p) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(proc_err(format!("Не удалось сменить каталог на '{}': {}", p, e))),
            }
        }
        "env_get" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.env_get ожидает 1 аргумент (name)",
                    span,
                ));
            }
            let key = args[0].as_string(span)?;
            let val = std::env::var(&key).ok().map(|s| Box::new(Value::String(s)));
            Ok(Value::OptionVal(val))
        }
        "env_set" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.env_set ожидает 2 аргумента (name, value)",
                    span,
                ));
            }
            let key = args[0].as_string(span)?;
            let val = args[1].as_string(span)?;
            if key.is_empty() || key.contains('=') || key.contains('\0') {
                return Ok(proc_err("Недопустимое имя переменной окружения"));
            }
            std::env::set_var(&key, &val);
            Ok(Value::Void)
        }
        "env_remove" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.env_remove ожидает 1 аргумент (name)",
                    span,
                ));
            }
            let key = args[0].as_string(span)?;
            std::env::remove_var(&key);
            Ok(Value::Void)
        }
        "env_map" => {
            let mut m = BTreeMap::new();
            for (k, v) in std::env::vars() {
                m.insert(k, Value::String(v));
            }
            Ok(Value::Map(Rc::new(RefCell::new(m))))
        }
        "which" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.which ожидает 1 аргумент (program)",
                    span,
                ));
            }
            let prog = args[0].as_string(span)?;
            let path_env = std::env::var_os("PATH").unwrap_or_default();
            for dir in std::env::split_paths(&path_env) {
                let candidate = dir.join(&prog);
                if candidate.is_file() {
                    return Ok(Value::OptionVal(Some(Box::new(Value::String(
                        candidate.to_string_lossy().to_string(),
                    )))));
                }
                #[cfg(windows)]
                {
                    for ext in ["exe", "bat", "cmd"] {
                        let cand_ext = dir.join(format!("{}.{}", prog, ext));
                        if cand_ext.is_file() {
                            return Ok(Value::OptionVal(Some(Box::new(Value::String(
                                cand_ext.to_string_lossy().to_string(),
                            )))));
                        }
                    }
                }
            }
            Ok(Value::OptionVal(None))
        }
        "install_ctrlc" => {
            ensure_ctrlc_handler();
            CTRLC_FLAG.store(false, Ordering::SeqCst);
            Ok(Value::Void)
        }
        "was_ctrlc" => {
            ensure_ctrlc_handler();
            Ok(Value::Bool(CTRLC_FLAG.swap(false, Ordering::SeqCst)))
        }
        "pipe" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.pipe ожидает (program, stdin_text [, args_array])",
                    span,
                ));
            }
            let prog = args[0].as_string(span)?;
            let input_text = args[1].as_string(span)?;
            let mut cmd_args = Vec::new();
            if let Some(Value::Array(arr)) = args.get(2) {
                for a in arr.borrow().iter() {
                    cmd_args.push(a.as_string(span)?);
                }
            }
            let mut child = match Command::new(&prog)
                .args(&cmd_args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => return Ok(proc_err(format!("Не удалось запустить '{}': {}", prog, e))),
            };
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(input_text.as_bytes());
            }
            match child.wait_with_output() {
                Ok(out) => {
                    let mut m = BTreeMap::new();
                    m.insert(
                        "status".to_string(),
                        Value::Int(out.status.code().unwrap_or(-1) as i64),
                    );
                    m.insert("success".to_string(), Value::Bool(out.status.success()));
                    m.insert(
                        "stdout".to_string(),
                        Value::String(String::from_utf8_lossy(&out.stdout).to_string()),
                    );
                    m.insert(
                        "stderr".to_string(),
                        Value::String(String::from_utf8_lossy(&out.stderr).to_string()),
                    );
                    Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
                }
                Err(e) => Ok(proc_err(format!("Ошибка ожидания '{}': {}", prog, e))),
            }
        }
        "kill" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.kill ожидает 1 аргумент (pid)",
                    span,
                ));
            }
            let pid = args[0].as_i64(span)?;
            if pid <= 0 {
                return Ok(proc_err("PID должен быть положительным"));
            }
            #[cfg(windows)]
            let out = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .output();
            #[cfg(not(windows))]
            let out = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .output();
            match out {
                Ok(r) if r.status.success() => Ok(ok_val(Value::Void)),
                Ok(r) => Ok(proc_err(format!(
                    "Не удалось завершить процесс {}: {}",
                    pid,
                    String::from_utf8_lossy(&r.stderr).trim()
                ))),
                Err(e) => Ok(proc_err(format!("Ошибка завершения процесса {}: {}", pid, e))),
            }
        }
        "run_capture" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.run_capture ожидает (program [, args_array])",
                    span,
                ));
            }
            let prog = args[0].as_string(span)?;
            let mut cmd_args = Vec::new();
            if let Some(Value::Array(arr)) = args.get(1) {
                for a in arr.borrow().iter() {
                    cmd_args.push(a.as_string(span)?);
                }
            }
            match Command::new(&prog).args(&cmd_args).output() {
                Ok(out) => {
                    let mut m = BTreeMap::new();
                    m.insert(
                        "status".to_string(),
                        Value::Int(out.status.code().unwrap_or(-1) as i64),
                    );
                    m.insert("success".to_string(), Value::Bool(out.status.success()));
                    m.insert(
                        "stdout".to_string(),
                        Value::String(String::from_utf8_lossy(&out.stdout).to_string()),
                    );
                    m.insert(
                        "stderr".to_string(),
                        Value::String(String::from_utf8_lossy(&out.stderr).to_string()),
                    );
                    Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
                }
                Err(e) => Ok(proc_err(format!("Не удалось запустить '{}': {}", prog, e))),
            }
        }
        "run_timeout" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Process.run_timeout ожидает 3 аргумента (program, args_array, timeout_ms)",
                    span,
                ));
            }
            let prog = args[0].as_string(span)?;
            let mut cmd_args = Vec::new();
            if let Value::Array(arr) = &args[1] {
                for a in arr.borrow().iter() {
                    cmd_args.push(a.as_string(span)?);
                }
            }
            let timeout_ms = args[2].as_i64(span)?.max(1) as u64;
            let mut child = match Command::new(&prog)
                .args(&cmd_args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => return Ok(proc_err(format!("Не удалось запустить '{}': {}", prog, e))),
            };

            let start = Instant::now();
            let limit = Duration::from_millis(timeout_ms);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => match child.wait_with_output() {
                        Ok(out) => {
                            let mut m = BTreeMap::new();
                            m.insert(
                                "status".to_string(),
                                Value::Int(out.status.code().unwrap_or(-1) as i64),
                            );
                            m.insert("success".to_string(), Value::Bool(out.status.success()));
                            m.insert("timed_out".to_string(), Value::Bool(false));
                            m.insert(
                                "stdout".to_string(),
                                Value::String(String::from_utf8_lossy(&out.stdout).to_string()),
                            );
                            m.insert(
                                "stderr".to_string(),
                                Value::String(String::from_utf8_lossy(&out.stderr).to_string()),
                            );
                            return Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))));
                        }
                        Err(e) => {
                            return Ok(proc_err(format!("Ошибка ожидания '{}': {}", prog, e)))
                        }
                    },
                    Ok(None) => {
                        if start.elapsed() >= limit {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Ok(proc_err(format!(
                                "Превышено время ожидания ({} мс) процесса '{}'",
                                timeout_ms, prog
                            )));
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => {
                        return Ok(proc_err(format!(
                            "Ошибка проверки статуса '{}': {}",
                            prog, e
                        )))
                    }
                }
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Process.{}'", method),
            span,
        )),
    }
}
