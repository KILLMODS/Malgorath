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

fn transliterate_ru_to_lat(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        match ch {
            'а' => out.push('a'),
            'б' => out.push('b'),
            'в' => out.push('v'),
            'г' => out.push('g'),
            'д' => out.push('d'),
            'е' => out.push('e'),
            'ё' => out.push_str("yo"),
            'ж' => out.push_str("zh"),
            'з' => out.push('z'),
            'и' => out.push('i'),
            'й' => out.push('y'),
            'к' => out.push('k'),
            'л' => out.push('l'),
            'м' => out.push('m'),
            'н' => out.push('n'),
            'о' => out.push('o'),
            'п' => out.push('p'),
            'р' => out.push('r'),
            'с' => out.push('s'),
            'т' => out.push('t'),
            'у' => out.push('u'),
            'ф' => out.push('f'),
            'х' => out.push_str("kh"),
            'ц' => out.push_str("ts"),
            'ч' => out.push_str("ch"),
            'ш' => out.push_str("sh"),
            'щ' => out.push_str("shch"),
            'ъ' | 'ь' => {}
            'ы' => out.push('y'),
            'э' => out.push('e'),
            'ю' => out.push_str("yu"),
            'я' => out.push_str("ya"),
            'А' => out.push('A'),
            'Б' => out.push('B'),
            'В' => out.push('V'),
            'Г' => out.push('G'),
            'Д' => out.push('D'),
            'Е' => out.push('E'),
            'Ё' => out.push_str("Yo"),
            'Ж' => out.push_str("Zh"),
            'З' => out.push('Z'),
            'И' => out.push('I'),
            'Й' => out.push('Y'),
            'К' => out.push('K'),
            'Л' => out.push('L'),
            'М' => out.push('M'),
            'Н' => out.push('N'),
            'О' => out.push('O'),
            'П' => out.push('P'),
            'Р' => out.push('R'),
            'С' => out.push('S'),
            'Т' => out.push('T'),
            'У' => out.push('U'),
            'Ф' => out.push('F'),
            'Х' => out.push_str("Kh"),
            'Ц' => out.push_str("Ts"),
            'Ч' => out.push_str("Ch"),
            'Ш' => out.push_str("Sh"),
            'Щ' => out.push_str("Shch"),
            'Ъ' | 'Ь' => {}
            'Ы' => out.push('Y'),
            'Э' => out.push('E'),
            'Ю' => out.push_str("Yu"),
            'Я' => out.push_str("Ya"),
            other => out.push(other),
        }
    }
    out
}

