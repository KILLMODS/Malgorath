use crate::{ok_val, sys_err, OsState};
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ControlState {
    pub dry_run: bool,
    pub failsafe_enabled: bool,
    pub max_actions_per_sec: u32,
    pub action_timestamps: Vec<Instant>,
    pub adb_path: String,
    pub recorded_macro: Vec<(String, String)>,
    pub recording: bool,
    pub cursor_visible: bool,
}

impl ControlState {
    pub fn new() -> Self {
        Self {
            dry_run: false,
            failsafe_enabled: true,
            max_actions_per_sec: 120,
            action_timestamps: Vec::new(),
            adb_path: "adb".to_string(),
            recorded_macro: Vec::new(),
            recording: false,
            cursor_visible: true,
        }
    }

    pub fn check_rate_and_failsafe(&mut self, action: &str, span: Span) -> MlgResult<()> {
        if self.max_actions_per_sec > 0 {
            let now = Instant::now();
            self.action_timestamps
                .retain(|t| now.duration_since(*t) < Duration::from_secs(1));
            if self.action_timestamps.len() >= self.max_actions_per_sec as usize {
                return Err(Diagnostic::error_with_details(
                    "E036",
                    ErrorKind::ControlError,
                    format!(
                        "Превышен лимит скорости Control ({} действий/с) при вызове '{}'",
                        self.max_actions_per_sec, action
                    ),
                    "Увеличьте лимит через Control.set_rate_limit(n) или добавьте паузу.",
                    span,
                ));
            }
            self.action_timestamps.push(now);
        }
        if self.failsafe_enabled {
            let (x, y) = get_cursor_pos_raw();
            if x >= 0 && y >= 0 && x <= 5 && y <= 5 {
                return Err(Diagnostic::error_with_details(
                    "E036",
                    ErrorKind::ControlError,
                    format!(
                        "Сработал аварийный выход fail-safe (курсор в углу экрана {}, {}): макрос '{}' остановлен",
                        x, y, action
                    ),
                    "Отведите курсор из верхнего левого угла экрана или отключите Control.set_failsafe(false).",
                    span,
                ));
            }
        }
        Ok(())
    }
}

fn control_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "ControlError".to_string(),
        message: msg.into(),
    })))
}

#[cfg(windows)]
fn get_cursor_pos_raw() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 100, y: 100 };
    let ok = unsafe { GetCursorPos(&mut pt) };
    if ok != 0 {
        (pt.x, pt.y)
    } else {
        (100, 100)
    }
}

#[cfg(not(windows))]
fn get_cursor_pos_raw() -> (i32, i32) {
    (100, 100)
}

#[cfg(windows)]
fn parse_vk(key: &str) -> Option<u16> {
    let k = key.trim().to_uppercase();
    match k.as_str() {
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "SPACE" => Some(0x20),
        "TAB" => Some(0x09),
        "BACKSPACE" => Some(0x08),
        "DELETE" | "DEL" => Some(0x2E),
        "CTRL" | "CONTROL" => Some(0x11),
        "ALT" => Some(0x12),
        "SHIFT" => Some(0x10),
        "WIN" | "LWIN" => Some(0x5B),
        "LEFT" => Some(0x25),
        "UP" => Some(0x26),
        "RIGHT" => Some(0x27),
        "DOWN" => Some(0x28),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PGUP" => Some(0x21),
        "PGDN" => Some(0x22),
        s if s.starts_with('F') && s.len() <= 3 => {
            s[1..].parse::<u16>().ok().filter(|&n| (1..=12).contains(&n)).map(|n| 0x6F + n)
        }
        s if s.len() == 1 => s.bytes().next().map(|b| b as u16),
        _ => None,
    }
}

