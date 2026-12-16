use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use memmap2::Mmap;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

/// Режим открытия файлового дескриптора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    Read,
    Write,
    Append,
    ReadWrite,
    CreateNew,
}

impl OpenMode {
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "read" | "r" => Some(OpenMode::Read),
            "write" | "w" => Some(OpenMode::Write),
            "append" | "a" => Some(OpenMode::Append),
            "read_write" | "rw" => Some(OpenMode::ReadWrite),
            "create_new" => Some(OpenMode::CreateNew),
            _ => None,
        }
    }

    fn is_mutating(&self) -> bool {
        !matches!(self, OpenMode::Read)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Ascii,
    Utf16Le,
    Utf16Be,
}

impl TextEncoding {
    fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "utf8" | "utf-8" => Some(TextEncoding::Utf8),
            "ascii" | "us-ascii" => Some(TextEncoding::Ascii),
            "utf16" | "utf-16" | "utf16le" | "utf-16le" => Some(TextEncoding::Utf16Le),
            "utf16be" | "utf-16be" => Some(TextEncoding::Utf16Be),
            _ => None,
        }
    }
}

struct OpenFileEntry {
    file: File,
    path: String,
    writable: bool,
    encoding: TextEncoding,
    binary: bool,
    sync_writes: bool,
    buffering_bytes: usize,
    write_buf: Vec<u8>,
    lock_mode: Option<bool>,
}

struct MmapEntry {
    mmap: Mmap,
    path: String,
}

/// Реестр открытых дескрипторов файлов и mmap-отображений для автоматического освобождения.
#[derive(Default)]
pub struct FileRegistry {
    next_id: u64,
    handles: HashMap<u64, OpenFileEntry>,
    mmaps: HashMap<u64, MmapEntry>,
}

impl FileRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            handles: HashMap::new(),
            mmaps: HashMap::new(),
        }
    }

    /// Закрывает все незакрытые дескрипторы и возвращает предупреждения на русском.
    pub fn close_all_with_warnings(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut keys: Vec<u64> = self.handles.keys().copied().collect();
        keys.sort_unstable();
        for id in keys {
            if let Some(mut entry) = self.handles.remove(&id) {
                let _ = flush_entry_buf(&mut entry);
                if entry.lock_mode.is_some() {
                    let _ = os_unlock_file(&entry.file);
                }
                warnings.push(format!(
                    "предупреждение[W001]: дескриптор файла #{} ('{}') не был закрыт через File->>close() и освобождён автоматически.",
                    id, entry.path
                ));
            }
        }
        let mut mmap_keys: Vec<u64> = self.mmaps.keys().copied().collect();
        mmap_keys.sort_unstable();
        for id in mmap_keys {
            if let Some(entry) = self.mmaps.remove(&id) {
                warnings.push(format!(
                    "предупреждение[W001]: отображение памяти mmap #{} ('{}') не было закрыто через File->>mmap_close() и освобождено автоматически.",
                    id, entry.path
                ));
            }
        }
        warnings
    }

    pub fn open_count(&self) -> usize {
        self.handles.len() + self.mmaps.len()
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn io_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "IoError".to_string(),
        message: msg.into(),
    })))
}

fn format_io_error(prefix: &str, path: &str, err: &io::Error) -> Value {
    let reason = match err.kind() {
        io::ErrorKind::NotFound => "файл не найден",
        io::ErrorKind::PermissionDenied => "нет прав",
        io::ErrorKind::AlreadyExists => "файл уже существует",
        io::ErrorKind::WouldBlock => "файл занят",
        io::ErrorKind::UnexpectedEof => "достигнут конец файла",
        io::ErrorKind::InvalidInput => "неверный путь или аргумент",
        _ => {
            let raw = err.to_string().to_lowercase();
            if raw.contains("space") || raw.contains("full") {
                "диск полон"
            } else {
                ""
            }
        }
    };
    if reason.is_empty() {
        io_err(format!("{} '{}': {}", prefix, path, err))
    } else {
        io_err(format!("{} '{}': {} ({})", prefix, path, reason, err))
    }
}

fn flush_entry_buf(entry: &mut OpenFileEntry) -> io::Result<()> {
    if !entry.write_buf.is_empty() {
        entry.file.write_all(&entry.write_buf)?;
        entry.write_buf.clear();
    }
    entry.file.flush()?;
    if entry.sync_writes {
        entry.file.sync_data()?;
    }
    Ok(())
}

fn is_system_protected_path(path: &str) -> bool {
    let lower = path.replace('\\', "/").to_lowercase();
    lower.starts_with("/etc/")
        || lower == "/etc"
        || lower.starts_with("/usr/")
        || lower.starts_with("/sys/")
        || lower.starts_with("/proc/")
        || lower.starts_with("/boot/")
        || lower.starts_with("c:/windows")
        || lower.starts_with("c:/program files")
        || lower.starts_with("c:/program files (x86)")
}

fn check_write_clearance(path: &str, clearance: ClearanceLevel, span: Span) -> MlgResult<()> {
    if is_system_protected_path(path) && clearance < ClearanceLevel::Kernel {
        return Err(Diagnostic::error(
            ErrorKind::ClearanceError,
            format!(
                "Запись или изменение в системном каталоге '{}' требует '#[clearance(kernel)]' или 'root' (текущий: '{}')",
                path,
                clearance.as_str()
            ),
            span,
        ));
    }
    Ok(())
}

/// Вычисляет контрольную сумму CRC32 (ISO 3309 / IEEE 802.3) для проверки копирования.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn decode_bytes(raw: &[u8], encoding: TextEncoding) -> Result<String, String> {
    match encoding {
        TextEncoding::Utf8 => {
            let body = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            String::from_utf8(body.to_vec()).map_err(|e| format!("Некорректный UTF-8 текст: {}", e))
        }
        TextEncoding::Ascii => {
            if raw.iter().any(|&b| b > 0x7F) {
                return Err("Обнаружены не-ASCII байты при кодировке ASCII".to_string());
            }
            Ok(raw.iter().map(|&b| b as char).collect())
        }
        TextEncoding::Utf16Le => {
            let body = raw.strip_prefix(&[0xFF, 0xFE]).unwrap_or(raw);
            if body.len() % 2 != 0 {
                return Err("Нечётное число байт для UTF-16LE".to_string());
            }
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).map_err(|e| format!("Некорректный UTF-16LE текст: {}", e))
        }
        TextEncoding::Utf16Be => {
            let body = raw.strip_prefix(&[0xFE, 0xFF]).unwrap_or(raw);
            if body.len() % 2 != 0 {
                return Err("Нечётное число байт для UTF-16BE".to_string());
            }
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).map_err(|e| format!("Некорректный UTF-16BE текст: {}", e))
        }
    }
}

fn encode_text(text: &str, encoding: TextEncoding) -> Result<Vec<u8>, String> {
    match encoding {
        TextEncoding::Utf8 => Ok(text.as_bytes().to_vec()),
        TextEncoding::Ascii => {
            if text.bytes().any(|b| b > 0x7F) {
                return Err("Строка содержит символы вне диапазона ASCII".to_string());
            }
            Ok(text.as_bytes().to_vec())
        }
        TextEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            Ok(out)
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            Ok(out)
        }
    }
}

