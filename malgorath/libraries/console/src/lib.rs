use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{read, Event, KeyCode, KeyModifiers};
use crossterm::execute;
use crossterm::style::{
    Attribute, Color, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, size, Clear, ClearType, SetTitle};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::io::{self, Write};
use std::sync::atomic::{compiler_fence, Ordering};

fn wipe_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn parse_color(name: &str) -> Color {
    match name.trim().to_lowercase().as_str() {
        "black" | "чёрный" => Color::Black,
        "red" | "красный" => Color::Red,
        "green" | "зелёный" => Color::Green,
        "yellow" | "жёлтый" => Color::Yellow,
        "blue" | "синий" => Color::Blue,
        "magenta" | "пурпурный" => Color::Magenta,
        "cyan" | "голубой" => Color::Cyan,
        "white" | "белый" => Color::White,
        "gray" | "grey" | "серый" => Color::DarkGrey,
        _ => Color::Reset,
    }
}

fn format_key(code: KeyCode, mods: KeyModifiers) -> String {
    let base = match code {
        KeyCode::Up => "Up".to_string(),
        KeyCode::Down => "Down".to_string(),
        KeyCode::Left => "Left".to_string(),
        KeyCode::Right => "Right".to_string(),
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Esc => "Esc".to_string(),
        KeyCode::Backspace => "Backspace".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::Delete => "Delete".to_string(),
        KeyCode::Home => "Home".to_string(),
        KeyCode::End => "End".to_string(),
        KeyCode::F(n) => format!("F{}", n),
        KeyCode::Char(c) => c.to_string(),
        other => format!("{:?}", other),
    };
    if mods.contains(KeyModifiers::CONTROL) {
        format!("Ctrl+{}", base)
    } else {
        base
    }
}

