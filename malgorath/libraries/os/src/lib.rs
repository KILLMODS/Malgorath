use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};
use sysinfo::System;

pub mod control;

pub const ROOT_ACCESS_DENIED_MSG: &str = "Отказано в доступе. Для библиотеки OS нужен уровень root: запустите программу от имени администратора и укажите clearance(root)";

#[derive(Default)]
pub struct OsState {
    pub audit_log_path: Option<String>,
    pub force_non_admin: bool,
    pub allow_without_admin: bool,
}

impl OsState {
    pub fn new(force_non_admin: bool, allow_without_admin: bool) -> Self {
        Self {
            audit_log_path: None,
            force_non_admin,
            allow_without_admin,
        }
    }

    pub fn log_action(&self, action: &str, details: &str) {
        let Some(ref log_path) = self.audit_log_path else {
            return;
        };
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(f, "[{}] OS->>{} | {}", ts, action, details);
        }
    }
}

/// Проверяет реальные привилегии администратора/root в ОС.
#[cfg(unix)]
pub fn is_process_elevated() -> bool {
    extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() == 0 }
}

#[cfg(windows)]
pub fn is_process_elevated() -> bool {
    use std::ffi::c_void;
    type FnIsUserAnAdmin = unsafe extern "system" fn() -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    unsafe {
        let h_shell = LoadLibraryA(b"shell32.dll\0".as_ptr());
        if h_shell.is_null() {
            return false;
        }
        let proc_addr = GetProcAddress(h_shell, b"IsUserAnAdmin\0".as_ptr());
        if proc_addr.is_null() {
            return false;
        }
        let func: FnIsUserAnAdmin = std::mem::transmute(proc_addr);
        func() != 0
    }
}