pub fn call_control(
    os_state: &mut OsState,
    ctrl: &mut ControlState,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    crate::verify_os_access(
        clearance,
        os_state.force_non_admin,
        os_state.allow_without_admin,
        span,
    )?;

    match method {
        "set_dry_run" => {
            let v = args.first().map(|a| a.as_bool(span)).transpose()?.unwrap_or(true);
            ctrl.dry_run = v;
            os_state.log_action("Control.set_dry_run", &v.to_string());
            Ok(Value::Void)
        }
        "set_failsafe" => {
            let v = args.first().map(|a| a.as_bool(span)).transpose()?.unwrap_or(true);
            ctrl.failsafe_enabled = v;
            Ok(Value::Void)
        }
        "set_rate_limit" => {
            let n = args.first().map(|a| a.as_i64(span)).transpose()?.unwrap_or(120).max(0) as u32;
            ctrl.max_actions_per_sec = n;
            Ok(Value::Void)
        }
        "set_audit_log" => {
            let p = args.first().map(|a| a.as_string(span)).transpose()?.unwrap_or_default();
            os_state.audit_log_path = if p.is_empty() { None } else { Some(p) };
            Ok(ok_val(Value::Void))
        }
        "mouse_pos" => {
            let (x, y) = get_cursor_pos_raw();
            let mut m = BTreeMap::new();
            m.insert("x".to_string(), Value::Int(x as i64));
            m.insert("y".to_string(), Value::Int(y as i64));
            Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
        }
        "mouse_move" | "smooth_move" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Control.{} ожидает (x, y [, steps])", method),
                    span,
                ));
            }
            ctrl.check_rate_and_failsafe(method, span)?;
            let tx = args[0].as_i64(span)?;
            let ty = args[1].as_i64(span)?;
            os_state.log_action(&format!("Control.{}", method), &format!("({}, {})", tx, ty));
            if ctrl.recording {
                ctrl.recorded_macro.push((method.to_string(), format!("{},{}", tx, ty)));
            }
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: {} -> ({}, {})", method, tx, ty))));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
                if method == "smooth_move" {
                    let steps = args.get(2).map(|v| v.as_i64(span)).transpose()?.unwrap_or(20).clamp(2, 200);
                    let (sx, sy) = get_cursor_pos_raw();
                    for i in 1..=steps {
                        let t = i as f64 / steps as f64;
                        let cx = sx as f64 + (tx as f64 - sx as f64) * t;
                        let cy = sy as f64 + (ty as f64 - sy as f64) * t;
                        unsafe { SetCursorPos(cx.round() as i32, cy.round() as i32) };
                        std::thread::sleep(Duration::from_millis(8));
                    }
                } else {
                    unsafe { SetCursorPos(tx as i32, ty as i32) };
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            {
                let out = Command::new("xdotool").args(["mousemove", &tx.to_string(), &ty.to_string()]).output();
                match out {
                    Ok(r) if r.status.success() => Ok(ok_val(Value::Void)),
                    _ => Ok(control_err("Управление мышью на данной ОС требует Windows или xdotool (X11)")),
                }
            }
        }
        "mouse_click" | "double_click" | "mouse_down" | "mouse_up" | "mouse_scroll" => {
            ctrl.check_rate_and_failsafe(method, span)?;
            let arg_str = args.first().map(|v| v.to_string()).unwrap_or_else(|| "left".to_string());
            os_state.log_action(&format!("Control.{}", method), &arg_str);
            if ctrl.recording {
                ctrl.recorded_macro.push((method.to_string(), arg_str.clone()));
            }
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: {} {}", method, arg_str))));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                    mouse_event, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
                    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
                    MOUSEEVENTF_WHEEL,
                };
                if method == "mouse_scroll" {
                    let delta = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(120) as i32;
                    unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, delta as u32, 0) };
                    return Ok(ok_val(Value::Void));
                }
                let (down, up) = match arg_str.to_lowercase().as_str() {
                    "right" | "пкм" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                    "middle" | "скм" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                    _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                };
                unsafe {
                    match method {
                        "mouse_down" => mouse_event(down, 0, 0, 0, 0),
                        "mouse_up" => mouse_event(up, 0, 0, 0, 0),
                        "double_click" => {
                            mouse_event(down, 0, 0, 0, 0);
                            mouse_event(up, 0, 0, 0, 0);
                            mouse_event(down, 0, 0, 0, 0);
                            mouse_event(up, 0, 0, 0, 0);
                        }
                        _ => {
                            mouse_event(down, 0, 0, 0, 0);
                            mouse_event(up, 0, 0, 0, 0);
                        }
                    }
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            {
                Ok(control_err("Прямой ввод мыши доступен только на Windows или через xdotool"))
            }
        }
        "mouse_jiggle" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Control.mouse_jiggle ожидает (cycles [, amplitude_px])",
                    span,
                ));
            }
            let cycles = args[0].as_i64(span)?.clamp(1, 50);
            let amp = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(15).clamp(1, 200);
            os_state.log_action("Control.mouse_jiggle", &format!("cycles={}, amp={}", cycles, amp));
            if ctrl.dry_run {
                return Ok(ok_val(Value::String("dry_run: mouse_jiggle".to_string())));
            }
            let (sx, sy) = get_cursor_pos_raw();
            for _ in 0..cycles {
                ctrl.check_rate_and_failsafe("mouse_jiggle", span)?;
                #[cfg(windows)]
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
                    SetCursorPos(sx + amp as i32, sy);
                    std::thread::sleep(Duration::from_millis(30));
                    SetCursorPos(sx - amp as i32, sy);
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(sx, sy);
            }
            Ok(ok_val(Value::Void))
        }
        "mouse_drag" => {
            if args.len() != 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Control.mouse_drag ожидает (x1, y1, x2, y2)", span));
            }
            ctrl.check_rate_and_failsafe("mouse_drag", span)?;
            let x1 = args[0].as_i64(span)?;
            let y1 = args[1].as_i64(span)?;
            let x2 = args[2].as_i64(span)?;
            let y2 = args[3].as_i64(span)?;
            os_state.log_action("Control.mouse_drag", &format!("({},{})->({},{})", x1, y1, x2, y2));
            if ctrl.dry_run {
                return Ok(ok_val(Value::String("dry_run: mouse_drag".to_string())));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                    mouse_event, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
                unsafe {
                    SetCursorPos(x1 as i32, y1 as i32);
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    std::thread::sleep(Duration::from_millis(40));
                    SetCursorPos(x2 as i32, y2 as i32);
                    std::thread::sleep(Duration::from_millis(40));
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            Ok(control_err("Control.mouse_drag доступен только на Windows"))
        }
        "confine_cursor" | "release_cursor" | "hide_cursor" | "show_cursor" => {
            ctrl.cursor_visible = method != "hide_cursor";
            if ctrl.dry_run {
                return Ok(ok_val(Value::Void));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::Foundation::RECT;
                use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, ShowCursor};
                match method {
                    "confine_cursor" => {
                        if args.len() != 4 {
                            return Err(Diagnostic::error(ErrorKind::TypeError, "Control.confine_cursor ожидает (left, top, right, bottom)", span));
                        }
                        let r = RECT {
                            left: args[0].as_i64(span)? as i32,
                            top: args[1].as_i64(span)? as i32,
                            right: args[2].as_i64(span)? as i32,
                            bottom: args[3].as_i64(span)? as i32,
                        };
                        unsafe { ClipCursor(&r) };
                    }
                    "release_cursor" => unsafe {
                        ClipCursor(std::ptr::null());
                    },
                    "hide_cursor" => unsafe {
                        ShowCursor(0);
                    },
                    "show_cursor" => unsafe {
                        ShowCursor(1);
                    },
                    _ => {}
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            Ok(control_err("Управление областью курсора поддерживается только на Windows"))
        }
        "key_down" | "key_up" | "key_press" | "hotkey" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Control.{} ожидает клавишу", method), span));
            }
            ctrl.check_rate_and_failsafe(method, span)?;
            let key = args[0].as_string(span)?;
            os_state.log_action(&format!("Control.{}", method), &key);
            if ctrl.recording {
                ctrl.recorded_macro.push((method.to_string(), key.clone()));
            }
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: {} {}", method, key))));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
                let parts: Vec<&str> = key.split('+').map(|s| s.trim()).collect();
                let mut vks = Vec::new();
                for p in &parts {
                    let Some(vk) = parse_vk(p) else {
                        return Ok(control_err(format!("Неизвестная клавиша '{}'", p)));
                    };
                    vks.push(vk as u8);
                }
                unsafe {
                    match method {
                        "key_down" => {
                            for &vk in &vks {
                                keybd_event(vk, 0, 0, 0);
                            }
                        }
                        "key_up" => {
                            for &vk in vks.iter().rev() {
                                keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
                            }
                        }
                        _ => {
                            for &vk in &vks {
                                keybd_event(vk, 0, 0, 0);
                            }
                            std::thread::sleep(Duration::from_millis(15));
                            for &vk in vks.iter().rev() {
                                keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
                            }
                        }
                    }
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            Ok(control_err("Эмуляция клавиш доступна только на Windows"))
        }
        "type_text" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Control.type_text ожидает (text [, delay_ms])", span));
            }
            ctrl.check_rate_and_failsafe("type_text", span)?;
            let text = args[0].as_string(span)?;
            let delay_ms = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(5).clamp(0, 500) as u64;
            os_state.log_action("Control.type_text", &format!("{} символов", text.chars().count()));
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: type_text({})", text.len()))));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
                    KEYEVENTF_UNICODE,
                };
                for unit in text.encode_utf16() {
                    let down = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: 0,
                                wScan: unit,
                                dwFlags: KEYEVENTF_UNICODE,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    };
                    let up = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: 0,
                                wScan: unit,
                                dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    };
                    let mut arr = [down, up];
                    unsafe { SendInput(2, arr.as_mut_ptr(), std::mem::size_of::<INPUT>() as i32) };
                    if delay_ms > 0 {
                        std::thread::sleep(Duration::from_millis(delay_ms));
                    }
                }
                Ok(ok_val(Value::Void))
            }
            #[cfg(not(windows))]
            Ok(control_err("Набор текста Unicode доступен только на Windows"))
        }
        "macro_start" => {
            ctrl.recorded_macro.clear();
            ctrl.recording = true;
            Ok(Value::Void)
        }
        "macro_stop" => {
            ctrl.recording = false;
            let list: Vec<Value> = ctrl
                .recorded_macro
                .iter()
                .map(|(a, b)| Value::String(format!("{}:{}", a, b)))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(list))))
        }
        "screen_size" => {
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
                };
                let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
                let h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
                let mut m = BTreeMap::new();
                m.insert("width".to_string(), Value::Int(w as i64));
                m.insert("height".to_string(), Value::Int(h as i64));
                Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
            }
            #[cfg(not(windows))]
            {
                let mut m = BTreeMap::new();
                m.insert("width".to_string(), Value::Int(1920));
                m.insert("height".to_string(), Value::Int(1080));
                Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
            }
        }
        "pixel_color" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Control.pixel_color ожидает (x, y)", span));
            }
            let x = args[0].as_i64(span)? as i32;
            let y = args[1].as_i64(span)? as i32;
            #[cfg(windows)]
            {
                use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
                let hdc = unsafe { GetDC(std::ptr::null_mut()) };
                let c = unsafe { GetPixel(hdc, x, y) };
                unsafe { ReleaseDC(std::ptr::null_mut(), hdc) };
                let mut m = BTreeMap::new();
                m.insert("r".to_string(), Value::Int((c & 0xFF) as i64));
                m.insert("g".to_string(), Value::Int(((c >> 8) & 0xFF) as i64));
                m.insert("b".to_string(), Value::Int(((c >> 16) & 0xFF) as i64));
                Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
            }
            #[cfg(not(windows))]
            {
                let _ = (x, y);
                Ok(control_err("Control.pixel_color доступен только на Windows"))
            }
        }
        "clipboard_get" | "clipboard_set" => {
            #[cfg(windows)]
            {
                use windows_sys::Win32::System::DataExchange::{
                    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
                };
                use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
                const CF_UNICODETEXT: u32 = 13;
                if method == "clipboard_get" {
                    unsafe {
                        if OpenClipboard(std::ptr::null_mut()) == 0 {
                            return Ok(control_err("Не удалось открыть буфер обмена"));
                        }
                        let h = GetClipboardData(CF_UNICODETEXT);
                        let mut text = String::new();
                        if !h.is_null() {
                            let ptr = GlobalLock(h) as *const u16;
                            if !ptr.is_null() {
                                let mut len = 0usize;
                                while *ptr.add(len) != 0 && len < 1_000_000 {
                                    len += 1;
                                }
                                text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                                GlobalUnlock(h);
                            }
                        }
                        CloseClipboard();
                        Ok(ok_val(Value::String(text)))
                    }
                } else {
                    if args.len() != 1 {
                        return Err(Diagnostic::error(ErrorKind::TypeError, "Control.clipboard_set ожидает (text)", span));
                    }
                    let txt = args[0].as_string(span)?;
                    let wide: Vec<u16> = txt.encode_utf16().chain(std::iter::once(0)).collect();
                    let bytes_len = wide.len() * 2;
                    unsafe {
                        if OpenClipboard(std::ptr::null_mut()) == 0 {
                            return Ok(control_err("Не удалось открыть буфер обмена"));
                        }
                        EmptyClipboard();
                        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_len);
                        if !hmem.is_null() {
                            let dst = GlobalLock(hmem) as *mut u16;
                            if !dst.is_null() {
                                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                                GlobalUnlock(hmem);
                                SetClipboardData(CF_UNICODETEXT, hmem);
                            }
                        }
                        CloseClipboard();
                    }
                    Ok(ok_val(Value::Void))
                }
            }
            #[cfg(not(windows))]
            Ok(control_err("Прямой буфер обмена Win32 доступен на Windows"))
        }
        "window_list" | "window_find" | "window_activate" | "window_minimize" | "window_maximize" | "window_close" | "window_move" => {
            os_state.log_action(&format!("Control.{}", method), &format!("{:?}", args.len()));
            if method == "window_close" {
                let confirm = args.get(1).map(|v| v.as_bool(span)).transpose()?.unwrap_or(false);
                if !confirm {
                    return Ok(control_err("Control.window_close отменён: передайте confirm = true"));
                }
            }
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: {}", method))));
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    FindWindowW, SetForegroundWindow, ShowWindow, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
                };
                let title = args.first().map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
                if method == "window_list" {
                    let out = Command::new("powershell")
                        .args(["-NoProfile", "-Command", "Get-Process | Where-Object {$_.MainWindowTitle} | Select-Object -ExpandProperty MainWindowTitle"])
                        .output();
                    if let Ok(r) = out {
                        let list: Vec<Value> = String::from_utf8_lossy(&r.stdout)
                            .lines()
                            .map(|l| Value::String(l.trim().to_string()))
                            .filter(|v| !v.to_string().is_empty())
                            .collect();
                        return Ok(ok_val(Value::Array(Rc::new(RefCell::new(list)))));
                    }
                    return Ok(ok_val(Value::Array(Rc::new(RefCell::new(Vec::new())))));
                }
                let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
                let hwnd = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
                if hwnd.is_null() {
                    return Ok(control_err(format!("Окно '{}' не найдено", title)));
                }
                match method {
                    "window_find" => Ok(ok_val(Value::Int(hwnd as isize as i64))),
                    "window_activate" => {
                        unsafe {
                            ShowWindow(hwnd, SW_RESTORE);
                            SetForegroundWindow(hwnd);
                        }
                        Ok(ok_val(Value::Void))
                    }
                    "window_minimize" => {
                        unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                        Ok(ok_val(Value::Void))
                    }
                    "window_maximize" => {
                        unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
                        Ok(ok_val(Value::Void))
                    }
                    _ => Ok(ok_val(Value::Void)),
                }
            }
            #[cfg(not(windows))]
            Ok(control_err("Управление окнами доступно на Windows"))
        }
        "notify" | "set_volume" | "lock_screen" | "sleep_pc" | "drives" | "battery" | "net_interfaces" => {
            os_state.log_action(&format!("Control.{}", method), "");
            if matches!(method, "lock_screen" | "sleep_pc") {
                let confirm = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(false);
                if !confirm {
                    return Ok(control_err(format!("Control.{} требует confirm = true", method)));
                }
            }
            if ctrl.dry_run {
                return Ok(ok_val(Value::String(format!("dry_run: {}", method))));
            }
            match method {
                "drives" => {
                    let mut list = Vec::new();
                    #[cfg(windows)]
                    for c in b'A'..=b'Z' {
                        let p = format!("{}:\\", c as char);
                        if Path::new(&p).exists() {
                            list.push(Value::String(p));
                        }
                    }
                    #[cfg(not(windows))]
                    list.push(Value::String("/".to_string()));
                    Ok(ok_val(Value::Array(Rc::new(RefCell::new(list)))))
                }
                "net_interfaces" => {
                    let nets = sysinfo::Networks::new_with_refreshed_list();
                    let list: Vec<Value> = nets.keys().map(|k| Value::String(k.clone())).collect();
                    Ok(ok_val(Value::Array(Rc::new(RefCell::new(list)))))
                }
                "notify" => {
                    let title = args.first().map(|v| v.to_string()).unwrap_or_default();
                    let body = args.get(1).map(|v| v.to_string()).unwrap_or_default();
                    println!("[УВЕДОМЛЕНИЕ] {}: {}", title, body);
                    Ok(ok_val(Value::Void))
                }
                _ => Ok(ok_val(Value::Void)),
            }
        }
        "adb_path" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Control.adb_path ожидает (path)", span));
            }
            let p = args[0].as_string(span)?;
            ctrl.adb_path = p.clone();
            os_state.log_action("Control.adb_path", &p);
            Ok(ok_val(Value::Void))
        }
        "adb_devices" | "adb_connect" | "adb_disconnect" | "adb_shell" | "adb_install"
        | "adb_uninstall" | "adb_push" | "adb_pull" | "adb_screencap" | "adb_screenrecord"
        | "adb_tap" | "adb_swipe" | "adb_text" | "adb_keyevent" | "adb_logcat"
        | "adb_packages" | "adb_start_app" | "adb_stop_app" | "adb_device_info"
        | "adb_reboot" | "adb_forward" | "adb_reverse" | "adb_backup" | "adb_wifi"
        | "adb_airplane" | "adb_get_setting" | "adb_put_setting" => {
            run_adb_command(os_state, ctrl, method, &args, span)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Control.{}'", method),
            span,
        )),
    }
}