/// Диспетчер вызовов модуля `File->>...`.
pub fn call_file(
    registry: &mut FileRegistry,
    method: &str,
    args: Vec<Value>,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "open" => file_open(registry, &args, clearance, span),
        "close" => file_close(registry, &args, span),
        "read_all_text" => file_read_all_text(&args, span),
        "read_line" => file_read_line(registry, &args, span),
        "read_lines" => file_read_lines(registry, &args, span),
        "read_bytes" => file_read_bytes(registry, &args, span),
        "read_to_end" => file_read_to_end(registry, &args, span),
        "read_chunk" => file_read_chunk(registry, &args, span),
        "is_eof" => file_is_eof(registry, &args, span),
        "write_text" => file_write_text(registry, &args, span),
        "write_bytes" => file_write_bytes(registry, &args, span),
        "write_fmt" => file_write_fmt(registry, &args, span),
        "flush" => file_flush(registry, &args, span),
        "sync" => file_sync(registry, &args, span),
        "truncate" => file_truncate(registry, &args, span),
        "set_buffering" => file_set_buffering(registry, &args, span),
        "seek" => file_seek(registry, &args, span),
        "tell" => file_tell(registry, &args, span),
        "size" => file_size(registry, &args, span),
        "patch_bytes" => file_patch_bytes(&args, clearance, span),
        "find_bytes" => file_find_bytes(registry, &args, span),
        "read_header" => file_read_header(&args, span),
        "exists" => file_exists(&args, span),
        "delete" => file_delete(&args, clearance, span),
        "copy" | "copy_verified" => file_copy(&args, clearance, span),
        "rename" => file_rename(&args, clearance, span),
        "move" => file_move(&args, clearance, span),
        "hard_link" => file_hard_link(&args, clearance, span),
        "symlink" => file_symlink(&args, clearance, span),
        "create_dir" | "mkdir" => file_create_dir(&args, clearance, span),
        "list_dir" => file_list_dir(&args, span),
        "walk_dir" => file_walk_dir(&args, span),
        "copy_dir" => file_copy_dir(&args, clearance, span),
        "watch_snapshot" => file_watch_snapshot(&args, span),
        "watch_diff" => file_watch_diff(&args, span),
        "remove_dir_all" => file_remove_dir_all(&args, clearance, span),
        "temp_file" => file_temp_file(&args, span),
        "temp_dir" => file_temp_dir(&args, span),
        "lock" => file_lock(registry, &args, span),
        "unlock" => file_unlock(registry, &args, span),
        "stat" | "metadata" => file_stat(&args, span),
        "chmod" => file_chmod(&args, clearance, span),
        "set_attrs" => file_set_attrs(&args, clearance, span),
        "mmap_open" => file_mmap_open(registry, &args, span),
        "mmap_len" => file_mmap_len(registry, &args, span),
        "mmap_read_bytes" => file_mmap_read_bytes(registry, &args, span),
        "mmap_read_u8" => file_mmap_read_int(registry, &args, 1, span),
        "mmap_read_u16" => file_mmap_read_int(registry, &args, 2, span),
        "mmap_read_u32" => file_mmap_read_int(registry, &args, 4, span),
        "mmap_read_u64" => file_mmap_read_int(registry, &args, 8, span),
        "mmap_find" => file_mmap_find(registry, &args, span),
        "mmap_close" => file_mmap_close(registry, &args, span),
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'File->>{}'", method),
            span,
        )),
    }
}

/// Диспетчер вызовов модуля `Path->>...`.
pub fn call_path(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "join" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>join ожидает 2 строковых аргумента (a, b)",
                    span,
                ));
            }
            let a = args[0].as_string(span)?;
            let b = args[1].as_string(span)?;
            let joined = Path::new(&a).join(&b);
            Ok(Value::String(joined.to_string_lossy().to_string()))
        }
        "parent" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>parent ожидает 1 строковый аргумент",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            let parent = Path::new(&p)
                .parent()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(Value::String(parent))
        }
        "file_name" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>file_name ожидает 1 строковый аргумент",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            let name = Path::new(&p)
                .file_name()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(Value::String(name))
        }
        "extension" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>extension ожидает 1 строковый аргумент",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            let ext = Path::new(&p)
                .extension()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(Value::String(ext))
        }
        "normalize" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>normalize ожидает 1 строковый аргумент",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            Ok(Value::String(normalize_path(Path::new(&p))))
        }
        "abs" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>abs ожидает 1 строковый аргумент",
                    span,
                ));
            }
            let p = args[0].as_string(span)?;
            let path = Path::new(&p);
            let joined = if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(path)
            };
            Ok(Value::String(normalize_path(&joined)))
        }
        "rel" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>rel ожидает 2 аргумента (base, target)",
                    span,
                ));
            }
            let base = normalize_path(Path::new(&args[0].as_string(span)?));
            let target = normalize_path(Path::new(&args[1].as_string(span)?));
            Ok(Value::String(relative_path(
                Path::new(&base),
                Path::new(&target),
            )))
        }
        "sandbox_join" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Path->>sandbox_join ожидает 2 аргумента (root, child)",
                    span,
                ));
            }
            let root = args[0].as_string(span)?;
            let child = args[1].as_string(span)?;
            Ok(sandbox_join_impl(&root, &child))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Path->>{}'", method),
            span,
        )),
    }
}

fn normalize_path(path: &Path) -> String {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(stack.last(), Some(Component::Normal(_))) {
                    stack.pop();
                } else if !matches!(
                    stack.last(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    stack.push(comp);
                }
            }
            c => stack.push(c),
        }
    }
    let mut out = PathBuf::new();
    for c in stack {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        ".".to_string()
    } else {
        out.to_string_lossy().to_string()
    }
}

fn relative_path(base: &Path, target: &Path) -> String {
    let base_c: Vec<Component<'_>> = base.components().collect();
    let targ_c: Vec<Component<'_>> = target.components().collect();
    let mut common = 0usize;
    while common < base_c.len() && common < targ_c.len() && base_c[common] == targ_c[common] {
        common += 1;
    }
    let mut out = PathBuf::new();
    for _ in common..base_c.len() {
        out.push("..");
    }
    for c in &targ_c[common..] {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        ".".to_string()
    } else {
        out.to_string_lossy().to_string()
    }
}

fn sandbox_join_impl(root: &str, child: &str) -> Value {
    let child_path = Path::new(child);
    if child_path.is_absolute() {
        return io_err(format!(
            "Запрещённый выход за пределы каталога '{}': абсолютный путь '{}'",
            root, child
        ));
    }
    for comp in child_path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return io_err(format!(
                "Запрещённый выход за пределы разрешённой папки '{}' в пути '{}'",
                root, child
            ));
        }
    }
    let root_norm = PathBuf::from(normalize_path(Path::new(root)));
    let joined_norm = PathBuf::from(normalize_path(&root_norm.join(child_path)));
    if !joined_norm.starts_with(&root_norm) {
        return io_err(format!(
            "Путь '{}' выходит за границы разрешённого каталога '{}'",
            child, root
        ));
    }
    ok_val(Value::String(joined_norm.to_string_lossy().to_string()))
}

fn extract_handle(val: &Value, span: Span) -> MlgResult<u64> {
    match val {
        Value::FileHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался дескриптор файла FileHandle, получено '{}'", other),
            span,
        )),
    }
}

fn file_open(
    registry: &mut FileRegistry,
    args: &[Value],
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    if args.len() < 2 || args.len() > 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>open ожидает 2 или 3 аргумента (path, mode [, options])",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let mode_str = args[1].as_string(span)?;
    let Some(mode) = OpenMode::from_str(&mode_str) else {
        return Ok(io_err(format!(
            "Неизвестный режим открытия файла '{}': допустимы read, write, append, read_write, create_new",
            mode_str
        )));
    };

    let mut flag_create = matches!(
        mode,
        OpenMode::Write | OpenMode::Append | OpenMode::ReadWrite
    );
    let mut flag_excl = matches!(mode, OpenMode::CreateNew);
    let mut flag_truncate = matches!(mode, OpenMode::Write);
    let mut flag_sync = false;
    let mut binary = false;
    let mut encoding = TextEncoding::Utf8;

    if let Some(opt_val) = args.get(2) {
        let opt_str = opt_val.as_string(span)?;
        for tok in opt_str
            .split([',', ';', '|', ' '])
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        {
            match tok.as_str() {
                "create" => flag_create = true,
                "excl" | "exclusive" | "create_new" => flag_excl = true,
                "truncate" | "trunc" => flag_truncate = true,
                "sync" => flag_sync = true,
                "binary" | "bin" => binary = true,
                "text" => binary = false,
                other => {
                    if let Some(enc) = TextEncoding::from_str(other) {
                        encoding = enc;
                    } else {
                        return Ok(io_err(format!(
                            "Неизвестный флаг или кодировка '{}' в File->>open",
                            other
                        )));
                    }
                }
            }
        }
    }

    if mode.is_mutating() || flag_create || flag_excl || flag_truncate {
        check_write_clearance(&path, clearance, span)?;
    }

    let mut opts = OpenOptions::new();
    match mode {
        OpenMode::Read => {
            opts.read(true);
        }
        OpenMode::Write => {
            opts.write(true).create(flag_create).truncate(flag_truncate);
        }
        OpenMode::Append => {
            opts.write(true).create(flag_create).append(true);
        }
        OpenMode::ReadWrite => {
            opts.read(true)
                .write(true)
                .create(flag_create)
                .truncate(flag_truncate);
        }
        OpenMode::CreateNew => {
            opts.read(true).write(true).create_new(true);
        }
    }
    if flag_excl {
        opts.create_new(true);
    }

    match opts.open(&path) {
        Ok(file) => {
            let id = registry.next_id;
            registry.next_id = registry.next_id.saturating_add(1);
            registry.handles.insert(
                id,
                OpenFileEntry {
                    file,
                    path,
                    writable: mode.is_mutating(),
                    encoding,
                    binary,
                    sync_writes: flag_sync,
                    buffering_bytes: if flag_sync { 0 } else { 8192 },
                    write_buf: Vec::new(),
                    lock_mode: None,
                },
            );
            Ok(ok_val(Value::FileHandle(id)))
        }
        Err(e) => Ok(format_io_error("Не удалось открыть", &path, &e)),
    }
}

