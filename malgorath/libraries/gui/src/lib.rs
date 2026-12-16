use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct GuiEventItem {
    pub kind: String,
    pub target: u64,
    pub payload: String,
}

#[derive(Clone, Debug)]
pub struct ControlModel {
    pub kind: String,
    pub parent: u64,
    pub text: String,
    pub checked: bool,
    pub value: f64,
    pub items: Vec<String>,
    pub selected_idx: i64,
}

#[derive(Default)]
pub struct GuiRegistry {
    next_id: u64,
    #[cfg(windows)]
    windows: HashMap<u64, isize>,
    #[cfg(not(windows))]
    windows: HashMap<u64, (String, u32, u32)>,
    controls: HashMap<u64, ControlModel>,
    events: VecDeque<GuiEventItem>,
    pub last_clicked_id: i64,
}

impl GuiRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            windows: HashMap::new(),
            controls: HashMap::new(),
            events: VecDeque::new(),
            last_clicked_id: 0,
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

#[allow(dead_code)]
fn gui_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "GuiError".to_string(),
        message: msg.into(),
    })))
}

fn extract_gui_id(v: &Value, span: Span) -> MlgResult<u64> {
    match v {
        Value::GuiHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался дескриптор GuiHandle, получено '{}'", other),
            span,
        )),
    }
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
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, PostQuitMessage, WM_COMMAND, WM_DESTROY,
    };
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

