pub use malgorath_files as files;
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use malgorath_win32::{validate_win32_binding, HostArchCaps, TargetArch};
use malgorath_win64::validate_win64_binding;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::process::Command;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Disks, System};

/// Единая проверка правил выбора разрядности библиотек `Win`, `Win32`, `Win64` на этапе `vault<...>::bind`.
pub fn validate_vault_architectures(
    libraries: &[String],
    target_arch: TargetArch,
    caps: HostArchCaps,
    span: Span,
) -> MlgResult<()> {
    let has_win32 = libraries.iter().any(|l| l == "Win32");
    let has_win64 = libraries.iter().any(|l| l == "Win64");

    if has_win32 && has_win64 {
        return Err(Diagnostic::error_with_details(
            "E043",
            ErrorKind::ConflictingArchitectureError,
            "Нельзя подключать Win32 и Win64 в одной программе одновременно (ConflictingArchitectureError).",
            "Оставьте только одну разрядность (Win32 или Win64) либо используйте универсальную библиотеку Win@1.0.",
            span,
        ));
    }

    if has_win32 {
        validate_win32_binding(target_arch, caps, span)?;
    }
    if has_win64 {
        validate_win64_binding(target_arch, caps, span)?;
    }
    Ok(())
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn sys_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "SystemError".to_string(),
        message: msg.into(),
    })))
}