fn file_close(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>close ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    if let Some(mut entry) = registry.handles.remove(&id) {
        if let Err(e) = flush_entry_buf(&mut entry) {
            return Ok(format_io_error(
                "Ошибка сохранения при закрытии",
                &entry.path,
                &e,
            ));
        }
        if entry.lock_mode.is_some() {
            let _ = os_unlock_file(&entry.file);
        }
        Ok(ok_val(Value::Void))
    } else {
        Ok(io_err(format!(
            "Дескриптор файла #{} не найден или уже закрыт",
            id
        )))
    }
}

fn file_read_all_text(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_all_text ожидает 1 или 2 аргумента (path [, encoding])",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let enc = if let Some(e_val) = args.get(1) {
        let s = e_val.as_string(span)?;
        let Some(enc) = TextEncoding::from_str(&s) else {
            return Ok(io_err(format!(
                "Неподдерживаемая кодировка '{}': используйте utf-8, ascii, utf-16",
                s
            )));
        };
        enc
    } else {
        TextEncoding::Utf8
    };
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(e) => return Ok(format_io_error("Ошибка чтения файла", &path, &e)),
    };
    let effective_enc = if args.len() == 1 && raw.starts_with(&[0xFF, 0xFE]) {
        TextEncoding::Utf16Le
    } else if args.len() == 1 && raw.starts_with(&[0xFE, 0xFF]) {
        TextEncoding::Utf16Be
    } else {
        enc
    };
    match decode_bytes(&raw, effective_enc) {
        Ok(text) => Ok(ok_val(Value::String(text))),
        Err(msg) => Ok(io_err(msg)),
    }
}

fn file_read_line(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_line ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if entry.binary {
        return Ok(io_err(
            "Дескриптор открыт в бинарном режиме: для read_line откройте файл в текстовом режиме",
        ));
    }
    if entry.writable {
        let _ = flush_entry_buf(entry);
    }
    let pos = match entry.file.stream_position() {
        Ok(p) => p,
        Err(e) => return Ok(io_err(format!("Ошибка позиции чтения: {}", e))),
    };
    if matches!(
        entry.encoding,
        TextEncoding::Utf16Le | TextEncoding::Utf16Be
    ) {
        let mut raw = Vec::new();
        let mut pair = [0u8; 2];
        loop {
            match entry.file.read(&mut pair) {
                Ok(0) => break,
                Ok(1) => {
                    raw.push(pair[0]);
                    break;
                }
                Ok(_) => {
                    let ch = if entry.encoding == TextEncoding::Utf16Le {
                        u16::from_le_bytes(pair)
                    } else {
                        u16::from_be_bytes(pair)
                    };
                    if ch == b'\n' as u16 {
                        break;
                    }
                    if ch != b'\r' as u16 {
                        raw.extend_from_slice(&pair);
                    }
                }
                Err(e) => return Ok(io_err(format!("Ошибка чтения строки: {}", e))),
            }
        }
        if raw.is_empty() && entry.file.stream_position().unwrap_or(pos) == pos {
            return Ok(ok_val(Value::OptionVal(None)));
        }
        return match decode_bytes(&raw, entry.encoding) {
            Ok(s) => Ok(ok_val(Value::OptionVal(Some(Box::new(Value::String(s)))))),
            Err(m) => Ok(io_err(m)),
        };
    }

    let mut reader = BufReader::new(&entry.file);
    let mut raw_line = Vec::new();
    match reader.read_until(b'\n', &mut raw_line) {
        Ok(0) => Ok(ok_val(Value::OptionVal(None))),
        Ok(n) => {
            let new_pos = pos.saturating_add(n as u64);
            let _ = entry.file.seek(SeekFrom::Start(new_pos));
            while matches!(raw_line.last(), Some(b'\n' | b'\r')) {
                raw_line.pop();
            }
            match decode_bytes(&raw_line, entry.encoding) {
                Ok(line) => Ok(ok_val(Value::OptionVal(Some(Box::new(Value::String(
                    line,
                )))))),
                Err(m) => Ok(io_err(m)),
            }
        }
        Err(e) => Ok(io_err(format!("Ошибка чтения строки: {}", e))),
    }
}

fn file_read_lines(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_lines ожидает 1 аргумент (path или handle)",
            span,
        ));
    }
    let text = match &args[0] {
        Value::String(_) => {
            let res = file_read_all_text(args, span)?;
            match res {
                Value::ResultVal(Ok(v)) => v.as_string(span)?,
                other => return Ok(other),
            }
        }
        other => {
            let id = extract_handle(other, span)?;
            let Some(entry) = registry.handles.get_mut(&id) else {
                return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
            };
            if entry.writable {
                let _ = flush_entry_buf(entry);
            }
            let mut raw = Vec::new();
            if let Err(e) = entry.file.read_to_end(&mut raw) {
                return Ok(io_err(format!("Ошибка чтения файла: {}", e)));
            }
            match decode_bytes(&raw, entry.encoding) {
                Ok(s) => s,
                Err(m) => return Ok(io_err(m)),
            }
        }
    };
    let lines: Vec<Value> = text
        .lines()
        .map(|l| Value::String(l.trim_end_matches('\r').to_string()))
        .collect();
    Ok(ok_val(Value::Array(Rc::new(RefCell::new(lines)))))
}

fn file_read_bytes(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_bytes ожидает 2 аргумента (handle, count)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let count = args[1].as_i64(span)?;
    if count < 0 {
        return Ok(io_err(
            "Количество читаемых байтов не может быть отрицательным",
        ));
    }
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let max_read = (count as usize).min(64 * 1024 * 1024);
    let mut buf = vec![0u8; max_read];
    match entry.file.read(&mut buf) {
        Ok(n) => {
            buf.truncate(n);
            Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(buf)))))
        }
        Err(e) => Ok(io_err(format!("Ошибка чтения байтов: {}", e))),
    }
}

fn file_read_to_end(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_to_end ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let mut buf = Vec::new();
    match entry.file.read_to_end(&mut buf) {
        Ok(_) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(buf))))),
        Err(e) => Ok(io_err(format!("Ошибка чтения до конца файла: {}", e))),
    }
}

fn file_read_chunk(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_chunk ожидает 2 аргумента (handle, chunk_size)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let chunk_size = args[1].as_i64(span)?;
    if chunk_size <= 0 {
        return Ok(io_err("Размер блока чтения должен быть > 0"));
    }
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let cap = (chunk_size as usize).min(16 * 1024 * 1024);
    let mut buf = vec![0u8; cap];
    match entry.file.read(&mut buf) {
        Ok(0) => Ok(ok_val(Value::OptionVal(None))),
        Ok(n) => {
            buf.truncate(n);
            Ok(ok_val(Value::OptionVal(Some(Box::new(Value::Bytes(
                Rc::new(RefCell::new(buf)),
            ))))))
        }
        Err(e) => Ok(io_err(format!("Ошибка чтения блока: {}", e))),
    }
}

fn file_is_eof(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>is_eof ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let pos = match entry.file.stream_position() {
        Ok(p) => p,
        Err(e) => return Ok(io_err(format!("Ошибка определения позиции: {}", e))),
    };
    let len = match entry.file.metadata() {
        Ok(m) => m.len(),
        Err(e) => return Ok(io_err(format!("Ошибка чтения размера файла: {}", e))),
    };
    Ok(ok_val(Value::Bool(pos >= len)))
}