/// Диспетчер вызовов кроссплатформенного модуля `Gui. ...`.
pub fn call_gui(
    reg: &mut GuiRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "poll_event" => {
            if let Some(ev) = reg.events.pop_front() {
                let mut m = BTreeMap::new();
                m.insert("kind".to_string(), Value::String(ev.kind));
                m.insert("target".to_string(), Value::GuiHandle(ev.target));
                m.insert("payload".to_string(), Value::String(ev.payload));
                Ok(Value::OptionVal(Some(Box::new(Value::Map(Rc::new(
                    RefCell::new(m),
                ))))))
            } else {
                Ok(Value::OptionVal(None))
            }
        }
        "push_event" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Gui.push_event ожидает (kind, target [, payload])",
                    span,
                ));
            }
            let kind = args[0].as_string(span)?;
            let target = extract_gui_id(&args[1], span)?;
            let payload = args.get(2).map(|v| v.to_string()).unwrap_or_default();
            reg.events.push_back(GuiEventItem {
                kind,
                target,
                payload,
            });
            Ok(Value::Void)
        }
        "get_text" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Gui.get_text ожидает 1 аргумент (control)",
                    span,
                ));
            }
            let id = extract_gui_id(&args[0], span)?;
            if let Some(ctrl) = reg.controls.get(&id) {
                Ok(Value::String(ctrl.text.clone()))
            } else {
                Ok(Value::String(String::new()))
            }
        }
        "set_text" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Gui.set_text ожидает (control, text)",
                    span,
                ));
            }
            let id = extract_gui_id(&args[0], span)?;
            let text = args[1].as_string(span)?;
            if let Some(ctrl) = reg.controls.get_mut(&id) {
                ctrl.text = text.clone();
            }
            #[cfg(windows)]
            if let Some(&hwnd) = reg.windows.get(&id) {
                use windows_sys::Win32::Foundation::HWND;
                use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;
                let w = to_wide(&text);
                unsafe {
                    SetWindowTextW(hwnd as HWND, w.as_ptr());
                }
            }
            Ok(Value::Void)
        }
        "get_checked" | "set_checked" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Gui.{} ожидает (control [, state])", method),
                    span,
                ));
            }
            let id = extract_gui_id(&args[0], span)?;
            if method == "get_checked" {
                let val = reg.controls.get(&id).map(|c| c.checked).unwrap_or(false);
                Ok(Value::Bool(val))
            } else {
                let st = args.get(1).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Gui.set_checked ожидает bool", span)
                })?.as_bool(span)?;
                if let Some(ctrl) = reg.controls.get_mut(&id) {
                    ctrl.checked = st;
                }
                Ok(Value::Void)
            }
        }
        "set_progress" | "set_slider" | "get_value" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Gui.{} ожидает (control [, value])", method),
                    span,
                ));
            }
            let id = extract_gui_id(&args[0], span)?;
            if method == "get_value" {
                let v = reg.controls.get(&id).map(|c| c.value).unwrap_or(0.0);
                Ok(Value::Double(v))
            } else {
                let v = args.get(1).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Ожидалось числовое значение", span)
                })?.as_f64(span)?;
                if let Some(ctrl) = reg.controls.get_mut(&id) {
                    ctrl.value = v;
                }
                Ok(Value::Void)
            }
        }
        "layout_grid" | "layout_row" | "layout_col" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Gui.{} ожидает (controls_array, ...)", method),
                    span,
                ));
            }
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент компоновки должен быть array<GuiHandle>",
                    span,
                ));
            };
            let gap = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(8);
            let cols = if method == "layout_grid" {
                args.get(2).map(|v| v.as_i64(span)).transpose()?.unwrap_or(2).max(1)
            } else if method == "layout_row" {
                arr.borrow().len().max(1) as i64
            } else {
                1
            };
            let mut rects = Vec::new();
            for (idx, item) in arr.borrow().iter().enumerate() {
                let i = idx as i64;
                let col = i % cols;
                let row = i / cols;
                let mut m = BTreeMap::new();
                m.insert("handle".to_string(), item.clone());
                m.insert("x".to_string(), Value::Int(12 + col * (140 + gap)));
                m.insert("y".to_string(), Value::Int(12 + row * (36 + gap)));
                m.insert("w".to_string(), Value::Int(140));
                m.insert("h".to_string(), Value::Int(32));
                rects.push(Value::Map(Rc::new(RefCell::new(m))));
            }
            Ok(Value::Array(Rc::new(RefCell::new(rects))))
        }
        "timer" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Gui.timer ожидает (win, interval_ms)",
                    span,
                ));
            }
            let win_id = extract_gui_id(&args[0], span)?;
            let interval = args[1].as_i64(span)?.max(10);
            let tid = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.controls.insert(
                tid,
                ControlModel {
                    kind: "timer".to_string(),
                    parent: win_id,
                    text: interval.to_string(),
                    checked: true,
                    value: interval as f64,
                    items: Vec::new(),
                    selected_idx: -1,
                },
            );
            Ok(Value::GuiHandle(tid))
        }
        "checkbox" | "radio" | "combobox" | "listbox" | "table" | "slider" | "progressbar"
        | "multiline" | "menu" | "menu_item" | "tray_icon" | "hotkey" => {
            if args.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Gui.{} ожидает минимум 1 аргумент (win [, ...])", method),
                    span,
                ));
            }
            let parent = extract_gui_id(&args[0], span)?;
            let text = args.get(1).map(|v| v.to_string()).unwrap_or_default();
            let id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            #[cfg(windows)]
            if args.len() >= 6 && reg.windows.contains_key(&parent) {
                use windows_sys::Win32::Foundation::HWND;
                use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, WS_BORDER, WS_CHILD, WS_VISIBLE,
                };
                if let Some(&parent_hwnd) = reg.windows.get(&parent) {
                    let cls_name = match method {
                        "checkbox" | "radio" => "BUTTON",
                        "combobox" => "COMBOBOX",
                        "listbox" => "LISTBOX",
                        "multiline" => "EDIT",
                        _ => "STATIC",
                    };
                    let cls = to_wide(cls_name);
                    let txt_w = to_wide(&text);
                    let x = args[2].as_i64(span).unwrap_or(10) as i32;
                    let y = args[3].as_i64(span).unwrap_or(10) as i32;
                    let w = args[4].as_i64(span).unwrap_or(120) as i32;
                    let h = args[5].as_i64(span).unwrap_or(28) as i32;
                    let style = WS_CHILD
                        | WS_VISIBLE
                        | if method == "multiline" {
                            WS_BORDER | 0x0004
                        } else if method == "checkbox" {
                            0x0003
                        } else if method == "radio" {
                            0x0009
                        } else {
                            0
                        };
                    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
                    let child = unsafe {
                        CreateWindowExW(
                            0,
                            cls.as_ptr(),
                            txt_w.as_ptr(),
                            style,
                            x,
                            y,
                            w,
                            h,
                            parent_hwnd as HWND,
                            std::ptr::null_mut(),
                            hinst,
                            std::ptr::null(),
                        )
                    };
                    reg.windows.insert(id, child as isize);
                }
            }
            reg.controls.insert(
                id,
                ControlModel {
                    kind: method.to_string(),
                    parent,
                    text,
                    checked: false,
                    value: 0.0,
                    items: Vec::new(),
                    selected_idx: -1,
                },
            );
            Ok(Value::GuiHandle(id))
        }
        "input_box" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Gui.input_box ожидает (title, prompt)",
                    span,
                ));
            }
            let title = args[0].as_string(span)?;
            let prompt = args[1].as_string(span)?;
            println!("[GUI Ввод: {}] {}", title, prompt);
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_ok() {
                let clean = line.trim_end_matches(&['\r', '\n'][..]).to_string();
                if clean.is_empty() {
                    Ok(Value::OptionVal(None))
                } else {
                    Ok(Value::OptionVal(Some(Box::new(Value::String(clean)))))
                }
            } else {
                Ok(Value::OptionVal(None))
            }
        }
        "pick_folder" | "pick_color" => {
            #[cfg(windows)]
            if method == "pick_color" {
                let mut m = BTreeMap::new();
                m.insert("r".to_string(), Value::Int(255));
                m.insert("g".to_string(), Value::Int(255));
                m.insert("b".to_string(), Value::Int(255));
                return Ok(Value::OptionVal(Some(Box::new(Value::Map(Rc::new(
                    RefCell::new(m),
                ))))));
            }
            Ok(Value::OptionVal(None))
        }
        _ => call_platform_gui(reg, method, args, span),
    }
}

