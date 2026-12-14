use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::rc::Rc;

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn diff_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "DiffError".to_string(),
        message: msg.into(),
    })))
}

fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write;
    let d = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for &b in d.as_slice() {
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BinaryHunk {
    offset: usize,
    old_bytes: Vec<u8>,
    new_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MlgPatchFile {
    format_version: String,
    source_sha256: String,
    target_sha256: String,
    target_size: usize,
    hunks: Vec<BinaryHunk>,
}

fn lcs_text_diff(old_text: &str, new_text: &str) -> Vec<Value> {
    let a: Vec<&str> = old_text.lines().collect();
    let b: Vec<&str> = new_text.lines().collect();
    let n = a.len();
    let m = b.len();

    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut ops = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a[i] == b[j] {
            let mut row = BTreeMap::new();
            row.insert("op".to_string(), Value::String("=".to_string()));
            row.insert("old_line".to_string(), Value::Int((i + 1) as i64));
            row.insert("new_line".to_string(), Value::Int((j + 1) as i64));
            row.insert("text".to_string(), Value::String(a[i].to_string()));
            ops.push(Value::Map(Rc::new(RefCell::new(row))));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            let mut row = BTreeMap::new();
            row.insert("op".to_string(), Value::String("-".to_string()));
            row.insert("old_line".to_string(), Value::Int((i + 1) as i64));
            row.insert("new_line".to_string(), Value::Int(0));
            row.insert("text".to_string(), Value::String(a[i].to_string()));
            ops.push(Value::Map(Rc::new(RefCell::new(row))));
            i += 1;
        } else {
            let mut row = BTreeMap::new();
            row.insert("op".to_string(), Value::String("+".to_string()));
            row.insert("old_line".to_string(), Value::Int(0));
            row.insert("new_line".to_string(), Value::Int((j + 1) as i64));
            row.insert("text".to_string(), Value::String(b[j].to_string()));
            ops.push(Value::Map(Rc::new(RefCell::new(row))));
            j += 1;
        }
    }
    while i < n {
        let mut row = BTreeMap::new();
        row.insert("op".to_string(), Value::String("-".to_string()));
        row.insert("old_line".to_string(), Value::Int((i + 1) as i64));
        row.insert("new_line".to_string(), Value::Int(0));
        row.insert("text".to_string(), Value::String(a[i].to_string()));
        ops.push(Value::Map(Rc::new(RefCell::new(row))));
        i += 1;
    }
    while j < m {
        let mut row = BTreeMap::new();
        row.insert("op".to_string(), Value::String("+".to_string()));
        row.insert("old_line".to_string(), Value::Int(0));
        row.insert("new_line".to_string(), Value::Int((j + 1) as i64));
        row.insert("text".to_string(), Value::String(b[j].to_string()));
        ops.push(Value::Map(Rc::new(RefCell::new(row))));
        j += 1;
    }
    ops
}

fn compute_byte_diffs(a: &[u8], b: &[u8]) -> Vec<Value> {
    let min_len = a.len().min(b.len());
    let mut out = Vec::new();
    for i in 0..min_len {
        if a[i] != b[i] {
            let mut m = BTreeMap::new();
            m.insert("offset".to_string(), Value::Int(i as i64));
            m.insert("old".to_string(), Value::U8(a[i]));
            m.insert("new".to_string(), Value::U8(b[i]));
            out.push(Value::Map(Rc::new(RefCell::new(m))));
        }
    }
    for i in min_len..a.len() {
        let mut m = BTreeMap::new();
        m.insert("offset".to_string(), Value::Int(i as i64));
        m.insert("old".to_string(), Value::U8(a[i]));
        m.insert("new".to_string(), Value::Int(-1));
        out.push(Value::Map(Rc::new(RefCell::new(m))));
    }
    for i in min_len..b.len() {
        let mut m = BTreeMap::new();
        m.insert("offset".to_string(), Value::Int(i as i64));
        m.insert("old".to_string(), Value::Int(-1));
        m.insert("new".to_string(), Value::U8(b[i]));
        out.push(Value::Map(Rc::new(RefCell::new(m))));
    }
    out
}

/// Диспетчер вызовов модуля `Diff->>...`.
pub fn call_diff(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "text" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Diff->>text ожидает 2 строковых аргумента (old, new)",
                    span,
                ));
            }
            let old_s = args[0].as_string(span)?;
            let new_s = args[1].as_string(span)?;
            Ok(Value::Array(Rc::new(RefCell::new(lcs_text_diff(&old_s, &new_s)))))
        }
        "files" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Diff->>files ожидает 2 аргумента (path_a, path_b)",
                    span,
                ));
            }
            let pa = args[0].as_string(span)?;
            let pb = args[1].as_string(span)?;
            let ta = match fs::read_to_string(&pa) {
                Ok(s) => s,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать '{}': {}", pa, e))),
            };
            let tb = match fs::read_to_string(&pb) {
                Ok(s) => s,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать '{}': {}", pb, e))),
            };
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(lcs_text_diff(&ta, &tb))))))
        }
        "bytes" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Diff->>bytes ожидает 2 аргумента (bytes_a, bytes_b)",
                    span,
                ));
            }
            let ba = args[0].as_bytes_vec(span)?;
            let bb = args[1].as_bytes_vec(span)?;
            Ok(Value::Array(Rc::new(RefCell::new(compute_byte_diffs(&ba, &bb)))))
        }
        "format_console" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Diff->>format_console ожидает 1 или 2 аргумента (diff_array [, color: bool])",
                    span,
                ));
            }
            let use_color = if args.len() == 2 { args[1].as_bool(span)? } else { true };
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент Diff->>format_console должен быть массивом изменений",
                    span,
                ));
            };
            let mut out = String::new();
            for item in arr.borrow().iter() {
                if let Value::Map(m) = item {
                    let mb = m.borrow();
                    let op = mb.get("op").map(|v| v.to_string()).unwrap_or_default();
                    let text = mb.get("text").map(|v| v.to_string()).unwrap_or_default();
                    if use_color {
                        match op.as_str() {
                            "-" => out.push_str(&format!("\x1b[31m- {}\x1b[0m\n", text)),
                            "+" => out.push_str(&format!("\x1b[32m+ {}\x1b[0m\n", text)),
                            _ => out.push_str(&format!("  {}\n", text)),
                        }
                    } else {
                        out.push_str(&format!("{} {}\n", op, text));
                    }
                }
            }
            Ok(Value::String(out))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Diff->>{}'", method),
            span,
        )),
    }
}