fn write_with_buffering(entry: &mut OpenFileEntry, bytes: &[u8]) -> io::Result<usize> {
    if entry.buffering_bytes == 0 || entry.sync_writes {
        if !entry.write_buf.is_empty() {
            entry.file.write_all(&entry.write_buf)?;
            entry.write_buf.clear();
        }
        entry.file.write_all(bytes)?;
        if entry.sync_writes {
            entry.file.sync_data()?;
        }
    } else {
        entry.write_buf.extend_from_slice(bytes);
        if entry.write_buf.len() >= entry.buffering_bytes {
            entry.file.write_all(&entry.write_buf)?;
            entry.write_buf.clear();
        }
    }
    Ok(bytes.len())
}

fn file_write_text(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>write_text ожидает 2 аргумента (handle, text)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let text = args[1].as_string(span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.writable {
        return Ok(io_err("Дескриптор открыт только для чтения"));
    }
    let encoded = match encode_text(&text, entry.encoding) {
        Ok(b) => b,
        Err(m) => return Ok(io_err(m)),
    };
    match write_with_buffering(entry, &encoded) {
        Ok(n) => Ok(ok_val(Value::Int(n as i64))),
        Err(e) => Ok(format_io_error("Ошибка записи текста", &entry.path, &e)),
    }
}

fn file_write_fmt(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() < 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>write_fmt ожидает handle, шаблон и аргументы",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let template = args[1].as_string(span)?;
    let values: Vec<String> = if args.len() == 3 {
        match &args[2] {
            Value::Array(arr) => arr.borrow().iter().map(|v| v.to_string()).collect(),
            other => vec![other.to_string()],
        }
    } else {
        args[2..].iter().map(|v| v.to_string()).collect()
    };

    let mut formatted = String::new();
    let mut idx = 0usize;
    let mut rest = template.as_str();
    while let Some(pos) = rest.find("{}") {
        formatted.push_str(&rest[..pos]);
        if let Some(val) = values.get(idx) {
            formatted.push_str(val);
            idx += 1;
        } else {
            formatted.push_str("{}");
        }
        rest = &rest[pos + 2..];
    }
    formatted.push_str(rest);

    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.writable {
        return Ok(io_err("Дескриптор открыт только для чтения"));
    }
    let encoded = match encode_text(&formatted, entry.encoding) {
        Ok(b) => b,
        Err(m) => return Ok(io_err(m)),
    };
    match write_with_buffering(entry, &encoded) {
        Ok(n) => Ok(ok_val(Value::Int(n as i64))),
        Err(e) => Ok(format_io_error("Ошибка форматной записи", &entry.path, &e)),
    }
}

fn file_write_bytes(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>write_bytes ожидает 2 аргумента (handle, bytes)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let data = args[1].as_bytes_vec(span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.writable {
        return Ok(io_err("Дескриптор открыт только для чтения"));
    }
    match write_with_buffering(entry, &data) {
        Ok(n) => Ok(ok_val(Value::Int(n as i64))),
        Err(e) => Ok(format_io_error("Ошибка записи байтов", &entry.path, &e)),
    }
}

fn file_flush(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>flush ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.write_buf.is_empty() {
        if let Err(e) = entry.file.write_all(&entry.write_buf) {
            return Ok(io_err(format!("Ошибка сброса буфера файла: {}", e)));
        }
        entry.write_buf.clear();
    }
    match entry.file.flush() {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(io_err(format!("Ошибка сброса буфера файла: {}", e))),
    }
}

fn file_sync(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>sync ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.write_buf.is_empty() {
        if let Err(e) = entry.file.write_all(&entry.write_buf) {
            return Ok(io_err(format!("Ошибка записи перед sync: {}", e)));
        }
        entry.write_buf.clear();
    }
    if let Err(e) = entry.file.flush() {
        return Ok(io_err(format!("Ошибка flush перед sync: {}", e)));
    }
    match entry.file.sync_all() {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(io_err(format!("Ошибка синхронизации на диск: {}", e))),
    }
}

fn file_truncate(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>truncate ожидает 2 аргумента (handle, new_len)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let new_len = args[1].as_i64(span)?;
    if new_len < 0 {
        return Ok(io_err("Длина при truncate не может быть отрицательной"));
    }
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !entry.writable {
        return Ok(io_err("Дескриптор открыт только для чтения"));
    }
    let _ = flush_entry_buf(entry);
    match entry.file.set_len(new_len as u64) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Ошибка усечения файла", &entry.path, &e)),
    }
}

fn file_set_buffering(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() < 2 || args.len() > 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>set_buffering ожидает 2 или 3 аргумента (handle, enabled [, size_bytes])",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let enabled = args[1].as_bool(span)?;
    let size = if let Some(sz) = args.get(2) {
        let v = sz.as_i64(span)?;
        if v < 0 {
            return Ok(io_err("Размер буфера не может быть отрицательным"));
        }
        v as usize
    } else if enabled {
        8192
    } else {
        0
    };
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    if !enabled || size == 0 {
        if let Err(e) = flush_entry_buf(entry) {
            return Ok(io_err(format!("Ошибка сброса буфера: {}", e)));
        }
        entry.buffering_bytes = 0;
    } else {
        entry.buffering_bytes = size.min(16 * 1024 * 1024);
    }
    Ok(ok_val(Value::Int(entry.buffering_bytes as i64)))
}

fn file_seek(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>seek ожидает 3 аргумента (handle, offset, origin)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let offset = args[1].as_i64(span)?;
    let origin = args[2].as_string(span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let _ = flush_entry_buf(entry);
    let pos = match origin.as_str() {
        "start" | "begin" => {
            if offset < 0 {
                return Ok(io_err(
                    "Смещение от начала файла не может быть отрицательным",
                ));
            }
            SeekFrom::Start(offset as u64)
        }
        "current" | "cur" => SeekFrom::Current(offset),
        "end" => SeekFrom::End(offset),
        other => {
            return Ok(io_err(format!(
                "Неизвестная точка отсчёта '{}' (допустимы start, current, end)",
                other
            )));
        }
    };
    match entry.file.seek(pos) {
        Ok(new_pos) => Ok(ok_val(Value::Int(new_pos as i64))),
        Err(e) => Ok(io_err(format!("Ошибка перемещения позиции файла: {}", e))),
    }
}

fn file_tell(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>tell ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let buffered = entry.write_buf.len() as u64;
    match entry.file.stream_position() {
        Ok(pos) => Ok(ok_val(Value::Int(pos.saturating_add(buffered) as i64))),
        Err(e) => Ok(io_err(format!("Ошибка получения позиции файла: {}", e))),
    }
}

fn file_size(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>size ожидает 1 аргумент (handle или path)",
            span,
        ));
    }
    match &args[0] {
        Value::String(path) => match fs::metadata(path) {
            Ok(m) => Ok(ok_val(Value::Int(m.len() as i64))),
            Err(e) => Ok(format_io_error("Не удалось получить размер", path, &e)),
        },
        other => {
            let id = extract_handle(other, span)?;
            let Some(entry) = registry.handles.get_mut(&id) else {
                return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
            };
            let _ = flush_entry_buf(entry);
            match entry.file.metadata() {
                Ok(m) => Ok(ok_val(Value::Int(m.len() as i64))),
                Err(e) => Ok(io_err(format!("Не удалось получить размер файла: {}", e))),
            }
        }
    }
}

fn file_patch_bytes(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() < 3 || args.len() > 4 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>patch_bytes ожидает 3 или 4 аргумента (path, offset, bytes [, no_backup])",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let offset = args[1].as_i64(span)?;
    if offset < 0 {
        return Ok(io_err("Смещение patch_bytes не может быть отрицательным"));
    }
    let patch = args[2].as_bytes_vec(span)?;
    let no_backup = if args.len() == 4 {
        match &args[3] {
            Value::Bool(b) => *b,
            Value::String(s) => s == "no_backup",
            _ => false,
        }
    } else {
        false
    };

    check_write_clearance(&path, clearance, span)?;

    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return Ok(format_io_error("Файл не найден", &path, &e)),
    };
    let file_len = meta.len();
    let off_u64 = offset as u64;
    let end_u64 = match off_u64.checked_add(patch.len() as u64) {
        Some(end) => end,
        None => {
            return Ok(io_err(
                "Переполнение смещения при проверке границ patch_bytes",
            ))
        }
    };
    if end_u64 > file_len {
        return Ok(io_err(format!(
            "Выход за границы файла при patch_bytes: диапазон {}..{} превышает размер {} байт",
            off_u64, end_u64, file_len
        )));
    }

    if !no_backup {
        let bak_path = format!("{}.bak", path);
        if let Err(e) = fs::copy(&path, &bak_path) {
            return Ok(io_err(format!(
                "Не удалось создать резервную копию '{}': {}",
                bak_path, e
            )));
        }
    }

    let mut file = match OpenOptions::new().read(true).write(true).open(&path) {
        Ok(f) => f,
        Err(e) => return Ok(format_io_error("Не удалось открыть для правки", &path, &e)),
    };
    if let Err(e) = file.seek(SeekFrom::Start(off_u64)) {
        return Ok(io_err(format!("Ошибка позиционирования: {}", e)));
    }
    if let Err(e) = file.write_all(&patch) {
        return Ok(io_err(format!("Ошибка записи патча: {}", e)));
    }
    if let Err(e) = file.flush() {
        return Ok(io_err(format!("Ошибка сохранения файла: {}", e)));
    }
    Ok(ok_val(Value::Void))
}

