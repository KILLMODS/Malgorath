use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::Compression;
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::rc::Rc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn comp_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "IoError".to_string(),
        message: msg.into(),
    })))
}

fn extract_bytes(val: &Value, span: Span) -> MlgResult<Vec<u8>> {
    match val {
        Value::String(s) => Ok(s.as_bytes().to_vec()),
        other => other.as_bytes_vec(span),
    }
}

/// Диспетчер вызовов модуля `Compress->>...`.
pub fn call_compress(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "gzip_compress" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>gzip_compress ожидает 1 аргумент (bytes или string)",
                    span,
                ));
            }
            let input = extract_bytes(&args[0], span)?;
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            if let Err(e) = encoder.write_all(&input) {
                return Ok(comp_err(format!("Ошибка сжатия gzip: {}", e)));
            }
            match encoder.finish() {
                Ok(out) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(comp_err(format!("Ошибка завершения gzip: {}", e))),
            }
        }
        "gzip_decompress" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>gzip_decompress ожидает 1 аргумент (bytes)",
                    span,
                ));
            }
            let input = args[0].as_bytes_vec(span)?;
            let mut decoder = GzDecoder::new(input.as_slice());
            let mut out = Vec::new();
            match decoder.read_to_end(&mut out) {
                Ok(_) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(comp_err(format!("Ошибка распаковки gzip: {}", e))),
            }
        }
        "zlib_compress" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>zlib_compress ожидает 1 аргумент (bytes или string)",
                    span,
                ));
            }
            let input = extract_bytes(&args[0], span)?;
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            if let Err(e) = encoder.write_all(&input) {
                return Ok(comp_err(format!("Ошибка сжатия zlib: {}", e)));
            }
            match encoder.finish() {
                Ok(out) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(comp_err(format!("Ошибка завершения zlib: {}", e))),
            }
        }
        "zlib_decompress" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>zlib_decompress ожидает 1 аргумент (bytes)",
                    span,
                ));
            }
            let input = args[0].as_bytes_vec(span)?;
            let mut decoder = ZlibDecoder::new(input.as_slice());
            let mut out = Vec::new();
            match decoder.read_to_end(&mut out) {
                Ok(_) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out))))),
                Err(e) => Ok(comp_err(format!("Ошибка распаковки zlib: {}", e))),
            }
        }
        "zip_create" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>zip_create ожидает 2 аргумента (zip_path, files: array<string> или map<string, bytes>)",
                    span,
                ));
            }
            let zip_path = args[0].as_string(span)?;
            let file = match File::create(&zip_path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(comp_err(format!(
                        "Не удалось создать архив '{}': {}",
                        zip_path, e
                    )))
                }
            };
            let mut writer = ZipWriter::new(file);
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

            match &args[1] {
                Value::Array(arr) => {
                    let paths = arr.borrow();
                    for item in paths.iter() {
                        let src_path = item.as_string(span)?;
                        let entry_name = Path::new(&src_path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| src_path.clone());
                        let content = match fs::read(&src_path) {
                            Ok(c) => c,
                            Err(e) => {
                                return Ok(comp_err(format!(
                                    "Не удалось прочитать файл '{}' для архива: {}",
                                    src_path, e
                                )))
                            }
                        };
                        if let Err(e) = writer.start_file(&entry_name, options) {
                            return Ok(comp_err(format!("Ошибка добавления '{}' в ZIP: {}", entry_name, e)));
                        }
                        if let Err(e) = writer.write_all(&content) {
                            return Ok(comp_err(format!("Ошибка записи '{}' в ZIP: {}", entry_name, e)));
                        }
                    }
                }
                Value::Map(map) => {
                    let entries = map.borrow();
                    for (entry_name, val) in entries.iter() {
                        let content = extract_bytes(val, span)?;
                        if let Err(e) = writer.start_file(entry_name, options) {
                            return Ok(comp_err(format!("Ошибка добавления '{}' в ZIP: {}", entry_name, e)));
                        }
                        if let Err(e) = writer.write_all(&content) {
                            return Ok(comp_err(format!("Ошибка записи '{}' в ZIP: {}", entry_name, e)));
                        }
                    }
                }
                other => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!(
                            "Второй аргумент zip_create должен быть array<string> или map, получено '{}'",
                            other
                        ),
                        span,
                    ))
                }
            }
            match writer.finish() {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(comp_err(format!("Ошибка финализации ZIP '{}': {}", zip_path, e))),
            }
        }
        "zip_list" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>zip_list ожидает 1 аргумент (zip_path)",
                    span,
                ));
            }
            let zip_path = args[0].as_string(span)?;
            let file = match File::open(&zip_path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(comp_err(format!(
                        "Не удалось открыть ZIP '{}': {}",
                        zip_path, e
                    )))
                }
            };
            let mut archive = match ZipArchive::new(file) {
                Ok(a) => a,
                Err(e) => return Ok(comp_err(format!("Повреждённый ZIP '{}': {}", zip_path, e))),
            };
            let mut names = Vec::with_capacity(archive.len());
            for i in 0..archive.len() {
                match archive.by_index(i) {
                    Ok(entry) => names.push(Value::String(entry.name().to_string())),
                    Err(e) => {
                        return Ok(comp_err(format!(
                            "Ошибка чтения записи #{} из ZIP '{}': {}",
                            i, zip_path, e
                        )))
                    }
                }
            }
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(names)))))
        }
        "zip_read" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Compress->>zip_read ожидает 2 аргумента (zip_path, entry_name)",
                    span,
                ));
            }
            let zip_path = args[0].as_string(span)?;
            let entry_name = args[1].as_string(span)?;
            let file = match File::open(&zip_path) {
                Ok(f) => f,
                Err(e) => {
                    return Ok(comp_err(format!(
                        "Не удалось открыть ZIP '{}': {}",
                        zip_path, e
                    )))
                }
            };
            let mut archive = match ZipArchive::new(file) {
                Ok(a) => a,
                Err(e) => return Ok(comp_err(format!("Повреждённый ZIP '{}': {}", zip_path, e))),
            };
            let mut entry = match archive.by_name(&entry_name) {
                Ok(e) => e,
                Err(e) => {
                    return Ok(comp_err(format!(
                        "Запись '{}' не найдена в ZIP '{}': {}",
                        entry_name, zip_path, e
                    )))
                }
            };
            let mut buf = Vec::new();
            match entry.read_to_end(&mut buf) {
                Ok(_) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(buf))))),
                Err(e) => Ok(comp_err(format!(
                    "Ошибка чтения '{}' из ZIP '{}': {}",
                    entry_name, zip_path, e
                ))),
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Compress->>{}'", method),
            span,
        )),
    }
}
