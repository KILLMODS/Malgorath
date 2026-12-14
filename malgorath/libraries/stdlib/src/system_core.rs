use crate::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use sysinfo::{Disks, System};

pub fn call(
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if clearance < ClearanceLevel::Kernel {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            format!(
                "Вызов SystemCore->>{}() заблокирован во время выполнения: требуется допуск 'kernel' или 'root'",
                method
            ),
            span,
        ));
    }

    match method {
        "system_dirs" => {
            let mut dirs = Vec::new();
            #[cfg(target_os = "windows")]
            {
                let win_dir =
                    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
                dirs.push(Value::String(format!("{}\\System32", win_dir)));
                dirs.push(Value::String(win_dir));
            }
            #[cfg(not(target_os = "windows"))]
            {
                dirs.push(Value::String("/proc".to_string()));
                dirs.push(Value::String("/sys".to_string()));
                dirs.push(Value::String("/etc".to_string()));
            }
            dirs.push(Value::String(
                std::env::temp_dir().to_string_lossy().to_string(),
            ));
            if let Ok(cwd) = std::env::current_dir() {
                dirs.push(Value::String(cwd.to_string_lossy().to_string()));
            }
            Ok(Value::Array(Rc::new(RefCell::new(dirs))))
        }
        "kernel_info_path" => {
            #[cfg(target_os = "windows")]
            let p = {
                let win_dir =
                    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
                format!("{}\\System32", win_dir)
            };
            #[cfg(not(target_os = "windows"))]
            let p = "/proc".to_string();
            Ok(Value::String(p))
        }
        "inspect_system_dir" => {
            if clearance < ClearanceLevel::Root {
                return Err(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    "SystemCore->>inspect_system_dir() требует '#[clearance(root)]'",
                    span,
                ));
            }
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "SystemCore->>inspect_system_dir ожидает 1 строковый аргумент пути",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let entries = std::fs::read_dir(&path).map_err(|e| {
                Diagnostic::error(
                    ErrorKind::SystemError,
                    format!("Не удалось прочитать системный каталог '{}': {}", path, e),
                    span,
                )
            })?;
            let mut count = 0usize;
            for _ in entries {
                count += 1;
                if count >= 5000 {
                    break;
                }
            }
            Ok(Value::String(format!(
                "Каталог '{}' доступен (просмотрено записей: {})",
                path, count
            )))
        }
        "cpu_info" => {
            let mut sys = System::new_all();
            sys.refresh_cpu_all();
            let brand = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_else(|| "Неизвестный CPU".to_string());
            let logical_cores = sys.cpus().len() as i64;
            let physical_cores = sys.physical_core_count().unwrap_or(logical_cores as usize) as i64;
            let arch = std::env::consts::ARCH.to_string();
            let os = System::long_os_version().unwrap_or_else(|| std::env::consts::OS.to_string());

            let summary = format!(
                "CPU: {} | Логических ядер: {} | Физических ядер: {} | Архитектура: {} | ОС: {}",
                brand, logical_cores, physical_cores, arch, os
            );
            let mut props = HashMap::new();
            props.insert("brand".to_string(), Value::String(brand));
            props.insert("cores".to_string(), Value::Int(logical_cores));
            props.insert("physical_cores".to_string(), Value::Int(physical_cores));
            props.insert("arch".to_string(), Value::String(arch));
            props.insert("os".to_string(), Value::String(os));
            Ok(Value::HardwareInfo { summary, props })
        }
        "cpu_cores" => {
            let sys = System::new_all();
            Ok(Value::Int(sys.cpus().len() as i64))
        }
        "ram_info" => {
            let mut sys = System::new_all();
            sys.refresh_memory();
            let total_mb = (sys.total_memory() / (1024 * 1024)) as i64;
            let used_mb = (sys.used_memory() / (1024 * 1024)) as i64;
            let free_mb = (sys.available_memory() / (1024 * 1024)) as i64;
            let summary = format!(
                "ОЗУ всего: {} МБ | Занято: {} МБ | Доступно: {} МБ",
                total_mb, used_mb, free_mb
            );
            let mut props = HashMap::new();
            props.insert("total_mb".to_string(), Value::Int(total_mb));
            props.insert("used_mb".to_string(), Value::Int(used_mb));
            props.insert("free_mb".to_string(), Value::Int(free_mb));
            Ok(Value::HardwareInfo { summary, props })
        }
        "ram_total_mb" => {
            let mut sys = System::new_all();
            sys.refresh_memory();
            Ok(Value::Int((sys.total_memory() / (1024 * 1024)) as i64))
        }
        "ram_used_mb" => {
            let mut sys = System::new_all();
            sys.refresh_memory();
            Ok(Value::Int((sys.used_memory() / (1024 * 1024)) as i64))
        }
        "disk_info" => {
            let disks = Disks::new_with_refreshed_list();
            let mut out = Vec::new();
            for d in disks.list() {
                let total_gb = d.total_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                let avail_gb = d.available_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                out.push(Value::String(format!(
                    "{} ({}): {:.2} ГБ свободно / {:.2} ГБ всего",
                    d.mount_point().to_string_lossy(),
                    d.name().to_string_lossy(),
                    avail_gb,
                    total_gb
                )));
            }
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
        "process_memory" => {
            let mut sys = System::new_all();
            sys.refresh_all();
            let pid = sysinfo::get_current_pid().map_err(|e| {
                Diagnostic::error(
                    ErrorKind::SystemError,
                    format!("Не удалось получить PID текущего процесса: {}", e),
                    span,
                )
            })?;
            let mem = sys.process(pid).map(|p| p.memory() as i64).unwrap_or(0);
            Ok(Value::Int(mem))
        }
        "process_pid" => Ok(Value::Int(std::process::id() as i64)),
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'SystemCore->>{}'", method),
            span,
        )),
    }
}