/// Диспетчер вызовов библиотек `Win`, `Win32` и `Win64`.
pub fn call_win(
    module_name: &str,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    start_instant: Instant,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "os_info" => {
            let caps = HostArchCaps::detect();
            let mut m = BTreeMap::new();
            m.insert("os".to_string(), Value::String(caps.os.to_string()));
            m.insert("arch".to_string(), Value::String(caps.cpu_arch.to_string()));
            m.insert(
                "pointer_width".to_string(),
                Value::String(caps.pointer_width.to_string()),
            );
            m.insert(
                "supports_32bit".to_string(),
                Value::String(caps.supports_32bit.to_string()),
            );
            m.insert(
                "supports_64bit".to_string(),
                Value::String(caps.supports_64bit.to_string()),
            );
            m.insert(
                "wow64".to_string(),
                Value::String(caps.wow64_active.to_string()),
            );
            m.insert(
                "binding".to_string(),
                Value::String(module_name.to_string()),
            );
            Ok(Value::Map(Rc::new(RefCell::new(m))))
        }
        "arch" => {
            let bits = match module_name {
                "Win32" => "x86 (32-bit)".to_string(),
                "Win64" => "x64 (64-bit)".to_string(),
                _ => {
                    let caps = HostArchCaps::detect();
                    format!("{} ({}-bit)", caps.cpu_arch, caps.pointer_width)
                }
            };
            Ok(Value::String(bits))
        }
        "is_windows" => Ok(Value::Bool(cfg!(windows))),
        "uptime" => Ok(Value::Int(System::uptime() as i64)),
        "hardware_specs" => {
            let mut sys = System::new_all();
            sys.refresh_cpu_all();
            sys.refresh_memory();
            let caps = HostArchCaps::detect();
            let brand = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_else(|| "Неизвестный CPU".to_string());
            let logical_cores = sys.cpus().len();
            let physical_cores = sys.physical_core_count().unwrap_or(logical_cores);
            let total_mb = sys.total_memory() / (1024 * 1024);
            let used_mb = sys.used_memory() / (1024 * 1024);
            let free_mb = sys.available_memory() / (1024 * 1024);
            let os_name = System::long_os_version().unwrap_or_else(|| caps.os.to_string());

            let disks = Disks::new_with_refreshed_list();
            let disk_list: Vec<String> = disks
                .list()
                .iter()
                .map(|d| {
                    let tot = d.total_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                    let av = d.available_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                    format!(
                        "{} ({:.1}/{:.1} ГБ)",
                        d.mount_point().to_string_lossy(),
                        av,
                        tot
                    )
                })
                .collect();

            let mut m = BTreeMap::new();
            m.insert("cpu_brand".to_string(), Value::String(brand));
            m.insert(
                "cpu_cores".to_string(),
                Value::String(logical_cores.to_string()),
            );
            m.insert(
                "physical_cores".to_string(),
                Value::String(physical_cores.to_string()),
            );
            m.insert(
                "ram_total_mb".to_string(),
                Value::String(total_mb.to_string()),
            );
            m.insert(
                "ram_used_mb".to_string(),
                Value::String(used_mb.to_string()),
            );
            m.insert(
                "ram_free_mb".to_string(),
                Value::String(free_mb.to_string()),
            );
            m.insert("disks".to_string(), Value::String(disk_list.join("; ")));
            m.insert("os".to_string(), Value::String(os_name));
            m.insert("arch".to_string(), Value::String(caps.cpu_arch.to_string()));
            m.insert(
                "pointer_width".to_string(),
                Value::String(caps.pointer_width.to_string()),
            );
            m.insert(
                "uptime_sec".to_string(),
                Value::String(System::uptime().to_string()),
            );
            Ok(Value::Map(Rc::new(RefCell::new(m))))
        }
        "process_list" => {
            let mut sys = System::new_all();
            sys.refresh_all();
            let mut list = Vec::new();
            for (pid, p) in sys.processes() {
                let mut m = BTreeMap::new();
                m.insert("pid".to_string(), Value::String(pid.as_u32().to_string()));
                m.insert(
                    "name".to_string(),
                    Value::String(p.name().to_string_lossy().to_string()),
                );
                m.insert(
                    "cpu_percent".to_string(),
                    Value::String(format!("{:.1}", p.cpu_usage())),
                );
                m.insert(
                    "memory_mb".to_string(),
                    Value::String(format!("{:.2}", p.memory() as f64 / (1024.0 * 1024.0))),
                );
                list.push(Value::Map(Rc::new(RefCell::new(m))));
            }
            Ok(Value::Array(Rc::new(RefCell::new(list))))
        }
        "env_get" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("{}->>env_get ожидает 1 аргумент (key)", module_name),
                    span,
                ));
            }
            let key = args[0].as_string(span)?;
            match env::var(&key) {
                Ok(val) => Ok(Value::OptionVal(Some(Box::new(Value::String(val))))),
                Err(_) => Ok(Value::OptionVal(None)),
            }
        }
        "env_set" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("{}->>env_set ожидает 2 аргумента (key, value)", module_name),
                    span,
                ));
            }
            let key = args[0].as_string(span)?;
            let val = args[1].as_string(span)?;
            if key.is_empty() || key.contains('=') || key.contains('\0') {
                return Ok(sys_err("Недопустимое имя переменной окружения"));
            }
            env::set_var(&key, &val);
            Ok(ok_val(Value::Void))
        }
        "current_dir" => match env::current_dir() {
            Ok(p) => Ok(ok_val(Value::String(p.to_string_lossy().to_string()))),
            Err(e) => Ok(sys_err(format!(
                "Не удалось получить текущую директорию: {}",
                e
            ))),
        },
        "set_current_dir" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "{}->>set_current_dir ожидает 1 аргумент (path)",
                        module_name
                    ),
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            match env::set_current_dir(&path) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(sys_err(format!(
                    "Не удалось сменить директорию на '{}': {}",
                    path, e
                ))),
            }
        }
        "sleep" | "Sleep" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("{}->>{} ожидает 1 аргумент (ms)", module_name, method),
                    span,
                ));
            }
            let ms = args[0].as_i64(span)?;
            if ms > 0 {
                // Ограничиваем разовый sleep разумным пределом безопасности, но поддерживаем стандартные задержки.
                let bounded = (ms as u64).min(60_000);
                thread::sleep(Duration::from_millis(bounded));
            }
            Ok(Value::Void)
        }
        "tick_ms" => {
            let elapsed = start_instant.elapsed().as_millis() as i64;
            Ok(Value::Int(elapsed))
        }
        "unix_ms" => {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Ok(Value::Int(ms))
        }
        "exec" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "{}->>exec ожидает 1 или 2 аргумента (program [, args])",
                        module_name
                    ),
                    span,
                ));
            }
            if clearance < ClearanceLevel::Kernel {
                return Err(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    format!(
                        "Запуск внешней программы через {}->>exec требует '#[clearance(kernel)]' или 'root'",
                        module_name
                    ),
                    span,
                ));
            }
            let program = args[0].as_string(span)?;
            let mut cmd_args: Vec<String> = Vec::new();
            if args.len() == 2 {
                if let Value::Array(arr) = &args[1] {
                    for item in arr.borrow().iter() {
                        cmd_args.push(item.to_string());
                    }
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Второй аргумент exec должен быть массивом array<string>",
                        span,
                    ));
                }
            }
            match Command::new(&program).args(&cmd_args).status() {
                Ok(status) => Ok(ok_val(Value::Int(status.code().unwrap_or(-1) as i64))),
                Err(e) => Ok(sys_err(format!(
                    "Не удалось запустить '{}': {}",
                    program, e
                ))),
            }
        }
        "exec_capture" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "{}->>exec_capture ожидает 1 или 2 аргумента (program [, args])",
                        module_name
                    ),
                    span,
                ));
            }
            if clearance < ClearanceLevel::Kernel {
                return Err(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    format!(
                        "Запуск внешней программы через {}->>exec_capture требует '#[clearance(kernel)]' или 'root'",
                        module_name
                    ),
                    span,
                ));
            }
            let program = args[0].as_string(span)?;
            let mut cmd_args: Vec<String> = Vec::new();
            if args.len() == 2 {
                if let Value::Array(arr) = &args[1] {
                    for item in arr.borrow().iter() {
                        cmd_args.push(item.to_string());
                    }
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Второй аргумент exec_capture должен быть массивом array<string>",
                        span,
                    ));
                }
            }
            match Command::new(&program).args(&cmd_args).output() {
                Ok(out) => {
                    let mut m = BTreeMap::new();
                    m.insert(
                        "exit_code".to_string(),
                        Value::String(out.status.code().unwrap_or(-1).to_string()),
                    );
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
                Err(e) => Ok(sys_err(format!(
                    "Не удалось запустить '{}': {}",
                    program, e
                ))),
            }
        }
        "reg_read" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "{}->>reg_read ожидает 3 аргумента (hive, subkey, name)",
                        module_name
                    ),
                    span,
                ));
            }
            let hive = args[0].as_string(span)?;
            let subkey = args[1].as_string(span)?;
            let name = args[2].as_string(span)?;
            if hive.eq_ignore_ascii_case("HKLM") && clearance < ClearanceLevel::Root {
                return Err(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    "Чтение ветки реестра HKLM требует '#[clearance(root)]'",
                    span,
                ));
            }
            reg_read_impl(&hive, &subkey, &name)
        }
        "reg_write" => {
            if args.len() != 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "{}->>reg_write ожидает 4 аргумента (hive, subkey, name, value)",
                        module_name
                    ),
                    span,
                ));
            }
            let hive = args[0].as_string(span)?;
            let subkey = args[1].as_string(span)?;
            let name = args[2].as_string(span)?;
            let val = args[3].as_string(span)?;
            if hive.eq_ignore_ascii_case("HKLM") && clearance < ClearanceLevel::Root {
                return Err(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    "Запись в ветку реестра HKLM требует '#[clearance(root)]'",
                    span,
                ));
            }
            reg_write_impl(&hive, &subkey, &name, &val)
        }
        "clipboard_get" => clipboard_get_impl(),
        "clipboard_set" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("{}->>clipboard_set ожидает 1 аргумент (text)", module_name),
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            clipboard_set_impl(&text)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод '{}->>{}'", module_name, method),
            span,
        )),
    }
}

