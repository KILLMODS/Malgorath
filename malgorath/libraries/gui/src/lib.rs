use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::collections::HashMap;

#[derive(Default)]
pub struct GuiRegistry {
    next_id: u64,
    #[cfg(windows)]
    windows: HashMap<u64, isize>,
    #[cfg(not(windows))]
    windows: HashMap<u64, String>,
    pub last_clicked_id: i64,
}

impl GuiRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            windows: HashMap::new(),
            last_clicked_id: 0,
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

#[cfg(not(windows))]
fn gui_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "GuiError".to_string(),
        message: msg.into(),
    })))
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
unsafe extern "system" fn mlg_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, PostQuitMessage, WM_COMMAND, WM_DESTROY};
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_COMMAND => {
            let _ctrl_id = wparam & 0xFFFF;
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Диспетчер вызовов графического модуля `Gui->>...`.
pub fn call_gui(
    reg: &mut GuiRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, MessageBoxW, RegisterClassW, ShowWindow,
            TranslateMessage, CW_USEDEFAULT, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
            MB_YESNO, MSG, SW_SHOW, WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW,
            WS_VISIBLE,
        };

        match method {
            "msg_box" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(Diagnostic::error(ErrorKind::TypeError, "Gui->>msg_box ожидает (title, text [, kind])", span));
                }
                let title = to_wide(&args[0].as_string(span)?);
                let text = to_wide(&args[1].as_string(span)?);
                let kind = args.get(2).map(|v| v.to_string()).unwrap_or_else(|| "info".to_string());
                let flags = match kind.as_str() {
                    "error" => MB_OK | MB_ICONERROR,
                    "yesno" => MB_YESNO | MB_ICONINFORMATION,
                    _ => MB_OK | MB_ICONINFORMATION,
                };
                let res = unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), flags) };
                Ok(Value::Bool(res == IDYES || (flags & MB_YESNO) == 0))
            }
            "open_file" | "save_file" => {
                let title = args.first().map(|v| v.to_string()).unwrap_or_else(|| "Выбор файла".to_string());
                let title_w = to_wide(&title);
                let mut buf = vec![0u16; 1024];
                let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
                ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
                ofn.lpstrFile = buf.as_mut_ptr();
                ofn.nMaxFile = buf.len() as u32;
                ofn.lpstrTitle = title_w.as_ptr();
                let ok = unsafe {
                    if method == "open_file" {
                        GetOpenFileNameW(&mut ofn)
                    } else {
                        GetSaveFileNameW(&mut ofn)
                    }
                };
                if ok != 0 {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    let path = String::from_utf16_lossy(&buf[..end]);
                    Ok(Value::OptionVal(Some(Box::new(Value::String(path)))))
                } else {
                    Ok(Value::OptionVal(None))
                }
            }
            "window" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(ErrorKind::TypeError, "Gui->>window ожидает (title, width, height)", span));
                }
                let title_w = to_wide(&args[0].as_string(span)?);
                let w = args[1].as_i64(span)?.clamp(100, 4096) as i32;
                let h = args[2].as_i64(span)?.clamp(100, 4096) as i32;
                let cls = to_wide("MalgorathWindowClass");
                let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
                let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
                wc.lpfnWndProc = Some(mlg_wnd_proc);
                wc.hInstance = hinst;
                wc.lpszClassName = cls.as_ptr();
                unsafe { RegisterClassW(&wc) };
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        cls.as_ptr(),
                        title_w.as_ptr(),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        w,
                        h,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        hinst,
                        std::ptr::null(),
                    )
                };
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.windows.insert(id, hwnd as isize);
                unsafe { ShowWindow(hwnd, SW_SHOW) };
                Ok(ok_val(Value::GuiHandle(id)))
            }
            "button" | "label" | "input" => {
                if args.len() != 6 {
                    return Err(Diagnostic::error(ErrorKind::TypeError, format!("Gui->>{} ожидает (win, text, x, y, w, h)", method), span));
                }
                let win_id = match &args[0] {
                    Value::GuiHandle(id) => *id,
                    other => other.as_u64(span)?,
                };
                let Some(&parent) = reg.windows.get(&win_id) else {
                    return Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Окно #{} не найдено", win_id), span));
                };
                let text_w = to_wide(&args[1].as_string(span)?);
                let x = args[2].as_i64(span)? as i32;
                let y = args[3].as_i64(span)? as i32;
                let w = args[4].as_i64(span)? as i32;
                let h = args[5].as_i64(span)? as i32;
                let cls = to_wide(match method {
                    "button" => "BUTTON",
                    "input" => "EDIT",
                    _ => "STATIC",
                });
                let style = WS_CHILD | WS_VISIBLE | if method == "input" { WS_BORDER } else { 0 };
                let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
                let child = unsafe {
                    CreateWindowExW(
                        0,
                        cls.as_ptr(),
                        text_w.as_ptr(),
                        style,
                        x,
                        y,
                        w,
                        h,
                        parent as HWND,
                        std::ptr::null_mut(),
                        hinst,
                        std::ptr::null(),
                    )
                };
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.windows.insert(id, child as isize);
                Ok(Value::GuiHandle(id))
            }
            "run_loop" => {
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                unsafe {
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                Ok(Value::Void)
            }
            _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Gui->>{}'", method), span)),
        }
    }

    #[cfg(not(windows))]
    {
        match method {
            "msg_box" => {
                if args.len() < 2 {
                    return Err(Diagnostic::error(ErrorKind::TypeError, "Gui->>msg_box ожидает (title, text [, kind])", span));
                }
                let title = args[0].as_string(span)?;
                let text = args[1].as_string(span)?;
                println!("[GUI: {}] {}", title, text);
                Ok(Value::Bool(true))
            }
            "window" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(ErrorKind::TypeError, "Gui->>window ожидает (title, width, height)", span));
                }
                let title = args[0].as_string(span)?;
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.windows.insert(id, title);
                Ok(ok_val(Value::GuiHandle(id)))
            }
            "button" | "label" | "input" => {
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.windows.insert(id, method.to_string());
                Ok(Value::GuiHandle(id))
            }
            "open_file" | "save_file" => Ok(Value::OptionVal(None)),
            "run_loop" => Ok(gui_err("Графический цикл окон Windows (Win32) доступен только на Windows")),
            _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Gui->>{}'", method), span)),
        }
    }
}
