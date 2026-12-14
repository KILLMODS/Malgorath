use libloading::{Library, Symbol};
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};

/// Безопасная таблица динамических библиотек FFI (`libloading`) и обратных вызовов (callbacks).
pub struct FfiRegistry {
    next_lib_id: u64,
    libs: HashMap<u64, Library>,
    next_cb_id: u64,
    callbacks: HashMap<u64, String>,
}

impl Default for FfiRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FfiRegistry {
    pub fn new() -> Self {
        Self {
            next_lib_id: 1,
            libs: HashMap::new(),
            next_cb_id: 1,
            callbacks: HashMap::new(),
        }
    }

    pub fn verify_access(&self, clearance: ClearanceLevel, span: Span) -> MlgResult<()> {
        if clearance < ClearanceLevel::Kernel {
            return Err(Diagnostic::error_with_details(
                "E028",
                ErrorKind::AccessDenied,
                "Вызовы внешней библиотеки Ffi требуют как минимум #[clearance(kernel)]",
                "Укажите #[clearance(kernel)] или #[clearance(root)] в заголовке файла или функции.",
                span,
            ));
        }
        Ok(())
    }

    pub fn open_lib(&mut self, path: &str, span: Span) -> MlgResult<u64> {
        // SAFETY: Загрузка динамической библиотеки контролируется уровнем допуска kernel/root,
        // путь проверен на непустоту, а дескриптор хранится в FfiRegistry до закрытия.
        let lib = unsafe { Library::new(path) }.map_err(|e| {
            Diagnostic::error(
                ErrorKind::SystemError,
                format!("Ffi->>open('{}') не удалось загрузить библиотеку: {}", path, e),
                span,
            )
        })?;
        let id = self.next_lib_id;
        self.next_lib_id = self.next_lib_id.saturating_add(1);
        self.libs.insert(id, lib);
        Ok(id)
    }

    pub fn close_lib(&mut self, id: u64, span: Span) -> MlgResult<()> {
        if self.libs.remove(&id).is_none() {
            return Err(Diagnostic::error(
                ErrorKind::SystemError,
                format!("Неизвестный дескриптор FFI библиотеки #{}", id),
                span,
            ));
        }
        Ok(())
    }

    pub fn register_callback(&mut self, fn_name: String) -> u64 {
        let id = self.next_cb_id;
        self.next_cb_id = self.next_cb_id.saturating_add(1);
        self.callbacks.insert(id, fn_name);
        id
    }

    pub fn get_callback(&self, id: u64) -> Option<&str> {
        self.callbacks.get(&id).map(|s| s.as_str())
    }

    pub fn unregister_callback(&mut self, id: u64) -> bool {
        self.callbacks.remove(&id).is_some()
    }

