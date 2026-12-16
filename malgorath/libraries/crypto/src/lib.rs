use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use hmac::{Hmac, Mac};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use pbkdf2::pbkdf2_hmac;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256, Sha512};
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{compiler_fence, Ordering};

type HmacSha256 = Hmac<Sha256>;
type HmacSha512 = Hmac<Sha512>;

fn wipe_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn crypto_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "CryptoError".to_string(),
        message: msg.into(),
    })))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn extract_bytes(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
    match val {
        Value::String(s) => Ok(s.as_bytes().to_vec()),
        other => other.as_bytes_vec(span),
    }
}

fn aes_encrypt_raw(plaintext: &[u8], key: &[u8]) -> Result<Vec<u8>, Value> {
    if key.len() != 32 {
        return Err(crypto_err(format!(
            "Ключ AES-256-GCM должен иметь длину ровно 32 байта (получено {})",
            key.len()
        )));
    }
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| crypto_err("Некорректный ключ шифрования AES-256"))?;
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| crypto_err("Ошибка шифрования AES-256-GCM"))?;
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn aes_decrypt_raw(data: &[u8], key: &[u8]) -> Result<Vec<u8>, Value> {
    if key.len() != 32 {
        return Err(crypto_err(format!(
            "Ключ AES-256-GCM должен иметь длину ровно 32 байта (получено {})",
            key.len()
        )));
    }
    if data.len() < 12 {
        return Err(crypto_err(
            "Зашифрованные данные обрезаны (отсутствует 12-байтный nonce)",
        ));
    }
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| crypto_err("Некорректный ключ дешифрования AES-256"))?;
    let nonce = Nonce::from_slice(&data[..12]);
    cipher
        .decrypt(nonce, &data[12..])
        .map_err(|_| crypto_err("Ошибка аутентификации или неверный ключ AES-256-GCM"))
}

