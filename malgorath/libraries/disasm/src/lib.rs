use iced_x86::{Decoder, DecoderOptions, FlowControl, Formatter, Instruction, IntelFormatter};
use malgorath_format::parse_pe_bytes;
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use memmap2::Mmap;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::rc::Rc;

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn dis_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "DisasmError".to_string(),
        message: msg.into(),
    })))
}

fn decode_hex_or_bytes(val: &Value, span: Span) -> MlgResult<Result<Vec<u8>, Value>> {
    match val {
        Value::String(hex_str) => {
            let cleaned: String = hex_str.chars().filter(|c| !c.is_whitespace()).collect();
            if cleaned.len() % 2 != 0 {
                return Ok(Err(dis_err("Нечётная длина hex-строки для дизассемблирования")));
            }
            let mut out = Vec::with_capacity(cleaned.len() / 2);
            let bytes = cleaned.as_bytes();
            for i in (0..bytes.len()).step_by(2) {
                let s = std::str::from_utf8(&bytes[i..i + 2]).unwrap_or("00");
                match u8::from_str_radix(s, 16) {
                    Ok(v) => out.push(v),
                    Err(_) => {
                        return Ok(Err(dis_err(format!("Некорректный hex-байт '{}'", s))));
                    }
                }
            }
            Ok(Ok(out))
        }
        other => Ok(Ok(other.as_bytes_vec(span)?)),
    }
}

fn decode_instructions(bytes: &[u8], bitness: u32, base_ip: u64, limit: usize) -> Vec<Value> {
    let mut decoder = Decoder::with_ip(bitness, bytes, base_ip, DecoderOptions::NONE);
    let mut formatter = IntelFormatter::new();
    let mut insn = Instruction::default();
    let mut out = Vec::new();

    while decoder.can_decode() && out.len() < limit {
        decoder.decode_out(&mut insn);
        let mut mnemonic_text = String::new();
        formatter.format(&insn, &mut mnemonic_text);
        let mut m = BTreeMap::new();
        m.insert("address".to_string(), Value::String(format!("0x{:X}", insn.ip())));
        m.insert("ip".to_string(), Value::U64(insn.ip()));
        m.insert("length".to_string(), Value::Int(insn.len() as i64));
        m.insert("text".to_string(), Value::String(mnemonic_text));
        let kind = match insn.flow_control() {
            FlowControl::Call | FlowControl::IndirectCall => "call",
            FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch => "jump",
            FlowControl::Return => "ret",
            _ => "normal",
        };
        m.insert("kind".to_string(), Value::String(kind.to_string()));
        if insn.is_call_near() || insn.is_jmp_near() || insn.is_jcc_short_or_near() {
            m.insert("target".to_string(), Value::U64(insn.near_branch_target()));
        }
        out.push(Value::Map(Rc::new(RefCell::new(m))));
    }
    out
}

fn extract_ascii_strings(bytes: &[u8], min_len: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_run = false;
    for (idx, &b) in bytes.iter().enumerate() {
        let printable = (0x20..=0x7E).contains(&b);
        if printable && !in_run {
            start = idx;
            in_run = true;
        } else if !printable && in_run {
            if idx - start >= min_len {
                let s = String::from_utf8_lossy(&bytes[start..idx]).to_string();
                let mut m = BTreeMap::new();
                m.insert("offset".to_string(), Value::Int(start as i64));
                m.insert("text".to_string(), Value::String(s));
                out.push(Value::Map(Rc::new(RefCell::new(m))));
            }
            in_run = false;
        }
    }
    if in_run && bytes.len() - start >= min_len {
        let s = String::from_utf8_lossy(&bytes[start..]).to_string();
        let mut m = BTreeMap::new();
        m.insert("offset".to_string(), Value::Int(start as i64));
        m.insert("text".to_string(), Value::String(s));
        out.push(Value::Map(Rc::new(RefCell::new(m))));
    }
    out
}