fn file_find_bytes(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>find_bytes ожидает 2 аргумента (handle, pattern)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let pattern = match &args[1] {
        Value::String(s) => s.as_bytes().to_vec(),
        other => other.as_bytes_vec(span)?,
    };
    if pattern.is_empty() {
        return Ok(ok_val(Value::OptionVal(Some(Box::new(Value::Int(0))))));
    }
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    let saved = entry.file.stream_position().unwrap_or(0);
    let chunk_cap = 64 * 1024;
    let overlap = pattern.len().saturating_sub(1);
    let mut window = Vec::new();
    let mut chunk = vec![0u8; chunk_cap];
    let mut base_offset = saved;

    loop {
        let n = match entry.file.read(&mut chunk) {
            Ok(n) => n,
            Err(e) => {
                let _ = entry.file.seek(SeekFrom::Start(saved));
                return Ok(io_err(format!("Ошибка чтения файла: {}", e)));
            }
        };
        if n == 0 {
            break;
        }
        window.extend_from_slice(&chunk[..n]);
        if let Some(pos) = window
            .windows(pattern.len())
            .position(|w| w == pattern.as_slice())
        {
            let _ = entry.file.seek(SeekFrom::Start(saved));
            return Ok(ok_val(Value::OptionVal(Some(Box::new(Value::Int(
                (base_offset + pos as u64) as i64,
            ))))));
        }
        if window.len() > overlap {
            let drain_len = window.len() - overlap;
            base_offset += drain_len as u64;
            window.drain(..drain_len);
        }
    }

    let _ = entry.file.seek(SeekFrom::Start(saved));
    Ok(ok_val(Value::OptionVal(None)))
}

fn file_read_header(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>read_header ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => return Ok(format_io_error("Не удалось открыть", &path, &e)),
    };
    let mut buf = vec![0u8; 4096];
    let n = match file.read(&mut buf) {
        Ok(n) => n,
        Err(e) => return Ok(io_err(format!("Ошибка чтения заголовка '{}': {}", path, e))),
    };
    buf.truncate(n);

    let mut info = BTreeMap::new();
    info.insert("path".to_string(), Value::String(path));

    if buf.len() >= 64 && &buf[0..2] == b"MZ" {
        let lfanew = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
        if let Some(pe_end) = lfanew.checked_add(24) {
            if pe_end <= buf.len() && &buf[lfanew..lfanew + 4] == b"PE\0\0" {
                let machine = u16::from_le_bytes([buf[lfanew + 4], buf[lfanew + 5]]);
                let sections = u16::from_le_bytes([buf[lfanew + 6], buf[lfanew + 7]]);
                let arch_str = match machine {
                    0x014c => "x86 (i386)",
                    0x8664 => "x64 (AMD64)",
                    0xAA64 => "ARM64",
                    _ => "unknown",
                };
                info.insert("format".to_string(), Value::String("PE".to_string()));
                info.insert("arch".to_string(), Value::String(arch_str.to_string()));
                info.insert("sections".to_string(), Value::String(sections.to_string()));
                if let Some(opt_end) = lfanew.checked_add(26) {
                    if opt_end <= buf.len() {
                        let magic = u16::from_le_bytes([buf[lfanew + 24], buf[lfanew + 25]]);
                        let pe_kind = match magic {
                            0x10b => "PE32 (32-bit)",
                            0x20b => "PE32+ (64-bit)",
                            _ => "PE-unknown",
                        };
                        info.insert("pe_type".to_string(), Value::String(pe_kind.to_string()));
                    }
                }
                info.insert("valid".to_string(), Value::String("true".to_string()));
                return Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))));
            }
        }
    }

    if buf.len() >= 20 && &buf[0..4] == b"\x7FELF" {
        let class = match buf[4] {
            1 => "ELF32",
            2 => "ELF64",
            _ => "unknown",
        };
        let endian = match buf[5] {
            1 => "little-endian",
            2 => "big-endian",
            _ => "unknown",
        };
        let machine = if buf[5] == 2 {
            u16::from_be_bytes([buf[18], buf[19]])
        } else {
            u16::from_le_bytes([buf[18], buf[19]])
        };
        let arch = match machine {
            0x03 => "x86",
            0x3E => "x86_64",
            0xB7 => "AArch64",
            _ => "other",
        };
        info.insert("format".to_string(), Value::String("ELF".to_string()));
        info.insert("class".to_string(), Value::String(class.to_string()));
        info.insert("endian".to_string(), Value::String(endian.to_string()));
        info.insert("arch".to_string(), Value::String(arch.to_string()));
        info.insert("valid".to_string(), Value::String("true".to_string()));
        return Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))));
    }

    if buf.len() >= 24 && &buf[0..8] == b"\x89PNG\r\n\x1a\n" && &buf[12..16] == b"IHDR" {
        let width = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
        let height = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]);
        info.insert("format".to_string(), Value::String("PNG".to_string()));
        info.insert("width".to_string(), Value::String(width.to_string()));
        info.insert("height".to_string(), Value::String(height.to_string()));
        if buf.len() >= 26 {
            info.insert("bit_depth".to_string(), Value::String(buf[24].to_string()));
            info.insert("color_type".to_string(), Value::String(buf[25].to_string()));
        }
        info.insert("valid".to_string(), Value::String("true".to_string()));
        return Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))));
    }

    if buf.len() >= 30 && (&buf[0..4] == b"PK\x03\x04" || &buf[0..4] == b"PK\x05\x06") {
        let ver = u16::from_le_bytes([buf[4], buf[5]]);
        let method = u16::from_le_bytes([buf[8], buf[9]]);
        info.insert("format".to_string(), Value::String("ZIP".to_string()));
        info.insert("version_needed".to_string(), Value::String(ver.to_string()));
        info.insert("compression".to_string(), Value::String(method.to_string()));
        info.insert("valid".to_string(), Value::String("true".to_string()));
        return Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))));
    }

    let hex_magic: String = buf.iter().take(8).map(|b| format!("{:02X}", b)).collect();
    info.insert("format".to_string(), Value::String("UNKNOWN".to_string()));
    info.insert("magic_hex".to_string(), Value::String(hex_magic));
    info.insert("valid".to_string(), Value::String("false".to_string()));
    Ok(ok_val(Value::Map(Rc::new(RefCell::new(info)))))
}

fn file_exists(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>exists ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    Ok(ok_val(Value::Bool(Path::new(&path).exists())))
}

fn file_delete(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>delete ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    check_write_clearance(&path, clearance, span)?;
    let p = Path::new(&path);
    let res = if p.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    };
    match res {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Не удалось удалить", &path, &e)),
    }
}

fn compute_file_crc32(path: &str) -> io::Result<(u64, u32)> {
    let mut f = File::open(path)?;
    let mut buf = [0u8; 65536];
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut total: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        for &b in &buf[..n] {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
    }
    Ok((total, !crc))
}

