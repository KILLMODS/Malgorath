use encoding_rs::Encoding;
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use regex::Regex;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Default)]
pub struct RegexRegistry {
    next_id: u64,
    compiled: HashMap<u64, Regex>,
}

impl RegexRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            compiled: HashMap::new(),
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn text_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "TextError".to_string(),
        message: msg.into(),
    })))
}

fn find_encoding(label: &str) -> Option<&'static Encoding> {
    let norm = label.trim().to_lowercase();
    match norm.as_str() {
        "utf8" | "utf-8" => Some(encoding_rs::UTF_8),
        "utf16" | "utf-16" | "utf16le" | "utf-16le" => Some(encoding_rs::UTF_16LE),
        "utf16be" | "utf-16be" => Some(encoding_rs::UTF_16BE),
        "win1251" | "windows-1251" | "cp1251" => Some(encoding_rs::WINDOWS_1251),
        "cp866" | "ibm866" | "dos866" => Some(encoding_rs::IBM866),
        "ascii" => Encoding::for_label(b"windows-1252"),
        _ => Encoding::for_label(norm.as_bytes()),
    }
}

/// Диспетчер вызовов модуля `Text->>...`.
pub fn call_text(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "upper" => Ok(Value::String(args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Text->>upper ожидает строку", span))?.as_string(span)?.to_uppercase())),
        "lower" => Ok(Value::String(args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Text->>lower ожидает строку", span))?.as_string(span)?.to_lowercase())),
        "trim" => Ok(Value::String(args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Text->>trim ожидает строку", span))?.as_string(span)?.trim().to_string())),
        "split" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>split ожидает 2 аргумента (text, sep)", span));
            }
            let text = args[0].as_string(span)?;
            let sep = args[1].as_string(span)?;
            let parts: Vec<Value> = text.split(&sep).map(|s| Value::String(s.to_string())).collect();
            Ok(Value::Array(Rc::new(RefCell::new(parts))))
        }
        "join" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>join ожидает 2 аргумента (array, sep)", span));
            }
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Первый аргумент Text->>join должен быть array", span));
            };
            let sep = args[1].as_string(span)?;
            let parts: Vec<String> = arr.borrow().iter().map(|v| v.to_string()).collect();
            Ok(Value::String(parts.join(&sep)))
        }
        "replace" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>replace ожидает 3 аргумента (text, from, to)", span));
            }
            let text = args[0].as_string(span)?;
            let from = args[1].as_string(span)?;
            let to = args[2].as_string(span)?;
            Ok(Value::String(text.replace(&from, &to)))
        }
        "contains" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>contains ожидает 2 аргумента (text, substr)", span));
            }
            Ok(Value::Bool(args[0].as_string(span)?.contains(&args[1].as_string(span)?)))
        }
        "starts_with" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>starts_with ожидает 2 аргумента", span));
            }
            Ok(Value::Bool(args[0].as_string(span)?.starts_with(&args[1].as_string(span)?)))
        }
        "ends_with" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>ends_with ожидает 2 аргумента", span));
            }
            Ok(Value::Bool(args[0].as_string(span)?.ends_with(&args[1].as_string(span)?)))
        }
        "lines" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>lines ожидает 1 аргумент", span));
            }
            let lines: Vec<Value> = args[0].as_string(span)?.lines().map(|l| Value::String(l.to_string())).collect();
            Ok(Value::Array(Rc::new(RefCell::new(lines))))
        }
        "pad_left" | "pad_right" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Text->>{} ожидает (text, width [, fill_char])", method), span));
            }
            let text = args[0].as_string(span)?;
            let width = args[1].as_i64(span)?.max(0) as usize;
            let fill = if args.len() == 3 {
                args[2].as_string(span)?.chars().next().unwrap_or(' ')
            } else {
                ' '
            };
            let len = text.chars().count();
            if len >= width {
                Ok(Value::String(text))
            } else {
                let pad: String = std::iter::repeat(fill).take(width - len).collect();
                if method == "pad_left" {
                    Ok(Value::String(format!("{}{}", pad, text)))
                } else {
                    Ok(Value::String(format!("{}{}", text, pad)))
                }
            }
        }
        "encode" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>encode ожидает 2 аргумента (text, encoding)", span));
            }
            let text = args[0].as_string(span)?;
            let enc_name = args[1].as_string(span)?;
            if enc_name.eq_ignore_ascii_case("ascii") && text.bytes().any(|b| b > 0x7F) {
                return Ok(text_err("Строка содержит не-ASCII символы"));
            }
            let Some(enc) = find_encoding(&enc_name) else {
                return Ok(text_err(format!("Неизвестная кодировка '{}'", enc_name)));
            };
            if enc == encoding_rs::UTF_16LE {
                let out: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                return Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out)))));
            }
            if enc == encoding_rs::UTF_16BE {
                let out: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
                return Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out)))));
            }
            let (cow, _, _) = enc.encode(&text);
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(cow.into_owned())))))
        }
        "decode" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Text->>decode ожидает 2 аргумента (bytes, encoding)", span));
            }
            let bytes = args[0].as_bytes_vec(span)?;
            let enc_name = args[1].as_string(span)?;
            if enc_name.eq_ignore_ascii_case("ascii") && bytes.iter().any(|&b| b > 0x7F) {
                return Ok(text_err("Обнаружены не-ASCII байты"));
            }
            let Some(enc) = find_encoding(&enc_name) else {
                return Ok(text_err(format!("Неизвестная кодировка '{}'", enc_name)));
            };
            let (cow, _, had_errors) = enc.decode(&bytes);
            if had_errors {
                return Ok(text_err(format!("Ошибка декодирования текста в кодировке '{}'", enc_name)));
            }
            Ok(ok_val(Value::String(cow.into_owned())))
        }
        _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Text->>{}'", method), span)),
    }
}

