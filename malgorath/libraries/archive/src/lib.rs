use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn arch_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "ArchiveError".to_string(),
        message: msg.into(),
    })))
}

/// Проверяет относительный путь внутри архива на попытку выхода за пределы каталога назначения.
fn safe_archive_rel_path(raw: &str) -> Result<PathBuf, String> {
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err(format!(
            "Заблокирован абсолютный путь '{}' внутри архива (защита от path traversal)",
            raw
        ));
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Normal(s) => clean.push(s),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Заблокирован опасный путь '{}' (попытка выхода за пределы каталога)",
                    raw
                ));
            }
        }
    }
    Ok(clean)
}

fn add_path_to_zip<W: Write + io::Seek>(
    zw: &mut ZipWriter<W>,
    src: &Path,
    prefix: &Path,
    opts: SimpleFileOptions,
) -> Result<u64, String> {
    if src.is_file() {
        let rel = src.strip_prefix(prefix).unwrap_or(src);
        let name = rel.to_string_lossy().replace('\\', "/");
        zw.start_file(name, opts)
            .map_err(|e| format!("Ошибка записи записи ZIP: {}", e))?;
        let mut f = File::open(src).map_err(|e| format!("Не удалось открыть '{}': {}", src.display(), e))?;
        io::copy(&mut f, zw).map_err(|e| format!("Ошибка сжатия '{}': {}", src.display(), e))?;
        return Ok(1);
    }
    let mut cnt = 0u64;
    if src.is_dir() {
        for entry in fs::read_dir(src).map_err(|e| format!("Ошибка чтения папки '{}': {}", src.display(), e))? {
            let entry = entry.map_err(|e| format!("Ошибка записи каталога: {}", e))?;
            cnt += add_path_to_zip(zw, &entry.path(), prefix, opts)?;
        }
    }
    Ok(cnt)
}