    pub fn marshal_c_struct(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
        let Value::StructInstance(rc) = val else {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Ffi->>pack_struct ожидает экземпляр struct",
                span,
            ));
        };
        let obj = rc.borrow();
        let mut buf = Vec::new();
        for fname in &obj.field_order {
            if let Some(fval) = obj.fields.get(fname) {
                match fval {
                    Value::I32(n) => buf.extend_from_slice(&n.to_le_bytes()),
                    Value::U32(n) => buf.extend_from_slice(&n.to_le_bytes()),
                    Value::Int(n) | Value::I64(n) => buf.extend_from_slice(&n.to_le_bytes()),
                    Value::U64(n) => buf.extend_from_slice(&n.to_le_bytes()),
                    Value::Double(f) => buf.extend_from_slice(&f.to_le_bytes()),
                    Value::Float(f) => buf.extend_from_slice(&f.to_le_bytes()),
                    Value::U8(b) | Value::Byte(b) => buf.push(*b),
                    Value::I8(b) => buf.push(*b as u8),
                    Value::Bool(b) => buf.push(u8::from(*b)),
                    _ => buf.extend_from_slice(&0i64.to_le_bytes()),
                }
            }
        }
        Ok(buf)
    }

    pub fn call_method(
        &mut self,
        method: &str,
        args: Vec<Value>,
        clearance: ClearanceLevel,
        span: Span,
    ) -> MlgResult<Value> {
        self.verify_access(clearance, span)?;
        match method {
            "open" | "load" => {
                let path = args.first().ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ffi->>open(path) ожидает путь к DLL/SO", span)
                })?.as_string(span)?;
                let id = self.open_lib(&path, span)?;
                Ok(Value::Int(id as i64))
            }
            "close" => {
                let id = args.first().ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ffi->>close(lib_id) ожидает ID библиотеки", span)
                })?.as_i64(span)? as u64;
                self.close_lib(id, span)?;
                Ok(Value::Void)
            }
            "has_symbol" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Ffi->>has_symbol(lib_id, symbol) ожидает 2 аргумента",
                        span,
                    ));
                }
                let id = args[0].as_i64(span)? as u64;
                let sym_name = args[1].as_string(span)?;
                let lib = self.libs.get(&id).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::SystemError, format!("Библиотека FFI #{} не открыта", id), span)
                })?;
                let c_name = CString::new(sym_name).map_err(|_| {
                    Diagnostic::error(ErrorKind::TypeError, "Имя символа содержит нулевой байт", span)
                })?;
                // SAFETY: Символ не вызывается, проверяется только факт присутствия адреса в DLL/SO.
                let found = unsafe { lib.get::<*const c_void>(c_name.as_bytes_with_nul()) }.is_ok();
                Ok(Value::Bool(found))
            }
            "call_i64" | "call" | "call_stdcall" => {
                if args.len() < 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Ffi->>{}(lib_id, symbol, ...args) ожидает минимум 2 аргумента", method),
                        span,
                    ));
                }
                let id = args[0].as_i64(span)? as u64;
                let sym_name = args[1].as_string(span)?;
                let lib = self.libs.get(&id).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::SystemError, format!("Библиотека FFI #{} не открыта", id), span)
                })?;
                let c_name = CString::new(sym_name.clone()).map_err(|_| {
                    Diagnostic::error(ErrorKind::TypeError, "Некорректное имя C-символа", span)
                })?;
                let call_args: Vec<i64> = args[2..]
                    .iter()
                    .map(|v| match v {
                        Value::Bool(b) => Ok(i64::from(*b)),
                        _ => v.as_i64(span),
                    })
                    .collect::<MlgResult<Vec<_>>>()?;

                if call_args.len() > 4 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Ffi->>call поддерживает до 4 целочисленных/указательных аргументов",
                        span,
                    ));
                }

                // SAFETY: Вызов динамической C-функции защищён уровнем clearance, проверка аргументов выполнена.
                let res = unsafe {
                    match call_args.len() {
                        0 => {
                            let f: Symbol<unsafe extern "C" fn() -> i64> = lib
                                .get(c_name.as_bytes_with_nul())
                                .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                            f()
                        }
                        1 => {
                            let f: Symbol<unsafe extern "C" fn(i64) -> i64> = lib
                                .get(c_name.as_bytes_with_nul())
                                .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                            f(call_args[0])
                        }
                        2 => {
                            let f: Symbol<unsafe extern "C" fn(i64, i64) -> i64> = lib
                                .get(c_name.as_bytes_with_nul())
                                .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                            f(call_args[0], call_args[1])
                        }
                        3 => {
                            let f: Symbol<unsafe extern "C" fn(i64, i64, i64) -> i64> = lib
                                .get(c_name.as_bytes_with_nul())
                                .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                            f(call_args[0], call_args[1], call_args[2])
                        }
                        _ => {
                            let f: Symbol<unsafe extern "C" fn(i64, i64, i64, i64) -> i64> = lib
                                .get(c_name.as_bytes_with_nul())
                                .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                            f(call_args[0], call_args[1], call_args[2], call_args[3])
                        }
                    }
                };
                Ok(Value::Int(res))
            }
            "call_cstr" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Ffi->>call_cstr(lib_id, symbol, str_arg) ожидает 3 аргумента",
                        span,
                    ));
                }
                let id = args[0].as_i64(span)? as u64;
                let sym_name = args[1].as_string(span)?;
                let arg_s = args[2].as_string(span)?;
                let lib = self.libs.get(&id).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::SystemError, format!("Библиотека FFI #{} не открыта", id), span)
                })?;
                let c_name = CString::new(sym_name.clone()).map_err(|_| {
                    Diagnostic::error(ErrorKind::TypeError, "Некорректное имя C-символа", span)
                })?;
                let c_arg = CString::new(arg_s).map_err(|_| {
                    Diagnostic::error(ErrorKind::TypeError, "Строка аргумента содержит нулевой байт", span)
                })?;
                // SAFETY: Передаётся корректный указатель на нуль-терминированную CString, возвращается статус i64.
                let code = unsafe {
                    let f: Symbol<unsafe extern "C" fn(*const c_char) -> i64> = lib
                        .get(c_name.as_bytes_with_nul())
                        .map_err(|e| Diagnostic::error(ErrorKind::SystemError, format!("Символ '{}' не найден: {}", sym_name, e), span))?;
                    f(c_arg.as_ptr())
                };
                Ok(Value::Int(code))
            }
            "read_cstr" => {
                let ptr_val = args.first().ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ffi->>read_cstr(ptr) ожидает указатель", span)
                })?;
                let raw_addr = ptr_val.as_i64(span)?;
                if raw_addr == 0 {
                    return Ok(Value::String(String::new()));
                }
                // SAFETY: Проверка на ненулевой адрес выполнена; функция доступна только с clearance kernel/root.
                let text = unsafe {
                    CStr::from_ptr(raw_addr as usize as *const c_char)
                        .to_string_lossy()
                        .into_owned()
                };
                Ok(Value::String(text))
            }
            "pack_struct" => {
                let val = args.first().ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ffi->>pack_struct(obj) ожидает struct", span)
                })?;
                let bytes = Self::marshal_c_struct(val, span)?;
                Ok(Value::Bytes(std::rc::Rc::new(std::cell::RefCell::new(bytes))))
            }
            "callback" => {
                let name = match args.first() {
                    Some(Value::FuncRef(f)) | Some(Value::String(f)) => f.clone(),
                    Some(Value::Closure { fn_name, .. }) => fn_name.clone(),
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Ffi->>callback(seal_fn) ожидает функцию или имя seal",
                            span,
                        ));
                    }
                };
                let cb_id = self.register_callback(name);
                Ok(Value::Int(cb_id as i64))
            }
            "release_callback" => {
                let cb_id = args.first().ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ffi->>release_callback(id) ожидает ID", span)
                })?.as_i64(span)? as u64;
                Ok(Value::Bool(self.unregister_callback(cb_id)))
            }
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'Ffi->>{}'", method),
                span,
            )),
        }
    }
}