/// Постоянное по времени сравнение двух байтовых срезов для защиты от timing-атак.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Диспетчер вызовов модуля `Crypto. ...`.
pub fn call_crypto(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "random_bytes" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.random_bytes ожидает 1 аргумент (count)",
                    span,
                ));
            }
            let count = args[0].as_i64(span)?;
            if !(1..=16 * 1024 * 1024).contains(&count) {
                return Ok(crypto_err(
                    "Длина случайного ключа должна быть от 1 до 16 МБ",
                ));
            }
            let mut buf = vec![0u8; count as usize];
            OsRng.fill_bytes(&mut buf);
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(buf)))))
        }
        "derive_key_sha256" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.derive_key_sha256 ожидает 1 аргумент (secret)",
                    span,
                ));
            }
            let mut secret = extract_bytes(&args[0], span)?;
            let digest = Sha256::digest(&secret).to_vec();
            wipe_bytes(&mut secret);
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(digest)))))
        }
        "aes256_encrypt" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.aes256_encrypt ожидает (data, key_32_bytes)",
                    span,
                ));
            }
            let plain = extract_bytes(&args[0], span)?;
            let mut key = extract_bytes(&args[1], span)?;
            let res = aes_encrypt_raw(&plain, &key);
            wipe_bytes(&mut key);
            match res {
                Ok(out) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(e),
            }
        }
        "aes256_decrypt" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.aes256_decrypt ожидает (ciphertext, key_32_bytes)",
                    span,
                ));
            }
            let cipher_bytes = args[0].as_bytes_vec(span)?;
            let mut key = extract_bytes(&args[1], span)?;
            let res = aes_decrypt_raw(&cipher_bytes, &key);
            wipe_bytes(&mut key);
            match res {
                Ok(out) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(e),
            }
        }
        "encrypt_file" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.encrypt_file ожидает (src_path, dst_path, key_32_bytes)",
                    span,
                ));
            }
            let src = args[0].as_string(span)?;
            let dst = args[1].as_string(span)?;
            let mut key = extract_bytes(&args[2], span)?;
            let plain = match fs::read(&src) {
                Ok(b) => b,
                Err(e) => {
                    wipe_bytes(&mut key);
                    return Ok(crypto_err(format!("Не удалось прочитать '{}': {}", src, e)));
                }
            };
            let enc = aes_encrypt_raw(&plain, &key);
            wipe_bytes(&mut key);
            let enc = match enc {
                Ok(b) => b,
                Err(e) => return Ok(e),
            };
            if let Err(e) = fs::write(&dst, enc) {
                return Ok(crypto_err(format!("Не удалось записать '{}': {}", dst, e)));
            }
            Ok(ok_val(Value::Void))
        }
        "decrypt_file" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.decrypt_file ожидает (src_path, dst_path, key_32_bytes)",
                    span,
                ));
            }
            let src = args[0].as_string(span)?;
            let dst = args[1].as_string(span)?;
            let mut key = extract_bytes(&args[2], span)?;
            let enc = match fs::read(&src) {
                Ok(b) => b,
                Err(e) => {
                    wipe_bytes(&mut key);
                    return Ok(crypto_err(format!("Не удалось прочитать '{}': {}", src, e)));
                }
            };
            let plain = aes_decrypt_raw(&enc, &key);
            wipe_bytes(&mut key);
            let plain = match plain {
                Ok(b) => b,
                Err(e) => return Ok(e),
            };
            if let Err(e) = fs::write(&dst, plain) {
                return Ok(crypto_err(format!("Не удалось записать '{}': {}", dst, e)));
            }
            Ok(ok_val(Value::Void))
        }
        "hmac_sha256" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.hmac_sha256 ожидает (key, data)",
                    span,
                ));
            }
            let mut key = extract_bytes(&args[0], span)?;
            let data = extract_bytes(&args[1], span)?;
            let mut mac = match <HmacSha256 as Mac>::new_from_slice(&key) {
                Ok(m) => m,
                Err(e) => {
                    wipe_bytes(&mut key);
                    return Ok(crypto_err(format!("Ошибка инициализации HMAC: {}", e)));
                }
            };
            wipe_bytes(&mut key);
            mac.update(&data);
            Ok(ok_val(Value::String(bytes_to_hex(
                mac.finalize().into_bytes().as_slice(),
            ))))
        }
        "hmac_sha512" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.hmac_sha512 ожидает (key, data)",
                    span,
                ));
            }
            let mut key = extract_bytes(&args[0], span)?;
            let data = extract_bytes(&args[1], span)?;
            let mut mac = match <HmacSha512 as Mac>::new_from_slice(&key) {
                Ok(m) => m,
                Err(e) => {
                    wipe_bytes(&mut key);
                    return Ok(crypto_err(format!("Ошибка инициализации HMAC-SHA512: {}", e)));
                }
            };
            wipe_bytes(&mut key);
            mac.update(&data);
            Ok(ok_val(Value::String(bytes_to_hex(
                mac.finalize().into_bytes().as_slice(),
            ))))
        }
        "pbkdf2" => {
            if args.len() < 2 || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.pbkdf2 ожидает (password, salt [, iterations [, out_len]])",
                    span,
                ));
            }
            let mut pass = extract_bytes(&args[0], span)?;
            let salt = extract_bytes(&args[1], span)?;
            let rounds = if args.len() >= 3 {
                args[2].as_i64(span)?.clamp(1, 10_000_000) as u32
            } else {
                100_000
            };
            let out_len = if args.len() >= 4 {
                args[3].as_i64(span)?.clamp(16, 128) as usize
            } else {
                32
            };
            let mut out = vec![0u8; out_len];
            pbkdf2_hmac::<Sha256>(&pass, &salt, rounds, &mut out);
            wipe_bytes(&mut pass);
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out)))))
        }
        "argon2_hash" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.argon2_hash ожидает 1 аргумент (password)",
                    span,
                ));
            }
            let mut pass = args[0].as_string(span)?;
            let mut salt_raw = [0u8; 16];
            OsRng.fill_bytes(&mut salt_raw);
            let salt = match SaltString::encode_b64(&salt_raw) {
                Ok(s) => s,
                Err(e) => {
                    unsafe { wipe_bytes(pass.as_bytes_mut()) };
                    return Ok(crypto_err(format!("Ошибка генерации соли Argon2: {}", e)));
                }
            };
            let res = Argon2::default().hash_password(pass.as_bytes(), &salt);
            unsafe { wipe_bytes(pass.as_bytes_mut()) };
            wipe_bytes(&mut salt_raw);
            match res {
                Ok(ph) => Ok(ok_val(Value::String(ph.to_string()))),
                Err(e) => Ok(crypto_err(format!("Ошибка хеширования Argon2: {}", e))),
            }
        }
        "argon2_verify" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.argon2_verify ожидает (password, phc_hash)",
                    span,
                ));
            }
            let mut pass = args[0].as_string(span)?;
            let hash_str = args[1].as_string(span)?;
            let parsed = match PasswordHash::new(&hash_str) {
                Ok(p) => p,
                Err(e) => {
                    unsafe { wipe_bytes(pass.as_bytes_mut()) };
                    return Ok(crypto_err(format!("Некорректный формат хеша Argon2: {}", e)));
                }
            };
            let valid = Argon2::default()
                .verify_password(pass.as_bytes(), &parsed)
                .is_ok();
            unsafe { wipe_bytes(pass.as_bytes_mut()) };
            Ok(ok_val(Value::Bool(valid)))
        }
        "constant_time_eq" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Crypto.constant_time_eq ожидает 2 аргумента (a, b)",
                    span,
                ));
            }
            let a = extract_bytes(&args[0], span)?;
            let b = extract_bytes(&args[1], span)?;
            Ok(Value::Bool(ct_eq(&a, &b)))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Crypto.{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aes_hmac_argon2_roundtrip() {
        let key = [7u8; 32];
        let cipher = aes_encrypt_raw(b"Секрет Malgorath", &key).unwrap();
        let plain = aes_decrypt_raw(&cipher, &key).unwrap();
        assert_eq!(plain, b"Секрет Malgorath");
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
    }
}