/// Единая проверка доступа к библиотеке OS при bind и при каждом вызове.
pub fn verify_os_access(
    clearance: ClearanceLevel,
    force_non_admin: bool,
    allow_without_admin: bool,
    span: Span,
) -> MlgResult<()> {
    let has_clearance = clearance == ClearanceLevel::Root;
    let has_admin = !force_non_admin && (allow_without_admin || is_process_elevated());
    if !has_clearance || !has_admin {
        return Err(Diagnostic::error_with_details(
            "E028",
            ErrorKind::AccessDenied,
            ROOT_ACCESS_DENIED_MSG,
            "Запустите программу от имени администратора (root) и добавьте #[clearance(root)] в заголовок файла.",
            span,
        ));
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

fn expect_args(args: &[Value], min: usize, max: usize, name: &str, span: Span) -> MlgResult<()> {
    if args.len() < min || args.len() > max {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "OS->>{} ожидает от {} до {} аргумент(ов), получено {}",
                name,
                min,
                max,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

pub fn call_os(
    state: &mut OsState,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    verify_os_access(
        clearance,
        state.force_non_admin,
        state.allow_without_admin,
        span,
    )?;

    match method {
        "set_audit_log" => {
            expect_args(&args, 1, 1, "set_audit_log", span)?;
            let path = args[0].as_string(span)?;
            if path.trim().is_empty() {
                state.audit_log_path = None;
            } else {
                if let Some(parent) = Path::new(&path).parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = fs::create_dir_all(parent);
                    }
                }
                state.audit_log_path = Some(path.clone());
                state.log_action("set_audit_log", &format!("включён журнал: {}", path));
            }
            Ok(ok_val(Value::Void))
        }
        "is_admin" => {
            expect_args(&args, 0, 0, "is_admin", span)?;
            Ok(Value::Bool(is_process_elevated()))
        }
        "uptime" => {
            expect_args(&args, 0, 0, "uptime", span)?;
            Ok(Value::Int(System::uptime() as i64))
        }
        "run" => {
            expect_args(&args, 1, 3, "run", span)?;
            let program = args[0].as_string(span)?;
            let cmd_args = extract_string_args(args.get(1), span)?;
            let wait = if let Some(w) = args.get(2) {
                w.as_bool(span)?
            } else {
                true
            };
            state.log_action(
                "run",
                &format!("{} {:?} (wait={})", program, cmd_args, wait),
            );
            os_run(&program, &cmd_args, wait)
        }
        "exec" => {
            expect_args(&args, 1, 2, "exec", span)?;
            let program = args[0].as_string(span)?;
            let cmd_args = extract_string_args(args.get(1), span)?;
            state.log_action("exec", &format!("{} {:?}", program, cmd_args));
            match Command::new(&program).args(&cmd_args).status() {
                Ok(st) => Ok(ok_val(Value::Int(st.code().unwrap_or(-1) as i64))),
                Err(e) => Ok(sys_err(format!(
                    "Не удалось запустить '{}': {}",
                    program, e
                ))),
            }
        }
        "open_path" => {
            expect_args(&args, 1, 1, "open_path", span)?;
            let path = args[0].as_string(span)?;
            state.log_action("open_path", &path);
            os_open_path(&path)
        }
        "download" => {
            expect_args(&args, 2, 3, "download", span)?;
            let url = args[0].as_string(span)?;
            let dest = args[1].as_string(span)?;
            let max_bytes = if let Some(m) = args.get(2) {
                let v = m.as_i64(span)?;
                if v <= 0 {
                    return Ok(sys_err("Максимальный размер загрузки должен быть > 0"));
                }
                v as u64
            } else {
                256 * 1024 * 1024
            };
            state.log_action(
                "download",
                &format!("{} -> {} (max={})", url, dest, max_bytes),
            );
            os_download(&url, &dest, max_bytes)
        }
        "process_list" => {
            expect_args(&args, 0, 0, "process_list", span)?;
            state.log_action("process_list", "чтение списка процессов");
            Ok(ok_val(collect_processes(None)))
        }
        "find_process" => {
            expect_args(&args, 1, 1, "find_process", span)?;
            let query = args[0].as_string(span)?;
            state.log_action("find_process", &query);
            Ok(ok_val(collect_processes(Some(&query))))
        }
        "kill_process" => {
            expect_args(&args, 2, 2, "kill_process", span)?;
            let pid = args[0].as_i64(span)?;
            let confirm = args[1].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>kill_process отменена: передайте confirm = true",
                ));
            }
            if pid <= 0 {
                return Ok(sys_err(format!("Недопустимый PID процесса: {}", pid)));
            }
            state.log_action("kill_process", &format!("pid={}", pid));
            os_kill_process(pid)
        }
        "set_priority" => {
            expect_args(&args, 2, 2, "set_priority", span)?;
            let pid = args[0].as_i64(span)?;
            let level = args[1].as_string(span)?;
            state.log_action("set_priority", &format!("pid={}, level={}", pid, level));
            os_set_priority(pid, &level)
        }
        "env_get" => {
            expect_args(&args, 1, 1, "env_get", span)?;
            let key = args[0].as_string(span)?;
            match env::var(&key) {
                Ok(v) => Ok(Value::OptionVal(Some(Box::new(Value::String(v))))),
                Err(_) => Ok(Value::OptionVal(None)),
            }
        }
        "env_set" => {
            expect_args(&args, 2, 2, "env_set", span)?;
            let key = args[0].as_string(span)?;
            let val = args[1].as_string(span)?;
            if key.is_empty() || key.contains('=') || key.contains('\0') {
                return Ok(sys_err("Недопустимое имя переменной окружения"));
            }
            state.log_action("env_set", &format!("{}={}", key, val));
            env::set_var(&key, &val);
            Ok(ok_val(Value::Void))
        }
        "reg_read" => {
            expect_args(&args, 3, 3, "reg_read", span)?;
            let hive = args[0].as_string(span)?;
            let subkey = args[1].as_string(span)?;
            let name = args[2].as_string(span)?;
            state.log_action("reg_read", &format!("{}\\{}::{}", hive, subkey, name));
            os_reg_read(&hive, &subkey, &name)
        }
        "reg_write" => {
            expect_args(&args, 5, 5, "reg_write", span)?;
            let hive = args[0].as_string(span)?;
            let subkey = args[1].as_string(span)?;
            let name = args[2].as_string(span)?;
            let val = args[3].as_string(span)?;
            let confirm = args[4].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>reg_write отменена: передайте confirm = true",
                ));
            }
            state.log_action(
                "reg_write",
                &format!("{}\\{}::{}={}", hive, subkey, name, val),
            );
            os_reg_write(&hive, &subkey, &name, &val)
        }
        "service_status" => {
            expect_args(&args, 1, 1, "service_status", span)?;
            let svc = args[0].as_string(span)?;
            state.log_action("service_status", &svc);
            os_service_status(&svc)
        }
        "service_control" => {
            expect_args(&args, 3, 3, "service_control", span)?;
            let svc = args[0].as_string(span)?;
            let action = args[1].as_string(span)?;
            let confirm = args[2].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>service_control отменена: передайте confirm = true",
                ));
            }
            state.log_action("service_control", &format!("{} -> {}", svc, action));
            os_service_control(&svc, &action)
        }
        "read_file" => {
            expect_args(&args, 1, 1, "read_file", span)?;
            let path = args[0].as_string(span)?;
            state.log_action("read_file", &path);
            match fs::read_to_string(&path) {
                Ok(text) => Ok(ok_val(Value::String(text))),
                Err(e) => Ok(sys_err(format!("Не удалось прочитать '{}': {}", path, e))),
            }
        }
        "write_file" => {
            expect_args(&args, 3, 3, "write_file", span)?;
            let path = args[0].as_string(span)?;
            let text = args[1].as_string(span)?;
            let confirm = args[2].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>write_file отменена: передайте confirm = true",
                ));
            }
            state.log_action("write_file", &format!("{} ({} байт)", path, text.len()));
            match fs::write(&path, text.as_bytes()) {
                Ok(()) => Ok(ok_val(Value::Int(text.len() as i64))),
                Err(e) => Ok(sys_err(format!("Не удалось записать '{}': {}", path, e))),
            }
        }
        "delete_file" => {
            expect_args(&args, 2, 2, "delete_file", span)?;
            let path = args[0].as_string(span)?;
            let confirm = args[1].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>delete_file отменена: передайте confirm = true",
                ));
            }
            state.log_action("delete_file", &path);
            match fs::remove_file(&path) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(sys_err(format!("Не удалось удалить '{}': {}", path, e))),
            }
        }
        "shutdown" => {
            expect_args(&args, 2, 2, "shutdown", span)?;
            let delay = args[0].as_i64(span)?;
            let confirm = args[1].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>shutdown отменена: передайте confirm = true",
                ));
            }
            if delay < 0 {
                return Ok(sys_err("Задержка выключения не может быть отрицательной"));
            }
            state.log_action("shutdown", &format!("delay={}s", delay));
            os_power_action("shutdown", delay)
        }
        "reboot" => {
            expect_args(&args, 2, 2, "reboot", span)?;
            let delay = args[0].as_i64(span)?;
            let confirm = args[1].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>reboot отменена: передайте confirm = true",
                ));
            }
            if delay < 0 {
                return Ok(sys_err("Задержка перезагрузки не может быть отрицательной"));
            }
            state.log_action("reboot", &format!("delay={}s", delay));
            os_power_action("reboot", delay)
        }
        "logoff" => {
            expect_args(&args, 1, 1, "logoff", span)?;
            let confirm = args[0].as_bool(span)?;
            if !confirm {
                return Ok(sys_err(
                    "Операция OS->>logoff отменена: передайте confirm = true",
                ));
            }
            state.log_action("logoff", "выход из сеанса");
            os_power_action("logoff", 0)
        }
        "cancel_shutdown" => {
            expect_args(&args, 0, 0, "cancel_shutdown", span)?;
            state.log_action("cancel_shutdown", "отмена выключения");
            os_power_action("cancel", 0)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'OS->>{}'", method),
            span,
        )),
    }
}