fn file_copy(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>copy ожидает 2 аргумента (src, dst)",
            span,
        ));
    }
    let src = args[0].as_string(span)?;
    let dst = args[1].as_string(span)?;
    check_write_clearance(&dst, clearance, span)?;
    let copied = match fs::copy(&src, &dst) {
        Ok(n) => n,
        Err(e) => return Ok(format_io_error("Ошибка копирования", &src, &e)),
    };
    let (src_len, src_crc) = match compute_file_crc32(&src) {
        Ok(v) => v,
        Err(e) => return Ok(format_io_error("Ошибка проверки источника", &src, &e)),
    };
    let (dst_len, dst_crc) = match compute_file_crc32(&dst) {
        Ok(v) => v,
        Err(e) => return Ok(format_io_error("Ошибка проверки копии", &dst, &e)),
    };
    if copied != src_len || src_len != dst_len || src_crc != dst_crc {
        let _ = fs::remove_file(&dst);
        return Ok(io_err(format!(
            "Ошибка проверки целостности копии '{}' -> '{}': несовпадение CRC32 ({:08X} != {:08X})",
            src, dst, src_crc, dst_crc
        )));
    }
    Ok(ok_val(Value::Int(copied as i64)))
}

fn file_rename(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>rename ожидает 2 аргумента (src, dst)",
            span,
        ));
    }
    let src = args[0].as_string(span)?;
    let dst = args[1].as_string(span)?;
    check_write_clearance(&src, clearance, span)?;
    check_write_clearance(&dst, clearance, span)?;
    match fs::rename(&src, &dst) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Ошибка переименования", &src, &e)),
    }
}

fn file_move(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>move ожидает 2 аргумента (src, dst)",
            span,
        ));
    }
    let src = args[0].as_string(span)?;
    let dst = args[1].as_string(span)?;
    check_write_clearance(&src, clearance, span)?;
    check_write_clearance(&dst, clearance, span)?;
    match fs::rename(&src, &dst) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(_) => {
            if let Err(e) = fs::copy(&src, &dst) {
                return Ok(format_io_error("Ошибка перемещения", &src, &e));
            }
            if let Err(e) = fs::remove_file(&src) {
                return Ok(format_io_error(
                    "Копия создана, но не удалось удалить оригинал",
                    &src,
                    &e,
                ));
            }
            Ok(ok_val(Value::Void))
        }
    }
}

fn file_hard_link(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>hard_link ожидает 2 аргумента (original, link_path)",
            span,
        ));
    }
    let orig = args[0].as_string(span)?;
    let link = args[1].as_string(span)?;
    check_write_clearance(&link, clearance, span)?;
    match fs::hard_link(&orig, &link) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error(
            "Не удалось создать жёсткую ссылку",
            &link,
            &e,
        )),
    }
}

fn file_symlink(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>symlink ожидает 2 аргумента (target, link_path)",
            span,
        ));
    }
    let target = args[0].as_string(span)?;
    let link = args[1].as_string(span)?;
    check_write_clearance(&link, clearance, span)?;
    #[cfg(unix)]
    let res = std::os::unix::fs::symlink(&target, &link);
    #[cfg(windows)]
    let res = if Path::new(&target).is_dir() {
        std::os::windows::fs::symlink_dir(&target, &link)
    } else {
        std::os::windows::fs::symlink_file(&target, &link)
    };
    match res {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error(
            "Не удалось создать символическую ссылку",
            &link,
            &e,
        )),
    }
}

fn file_create_dir(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>create_dir ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    check_write_clearance(&path, clearance, span)?;
    match fs::create_dir_all(&path) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Не удалось создать каталог", &path, &e)),
    }
}

fn file_list_dir(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>list_dir ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let entries = match fs::read_dir(&path) {
        Ok(e) => e,
        Err(e) => return Ok(format_io_error("Не удалось прочитать каталог", &path, &e)),
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        items.push(Value::String(
            entry.file_name().to_string_lossy().to_string(),
        ));
    }
    Ok(ok_val(Value::Array(Rc::new(RefCell::new(items)))))
}

fn collect_walk(dir: &Path, out: &mut Vec<Value>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        out.push(Value::String(p.to_string_lossy().to_string()));
        if p.is_dir() && !p.is_symlink() {
            collect_walk(&p, out)?;
        }
    }
    Ok(())
}

fn file_walk_dir(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File.walk_dir ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let mut out = Vec::new();
    match collect_walk(Path::new(&path), &mut out) {
        Ok(()) => Ok(ok_val(Value::Array(Rc::new(RefCell::new(out))))),
        Err(e) => Ok(format_io_error("Ошибка обхода каталога", &path, &e)),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut count = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            count += copy_dir_recursive(&from, &to)?;
        } else if ty.is_file() {
            fs::copy(&from, &to)?;
            count += 1;
        }
    }
    Ok(count)
}

fn file_copy_dir(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File.copy_dir ожидает 2 аргумента (src_dir, dst_dir)",
            span,
        ));
    }
    let src = args[0].as_string(span)?;
    let dst = args[1].as_string(span)?;
    check_write_clearance(&dst, clearance, span)?;
    match copy_dir_recursive(Path::new(&src), Path::new(&dst)) {
        Ok(cnt) => Ok(ok_val(Value::Int(cnt as i64))),
        Err(e) => Ok(format_io_error("Ошибка копирования каталога", &src, &e)),
    }
}

fn collect_snapshot(dir: &Path, prefix: &Path, out: &mut BTreeMap<String, Value>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let rel = path.strip_prefix(prefix).unwrap_or(&path);
        let key = rel.to_string_lossy().replace('\\', "/");
        let meta = entry.metadata()?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        if meta.is_file() {
            out.insert(key, Value::String(format!("{}:{}", meta.len(), mtime)));
        } else if meta.is_dir() && !meta.file_type().is_symlink() {
            collect_snapshot(&path, prefix, out)?;
        }
    }
    Ok(())
}

fn file_watch_snapshot(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File.watch_snapshot ожидает 1 аргумент (dir_path)",
            span,
        ));
    }
    let dir = args[0].as_string(span)?;
    let mut map = BTreeMap::new();
    let root = Path::new(&dir);
    match collect_snapshot(root, root, &mut map) {
        Ok(()) => Ok(ok_val(Value::Map(Rc::new(RefCell::new(map))))),
        Err(e) => Ok(format_io_error("Ошибка снимка каталога", &dir, &e)),
    }
}

fn file_watch_diff(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File.watch_diff ожидает 2 аргумента (prev_snapshot, dir_path)",
            span,
        ));
    }
    let Value::Map(prev_map) = &args[0] else {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Первый аргумент File.watch_diff должен быть картой снимка",
            span,
        ));
    };
    let dir = args[1].as_string(span)?;
    let mut cur_map = BTreeMap::new();
    let root = Path::new(&dir);
    if let Err(e) = collect_snapshot(root, root, &mut cur_map) {
        return Ok(format_io_error("Ошибка наблюдения каталога", &dir, &e));
    }
    let prev = prev_map.borrow();
    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut removed = Vec::new();
    for (k, v) in &cur_map {
        match prev.get(k) {
            None => added.push(Value::String(k.clone())),
            Some(pv) if pv != v => modified.push(Value::String(k.clone())),
            _ => {}
        }
    }
    for k in prev.keys() {
        if !cur_map.contains_key(k) {
            removed.push(Value::String(k.clone()));
        }
    }
    let mut res = BTreeMap::new();
    res.insert("added".to_string(), Value::Array(Rc::new(RefCell::new(added))));
    res.insert("modified".to_string(), Value::Array(Rc::new(RefCell::new(modified))));
    res.insert("removed".to_string(), Value::Array(Rc::new(RefCell::new(removed))));
    res.insert("snapshot".to_string(), Value::Map(Rc::new(RefCell::new(cur_map))));
    Ok(ok_val(Value::Map(Rc::new(RefCell::new(res)))))
}

fn file_remove_dir_all(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>remove_dir_all ожидает 2 аргумента (path, confirm)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let confirm = args[1].as_bool(span)?;
    if !confirm {
        return Ok(io_err(
            "Удаление дерева каталогов отменено: передайте confirm = true",
        ));
    }
    check_write_clearance(&path, clearance, span)?;
    match fs::remove_dir_all(&path) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Не удалось удалить каталог", &path, &e)),
    }
}

fn unique_temp_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}_{}", std::process::id(), nanos)
}

fn file_temp_file(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() > 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>temp_file ожидает 0 или 1 аргумент ([prefix])",
            span,
        ));
    }
    let prefix = if args.len() == 1 {
        args[0].as_string(span)?
    } else {
        "mlg_tmp".to_string()
    };
    let dir = std::env::temp_dir();
    for attempt in 0..32u32 {
        let p = dir.join(format!(
            "{}_{}_{}.tmp",
            prefix,
            unique_temp_suffix(),
            attempt
        ));
        if OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
            .is_ok()
        {
            return Ok(ok_val(Value::String(p.to_string_lossy().to_string())));
        }
    }
    Ok(io_err("Не удалось создать уникальный временный файл"))
}