#[cfg(windows)]
fn reg_read_impl(hive: &str, subkey: &str, name: &str) -> MlgResult<Value> {
    let full_key = format!("{}\\{}", hive, subkey);
    match Command::new("reg")
        .args(["query", &full_key, "/v", name])
        .output()
    {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            Ok(ok_val(Value::String(text.trim().to_string())))
        }
        Ok(out) => Ok(sys_err(format!(
            "Параметр реестра не найден: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!("Ошибка вызова reg.exe: {}", e))),
    }
}

#[cfg(not(windows))]
fn reg_read_impl(_hive: &str, _subkey: &str, _name: &str) -> MlgResult<Value> {
    Ok(sys_err(
        "Реестр Windows недоступен на текущей ОС (поддерживается только на Windows)",
    ))
}

#[cfg(windows)]
fn reg_write_impl(hive: &str, subkey: &str, name: &str, value: &str) -> MlgResult<Value> {
    let full_key = format!("{}\\{}", hive, subkey);
    match Command::new("reg")
        .args([
            "add", &full_key, "/v", name, "/t", "REG_SZ", "/d", value, "/f",
        ])
        .output()
    {
        Ok(out) if out.status.success() => Ok(ok_val(Value::Void)),
        Ok(out) => Ok(sys_err(format!(
            "Ошибка записи в реестр: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!("Ошибка вызова reg.exe: {}", e))),
    }
}

#[cfg(not(windows))]
fn reg_write_impl(_hive: &str, _subkey: &str, _name: &str, _value: &str) -> MlgResult<Value> {
    Ok(sys_err(
        "Запись в реестр Windows недоступна на текущей ОС (поддерживается только на Windows)",
    ))
}

#[cfg(windows)]
fn clipboard_get_impl() -> MlgResult<Value> {
    match Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard"])
        .output()
    {
        Ok(out) if out.status.success() => Ok(ok_val(Value::String(
            String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string(),
        ))),
        Ok(out) => Ok(sys_err(format!(
            "Ошибка чтения буфера обмена: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!("Буфер обмена недоступен: {}", e))),
    }
}

#[cfg(not(windows))]
fn clipboard_get_impl() -> MlgResult<Value> {
    Ok(sys_err(
        "Системный буфер обмена Windows недоступен в текущем окружении",
    ))
}

#[cfg(windows)]
fn clipboard_set_impl(text: &str) -> MlgResult<Value> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = match Command::new("clip").stdin(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return Ok(sys_err(format!("Ошибка запуска clip.exe: {}", e))),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    match child.wait() {
        Ok(st) if st.success() => Ok(ok_val(Value::Void)),
        _ => Ok(sys_err("Не удалось записать текст в буфер обмена")),
    }
}

#[cfg(not(windows))]
fn clipboard_set_impl(_text: &str) -> MlgResult<Value> {
    Ok(sys_err(
        "Системный буфер обмена Windows недоступен в текущем окружении",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_win_hardware_specs_process_list_and_uptime() {
        let now = Instant::now();
        let specs = call_win(
            "Win",
            "hardware_specs",
            vec![],
            ClearanceLevel::User,
            now,
            Span::unknown(),
        )
        .unwrap();
        if let Value::Map(m) = specs {
            let b = m.borrow();
            assert!(b.contains_key("cpu_brand"));
            assert!(b.contains_key("ram_total_mb"));
            assert!(b.contains_key("os"));
        } else {
            panic!("expected specs map");
        }

        let procs = call_win(
            "Win",
            "process_list",
            vec![],
            ClearanceLevel::User,
            now,
            Span::unknown(),
        )
        .unwrap();
        if let Value::Array(arr) = procs {
            assert!(!arr.borrow().is_empty());
        } else {
            panic!("expected processes array");
        }

        let up = call_win(
            "Win",
            "uptime",
            vec![],
            ClearanceLevel::User,
            now,
            Span::unknown(),
        )
        .unwrap();
        assert!(up.as_i64(Span::unknown()).unwrap() >= 0);
    }
}