fn extract_string_args(arg: Option<&Value>, span: Span) -> MlgResult<Vec<String>> {
    let Some(val) = arg else {
        return Ok(Vec::new());
    };
    match val {
        Value::Array(arr) => Ok(arr.borrow().iter().map(|v| v.to_string()).collect()),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Ожидался массив array<string> аргументов, получено '{}'",
                other
            ),
            span,
        )),
    }
}

fn os_run(program: &str, cmd_args: &[String], wait: bool) -> MlgResult<Value> {
    if wait {
        match Command::new(program).args(cmd_args).output() {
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
                m.insert("status".to_string(), Value::String("finished".to_string()));
                Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
            }
            Err(e) => Ok(sys_err(format!("Ошибка запуска '{}': {}", program, e))),
        }
    } else {
        match Command::new(program)
            .args(cmd_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                let mut m = BTreeMap::new();
                m.insert("pid".to_string(), Value::String(child.id().to_string()));
                m.insert("status".to_string(), Value::String("running".to_string()));
                m.insert("exit_code".to_string(), Value::String("0".to_string()));
                m.insert("stdout".to_string(), Value::String(String::new()));
                m.insert("stderr".to_string(), Value::String(String::new()));
                Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
            }
            Err(e) => Ok(sys_err(format!(
                "Ошибка фонового запуска '{}': {}",
                program, e
            ))),
        }
    }
}

