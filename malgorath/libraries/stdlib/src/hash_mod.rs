use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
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

fn hmac_sha256_raw(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let h = Sha256::digest(key);
        k_block[..32].copy_from_slice(&h);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut i_pad = [0x36u8; 64];
    let mut o_pad = [0x5cu8; 64];
    for i in 0..64 {
        i_pad[i] ^= k_block[i];
        o_pad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(i_pad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_pad);
    outer.update(inner_digest);
    let final_digest = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&final_digest);
    out
}

fn hmac_sha512_raw(key: &[u8], data: &[u8]) -> [u8; 64] {
    let mut k_block = [0u8; 128];
    if key.len() > 128 {
        let h = Sha512::digest(key);
        k_block[..64].copy_from_slice(&h);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut i_pad = [0x36u8; 128];
    let mut o_pad = [0x5cu8; 128];
    for i in 0..128 {
        i_pad[i] ^= k_block[i];
        o_pad[i] ^= k_block[i];
    }
    let mut inner = Sha512::new();
    inner.update(i_pad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha512::new();
    outer.update(o_pad);
    outer.update(inner_digest);
    let final_digest = outer.finalize();
    let mut out = [0u8; 64];
    out.copy_from_slice(&final_digest);
    out
}

/// Диспетчер вызовов модуля `Hash. ...` (`Hash->>...`).
pub fn call_hash(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "sha256" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.sha256 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Sha256::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "sha384" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.sha384 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Sha384::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "sha512" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.sha512 ожидает 1 аргумент (строка или bytes)",
                    span,
                ));
            }
            let data = extract_input_bytes(&args[0], span)?;
            let digest = Sha512::digest(&data);
            Ok(Value::String(bytes_to_hex(digest.as_slice())))
        }
        "hmac_sha256" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.hmac_sha256 ожидает 2 аргумента (key, data)",
                    span,
                ));
            }
            let key = extract_input_bytes(&args[0], span)?;
            let data = extract_input_bytes(&args[1], span)?;
            Ok(Value::String(bytes_to_hex(&hmac_sha256_raw(&key, &data))))
        }
        "hmac_sha512" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.hmac_sha512 ожидает 2 аргумента (key, data)",
                    span,
                ));
            }
            let key = extract_input_bytes(&args[0], span)?;
            let data = extract_input_bytes(&args[1], span)?;
            Ok(Value::String(bytes_to_hex(&hmac_sha512_raw(&key, &data))))
        }
        "blake3" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.blake3 ожидает 1 аргумент (строка или bytes)",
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
                    "Hash.crc32 ожидает 1 аргумент (строка или bytes)",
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
                    "Hash.md5 ожидает 1 аргумент (устаревший алгоритм только для контрольных сумм)",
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
                    "Hash.sha1 ожидает 1 аргумент (устаревший алгоритм только для совместимости)",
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
                    "Hash.sha256_file ожидает 1 аргумент (путь к файлу)",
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
        "sha512_file" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.sha512_file ожидает 1 аргумент (путь к файлу)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let mut file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(hash_err(format!(
                        "Не удалось открыть файл '{}' для расчёта SHA-512: {}",
                        path, e
                    )))
                }
            };
            let mut hasher = Sha512::new();
            let mut buf = [0u8; 65536];
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => hasher.update(&buf[..n]),
                    Err(e) => {
                        return Ok(hash_err(format!(
                            "Ошибка чтения файла '{}' при расчёте SHA-512: {}",
                            path, e
                        )))
                    }
                }
            }
            let digest = hasher.finalize();
            Ok(ok_val(Value::String(bytes_to_hex(digest.as_slice()))))
        }
        "verify_file_sha256" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.verify_file_sha256 ожидает 2 аргумента (path, expected_hex)",
                    span,
                ));
            }
            let expected = args[1].as_string(span)?.trim().to_lowercase();
            match call_hash("sha256_file", vec![args[0].clone()], span)? {
                Value::ResultVal(Ok(v)) => {
                    let actual = v.as_string(span)?.to_lowercase();
                    Ok(ok_val(Value::Bool(actual == expected)))
                }
                err => Ok(err),
            }
        }
        "blake3_file" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Hash.blake3_file ожидает 1 аргумент (путь к файлу)",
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
            format!("Неизвестный метод 'Hash.{}'", method),
            span,
        )),
    }
}