/// Диспетчер вызовов модуля `Archive. ...`.
pub fn call_archive(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "zip_create" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Archive.zip_create ожидает (src_or_array, zip_path [, password])",
                    span,
                ));
            }
            let zip_path = args[1].as_string(span)?;
            let password = args.get(2).map(|v| v.as_string(span)).transpose()?.filter(|s| !s.is_empty());
            let file = match File::create(&zip_path) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось создать '{}': {}", zip_path, e))),
            };
            let mut zw = ZipWriter::new(file);
            let mut opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            if let Some(ref pwd) = password {
                opts = opts.with_aes_encryption(AesMode::Aes256, pwd);
            }
            let sources: Vec<String> = match &args[0] {
                Value::Array(arr) => arr.borrow().iter().map(|v| v.to_string()).collect(),
                other => vec![other.as_string(span)?],
            };
            let mut count = 0u64;
            for src in sources {
                let p = Path::new(&src);
                let base = p.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
                let prefix = if p.is_dir() { p } else { base };
                match add_path_to_zip(&mut zw, p, prefix, opts) {
                    Ok(n) => count += n,
                    Err(e) => return Ok(arch_err(e)),
                }
            }
            if let Err(e) = zw.finish() {
                return Ok(arch_err(format!("Ошибка финализации ZIP '{}': {}", zip_path, e)));
            }
            Ok(ok_val(Value::Int(count as i64)))
        }
        "zip_list" | "list" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Archive.list ожидает (archive_path)", span));
            }
            let path = args[0].as_string(span)?;
            let lower = path.to_lowercase();
            if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
                let f = match File::open(&path) {
                    Ok(f) => f,
                    Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", path, e))),
                };
                let dec = GzDecoder::new(f);
                let mut ar = tar::Archive::new(dec);
                let mut items = Vec::new();
                if let Ok(entries) = ar.entries() {
                    for entry in entries.flatten() {
                        if let Ok(ep) = entry.path() {
                            items.push(Value::String(ep.to_string_lossy().to_string()));
                        }
                    }
                }
                return Ok(ok_val(Value::Array(Rc::new(RefCell::new(items)))));
            } else if lower.ends_with(".tar") {
                let f = match File::open(&path) {
                    Ok(f) => f,
                    Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", path, e))),
                };
                let mut ar = tar::Archive::new(f);
                let mut items = Vec::new();
                if let Ok(entries) = ar.entries() {
                    for entry in entries.flatten() {
                        if let Ok(ep) = entry.path() {
                            items.push(Value::String(ep.to_string_lossy().to_string()));
                        }
                    }
                }
                return Ok(ok_val(Value::Array(Rc::new(RefCell::new(items)))));
            }
            let f = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось открыть ZIP '{}': {}", path, e))),
            };
            let mut ar = match ZipArchive::new(f) {
                Ok(a) => a,
                Err(e) => return Ok(arch_err(format!("Некорректный ZIP '{}': {}", path, e))),
            };
            let mut items = Vec::new();
            for i in 0..ar.len() {
                if let Ok(file) = ar.by_index(i) {
                    items.push(Value::String(file.name().to_string()));
                }
            }
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(items)))))
        }
        "zip_extract" | "extract" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Archive.extract ожидает (archive_path, dest_dir [, password])",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let dest_dir = args[1].as_string(span)?;
            let password = args.get(2).map(|v| v.as_string(span)).transpose()?.filter(|s| !s.is_empty());
            if let Err(e) = fs::create_dir_all(&dest_dir) {
                return Ok(arch_err(format!("Не удалось создать папку '{}': {}", dest_dir, e)));
            }
            let lower = path.to_lowercase();
            if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".tar") {
                let f = match File::open(&path) {
                    Ok(f) => f,
                    Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", path, e))),
                };
                let mut count = 0i64;
                if lower.ends_with(".tar") {
                    let mut ar = tar::Archive::new(f);
                    let entries = match ar.entries() {
                        Ok(e) => e,
                        Err(e) => return Ok(arch_err(format!("Ошибка чтения TAR: {}", e))),
                    };
                    for entry in entries {
                        let mut entry = match entry {
                            Ok(e) => e,
                            Err(e) => return Ok(arch_err(format!("Повреждённая запись TAR: {}", e))),
                        };
                        let raw_name = entry.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                        let rel = match safe_archive_rel_path(&raw_name) {
                            Ok(r) => r,
                            Err(e) => return Ok(arch_err(e)),
                        };
                        let out_path = Path::new(&dest_dir).join(rel);
                        if entry.header().entry_type().is_dir() {
                            let _ = fs::create_dir_all(&out_path);
                        } else if entry.header().entry_type().is_file() {
                            if let Some(p) = out_path.parent() {
                                let _ = fs::create_dir_all(p);
                            }
                            if let Err(e) = entry.unpack(&out_path) {
                                return Ok(arch_err(format!("Ошибка распаковки '{}': {}", raw_name, e)));
                            }
                            count += 1;
                        }
                    }
                } else {
                    let dec = GzDecoder::new(f);
                    let mut ar = tar::Archive::new(dec);
                    let entries = match ar.entries() {
                        Ok(e) => e,
                        Err(e) => return Ok(arch_err(format!("Ошибка чтения TAR.GZ: {}", e))),
                    };
                    for entry in entries {
                        let mut entry = match entry {
                            Ok(e) => e,
                            Err(e) => return Ok(arch_err(format!("Повреждённая запись TAR.GZ: {}", e))),
                        };
                        let raw_name = entry.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                        let rel = match safe_archive_rel_path(&raw_name) {
                            Ok(r) => r,
                            Err(e) => return Ok(arch_err(e)),
                        };
                        let out_path = Path::new(&dest_dir).join(rel);
                        if entry.header().entry_type().is_dir() {
                            let _ = fs::create_dir_all(&out_path);
                        } else if entry.header().entry_type().is_file() {
                            if let Some(p) = out_path.parent() {
                                let _ = fs::create_dir_all(p);
                            }
                            if let Err(e) = entry.unpack(&out_path) {
                                return Ok(arch_err(format!("Ошибка распаковки '{}': {}", raw_name, e)));
                            }
                            count += 1;
                        }
                    }
                }
                return Ok(ok_val(Value::Int(count)));
            }

            let f = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось открыть ZIP '{}': {}", path, e))),
            };
            let mut ar = match ZipArchive::new(f) {
                Ok(a) => a,
                Err(e) => return Ok(arch_err(format!("Некорректный ZIP '{}': {}", path, e))),
            };
            let mut count = 0i64;
            for i in 0..ar.len() {
                let mut zf = if let Some(ref pwd) = password {
                    match ar.by_index_decrypt(i, pwd.as_bytes()) {
                        Ok(f) => f,
                        Err(e) => return Ok(arch_err(format!("Неверный пароль или ошибка записи ZIP: {}", e))),
                    }
                } else {
                    match ar.by_index(i) {
                        Ok(f) => f,
                        Err(e) => return Ok(arch_err(format!("Ошибка чтения записи ZIP: {}", e))),
                    }
                };
                let rel = match safe_archive_rel_path(zf.name()) {
                    Ok(r) => r,
                    Err(e) => return Ok(arch_err(e)),
                };
                let out_path = Path::new(&dest_dir).join(rel);
                if zf.is_dir() {
                    let _ = fs::create_dir_all(&out_path);
                } else {
                    if let Some(p) = out_path.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    let mut out_f = match File::create(&out_path) {
                        Ok(f) => f,
                        Err(e) => return Ok(arch_err(format!("Не удалось создать '{}': {}", out_path.display(), e))),
                    };
                    if let Err(e) = io::copy(&mut zf, &mut out_f) {
                        return Ok(arch_err(format!("Ошибка распаковки '{}': {}", out_path.display(), e)));
                    }
                    count += 1;
                }
            }
            Ok(ok_val(Value::Int(count)))
        }
        "extract_one" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Archive.extract_one ожидает (zip_path, entry_name, dst_file)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let entry = args[1].as_string(span)?;
            let dst = args[2].as_string(span)?;
            let _ = safe_archive_rel_path(&entry).map_err(|e| Diagnostic::error(ErrorKind::ArchiveError, e, span))?;
            let f = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", path, e))),
            };
            let mut ar = match ZipArchive::new(f) {
                Ok(a) => a,
                Err(e) => return Ok(arch_err(format!("Некорректный ZIP: {}", e))),
            };
            let mut zf = match ar.by_name(&entry) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Файл '{}' не найден в архиве: {}", entry, e))),
            };
            let mut out = match File::create(&dst) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось создать '{}': {}", dst, e))),
            };
            match io::copy(&mut zf, &mut out) {
                Ok(n) => Ok(ok_val(Value::Int(n as i64))),
                Err(e) => Ok(arch_err(format!("Ошибка извлечения: {}", e))),
            }
        }
        "verify" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Archive.verify ожидает (zip_path)", span));
            }
            let path = args[0].as_string(span)?;
            let f = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", path, e))),
            };
            let mut ar = match ZipArchive::new(f) {
                Ok(a) => a,
                Err(e) => return Ok(arch_err(format!("Архив повреждён: {}", e))),
            };
            let mut ok_count = 0i64;
            for i in 0..ar.len() {
                match ar.by_index(i) {
                    Ok(mut entry) => {
                        if let Err(e) = safe_archive_rel_path(entry.name()) {
                            return Ok(arch_err(e));
                        }
                        if let Err(e) = io::copy(&mut entry, &mut io::sink()) {
                            return Ok(arch_err(format!("Повреждён элемент #{}: {}", i, e)));
                        }
                        ok_count += 1;
                    }
                    Err(e) => return Ok(arch_err(format!("Ошибка чтения элемента #{}: {}", i, e))),
                }
            }
            let mut info = BTreeMap::new();
            info.insert("valid".to_string(), Value::Bool(true));
            info.insert("entries".to_string(), Value::Int(ok_count));
            Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))))
        }
        "tar_create" | "targz_create" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Archive.{} ожидает (src_dir_or_file, out_path)", method),
                    span,
                ));
            }
            let src = args[0].as_string(span)?;
            let dst = args[1].as_string(span)?;
            let f = match File::create(&dst) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось создать '{}': {}", dst, e))),
            };
            let src_p = Path::new(&src);
            let name = src_p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "data".to_string());
            if method == "tar_create" {
                let mut tb = tar::Builder::new(f);
                let res = if src_p.is_dir() { tb.append_dir_all(".", src_p) } else { tb.append_path_with_name(src_p, &name) };
                if let Err(e) = res.and_then(|_| tb.finish()) {
                    return Ok(arch_err(format!("Ошибка создания TAR: {}", e)));
                }
            } else {
                let enc = GzEncoder::new(f, Compression::default());
                let mut tb = tar::Builder::new(enc);
                let res = if src_p.is_dir() { tb.append_dir_all(".", src_p) } else { tb.append_path_with_name(src_p, &name) };
                if let Err(e) = res.and_then(|_| tb.finish()) {
                    return Ok(arch_err(format!("Ошибка создания TAR.GZ: {}", e)));
                }
            }
            Ok(ok_val(Value::Void))
        }
        "gz_compress" | "gz_decompress" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Archive.{} ожидает (src_path, dst_path)", method),
                    span,
                ));
            }
            let src = args[0].as_string(span)?;
            let dst = args[1].as_string(span)?;
            let mut in_f = match File::open(&src) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось открыть '{}': {}", src, e))),
            };
            let out_f = match File::create(&dst) {
                Ok(f) => f,
                Err(e) => return Ok(arch_err(format!("Не удалось создать '{}': {}", dst, e))),
            };
            if method == "gz_compress" {
                let mut enc = GzEncoder::new(out_f, Compression::default());
                if let Err(e) = io::copy(&mut in_f, &mut enc).and_then(|_| enc.finish().map(|_| ())) {
                    return Ok(arch_err(format!("Ошибка GZ-сжатия: {}", e)));
                }
            } else {
                let mut dec = GzDecoder::new(in_f);
                let mut out_w = out_f;
                if let Err(e) = io::copy(&mut dec, &mut out_w) {
                    return Ok(arch_err(format!("Ошибка GZ-распаковки: {}", e)));
                }
            }
            Ok(ok_val(Value::Void))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Archive.{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_archive_blocks_path_traversal() {
        assert!(safe_archive_rel_path("../../etc/passwd").is_err());
        assert!(safe_archive_rel_path("/etc/shadow").is_err());
        assert!(safe_archive_rel_path("dir/file.txt").is_ok());
    }
}