fn os_open_path(path: &str) -> MlgResult<Value> {
    if !Path::new(path).exists() && !path.starts_with("http://") && !path.starts_with("https://") {
        return Ok(sys_err(format!("Путь '{}' не найден", path)));
    }
    #[cfg(windows)]
    let res = Command::new("cmd").args(["/C", "start", "", path]).spawn();
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let res = Command::new("xdg-open").arg(path).spawn();

    match res {
        Ok(_) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(sys_err(format!("Не удалось открыть '{}': {}", path, e))),
    }
}

fn os_download(url: &str, dest: &str, max_bytes: u64) -> MlgResult<Value> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Ok(sys_err("Поддерживаются только ссылки http:// или https://"));
    }
    if let Some(parent) = Path::new(dest).parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = fs::create_dir_all(parent) {
                return Ok(sys_err(format!(
                    "Не удалось создать папку для '{}': {}",
                    dest, e
                )));
            }
        }
    }

    #[cfg(windows)]
    let out = {
        let script = format!(
            "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
            url.replace('\'', "''"),
            dest.replace('\'', "''")
        );
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
    };

    #[cfg(not(windows))]
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-filesize",
            &max_bytes.to_string(),
            "-o",
            dest,
            url,
        ])
        .output();

    match out {
        Ok(res) if res.status.success() => match fs::metadata(dest) {
            Ok(meta) => {
                let len = meta.len();
                if len > max_bytes {
                    let _ = fs::remove_file(dest);
                    return Ok(sys_err(format!(
                        "Размер файла ({} байт) превышает предел {} байт",
                        len, max_bytes
                    )));
                }
                Ok(ok_val(Value::Int(len as i64)))
            }
            Err(e) => Ok(sys_err(format!(
                "Файл загружен, но недоступен '{}': {}",
                dest, e
            ))),
        },
        Ok(res) => {
            let code = res.status.code().unwrap_or(-1);
            let err_txt = String::from_utf8_lossy(&res.stderr).trim().to_string();
            Ok(sys_err(format!(
                "Ошибка загрузки (код {}): {}",
                code,
                if err_txt.is_empty() {
                    "проверьте URL и подключение к сети".to_string()
                } else {
                    err_txt
                }
            )))
        }
        Err(e) => Ok(sys_err(format!("Не удалось запустить загрузчик: {}", e))),
    }
}

fn collect_processes(filter: Option<&str>) -> Value {
    let mut sys = System::new_all();
    sys.refresh_all();
    let needle = filter.map(|s| s.to_lowercase());
    let mut list = Vec::new();
    for (pid, proc_info) in sys.processes() {
        let name = proc_info.name().to_string_lossy().to_string();
        if let Some(ref q) = needle {
            if !name.to_lowercase().contains(q) {
                continue;
            }
        }
        let mut m = BTreeMap::new();
        m.insert("pid".to_string(), Value::String(pid.as_u32().to_string()));
        m.insert("name".to_string(), Value::String(name));
        m.insert(
            "cpu_percent".to_string(),
            Value::String(format!("{:.1}", proc_info.cpu_usage())),
        );
        m.insert(
            "memory_mb".to_string(),
            Value::String(format!(
                "{:.2}",
                proc_info.memory() as f64 / (1024.0 * 1024.0)
            )),
        );
        list.push(Value::Map(Rc::new(RefCell::new(m))));
    }
    Value::Array(Rc::new(RefCell::new(list)))
}