fn file_temp_dir(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() > 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>temp_dir ожидает 0 или 1 аргумент ([prefix])",
            span,
        ));
    }
    let prefix = if args.len() == 1 {
        args[0].as_string(span)?
    } else {
        "mlg_dir".to_string()
    };
    let dir = std::env::temp_dir();
    for attempt in 0..32u32 {
        let p = dir.join(format!("{}_{}_{}", prefix, unique_temp_suffix(), attempt));
        if !p.exists() && fs::create_dir(&p).is_ok() {
            return Ok(ok_val(Value::String(p.to_string_lossy().to_string())));
        }
    }
    Ok(io_err("Не удалось создать уникальную временную папку"))
}

#[cfg(unix)]
fn os_lock_file(file: &File, exclusive: bool) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    const LOCK_SH: i32 = 1;
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    let op = (if exclusive { LOCK_EX } else { LOCK_SH }) | LOCK_NB;
    let rc = unsafe { flock(file.as_raw_fd(), op) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            io::Error::last_os_error(),
        ))
    }
}

#[cfg(unix)]
fn os_unlock_file(file: &File) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    const LOCK_UN: i32 = 8;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    let rc = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn os_lock_file(file: &File, exclusive: bool) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LockFileEx(
            h_file: *mut c_void,
            dw_flags: u32,
            dw_reserved: u32,
            n_bytes_low: u32,
            n_bytes_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    let flags = LOCKFILE_FAIL_IMMEDIATELY
        | if exclusive {
            LOCKFILE_EXCLUSIVE_LOCK
        } else {
            0
        };
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle() as *mut c_void,
            flags,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            io::Error::last_os_error(),
        ))
    }
}

#[cfg(windows)]
fn os_unlock_file(file: &File) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn UnlockFileEx(
            h_file: *mut c_void,
            dw_reserved: u32,
            n_bytes_low: u32,
            n_bytes_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    let ok = unsafe {
        UnlockFileEx(
            file.as_raw_handle() as *mut c_void,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn file_lock(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>lock ожидает 1 или 2 аргумента (handle [, exclusive: bool])",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let exclusive = if let Some(v) = args.get(1) {
        v.as_bool(span)?
    } else {
        true
    };
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    match os_lock_file(&entry.file, exclusive) {
        Ok(()) => {
            entry.lock_mode = Some(exclusive);
            Ok(ok_val(Value::Void))
        }
        Err(e) => Ok(format_io_error("Не удалось заблокировать", &entry.path, &e)),
    }
}

fn file_unlock(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>unlock ожидает 1 аргумент (handle)",
            span,
        ));
    }
    let id = extract_handle(&args[0], span)?;
    let Some(entry) = registry.handles.get_mut(&id) else {
        return Ok(io_err(format!("Неверный дескриптор файла #{}", id)));
    };
    match os_unlock_file(&entry.file) {
        Ok(()) => {
            entry.lock_mode = None;
            Ok(ok_val(Value::Void))
        }
        Err(e) => Ok(format_io_error(
            "Не удалось разблокировать",
            &entry.path,
            &e,
        )),
    }
}

fn sys_time_secs(res: io::Result<std::time::SystemTime>) -> String {
    res.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|| "0".to_string())
}

fn file_stat(args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>stat ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let link_meta = fs::symlink_metadata(&path);
    match fs::metadata(&path) {
        Ok(meta) => {
            let mut m = BTreeMap::new();
            let is_symlink = link_meta
                .as_ref()
                .map(|lm| lm.file_type().is_symlink())
                .unwrap_or(false);
            let ftype = if is_symlink {
                "symlink"
            } else if meta.is_dir() {
                "dir"
            } else if meta.is_file() {
                "file"
            } else {
                "other"
            };
            m.insert("size".to_string(), Value::String(meta.len().to_string()));
            m.insert("type".to_string(), Value::String(ftype.to_string()));
            m.insert(
                "is_file".to_string(),
                Value::String(meta.is_file().to_string()),
            );
            m.insert(
                "is_dir".to_string(),
                Value::String(meta.is_dir().to_string()),
            );
            m.insert(
                "is_symlink".to_string(),
                Value::String(is_symlink.to_string()),
            );
            m.insert(
                "readonly".to_string(),
                Value::String(meta.permissions().readonly().to_string()),
            );
            m.insert(
                "ctime".to_string(),
                Value::String(sys_time_secs(meta.created())),
            );
            m.insert(
                "mtime".to_string(),
                Value::String(sys_time_secs(meta.modified())),
            );
            m.insert(
                "atime".to_string(),
                Value::String(sys_time_secs(meta.accessed())),
            );

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = meta.permissions().mode() & 0o7777;
                m.insert(
                    "permissions".to_string(),
                    Value::String(format!("{:04o}", mode)),
                );
                m.insert(
                    "attributes".to_string(),
                    Value::String(if meta.permissions().readonly() {
                        "readonly".to_string()
                    } else {
                        "normal".to_string()
                    }),
                );
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                let attrs = meta.file_attributes();
                let mut attr_names = Vec::new();
                if attrs & 0x1 != 0 {
                    attr_names.push("readonly");
                }
                if attrs & 0x2 != 0 {
                    attr_names.push("hidden");
                }
                if attrs & 0x4 != 0 {
                    attr_names.push("system");
                }
                if attrs & 0x20 != 0 {
                    attr_names.push("archive");
                }
                m.insert(
                    "permissions".to_string(),
                    Value::String(if meta.permissions().readonly() {
                        "0444".to_string()
                    } else {
                        "0644".to_string()
                    }),
                );
                m.insert(
                    "attributes".to_string(),
                    Value::String(attr_names.join(",")),
                );
            }

            Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
        }
        Err(e) => Ok(format_io_error("Не удалось получить stat", &path, &e)),
    }
}

fn file_chmod(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>chmod ожидает 2 аргумента (path, mode)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    check_write_clearance(&path, clearance, span)?;
    let mode_val: u32 = match &args[1] {
        Value::String(s) => u32::from_str_radix(s.trim(), 8).map_err(|_| {
            Diagnostic::error(
                ErrorKind::TypeError,
                format!(
                    "Ожидался восьмеричный режим прав (например '644'), получено '{}'",
                    s
                ),
                span,
            )
        })?,
        other => other.as_u64(span)? as u32,
    };

    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return Ok(format_io_error("Файл не найден", &path, &e)),
    };
    let mut perms = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(mode_val);
    }
    #[cfg(not(unix))]
    {
        perms.set_readonly((mode_val & 0o200) == 0);
    }
    match fs::set_permissions(&path, perms) {
        Ok(()) => Ok(ok_val(Value::Void)),
        Err(e) => Ok(format_io_error("Не удалось изменить права", &path, &e)),
    }
}

fn file_set_attrs(args: &[Value], clearance: ClearanceLevel, span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>set_attrs ожидает 2 аргумента (path, attrs)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let attrs = args[1].as_string(span)?.to_lowercase();
    check_write_clearance(&path, clearance, span)?;

    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return Ok(format_io_error("Файл не найден", &path, &e)),
    };
    let mut perms = meta.permissions();
    if attrs.contains("readonly") {
        perms.set_readonly(true);
    } else if attrs.contains("writable") || attrs.contains("normal") {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let cur = perms.mode();
            perms.set_mode(cur | 0o200);
        }
        #[cfg(not(unix))]
        {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
        }
    }
    if let Err(e) = fs::set_permissions(&path, perms) {
        return Ok(format_io_error("Не удалось изменить атрибуты", &path, &e));
    }
    #[cfg(windows)]
    {
        if attrs.contains("hidden") {
            let _ = std::process::Command::new("attrib")
                .args(["+H", &path])
                .output();
        } else if attrs.contains("normal") {
            let _ = std::process::Command::new("attrib")
                .args(["-H", "-S", "-R", &path])
                .output();
        }
    }
    Ok(ok_val(Value::Void))
}

fn extract_mmap_id(val: &Value, span: Span) -> MlgResult<u64> {
    match val {
        Value::MmapHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался дескриптор отображения MmapHandle, получено '{}'", other),
            span,
        )),
    }
}