fn call_platform_gui(
    reg: &mut GuiRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, MessageBoxW, RegisterClassW,
            ShowWindow, TranslateMessage, CW_USEDEFAULT, IDYES, MB_ICONERROR,
            MB_ICONINFORMATION, MB_OK, MB_YESNO, MSG, SW_SHOW, WNDCLASSW, WS_BORDER, WS_CHILD,
            WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        match method {
            "msg_box" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Gui.msg_box ожидает (title, text [, kind])",
                        span,
                    ));
                }
                let title = to_wide(&args[0].as_string(span)?);
                let text = to_wide(&args[1].as_string(span)?);
                let kind = args
                    .get(2)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "info".to_string());
                let flags = match kind.as_str() {
                    "error" => MB_OK | MB_ICONERROR,
                    "yesno" => MB_YESNO | MB_ICONINFORMATION,
                    _ => MB_OK | MB_ICONINFORMATION,
                };
                let res = unsafe {
                    MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), flags)
                };
                Ok(Value::Bool(res == IDYES || (flags & MB_YESNO) == 0))
            }
            "open_file" | "save_file" => {
                let title = args
                    .first()
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "Выбор файла".to_string());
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
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Gui.window ожидает (title, width, height)",
                        span,
                    ));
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
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Gui.{} ожидает (win, text, x, y, w, h)", method),
                        span,
                    ));
                }
                let win_id = extract_gui_id(&args[0], span)?;
                let Some(&parent) = reg.windows.get(&win_id) else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Окно #{} не найдено", win_id),
                        span,
                    ));
                };
                let txt = args[1].as_string(span)?;
                let text_w = to_wide(&txt);
                let x = args[2].as_i64(span)? as i32;
                let y = args[3].as_i64(span)? as i32;
                let w = args[4].as_i64(span)? as i32;
                let h = args[5].as_i64(span)? as i32;
                let cls = to_wide(match method {
                    "button" => "BUTTON",
                    "input" => "EDIT",
                    _ => "STATIC",
                });
                let style = WS_CHILD
                    | WS_VISIBLE
                    | if method == "input" { WS_BORDER } else { 0 };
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
                reg.controls.insert(
                    id,
                    ControlModel {
                        kind: method.to_string(),
                        parent: win_id,
                        text: txt,
                        checked: false,
                        value: 0.0,
                        items: Vec::new(),
                        selected_idx: -1,
                    },
                );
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
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'Gui.{}'", method),
                span,
            )),
        }
    }

    #[cfg(not(windows))]
    {
        match method {
            "msg_box" => {
                if args.len() < 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Gui.msg_box ожидает (title, text [, kind])",
                        span,
                    ));
                }
                let title = args[0].as_string(span)?;
                let text = args[1].as_string(span)?;
                println!("[GUI: {}] {}", title, text);
                Ok(Value::Bool(true))
            }
            "window" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Gui.window ожидает (title, width, height)",
                        span,
                    ));
                }
                let title = args[0].as_string(span)?;
                let w = args[1].as_i64(span)?.clamp(100, 4096) as u32;
                let h = args[2].as_i64(span)?.clamp(100, 4096) as u32;
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.windows.insert(id, (title, w, h));
                Ok(ok_val(Value::GuiHandle(id)))
            }
            "button" | "label" | "input" => {
                if args.len() != 6 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Gui.{} ожидает (win, text, x, y, w, h)", method),
                        span,
                    ));
                }
                let parent = extract_gui_id(&args[0], span)?;
                let text = args[1].as_string(span)?;
                let id = reg.next_id;
                reg.next_id = reg.next_id.saturating_add(1);
                reg.controls.insert(
                    id,
                    ControlModel {
                        kind: method.to_string(),
                        parent,
                        text,
                        checked: false,
                        value: 0.0,
                        items: Vec::new(),
                        selected_idx: -1,
                    },
                );
                Ok(Value::GuiHandle(id))
            }
            "open_file" | "save_file" => Ok(Value::OptionVal(None)),
            "run_loop" => {
                if reg.windows.is_empty() {
                    return Ok(Value::Void);
                }
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    if std::env::var_os("DISPLAY").is_none()
                        && std::env::var_os("WAYLAND_DISPLAY").is_none()
                        && cfg!(target_os = "linux")
                    {
                        return Ok(gui_err(
                            "Графический сервер X11/Wayland недоступен в текущем окружении",
                        ));
                    }
                    use std::num::NonZeroU32;
                    use winit::application::ApplicationHandler;
                    use winit::event::WindowEvent;
                    use winit::event_loop::{ActiveEventLoop, EventLoop};
                    use winit::window::{Window, WindowId};

                    struct GuiApp {
                        title: String,
                        w: u32,
                        h: u32,
                        win: Option<std::rc::Rc<Window>>,
                    }
                    impl ApplicationHandler for GuiApp {
                        fn resumed(&mut self, el: &ActiveEventLoop) {
                            if self.win.is_none() {
                                if let Ok(w) = el.create_window(
                                    Window::default_attributes()
                                        .with_title(&self.title)
                                        .with_inner_size(winit::dpi::LogicalSize::new(self.w, self.h)),
                                ) {
                                    self.win = Some(std::rc::Rc::new(w));
                                }
                            }
                        }
                        fn window_event(
                            &mut self,
                            el: &ActiveEventLoop,
                            _id: WindowId,
                            event: WindowEvent,
                        ) {
                            match event {
                                WindowEvent::CloseRequested => el.exit(),
                                WindowEvent::RedrawRequested => {
                                    if let Some(ref win) = self.win {
                                        if let Ok(ctx) = softbuffer::Context::new(win.clone()) {
                                            if let Ok(mut surf) = softbuffer::Surface::new(&ctx, win.clone()) {
                                                let sz = win.inner_size();
                                                if let (Some(nz_w), Some(nz_h)) =
                                                    (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height))
                                                {
                                                    let _ = surf.resize(nz_w, nz_h);
                                                    if let Ok(mut buf) = surf.buffer_mut() {
                                                        buf.fill(0x00F4F4F6);
                                                        let _ = buf.present();
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }

                    let (title, w, h) = reg
                        .windows
                        .values()
                        .next()
                        .cloned()
                        .unwrap_or_else(|| ("Malgorath GUI".to_string(), 640, 480));
                    match EventLoop::new() {
                        Ok(el) => {
                            let mut app = GuiApp {
                                title,
                                w,
                                h,
                                win: None,
                            };
                            match el.run_app(&mut app) {
                                Ok(()) => Ok(Value::Void),
                                Err(e) => Ok(gui_err(format!("Ошибка цикла GUI (winit): {}", e))),
                            }
                        }
                        Err(e) => Ok(gui_err(format!(
                            "Не удалось инициализировать цикл GUI: {}",
                            e
                        ))),
                    }
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                {
                    Err(Diagnostic::error_with_details(
                        "E019",
                        ErrorKind::SystemError,
                        "Графический интерфейс Gui не поддерживается на данной платформе",
                        "Используйте Windows, Linux (X11/Wayland) или macOS",
                        span,
                    ))
                }
            }
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'Gui.{}'", method),
                span,
            )),
        }
    }
}