fn os_kill_process(pid: i64) -> MlgResult<Value> {
    #[cfg(windows)]
    let out = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .output();
    #[cfg(not(windows))]
    let out = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .output();

    match out {
        Ok(res) if res.status.success() => Ok(ok_val(Value::Void)),
        Ok(res) => Ok(sys_err(format!(
            "Не удалось завершить процесс {}: {}",
            pid,
            String::from_utf8_lossy(&res.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!(
            "Ошибка завершения процесса {}: {}",
            pid, e
        ))),
    }
}

fn os_set_priority(pid: i64, level: &str) -> MlgResult<Value> {
    if pid <= 0 {
        return Ok(sys_err("PID должен быть положительным"));
    }
    #[cfg(windows)]
    {
        let cls = match level.to_lowercase().as_str() {
            "low" | "idle" => "Idle",
            "below_normal" => "BelowNormal",
            "normal" => "Normal",
            "above_normal" => "AboveNormal",
            "high" => "High",
            "realtime" => "RealTime",
            other => {
                return Ok(sys_err(format!(
                    "Неизвестный приоритет '{}': ожидалось low, normal, high, realtime",
                    other
                )))
            }
        };
        let cmd = format!("(Get-Process -Id {}).PriorityClass = '{}'", pid, cls);
        match Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .output()
        {
            Ok(out) if out.status.success() => Ok(ok_val(Value::Void)),
            Ok(out) => Ok(sys_err(format!(
                "Ошибка смены приоритета: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            Err(e) => Ok(sys_err(format!("Ошибка PowerShell: {}", e))),
        }
    }
    #[cfg(not(windows))]
    {
        let nice_val = match level.to_lowercase().as_str() {
            "low" | "idle" => "15",
            "below_normal" => "5",
            "normal" => "0",
            "above_normal" => "-5",
            "high" => "-10",
            "realtime" => "-15",
            other => {
                return Ok(sys_err(format!(
                    "Неизвестный приоритет '{}': ожидалось low, normal, high, realtime",
                    other
                )))
            }
        };
        match Command::new("renice")
            .args(["-n", nice_val, "-p", &pid.to_string()])
            .output()
        {
            Ok(out) if out.status.success() => Ok(ok_val(Value::Void)),
            Ok(out) => Ok(sys_err(format!(
                "Не удалось изменить приоритет процесса {}: {}",
                pid,
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            Err(e) => Ok(sys_err(format!("Ошибка вызова renice: {}", e))),
        }
    }
}

#[cfg(windows)]
fn os_reg_read(hive: &str, subkey: &str, name: &str) -> MlgResult<Value> {
    let full = format!("{}\\{}", hive, subkey);
    match Command::new("reg")
        .args(["query", &full, "/v", name])
        .output()
    {
        Ok(out) if out.status.success() => Ok(ok_val(Value::String(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        ))),
        Ok(out) => Ok(sys_err(format!(
            "Параметр реестра не найден: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!("Ошибка reg.exe: {}", e))),
    }
}

#[cfg(not(windows))]
fn os_reg_read(_hive: &str, _subkey: &str, _name: &str) -> MlgResult<Value> {
    Ok(sys_err(
        "Реестр Windows недоступен на текущей ОС (поддерживается только на Windows)",
    ))
}

#[cfg(windows)]
fn os_reg_write(hive: &str, subkey: &str, name: &str, val: &str) -> MlgResult<Value> {
    let full = format!("{}\\{}", hive, subkey);
    match Command::new("reg")
        .args(["add", &full, "/v", name, "/t", "REG_SZ", "/d", val, "/f"])
        .output()
    {
        Ok(out) if out.status.success() => Ok(ok_val(Value::Void)),
        Ok(out) => Ok(sys_err(format!(
            "Ошибка записи в реестр: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!("Ошибка reg.exe: {}", e))),
    }
}

#[cfg(not(windows))]
fn os_reg_write(_hive: &str, _subkey: &str, _name: &str, _val: &str) -> MlgResult<Value> {
    Ok(sys_err(
        "Реестр Windows недоступен на текущей ОС (поддерживается только на Windows)",
    ))
}

fn os_service_status(name: &str) -> MlgResult<Value> {
    #[cfg(windows)]
    let out = Command::new("sc").args(["query", name]).output();
    #[cfg(not(windows))]
    let out = Command::new("systemctl").args(["status", name]).output();

    match out {
        Ok(res) => Ok(ok_val(Value::String(
            String::from_utf8_lossy(&res.stdout).trim().to_string(),
        ))),
        Err(e) => Ok(sys_err(format!(
            "Не удалось проверить службу '{}': {}",
            name, e
        ))),
    }
}

fn os_service_control(name: &str, action: &str) -> MlgResult<Value> {
    let act = match action.to_lowercase().as_str() {
        "start" => "start",
        "stop" => "stop",
        "restart" => "restart",
        other => {
            return Ok(sys_err(format!(
                "Неизвестное действие службы '{}': допустимы start, stop, restart",
                other
            )))
        }
    };
    #[cfg(windows)]
    {
        if act == "restart" {
            let _ = Command::new("sc").args(["stop", name]).output();
            let out = Command::new("sc").args(["start", name]).output();
            return match out {
                Ok(res) if res.status.success() => Ok(ok_val(Value::Void)),
                Ok(res) => Ok(sys_err(format!(
                    "Ошибка перезапуска службы '{}': {}",
                    name,
                    String::from_utf8_lossy(&res.stdout).trim()
                ))),
                Err(e) => Ok(sys_err(format!("Ошибка sc.exe: {}", e))),
            };
        }
        match Command::new("sc").args([act, name]).output() {
            Ok(res) if res.status.success() => Ok(ok_val(Value::Void)),
            Ok(res) => Ok(sys_err(format!(
                "Ошибка управления службой '{}': {}",
                name,
                String::from_utf8_lossy(&res.stdout).trim()
            ))),
            Err(e) => Ok(sys_err(format!("Ошибка sc.exe: {}", e))),
        }
    }
    #[cfg(not(windows))]
    {
        match Command::new("systemctl").args([act, name]).output() {
            Ok(res) if res.status.success() => Ok(ok_val(Value::Void)),
            Ok(res) => Ok(sys_err(format!(
                "Ошибка управления службой '{}': {}",
                name,
                String::from_utf8_lossy(&res.stderr).trim()
            ))),
            Err(e) => Ok(sys_err(format!(
                "Не удалось управлять службой '{}': {}",
                name, e
            ))),
        }
    }
}

fn os_power_action(action: &str, delay_sec: i64) -> MlgResult<Value> {
    #[cfg(windows)]
    let out = match action {
        "shutdown" => Command::new("shutdown")
            .args(["/s", "/t", &delay_sec.to_string()])
            .output(),
        "reboot" => Command::new("shutdown")
            .args(["/r", "/t", &delay_sec.to_string()])
            .output(),
        "logoff" => Command::new("shutdown").args(["/l"]).output(),
        "cancel" => Command::new("shutdown").args(["/a"]).output(),
        _ => return Ok(sys_err("Неизвестная команда питания")),
    };

    #[cfg(not(windows))]
    let out = {
        let mins = ((delay_sec + 59) / 60).to_string();
        match action {
            "shutdown" => Command::new("shutdown")
                .args(["-h", &format!("+{}", mins)])
                .output(),
            "reboot" => Command::new("shutdown")
                .args(["-r", &format!("+{}", mins)])
                .output(),
            "logoff" => return Ok(sys_err("logoff требует графической сессии на Unix")),
            "cancel" => Command::new("shutdown").args(["-c"]).output(),
            _ => return Ok(sys_err("Неизвестная команда питания")),
        }
    };

    match out {
        Ok(res) if res.status.success() => Ok(ok_val(Value::Void)),
        Ok(res) => Ok(sys_err(format!(
            "Команда питания '{}' отклонена ОС: {}",
            action,
            String::from_utf8_lossy(&res.stderr).trim()
        ))),
        Err(e) => Ok(sys_err(format!(
            "Ошибка команды питания '{}': {}",
            action, e
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_os_denies_without_root_clearance() {
        let mut st = OsState::new(false, true);
        let err = call_os(
            &mut st,
            "uptime",
            vec![],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::AccessDenied);
        assert_eq!(err.message, ROOT_ACCESS_DENIED_MSG);
    }

    #[test]
    fn test_os_denies_non_admin() {
        let mut st = OsState::new(true, false);
        let err = call_os(
            &mut st,
            "uptime",
            vec![],
            ClearanceLevel::Root,
            Span::unknown(),
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::AccessDenied);
        assert_eq!(err.message, ROOT_ACCESS_DENIED_MSG);
    }

    #[test]
    fn test_os_audit_log_and_process_list() {
        let log_path = env::temp_dir().join("malgorath_os_audit_test.log");
        let _ = fs::remove_file(&log_path);
        let mut st = OsState::new(false, true);
        call_os(
            &mut st,
            "set_audit_log",
            vec![Value::String(log_path.to_string_lossy().to_string())],
            ClearanceLevel::Root,
            Span::unknown(),
        )
        .unwrap();

        let procs = call_os(
            &mut st,
            "process_list",
            vec![],
            ClearanceLevel::Root,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(procs, Value::ResultVal(Ok(_))));

        let log_contents = fs::read_to_string(&log_path).unwrap();
        assert!(log_contents.contains("OS->>process_list"));
        let _ = fs::remove_file(&log_path);
    }

    #[test]
    fn test_os_kill_requires_confirm() {
        let mut st = OsState::new(false, true);
        let res = call_os(
            &mut st,
            "kill_process",
            vec![Value::Int(999999), Value::Bool(false)],
            ClearanceLevel::Root,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(res, Value::ResultVal(Err(_))));
    }
}