/// Диспетчер вызовов дизассемблера `Disasm->>...`.
pub fn call_disasm(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "decode" => {
            if args.len() < 2 || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Disasm->>decode ожидает 2..4 аргумента (bytes_or_hex, bits: 32|64 [, base_addr [, limit]])",
                    span,
                ));
            }
            let bytes = match decode_hex_or_bytes(&args[0], span)? {
                Ok(b) => b,
                Err(e) => return Ok(e),
            };
            let bits = args[1].as_i64(span)?;
            if bits != 32 && bits != 64 {
                return Ok(dis_err("Разрядность дизассемблера должна быть 32 или 64"));
            }
            let base_ip = if args.len() >= 3 {
                args[2].as_u64(span)?
            } else {
                0x1000
            };
            let limit = if args.len() >= 4 {
                args[3].as_i64(span)?.clamp(1, 100_000) as usize
            } else {
                1024
            };
            let decoded = decode_instructions(&bytes, bits as u32, base_ip, limit);
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(decoded)))))
        }
        "find_calls" | "find_jumps" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Disasm->>{} ожидает 2 или 3 аргумента (bytes, bits [, base_addr])", method),
                    span,
                ));
            }
            let bytes = match decode_hex_or_bytes(&args[0], span)? {
                Ok(b) => b,
                Err(e) => return Ok(e),
            };
            let bits = args[1].as_i64(span)?;
            if bits != 32 && bits != 64 {
                return Ok(dis_err("Разрядность должна быть 32 или 64"));
            }
            let base_ip = if args.len() == 3 {
                args[2].as_u64(span)?
            } else {
                0x1000
            };
            let want_kind = if method == "find_calls" { "call" } else { "jump" };
            let items = decode_instructions(&bytes, bits as u32, base_ip, 50_000)
                .into_iter()
                .filter(|v| {
                    if let Value::Map(m) = v {
                        matches!(m.borrow().get("kind"), Some(Value::String(k)) if k == want_kind)
                    } else {
                        false
                    }
                })
                .collect();
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(items)))))
        }
        "find_strings" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Disasm->>find_strings ожидает 1 или 2 аргумента (bytes_or_path [, min_len])",
                    span,
                ));
            }
            let min_len = if args.len() == 2 {
                args[1].as_i64(span)?.clamp(2, 256) as usize
            } else {
                4
            };
            let bytes = match &args[0] {
                Value::String(path) => match std::fs::read(path) {
                    Ok(b) => b,
                    Err(e) => return Ok(dis_err(format!("Не удалось прочитать файл '{}': {}", path, e))),
                },
                other => other.as_bytes_vec(span)?,
            };
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(
                extract_ascii_strings(&bytes, min_len),
            )))))
        }
        "decode_pe_section" => {
            if args.is_empty() || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Disasm->>decode_pe_section ожидает 1..3 аргумента (pe_path [, section_name [, limit]])",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let sec_name = if args.len() >= 2 {
                args[1].as_string(span)?
            } else {
                ".text".to_string()
            };
            let limit = if args.len() == 3 {
                args[2].as_i64(span)?.clamp(1, 50_000) as usize
            } else {
                512
            };
            let file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(dis_err(format!("Не удалось открыть PE '{}': {}", path, e))),
            };
            let mmap = unsafe {
                match Mmap::map(&file) {
                    Ok(m) => m,
                    Err(e) => return Ok(dis_err(format!("Ошибка отображения '{}': {}", path, e))),
                }
            };
            let pe_info = match parse_pe_bytes(&mmap) {
                Ok(v) => v,
                Err(e) => return Ok(e),
            };
            let Value::Map(pe_map) = pe_info else {
                return Ok(dis_err("Некорректная структура PE"));
            };
            let pe_b = pe_map.borrow();
            let bits = pe_b.get("bitness").and_then(|v| v.as_i64(span).ok()).unwrap_or(64) as u32;
            let image_base = pe_b.get("image_base").and_then(|v| v.as_u64(span).ok()).unwrap_or(0);
            let Some(Value::Array(secs)) = pe_b.get("sections") else {
                return Ok(dis_err("В PE отсутствуют секции"));
            };
            let secs_b = secs.borrow();
            for s in secs_b.iter() {
                if let Value::Map(sm) = s {
                    let sb = sm.borrow();
                    let name = sb.get("name").map(|v| v.to_string()).unwrap_or_default();
                    if name == sec_name {
                        let raw_off = sb.get("raw_offset").and_then(|v| v.as_i64(span).ok()).unwrap_or(0) as usize;
                        let raw_sz = sb.get("raw_size").and_then(|v| v.as_i64(span).ok()).unwrap_or(0) as usize;
                        let va = sb.get("virtual_address").and_then(|v| v.as_i64(span).ok()).unwrap_or(0) as u64;
                        let end = raw_off.saturating_add(raw_sz).min(mmap.len());
                        if raw_off >= end {
                            return Ok(dis_err(format!("Секция '{}' пуста или выходит за пределы файла", sec_name)));
                        }
                        let decoded = decode_instructions(&mmap[raw_off..end], bits, image_base.wrapping_add(va), limit);
                        return Ok(ok_val(Value::Array(Rc::new(RefCell::new(decoded)))));
                    }
                }
            }
            Ok(dis_err(format!("Секция '{}' не найдена в PE '{}'", sec_name, path)))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Disasm->>{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_x64_basic() {
        // 55 48 89 E5 C3 -> push rbp; mov rbp, rsp; ret
        let insns = decode_instructions(&[0x55, 0x48, 0x89, 0xE5, 0xC3], 64, 0x1000, 10);
        assert_eq!(insns.len(), 3);
    }
}