fn file_mmap_open(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>mmap_open ожидает 1 аргумент (path)",
            span,
        ));
    }
    let path = args[0].as_string(span)?;
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => return Ok(format_io_error("Не удалось открыть для mmap", &path, &e)),
    };
    let mmap = unsafe {
        match Mmap::map(&file) {
            Ok(m) => m,
            Err(e) => return Ok(format_io_error("Не удалось отобразить файл в память", &path, &e)),
        }
    };
    let id = registry.next_id;
    registry.next_id = registry.next_id.saturating_add(1);
    registry.mmaps.insert(id, MmapEntry { mmap, path });
    Ok(ok_val(Value::MmapHandle(id)))
}

fn file_mmap_len(registry: &FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>mmap_len ожидает 1 аргумент (mmap)",
            span,
        ));
    }
    let id = extract_mmap_id(&args[0], span)?;
    let Some(entry) = registry.mmaps.get(&id) else {
        return Ok(io_err(format!("Отображение mmap #{} не найдено или закрыто", id)));
    };
    Ok(ok_val(Value::Int(entry.mmap.len() as i64)))
}

fn file_mmap_read_bytes(registry: &FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>mmap_read_bytes ожидает 3 аргумента (mmap, offset, count)",
            span,
        ));
    }
    let id = extract_mmap_id(&args[0], span)?;
    let offset = args[1].as_i64(span)?;
    let count = args[2].as_i64(span)?;
    if offset < 0 || count < 0 {
        return Ok(io_err("Смещение и размер в mmap_read_bytes должны быть >= 0"));
    }
    let Some(entry) = registry.mmaps.get(&id) else {
        return Ok(io_err(format!("Отображение mmap #{} не найдено", id)));
    };
    let start = offset as usize;
    let len = (count as usize).min(64 * 1024 * 1024);
    let Some(end) = start.checked_add(len) else {
        return Ok(io_err("Переполнение смещения в mmap_read_bytes"));
    };
    if end > entry.mmap.len() {
        return Ok(io_err(format!(
            "Чтение {}..{} выходит за пределы mmap ({} байт)",
            start,
            end,
            entry.mmap.len()
        )));
    }
    Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(
        entry.mmap[start..end].to_vec(),
    )))))
}

fn file_mmap_read_int(
    registry: &FileRegistry,
    args: &[Value],
    width: usize,
    span: Span,
) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("File->>mmap_read_u{} ожидает 2 аргумента (mmap, offset)", width * 8),
            span,
        ));
    }
    let id = extract_mmap_id(&args[0], span)?;
    let offset = args[1].as_i64(span)?;
    if offset < 0 {
        return Ok(io_err("Смещение в mmap не может быть отрицательным"));
    }
    let Some(entry) = registry.mmaps.get(&id) else {
        return Ok(io_err(format!("Отображение mmap #{} не найдено", id)));
    };
    let start = offset as usize;
    let Some(end) = start.checked_add(width) else {
        return Ok(io_err("Переполнение смещения в mmap"));
    };
    if end > entry.mmap.len() {
        return Ok(io_err(format!(
            "Чтение {} байт по смещению {} выходит за пределы файла ({} байт)",
            width,
            start,
            entry.mmap.len()
        )));
    }
    let slice = &entry.mmap[start..end];
    let val = match width {
        1 => Value::U8(slice[0]),
        2 => Value::U16(u16::from_le_bytes([slice[0], slice[1]])),
        4 => Value::U32(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
        8 => Value::U64(u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ])),
        _ => unreachable!(),
    };
    Ok(ok_val(val))
}

fn file_mmap_find(registry: &FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 2 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>mmap_find ожидает 2 аргумента (mmap, pattern)",
            span,
        ));
    }
    let id = extract_mmap_id(&args[0], span)?;
    let pattern = match &args[1] {
        Value::String(s) => s.as_bytes().to_vec(),
        other => other.as_bytes_vec(span)?,
    };
    let Some(entry) = registry.mmaps.get(&id) else {
        return Ok(io_err(format!("Отображение mmap #{} не найдено", id)));
    };
    if pattern.is_empty() {
        return Ok(ok_val(Value::OptionVal(Some(Box::new(Value::Int(0))))));
    }
    let found = entry
        .mmap
        .windows(pattern.len())
        .position(|w| w == pattern.as_slice())
        .map(|pos| Box::new(Value::Int(pos as i64)));
    Ok(ok_val(Value::OptionVal(found)))
}

fn file_mmap_close(registry: &mut FileRegistry, args: &[Value], span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "File->>mmap_close ожидает 1 аргумент (mmap)",
            span,
        ));
    }
    let id = extract_mmap_id(&args[0], span)?;
    if registry.mmaps.remove(&id).is_some() {
        Ok(ok_val(Value::Void))
    } else {
        Ok(io_err(format!("Отображение mmap #{} уже закрыто или не найдено", id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_file_open_modes_flags_and_encodings() {
        let mut reg = FileRegistry::new();
        let tmp_dir = std::env::temp_dir().join(format!("mlg_files_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);
        let p = tmp_dir.join("utf16_test.txt");
        let ps = p.to_string_lossy().to_string();

        let h = match call_file(
            &mut reg,
            "open",
            vec![
                Value::String(ps.clone()),
                Value::String("write".to_string()),
                Value::String("utf-16,truncate".to_string()),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap()
        {
            Value::ResultVal(Ok(v)) => *v,
            other => panic!("unexpected open result: {:?}", other),
        };

        call_file(
            &mut reg,
            "write_text",
            vec![h.clone(), Value::String("Привет!\nСтрока2\n".to_string())],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        call_file(
            &mut reg,
            "close",
            vec![h],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();

        let read_txt = match call_file(
            &mut reg,
            "read_all_text",
            vec![
                Value::String(ps.clone()),
                Value::String("utf-16".to_string()),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap()
        {
            Value::ResultVal(Ok(v)) => v.as_string(Span::unknown()).unwrap(),
            other => panic!("unexpected read result: {:?}", other),
        };
        assert!(read_txt.contains("Привет!"));
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_file_copy_crc_lock_stat_walk_and_sandbox() {
        let mut reg = FileRegistry::new();
        let dir_val = call_file(
            &mut reg,
            "temp_dir",
            vec![Value::String("mlg_suite".to_string())],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        let dir = match dir_val {
            Value::ResultVal(Ok(v)) => v.as_string(Span::unknown()).unwrap(),
            other => panic!("temp_dir failed: {:?}", other),
        };
        let src = Path::new(&dir).join("a.bin").to_string_lossy().to_string();
        let dst = Path::new(&dir).join("b.bin").to_string_lossy().to_string();

        let h = match call_file(
            &mut reg,
            "open",
            vec![
                Value::String(src.clone()),
                Value::String("write".to_string()),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap()
        {
            Value::ResultVal(Ok(v)) => *v,
            _ => unreachable!(),
        };
        call_file(
            &mut reg,
            "lock",
            vec![h.clone(), Value::Bool(true)],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        call_file(
            &mut reg,
            "write_fmt",
            vec![
                h.clone(),
                Value::String("x={} y={}".to_string()),
                Value::Array(Rc::new(RefCell::new(vec![Value::Int(10), Value::Int(20)]))),
            ],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        call_file(
            &mut reg,
            "sync",
            vec![h.clone()],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        call_file(
            &mut reg,
            "unlock",
            vec![h.clone()],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        call_file(
            &mut reg,
            "close",
            vec![h],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();

        let copied = call_file(
            &mut reg,
            "copy",
            vec![Value::String(src.clone()), Value::String(dst.clone())],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(copied, Value::ResultVal(Ok(_))));

        // Отказ remove_dir_all без confirm = true
        let rejected = call_file(
            &mut reg,
            "remove_dir_all",
            vec![Value::String(dir.clone()), Value::Bool(false)],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(rejected, Value::ResultVal(Err(_))));

        // Защита от выхода за пределы песочницы
        let trav = call_path(
            "sandbox_join",
            vec![
                Value::String(dir.clone()),
                Value::String("../evil.txt".to_string()),
            ],
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(trav, Value::ResultVal(Err(_))));

        let removed = call_file(
            &mut reg,
            "remove_dir_all",
            vec![Value::String(dir), Value::Bool(true)],
            ClearanceLevel::User,
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(removed, Value::ResultVal(Ok(_))));
    }
}