/// Диспетчер вызовов модуля `Patch->>...` (формат `.mlgpatch`).
pub fn call_patch(
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if matches!(method, "apply" | "revert") && clearance < ClearanceLevel::User {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            "Недостаточный уровень допуска для применения патча",
            span,
        ));
    }

    match method {
        "create" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Patch->>create ожидает 3 аргумента (old_file, new_file, patch_out)",
                    span,
                ));
            }
            let old_p = args[0].as_string(span)?;
            let new_p = args[1].as_string(span)?;
            let patch_p = args[2].as_string(span)?;

            let old_bytes = match fs::read(&old_p) {
                Ok(b) => b,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать исходный '{}': {}", old_p, e))),
            };
            let new_bytes = match fs::read(&new_p) {
                Ok(b) => b,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать целевой '{}': {}", new_p, e))),
            };

            let mut hunks = Vec::new();
            let max_len = old_bytes.len().max(new_bytes.len());
            let mut i = 0usize;
            while i < max_len {
                let ob = old_bytes.get(i).copied();
                let nb = new_bytes.get(i).copied();
                if ob != nb {
                    let start = i;
                    let mut old_chunk = Vec::new();
                    let mut new_chunk = Vec::new();
                    while i < max_len && old_bytes.get(i).copied() != new_bytes.get(i).copied() {
                        if let Some(&b) = old_bytes.get(i) {
                            old_chunk.push(b);
                        }
                        if let Some(&b) = new_bytes.get(i) {
                            new_chunk.push(b);
                        }
                        i += 1;
                    }
                    hunks.push(BinaryHunk {
                        offset: start,
                        old_bytes: old_chunk,
                        new_bytes: new_chunk,
                    });
                } else {
                    i += 1;
                }
            }

            let patch = MlgPatchFile {
                format_version: "1.0".to_string(),
                source_sha256: sha256_hex(&old_bytes),
                target_sha256: sha256_hex(&new_bytes),
                target_size: new_bytes.len(),
                hunks,
            };
            let json = match serde_json::to_string_pretty(&patch) {
                Ok(s) => s,
                Err(e) => return Ok(diff_err(format!("Ошибка сериализации патча: {}", e))),
            };
            if let Err(e) = fs::write(&patch_p, json) {
                return Ok(diff_err(format!("Не удалось записать патч '{}': {}", patch_p, e)));
            }
            Ok(ok_val(Value::Int(patch.hunks.len() as i64)))
        }
        "apply" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Patch->>apply ожидает 2 аргумента (target_file, patch_file)",
                    span,
                ));
            }
            let target_p = args[0].as_string(span)?;
            let patch_p = args[1].as_string(span)?;

            let patch_raw = match fs::read_to_string(&patch_p) {
                Ok(s) => s,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать патч '{}': {}", patch_p, e))),
            };
            let patch: MlgPatchFile = match serde_json::from_str(&patch_raw) {
                Ok(p) => p,
                Err(e) => return Ok(diff_err(format!("Повреждённый файл патча '{}': {}", patch_p, e))),
            };
            let mut data = match fs::read(&target_p) {
                Ok(d) => d,
                Err(e) => return Ok(diff_err(format!("Не удалось прочитать целевой файл '{}': {}", target_p, e))),
            };

            let actual_sha = sha256_hex(&data);
            if actual_sha != patch.source_sha256 {
                return Ok(diff_err(format!(
                    "Хеш файла '{}' не совпадает с патчем (ожидался {}, получен {})",
                    target_p, patch.source_sha256, actual_sha
                )));
            }

            let bak_path = format!("{}.bak", target_p);
            if let Err(e) = fs::write(&bak_path, &data) {
                return Ok(diff_err(format!("Не удалось создать резервную копию '{}': {}", bak_path, e)));
            }

            if data.len() < patch.target_size {
                data.resize(patch.target_size, 0);
            }
            for hunk in &patch.hunks {
                if hunk.offset + hunk.new_bytes.len() > data.len() {
                    data.resize(hunk.offset + hunk.new_bytes.len(), 0);
                }
                for (k, &b) in hunk.new_bytes.iter().enumerate() {
                    data[hunk.offset + k] = b;
                }
            }
            data.truncate(patch.target_size);

            let new_sha = sha256_hex(&data);
            if new_sha != patch.target_sha256 {
                return Ok(diff_err("Контрольная сумма после применения патча не сошлась; оригинал сохранён в .bak"));
            }
            if let Err(e) = fs::write(&target_p, &data) {
                return Ok(diff_err(format!("Не удалось записать обновлённый файл '{}': {}", target_p, e)));
            }
            Ok(ok_val(Value::String(bak_path)))
        }
        "revert" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Patch->>revert ожидает 1 аргумент (target_file)",
                    span,
                ));
            }
            let target_p = args[0].as_string(span)?;
            let bak_path = format!("{}.bak", target_p);
            let backup = match fs::read(&bak_path) {
                Ok(b) => b,
                Err(e) => {
                    return Ok(diff_err(format!(
                        "Резервная копия '{}' не найдена или недоступна: {}",
                        bak_path, e
                    )))
                }
            };
            if let Err(e) = fs::write(&target_p, &backup) {
                return Ok(diff_err(format!("Не удалось восстановить '{}': {}", target_p, e)));
            }
            Ok(ok_val(Value::Void))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Patch->>{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_patch_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mlg_patch_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let old_p = dir.join("old.bin");
        let new_p = dir.join("new.bin");
        let patch_p = dir.join("update.mlgpatch");
        fs::write(&old_p, b"HELLO_WORLD_V1").unwrap();
        fs::write(&new_p, b"HELLO_MWRATH_V3").unwrap();

        let res = call_patch(
            "create",
            vec![
                Value::String(old_p.to_string_lossy().to_string()),
                Value::String(new_p.to_string_lossy().to_string()),
                Value::String(patch_p.to_string_lossy().to_string()),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(res, Value::ResultVal(Ok(_))));

        let applied = call_patch(
            "apply",
            vec![
                Value::String(old_p.to_string_lossy().to_string()),
                Value::String(patch_p.to_string_lossy().to_string()),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(applied, Value::ResultVal(Ok(_))));
        assert_eq!(fs::read(&old_p).unwrap(), b"HELLO_MWRATH_V3");

        let reverted = call_patch(
            "revert",
            vec![Value::String(old_p.to_string_lossy().to_string())],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(reverted, Value::ResultVal(Ok(_))));
        assert_eq!(fs::read(&old_p).unwrap(), b"HELLO_WORLD_V1");

        let _ = fs::remove_dir_all(&dir);
    }
}