/// Диспетчер вызовов модуля `Text. ...`.
pub fn call_text(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "upper" => Ok(Value::String(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.upper ожидает строку", span)
                })?
                .as_string(span)?
                .to_uppercase(),
        )),
        "lower" => Ok(Value::String(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.lower ожидает строку", span)
                })?
                .as_string(span)?
                .to_lowercase(),
        )),
        "trim" => Ok(Value::String(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.trim ожидает строку", span)
                })?
                .as_string(span)?
                .trim()
                .to_string(),
        )),
        "trim_start" => Ok(Value::String(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.trim_start ожидает строку", span)
                })?
                .as_string(span)?
                .trim_start()
                .to_string(),
        )),
        "trim_end" => Ok(Value::String(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.trim_end ожидает строку", span)
                })?
                .as_string(span)?
                .trim_end()
                .to_string(),
        )),
        "len" => Ok(Value::Int(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.len ожидает строку", span)
                })?
                .as_string(span)?
                .chars()
                .count() as i64,
        )),
        "is_empty" => Ok(Value::Bool(
            args.first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.is_empty ожидает строку", span)
                })?
                .as_string(span)?
                .is_empty(),
        )),
        "eq_ignore_case" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.eq_ignore_case ожидает 2 аргумента (a, b)",
                    span,
                ));
            }
            let a = args[0].as_string(span)?.to_lowercase();
            let b = args[1].as_string(span)?.to_lowercase();
            Ok(Value::Bool(a == b))
        }
        "capitalize" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.capitalize ожидает строку", span)
                })?
                .as_string(span)?;
            let mut chars = s.chars();
            let out = match chars.next() {
                Some(first) => format!(
                    "{}{}",
                    first.to_uppercase(),
                    chars.as_str().to_lowercase()
                ),
                None => String::new(),
            };
            Ok(Value::String(out))
        }
        "title_case" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.title_case ожидает строку", span)
                })?
                .as_string(span)?;
            let out: Vec<String> = s
                .split_whitespace()
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        Some(f) => format!("{}{}", f.to_uppercase(), c.as_str().to_lowercase()),
                        None => String::new(),
                    }
                })
                .collect();
            Ok(Value::String(out.join(" ")))
        }
        "transliterate" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::TypeError,
                        "Text.transliterate ожидает строку",
                        span,
                    )
                })?
                .as_string(span)?;
            Ok(Value::String(transliterate_ru_to_lat(&s)))
        }
        "slugify" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.slugify ожидает строку", span)
                })?
                .as_string(span)?;
            let lat = transliterate_ru_to_lat(&s).to_lowercase();
            let mut slug = String::new();
            let mut prev_dash = true;
            for ch in lat.chars() {
                if ch.is_ascii_alphanumeric() {
                    slug.push(ch);
                    prev_dash = false;
                } else if !prev_dash {
                    slug.push('-');
                    prev_dash = true;
                }
            }
            while slug.ends_with('-') {
                slug.pop();
            }
            Ok(Value::String(slug))
        }
        "repeat" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.repeat ожидает (text, count)",
                    span,
                ));
            }
            let s = args[0].as_string(span)?;
            let count = args[1].as_i64(span)?.clamp(0, 100_000) as usize;
            Ok(Value::String(s.repeat(count)))
        }
        "reverse" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.reverse ожидает строку", span)
                })?
                .as_string(span)?;
            Ok(Value::String(s.chars().rev().collect()))
        }
        "chars" => {
            let s = args
                .first()
                .ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Text.chars ожидает строку", span)
                })?
                .as_string(span)?;
            let arr: Vec<Value> = s.chars().map(Value::Char).collect();
            Ok(Value::Array(Rc::new(RefCell::new(arr))))
        }
        "count" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.count ожидает (text, substr)",
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            let sub = args[1].as_string(span)?;
            if sub.is_empty() {
                return Ok(Value::Int(0));
            }
            Ok(Value::Int(text.matches(&sub).count() as i64))
        }
        "substring" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.substring ожидает (text, start_char, end_char)",
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            let start = args[1].as_i64(span)?.max(0) as usize;
            let end = args[2].as_i64(span)?.max(0) as usize;
            if end < start {
                return Ok(Value::String(String::new()));
            }
            let sub: String = text.chars().skip(start).take(end - start).collect();
            Ok(Value::String(sub))
        }
        "wrap" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.wrap ожидает (text, width)",
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            let width = args[1].as_i64(span)?.max(1) as usize;
            let mut lines = Vec::new();
            let mut cur = String::new();
            for word in text.split_whitespace() {
                if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
                    lines.push(cur);
                    cur = word.to_string();
                } else {
                    if !cur.is_empty() {
                        cur.push(' ');
                    }
                    cur.push_str(word);
                }
            }
            if !cur.is_empty() {
                lines.push(cur);
            }
            Ok(Value::String(lines.join("\n")))
        }
        "split" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.split ожидает 2 аргумента (text, sep)",
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            let sep = args[1].as_string(span)?;
            let parts: Vec<Value> = text
                .split(&sep)
                .map(|s| Value::String(s.to_string()))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(parts))))
        }
        "join" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.join ожидает 2 аргумента (array, sep)",
                    span,
                ));
            }
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент Text.join должен быть array",
                    span,
                ));
            };
            let sep = args[1].as_string(span)?;
            let parts: Vec<String> = arr.borrow().iter().map(|v| v.to_string()).collect();
            Ok(Value::String(parts.join(&sep)))
        }
        "replace" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.replace ожидает 3 аргумента (text, from, to)",
                    span,
                ));
            }
            let text = args[0].as_string(span)?;
            let from = args[1].as_string(span)?;
            let to = args[2].as_string(span)?;
            Ok(Value::String(text.replace(&from, &to)))
        }
        "contains" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.contains ожидает 2 аргумента (text, substr)",
                    span,
                ));
            }
            Ok(Value::Bool(
                args[0].as_string(span)?.contains(&args[1].as_string(span)?),
            ))
        }
        "starts_with" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.starts_with ожидает 2 аргумента",
                    span,
                ));
            }
            Ok(Value::Bool(
                args[0]
                    .as_string(span)?
                    .starts_with(&args[1].as_string(span)?),
            ))
        }
        "ends_with" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.ends_with ожидает 2 аргумента",
                    span,
                ));
            }
            Ok(Value::Bool(
                args[0]
                    .as_string(span)?
                    .ends_with(&args[1].as_string(span)?),
            ))
        }
        "lines" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.lines ожидает 1 аргумент",
                    span,
                ));
            }
            let lines: Vec<Value> = args[0]
                .as_string(span)?
                .lines()
                .map(|l| Value::String(l.to_string()))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(lines))))
        }
        "pad_left" | "pad_right" | "pad_center" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Text.{} ожидает (text, width [, fill_char])", method),
                    span,
                ));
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
                let total_pad = width - len;
                if method == "pad_left" {
                    let pad: String = std::iter::repeat(fill).take(total_pad).collect();
                    Ok(Value::String(format!("{}{}", pad, text)))
                } else if method == "pad_right" {
                    let pad: String = std::iter::repeat(fill).take(total_pad).collect();
                    Ok(Value::String(format!("{}{}", text, pad)))
                } else {
                    let left = total_pad / 2;
                    let right = total_pad - left;
                    let lpad: String = std::iter::repeat(fill).take(left).collect();
                    let rpad: String = std::iter::repeat(fill).take(right).collect();
                    Ok(Value::String(format!("{}{}{}", lpad, text, rpad)))
                }
            }
        }
        "encode" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.encode ожидает 2 аргумента (text, encoding)",
                    span,
                ));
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
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(
                cow.into_owned(),
            )))))
        }
        "decode" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Text.decode ожидает 2 аргумента (bytes, encoding)",
                    span,
                ));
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
                return Ok(text_err(format!(
                    "Ошибка декодирования текста в кодировке '{}'",
                    enc_name
                )));
            }
            Ok(ok_val(Value::String(cow.into_owned())))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Text.{}'", method),
            span,
        )),
    }
}