fn resolve_regex<'a>(reg: &'a RegexRegistry, arg: &Value, span: Span) -> MlgResult<Result<std::borrow::Cow<'a, Regex>, Value>> {
    match arg {
        Value::RegexHandle(id) => match reg.compiled.get(id) {
            Some(re) => Ok(Ok(std::borrow::Cow::Borrowed(re))),
            None => Ok(Err(text_err(format!("Скомпилированное регулярное выражение #{} не найдено", id)))),
        },
        Value::String(pat) => match Regex::new(pat) {
            Ok(re) => Ok(Ok(std::borrow::Cow::Owned(re))),
            Err(e) => Ok(Err(text_err(format!("Ошибка в регулярном выражении '{}': {}", pat, e)))),
        },
        other => Err(Diagnostic::error(ErrorKind::TypeError, format!("Ожидался шаблон string или RegexHandle, получено '{}'", other), span)),
    }
}

/// Диспетчер вызовов модуля `Regex->>...`.
pub fn call_regex(
    reg: &mut RegexRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "compile" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>compile ожидает 1 аргумент (pattern)", span));
            }
            let pat = args[0].as_string(span)?;
            match Regex::new(&pat) {
                Ok(re) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.compiled.insert(id, re);
                    Ok(ok_val(Value::RegexHandle(id)))
                }
                Err(e) => Ok(text_err(format!("Ошибка компиляции Regex '{}': {}", pat, e))),
            }
        }
        "is_match" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>is_match ожидает 2 аргумента (regex_or_pattern, text)", span));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            Ok(ok_val(Value::Bool(re.is_match(&text))))
        }
        "find" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>find ожидает 2 аргумента (regex_or_pattern, text)", span));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let res = re.find(&text).map(|m| {
                let mut map = BTreeMap::new();
                map.insert("text".to_string(), Value::String(m.as_str().to_string()));
                map.insert("start".to_string(), Value::Int(m.start() as i64));
                map.insert("end".to_string(), Value::Int(m.end() as i64));
                Box::new(Value::Map(Rc::new(RefCell::new(map))))
            });
            Ok(ok_val(Value::OptionVal(res)))
        }
        "find_all" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>find_all ожидает 2 аргумента (regex_or_pattern, text)", span));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let matches: Vec<Value> = re.find_iter(&text).map(|m| Value::String(m.as_str().to_string())).collect();
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(matches)))))
        }
        "replace_all" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>replace_all ожидает 3 аргумента (regex_or_pattern, text, replacement)", span));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let repl = args[2].as_string(span)?;
            Ok(ok_val(Value::String(re.replace_all(&text, repl.as_str()).into_owned())))
        }
        "captures" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Regex->>captures ожидает 2 аргумента (regex_or_pattern, text)", span));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let res = re.captures(&text).map(|caps| {
                let items: Vec<Value> = caps
                    .iter()
                    .map(|g| Value::String(g.map(|m| m.as_str()).unwrap_or("").to_string()))
                    .collect();
                Box::new(Value::Array(Rc::new(RefCell::new(items))))
            });
            Ok(ok_val(Value::OptionVal(res)))
        }
        _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Regex->>{}'", method), span)),
    }
}