/// Диспетчер вызовов модуля `Console. ...`.
pub fn call_console(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let mut stdout = io::stdout();
    match method {
        "set_color" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.set_color ожидает (fg [, bg])",
                    span,
                ));
            }
            let fg = parse_color(&args[0].as_string(span)?);
            let _ = execute!(stdout, SetForegroundColor(fg));
            if let Some(bg_v) = args.get(1) {
                let bg = parse_color(&bg_v.as_string(span)?);
                let _ = execute!(stdout, SetBackgroundColor(bg));
            }
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "reset" => {
            let _ = execute!(stdout, SetAttribute(Attribute::Reset), ResetColor);
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "style" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.style ожидает (bold|italic|underline|reset)",
                    span,
                ));
            }
            let attr = match args[0].as_string(span)?.to_lowercase().as_str() {
                "bold" | "жирный" => Attribute::Bold,
                "italic" | "курсив" => Attribute::Italic,
                "underline" | "подчёркнутый" => Attribute::Underlined,
                "dim" => Attribute::Dim,
                _ => Attribute::Reset,
            };
            let _ = execute!(stdout, SetAttribute(attr));
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "clear" => {
            let _ = execute!(stdout, Clear(ClearType::All), MoveTo(0, 0));
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "clear_line" => {
            let _ = execute!(stdout, Clear(ClearType::CurrentLine));
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "move_cursor" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.move_cursor ожидает (x, y)",
                    span,
                ));
            }
            let x = args[0].as_i64(span)?.max(0) as u16;
            let y = args[1].as_i64(span)?.max(0) as u16;
            let _ = execute!(stdout, MoveTo(x, y));
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "hide_cursor" => {
            let _ = execute!(stdout, Hide);
            Ok(Value::Void)
        }
        "show_cursor" => {
            let _ = execute!(stdout, Show);
            Ok(Value::Void)
        }
        "set_title" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.set_title ожидает 1 аргумент",
                    span,
                ));
            }
            let title = args[0].as_string(span)?;
            let _ = execute!(stdout, SetTitle(title));
            Ok(Value::Void)
        }
        "size" => {
            let (cols, rows) = size().unwrap_or((80, 24));
            let mut m = std::collections::BTreeMap::new();
            m.insert("width".to_string(), Value::Int(cols as i64));
            m.insert("height".to_string(), Value::Int(rows as i64));
            Ok(Value::Map(std::rc::Rc::new(std::cell::RefCell::new(m))))
        }
        "read_key" => {
            if !args.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.read_key не принимает аргументов",
                    span,
                ));
            }
            if enable_raw_mode().is_err() {
                let mut buf = String::new();
                let _ = io::stdin().read_line(&mut buf);
                return Ok(Value::String(
                    buf.trim_end_matches(&['\r', '\n'][..]).to_string(),
                ));
            }
            let key_str = loop {
                match read() {
                    Ok(Event::Key(kev)) => break format_key(kev.code, kev.modifiers),
                    Ok(_) => continue,
                    Err(_) => break String::new(),
                }
            };
            let _ = disable_raw_mode();
            Ok(Value::String(key_str))
        }
        "read_password" => {
            let prompt = if let Some(v) = args.first() {
                v.as_string(span)?
            } else {
                "Введите пароль: ".to_string()
            };
            print!("{}", prompt);
            let _ = stdout.flush();
            let mut raw_bytes: Vec<u8> = Vec::new();
            if enable_raw_mode().is_ok() {
                let mut char_lens: Vec<usize> = Vec::new();
                loop {
                    match read() {
                        Ok(Event::Key(kev)) => match kev.code {
                            KeyCode::Enter => break,
                            KeyCode::Backspace => {
                                if let Some(len) = char_lens.pop() {
                                    let new_len = raw_bytes.len().saturating_sub(len);
                                    wipe_bytes(&mut raw_bytes[new_len..]);
                                    raw_bytes.truncate(new_len);
                                    print!("\x08 \x08");
                                    let _ = stdout.flush();
                                }
                            }
                            KeyCode::Esc => {
                                wipe_bytes(&mut raw_bytes);
                                raw_bytes.clear();
                                break;
                            }
                            KeyCode::Char(c) => {
                                let mut tmp = [0u8; 4];
                                let s = c.encode_utf8(&mut tmp);
                                raw_bytes.extend_from_slice(s.as_bytes());
                                char_lens.push(s.len());
                                wipe_bytes(&mut tmp);
                                print!("*");
                                let _ = stdout.flush();
                            }
                            _ => {}
                        },
                        Ok(_) => continue,
                        Err(_) => break,
                    }
                }
                let _ = disable_raw_mode();
                println!();
            } else {
                let mut buf = String::new();
                let _ = io::stdin().read_line(&mut buf);
                let trimmed = buf.trim_end_matches(&['\r', '\n'][..]);
                raw_bytes.extend_from_slice(trimmed.as_bytes());
                unsafe { wipe_bytes(buf.as_bytes_mut()) };
            }
            let out = String::from_utf8_lossy(&raw_bytes).to_string();
            wipe_bytes(&mut raw_bytes);
            Ok(Value::String(out))
        }
        "confirm" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.confirm ожидает (prompt [, default: bool])",
                    span,
                ));
            }
            let prompt = args[0].as_string(span)?;
            let default_yes = args.get(1).map(|v| v.as_bool(span)).transpose()?.unwrap_or(false);
            let hint = if default_yes { "[Д/н]" } else { "[д/Н]" };
            print!("{} {} ", prompt, hint);
            let _ = stdout.flush();
            let mut input = String::new();
            let _ = io::stdin().read_line(&mut input);
            let norm = input.trim().to_lowercase();
            let ans = if norm.is_empty() {
                default_yes
            } else {
                matches!(norm.as_str(), "y" | "yes" | "д" | "да" | "true" | "1")
            };
            Ok(Value::Bool(ans))
        }
        "prompt" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.prompt ожидает (label [, default])",
                    span,
                ));
            }
            let label = args[0].as_string(span)?;
            let def = args.get(1).map(|v| v.to_string()).unwrap_or_default();
            if def.is_empty() {
                print!("{}: ", label);
            } else {
                print!("{} [{}]: ", label, def);
            }
            let _ = stdout.flush();
            let mut input = String::new();
            let _ = io::stdin().read_line(&mut input);
            let val = input.trim_end_matches(&['\r', '\n'][..]).to_string();
            if val.is_empty() {
                Ok(Value::String(def))
            } else {
                Ok(Value::String(val))
            }
        }
        "table" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.table ожидает (headers: array<string>, rows: array<array>)",
                    span,
                ));
            }
            let Value::Array(hdr_arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент Console.table должен быть array<string>",
                    span,
                ));
            };
            let Value::Array(rows_arr) = &args[1] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Второй аргумент Console.table должен быть array<array>",
                    span,
                ));
            };
            let headers: Vec<String> = hdr_arr.borrow().iter().map(|v| v.to_string()).collect();
            let mut rows: Vec<Vec<String>> = Vec::new();
            for r in rows_arr.borrow().iter() {
                if let Value::Array(cells) = r {
                    rows.push(cells.borrow().iter().map(|c| c.to_string()).collect());
                } else {
                    rows.push(vec![r.to_string()]);
                }
            }
            let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
            for row in &rows {
                for (i, cell) in row.iter().enumerate() {
                    if i >= widths.len() {
                        widths.push(cell.chars().count());
                    } else {
                        widths[i] = widths[i].max(cell.chars().count());
                    }
                }
            }
            let sep = format!(
                "+{}+",
                widths
                    .iter()
                    .map(|w| "-".repeat(*w + 2))
                    .collect::<Vec<_>>()
                    .join("+")
            );
            println!("{}", sep);
            let hdr_line: Vec<String> = widths
                .iter()
                .enumerate()
                .map(|(i, &w)| {
                    let s = headers.get(i).map(|x| x.as_str()).unwrap_or("");
                    let pad = w.saturating_sub(s.chars().count());
                    format!(" {}{} ", s, " ".repeat(pad))
                })
                .collect();
            println!("|{}|", hdr_line.join("|"));
            println!("{}", sep);
            for row in &rows {
                let line: Vec<String> = widths
                    .iter()
                    .enumerate()
                    .map(|(i, &w)| {
                        let s = row.get(i).map(|x| x.as_str()).unwrap_or("");
                        let pad = w.saturating_sub(s.chars().count());
                        format!(" {}{} ", s, " ".repeat(pad))
                    })
                    .collect();
                println!("|{}|", line.join("|"));
            }
            println!("{}", sep);
            Ok(Value::Void)
        }
        "spinner" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.spinner ожидает (step_index: int, message: string)",
                    span,
                ));
            }
            let step = args[0].as_i64(span)?.unsigned_abs() as usize;
            let msg = args[1].as_string(span)?;
            let frames = ["|", "/", "-", "\\"];
            print!("\r[{}] {}", frames[step % frames.len()], msg);
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "progress_bar" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.progress_bar ожидает (current, total [, label])",
                    span,
                ));
            }
            let cur = args[0].as_i64(span)?.max(0) as f64;
            let total = args[1].as_i64(span)?.max(1) as f64;
            let label = if args.len() == 3 {
                args[2].as_string(span)?
            } else {
                String::new()
            };
            let ratio = (cur / total).clamp(0.0, 1.0);
            let width = 30usize;
            let filled = (ratio * width as f64).round() as usize;
            let bar = format!(
                "\r{}[{}{}] {:>3}%",
                if label.is_empty() {
                    String::new()
                } else {
                    format!("{} ", label)
                },
                "#".repeat(filled),
                "-".repeat(width.saturating_sub(filled)),
                (ratio * 100.0).round() as i64
            );
            print!("{}", bar);
            if ratio >= 1.0 {
                println!();
            }
            let _ = stdout.flush();
            Ok(Value::Void)
        }
        "menu" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Console.menu ожидает (title, items: array<string>)",
                    span,
                ));
            }
            let title = args[0].as_string(span)?;
            let Value::Array(arr) = &args[1] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Второй аргумент Console.menu должен быть array<string>",
                    span,
                ));
            };
            let items: Vec<String> = arr.borrow().iter().map(|v| v.to_string()).collect();
            if items.is_empty() {
                return Ok(Value::Int(-1));
            }
            println!("{}", title);
            for (idx, item) in items.iter().enumerate() {
                println!("  {}. {}", idx + 1, item);
            }
            print!("Выберите пункт (1..{}): ", items.len());
            let _ = stdout.flush();
            let mut input = String::new();
            let _ = io::stdin().read_line(&mut input);
            let choice = input.trim().parse::<i64>().unwrap_or(1);
            let idx = (choice - 1).clamp(0, (items.len() - 1) as i64);
            Ok(Value::Int(idx))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Console.{}'", method),
            span,
        )),
    }
}