fn resolve_regex<'a>(
    reg: &'a RegexRegistry,
    arg: &Value,
    span: Span,
) -> MlgResult<Result<std::borrow::Cow<'a, Regex>, Value>> {
    match arg {
        Value::RegexHandle(id) => match reg.compiled.get(id) {
            Some(re) => Ok(Ok(std::borrow::Cow::Borrowed(re))),
            None => Ok(Err(text_err(format!(
                "Скомпилированное регулярное выражение #{} не найдено",
                id
            )))),
        },
        Value::String(pat) => match Regex::new(pat) {
            Ok(re) => Ok(Ok(std::borrow::Cow::Owned(re))),
            Err(e) => Ok(Err(text_err(format!(
                "Ошибка в регулярном выражении '{}': {}",
                pat, e
            )))),
        },
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Ожидался шаблон string или RegexHandle, получено '{}'",
                other
            ),
            span,
        )),
    }
}

/// Диспетчер вызовов модуля `Regex. ...`.
pub fn call_regex(
    reg: &mut RegexRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "compile" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.compile ожидает 1 аргумент (pattern)",
                    span,
                ));
            }
            let pat = args[0].as_string(span)?;
            match Regex::new(&pat) {
                Ok(re) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.compiled.insert(id, re);
                    Ok(ok_val(Value::RegexHandle(id)))
                }
                Err(e) => Ok(text_err(format!(
                    "Ошибка компиляции Regex '{}': {}",
                    pat, e
                ))),
            }
        }
        "is_match" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.is_match ожидает 2 аргумента (regex_or_pattern, text)",
                    span,
                ));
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
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.find ожидает 2 аргумента (regex_or_pattern, text)",
                    span,
                ));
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
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.find_all ожидает 2 аргумента (regex_or_pattern, text)",
                    span,
                ));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let matches: Vec<Value> = re
                .find_iter(&text)
                .map(|m| Value::String(m.as_str().to_string()))
                .collect();
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(matches)))))
        }
        "split" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.split ожидает 2 аргумента (regex_or_pattern, text)",
                    span,
                ));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let parts: Vec<Value> = re
                .split(&text)
                .map(|s| Value::String(s.to_string()))
                .collect();
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(parts)))))
        }
        "replace_all" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.replace_all ожидает 3 аргумента (regex_or_pattern, text, replacement)",
                    span,
                ));
            }
            let re = match resolve_regex(reg, &args[0], span)? {
                Ok(r) => r,
                Err(e) => return Ok(e),
            };
            let text = args[1].as_string(span)?;
            let repl = args[2].as_string(span)?;
            Ok(ok_val(Value::String(
                re.replace_all(&text, repl.as_str()).into_owned(),
            )))
        }
        "captures" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Regex.captures ожидает 2 аргумента (regex_or_pattern, text)",
                    span,
                ));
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
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Regex.{}'", method),
            span,
        )),
    }
}