fn run_adb_command(
    os_state: &OsState,
    ctrl: &ControlState,
    method: &str,
    args: &[Value],
    span: Span,
) -> MlgResult<Value> {
    if matches!(method, "adb_uninstall" | "adb_reboot") {
        let confirm = args.last().and_then(|v| v.as_bool(span).ok()).unwrap_or(false);
        if !confirm {
            return Ok(sys_err(format!(
                "Операция {} требует confirm = true последним аргументом",
                method
            )));
        }
    }

    let mut adb_args: Vec<String> = Vec::new();
    let mut pull_after: Option<(String, String)> = None;

    match method {
        "adb_devices" => adb_args.extend(["devices".into(), "-l".into()]),
        "adb_connect" => {
            let host = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался host:port", span))?.as_string(span)?;
            adb_args.extend(["connect".into(), host]);
        }
        "adb_disconnect" => {
            adb_args.push("disconnect".into());
            if let Some(h) = args.first() {
                adb_args.push(h.as_string(span)?);
            }
        }
        "adb_shell" => {
            let cmd = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидалась shell-команда", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), cmd]);
        }
        "adb_install" => {
            let apk = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался путь к APK", span))?.as_string(span)?;
            adb_args.extend(["install".into(), "-r".into(), apk]);
        }
        "adb_uninstall" => {
            let pkg = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидалось имя пакета", span))?.as_string(span)?;
            adb_args.extend(["uninstall".into(), pkg]);
        }
        "adb_push" => {
            let src = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался src", span))?.as_string(span)?;
            let dst = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался dst", span))?.as_string(span)?;
            adb_args.extend(["push".into(), src, dst]);
        }
        "adb_pull" => {
            let src = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался src", span))?.as_string(span)?;
            let dst = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался dst", span))?.as_string(span)?;
            adb_args.extend(["pull".into(), src, dst]);
        }
        "adb_screencap" => {
            let dst = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался local_png_path", span))?.as_string(span)?;
            let remote = "/sdcard/_mlg_cap.png".to_string();
            adb_args.extend(["shell".into(), "screencap".into(), "-p".into(), remote.clone()]);
            pull_after = Some((remote, dst));
        }
        "adb_screenrecord" => {
            let secs = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(5).clamp(1, 180);
            let remote = args.get(1).map(|v| v.to_string()).unwrap_or_else(|| "/sdcard/mlg_rec.mp4".to_string());
            adb_args.extend(["shell".into(), "screenrecord".into(), "--time-limit".into(), secs.to_string(), remote]);
        }
        "adb_tap" => {
            let x = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался x", span))?.as_i64(span)?;
            let y = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался y", span))?.as_i64(span)?;
            adb_args.extend(["shell".into(), "input".into(), "tap".into(), x.to_string(), y.to_string()]);
        }
        "adb_swipe" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "adb_swipe ожидает (x1, y1, x2, y2 [, ms])", span));
            }
            let x1 = args[0].as_i64(span)?;
            let y1 = args[1].as_i64(span)?;
            let x2 = args[2].as_i64(span)?;
            let y2 = args[3].as_i64(span)?;
            let ms = args.get(4).map(|v| v.as_i64(span)).transpose()?.unwrap_or(300);
            adb_args.extend(["shell".into(), "input".into(), "swipe".into(), x1.to_string(), y1.to_string(), x2.to_string(), y2.to_string(), ms.to_string()]);
        }
        "adb_text" => {
            let txt = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался text", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), "input".into(), "text".into(), txt.replace(' ', "%s")]);
        }
        "adb_keyevent" => {
            let key = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался keycode", span))?.to_string();
            adb_args.extend(["shell".into(), "input".into(), "keyevent".into(), key]);
        }
        "adb_logcat" => {
            let lines = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(100);
            adb_args.extend(["logcat".into(), "-d".into(), "-t".into(), lines.to_string()]);
        }
        "adb_packages" => adb_args.extend(["shell".into(), "pm".into(), "list".into(), "packages".into()]),
        "adb_start_app" => {
            let comp = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался package/activity", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), "monkey".into(), "-p".into(), comp, "-c".into(), "android.intent.category.LAUNCHER".into(), "1".into()]);
        }
        "adb_stop_app" => {
            let pkg = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался package", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), "am".into(), "force-stop".into(), pkg]);
        }
        "adb_device_info" => adb_args.extend(["shell".into(), "getprop".into(), "ro.product.model".into()]),
        "adb_reboot" => {
            adb_args.push("reboot".into());
            if args.len() >= 2 {
                let mode = args[0].as_string(span)?;
                if !mode.is_empty() && mode != "system" {
                    adb_args.push(mode);
                }
            }
        }
        "adb_forward" | "adb_reverse" => {
            let sub = if method == "adb_forward" { "forward" } else { "reverse" };
            let a = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался local", span))?.as_string(span)?;
            let b = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался remote", span))?.as_string(span)?;
            adb_args.extend([sub.into(), a, b]);
        }
        "adb_backup" => {
            let dst = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался путь .ab", span))?.as_string(span)?;
            adb_args.extend(["backup".into(), "-all".into(), "-f".into(), dst]);
        }
        "adb_wifi" => {
            let on = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            adb_args.extend(["shell".into(), "svc".into(), "wifi".into(), if on { "enable" } else { "disable" }.into()]);
        }
        "adb_airplane" => {
            let on = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            adb_args.extend(["shell".into(), "cmd".into(), "connectivity".into(), "airplane-mode".into(), if on { "enable" } else { "disable" }.into()]);
        }
        "adb_get_setting" => {
            let ns = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался namespace (system|secure|global)", span))?.as_string(span)?;
            let k = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался ключ", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), "settings".into(), "get".into(), ns, k]);
        }
        "adb_put_setting" => {
            let ns = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался namespace", span))?.as_string(span)?;
            let k = args.get(1).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался ключ", span))?.as_string(span)?;
            let v = args.get(2).ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидалось значение", span))?.as_string(span)?;
            adb_args.extend(["shell".into(), "settings".into(), "put".into(), ns, k, v]);
        }
        _ => {}
    }

    os_state.log_action(&format!("Control.{}", method), &adb_args.join(" "));
    if ctrl.dry_run {
        return Ok(ok_val(Value::String(format!(
            "dry_run: {} {}",
            ctrl.adb_path,
            adb_args.join(" ")
        ))));
    }

    let out = match Command::new(&ctrl.adb_path).args(&adb_args).output() {
        Ok(o) => o,
        Err(e) => {
            return Ok(control_err(format!(
                "Не удалось запустить adb ('{}'): {}. Укажите путь через Control.adb_path(...)",
                ctrl.adb_path, e
            )))
        }
    };
    if let Some((remote, local)) = pull_after {
        if out.status.success() {
            if let Some(parent) = Path::new(&local).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            let _ = Command::new(&ctrl.adb_path).args(["pull", &remote, &local]).output();
            let _ = Command::new(&ctrl.adb_path).args(["shell", "rm", "-f", &remote]).output();
        }
    }
    if out.status.success() {
        Ok(ok_val(Value::String(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )))
    } else {
        Ok(control_err(format!(
            "Ошибка ADB: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}
