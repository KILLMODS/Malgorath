use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;

fn bytes_to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn extract_input_bytes(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
    match val {
        Value::String(s) => Ok(s.as_bytes().to_vec()),
        Value::Bytes(b) => Ok(b.borrow().clone()),
        other => other.as_bytes_vec(span),
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn hash_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "IoError".to_string(),
        message: msg.into(),
    })))
}

/// Диспетчер вызовов модуля `Hash->>...`.
pub fn call_hash(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "sha256" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>sha256 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Sha256::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "blake3" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>blake3 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            Ok(Value::String(blake3::hash(&data).to_hex().to_string()))
        }
        "crc32" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>crc32 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            Ok(Value::U32(crc32fast::hash(&data)))
        }
        "md5" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>md5 ожидает 1 аргумент (устаревший алгоритм только для контрольных сумм)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Md5::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "sha1" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>sha1 ожидает 1 аргумент (устаревший алгоритм только для совместимости)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Sha1::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "sha256_file" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>sha256_file ожидает 1 аргумент (путь к файлу)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let mut file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(hash_err(format!(
                        "Не удалось открыть файл '{}' для расчёта SHA-256: {}",
                        path, e
                    )))
                }
            };
            let mut hasher = Sha256::new();
            let mut buf = [0u8; 65536];
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => hasher.update(&buf[..n]),
                    Err(e) => {
                        return Ok(hash_err(format!(
                            "Ошибка чтения файла '{}' при расчёте SHA-256: {}",
                            path, e
                        )))
                    }
                }
            }
            let digest = hasher.finalize();
            Ok(ok_val(Value::String(bytes_to_hex(digest.as_slice()))))
        }
        "blake3_file" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash->>blake3_file ожидает 1 аргумент (путь к файлу)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let mut file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(hash_err(format!(
                        "Не удалось открыть файл '{}' для расчёта BLAKE3: {}",
                        path, e
                    )))
                }
            };
            let mut hasher = blake3::Hasher::new();
            let mut buf = [0u8; 65536];
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        hasher.update(&buf[..n]);
                    }
                    Err(e) => {
                        return Ok(hash_err(format!(
                            "Ошибка чтения файла '{}' при расчёте BLAKE3: {}",
                            path, e
                        )))
                    }
                }
            }
            Ok(ok_val(Value::String(hasher.finalize().to_hex().to_string())))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Hash->>{}'", method),
            span,
        )),
    }
}
