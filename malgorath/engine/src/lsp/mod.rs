use crate::ast::{Stmt, TopLevelItem};
use crate::error::{Diagnostic, Severity, Span};
use crate::lexer;
use crate::parser::Parser;
use crate::typecheck;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::time::{Duration, Instant};

struct PendingDiag {
    uri: String,
    due: Instant,
}

/// Запускает языковой сервер Malgorath (LSP v3.0) на stdio с дебаунсом диагностики.
pub fn run_lsp_server() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut documents: HashMap<String, String> = HashMap::new();
    let mut pending: Option<PendingDiag> = None;

    loop {
        if let Some(ref p) = pending {
            if Instant::now() >= p.due {
                if let Some(text) = documents.get(&p.uri) {
                    publish_diagnostics(&mut writer, &p.uri, text);
                }
                pending = None;
            }
        }

        let msg = match read_lsp_message(&mut reader) {
            Ok(Some(m)) => m,
            Ok(None) | Err(_) => break,
        };

        let response = handle_lsp_message(&msg, &mut documents);

        if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
            match method {
                "textDocument/didOpen" | "textDocument/didSave" => {
                    if let Some(uri) = msg
                        .pointer("/params/textDocument/uri")
                        .and_then(|u| u.as_str())
                    {
                        if let Some(text) = documents.get(uri) {
                            publish_diagnostics(&mut writer, uri, text);
                        }
                        pending = None;
                    }
                }
                "textDocument/didChange" => {
                    if let Some(uri) = msg
                        .pointer("/params/textDocument/uri")
                        .and_then(|u| u.as_str())
                    {
                        pending = Some(PendingDiag {
                            uri: uri.to_string(),
                            due: Instant::now() + Duration::from_millis(120),
                        });
                        if let Some(text) = documents.get(uri) {
                            publish_diagnostics(&mut writer, uri, text);
                            pending = None;
                        }
                    }
                }
                "exit" => break,
                _ => {}
            }
        }

        if let Some(resp) = response {
            let _ = write_lsp_message(&mut writer, &resp);
        }
    }
}

/// Обрабатывает отдельное JSON-RPC сообщение LSP (используется как в сервере, так и в тестах).
pub fn handle_lsp_message(msg: &Value, documents: &mut HashMap<String, String>) -> Option<Value> {
    let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let id = msg.get("id").cloned();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "capabilities": {
                    "textDocumentSync": 1,
                    "completionProvider": {
                        "resolveProvider": false,
                        "triggerCharacters": [">", "#", ":", "@", "~", "."]
                    },
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "documentSymbolProvider": true,
                    "documentFormattingProvider": true
                },
                "serverInfo": {
                    "name": "malgorath-lsp",
                    "version": "3.0.0"
                }
            }
        })),
        "initialized" | "exit" => None,
        "shutdown" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null })),
        "textDocument/didOpen" => {
            if let Some(td) = msg.pointer("/params/textDocument") {
                if let (Some(uri), Some(text)) = (
                    td.get("uri").and_then(|u| u.as_str()),
                    td.get("text").and_then(|t| t.as_str()),
                ) {
                    documents.insert(uri.to_string(), text.to_string());
                }
            }
            None
        }
        "textDocument/didChange" => {
            if let (Some(uri), Some(changes)) = (
                msg.pointer("/params/textDocument/uri")
                    .and_then(|u| u.as_str()),
                msg.pointer("/params/contentChanges")
                    .and_then(|c| c.as_array()),
            ) {
                if let Some(last) = changes.last() {
                    if let Some(text) = last.get("text").and_then(|t| t.as_str()) {
                        documents.insert(uri.to_string(), text.to_string());
                    }
                }
            }
            None
        }
        "textDocument/didSave" => None,
        "textDocument/completion" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let line_idx = msg
                .pointer("/params/position/line")
                .and_then(|l| l.as_u64())
                .unwrap_or(0) as usize;
            let char_idx = msg
                .pointer("/params/position/character")
                .and_then(|c| c.as_u64())
                .unwrap_or(0) as usize;
            let prefix = documents
                .get(uri)
                .map(|doc| get_line_prefix(doc, line_idx, char_idx))
                .unwrap_or_default();
            let items = build_completions(&prefix);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "isIncomplete": false,
                    "items": items
                }
            }))
        }
        "textDocument/hover" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let line_idx = msg
                .pointer("/params/position/line")
                .and_then(|l| l.as_u64())
                .unwrap_or(0) as usize;
            let char_idx = msg
                .pointer("/params/position/character")
                .and_then(|c| c.as_u64())
                .unwrap_or(0) as usize;
            let word = documents
                .get(uri)
                .map(|doc| get_word_at(doc, line_idx, char_idx))
                .unwrap_or_default();
            let result = match lookup_hover(&word) {
                Some(md) => json!({ "contents": { "kind": "markdown", "value": md } }),
                None => Value::Null,
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }))
        }
        "textDocument/definition" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let line_idx = msg
                .pointer("/params/position/line")
                .and_then(|l| l.as_u64())
                .unwrap_or(0) as usize;
            let char_idx = msg
                .pointer("/params/position/character")
                .and_then(|c| c.as_u64())
                .unwrap_or(0) as usize;
            let result = documents
                .get(uri)
                .and_then(|doc| {
                    let word = get_word_at(doc, line_idx, char_idx);
                    find_symbol_definition(doc, &word)
                })
                .map(|span| {
                    let l0 = span.line.saturating_sub(1);
                    let c0 = span.column.saturating_sub(1);
                    json!({
                        "uri": uri,
                        "range": {
                            "start": { "line": l0, "character": c0 },
                            "end": { "line": l0, "character": c0 + span.length }
                        }
                    })
                })
                .unwrap_or(Value::Null);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }))
        }
        "textDocument/documentSymbol" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let symbols = documents
                .get(uri)
                .map(|doc| collect_document_symbols(doc))
                .unwrap_or_default();
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": symbols
            }))
        }
        "textDocument/formatting" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(|u| u.as_str())
                .unwrap_or("");
            let edits = documents
                .get(uri)
                .map(|doc| {
                    let formatted = format_malgorath_source(doc);
                    let line_count = doc.lines().count();
                    vec![json!({
                        "range": {
                            "start": { "line": 0, "character": 0 },
                            "end": { "line": line_count + 1, "character": 0 }
                        },
                        "newText": formatted
                    })]
                })
                .unwrap_or_default();
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": edits
            }))
        }
        _ => id.map(|req_id| {
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": Value::Null
            })
        }),
    }
}

fn read_lsp_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            if let Ok(len) = rest.trim().parse::<usize>() {
                content_length = Some(len);
            }
        }
    }
    let Some(len) = content_length else {
        return Ok(None);
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    let val: Value =
        serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

fn write_lsp_message<W: Write>(writer: &mut W, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_string(msg)?;
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

/// Анализирует исходник с восстановлением после ошибок парсера, возвращая сразу несколько диагностик.
pub fn analyze_source_diagnostics(source: &str) -> Vec<Diagnostic> {
    let tokens = match lexer::tokenize(source) {
        Ok(t) => t,
        Err(diag) => return vec![diag],
    };
    let mut parser = Parser::new(tokens);
    let (program, parse_errors) = parser.parse_program_recovering();
    let mut all = parse_errors;
    if let Some(prog) = program {
        let report = typecheck::check_program(&prog);
        all.extend(report.diagnostics);
    }
    all
}

fn publish_diagnostics<W: Write>(writer: &mut W, uri: &str, source: &str) {
    let diags = analyze_source_diagnostics(source);
    let lsp_diags: Vec<Value> = diags
        .into_iter()
        .map(|d| {
            let line0 = d.span.line.saturating_sub(1);
            let col0 = d.span.column.saturating_sub(1);
            let end_col = col0 + d.span.length.max(1);
            let sev = match d.severity {
                Severity::Error => 1,
                Severity::Warning => 2,
            };
            let msg = if let Some(ref hint) = d.hint {
                format!("{}\nПодсказка: {}", d.message, hint)
            } else {
                d.message
            };
            json!({
                "range": {
                    "start": { "line": line0, "character": col0 },
                    "end": { "line": line0, "character": end_col }
                },
                "severity": sev,
                "source": "malgorath",
                "code": format!("{} [{}]", d.code, d.kind),
                "message": msg
            })
        })
        .collect();

    let notif = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": lsp_diags
        }
    });
    let _ = write_lsp_message(writer, &notif);
}

fn collect_document_symbols(source: &str) -> Vec<Value> {
    let Ok(tokens) = lexer::tokenize(source) else {
        return Vec::new();
    };
    let mut parser = Parser::new(tokens);
    let (Some(program), _) = parser.parse_program_recovering() else {
        return Vec::new();
    };

    let mut symbols = Vec::new();
    for item in &program.items {
        match item {
            TopLevelItem::Rune(r) => {
                let l0 = r.span.line.saturating_sub(1);
                let mut children = Vec::new();
                for f in &r.fields {
                    let fl0 = f.span.line.saturating_sub(1);
                    children.push(json!({
                        "name": f.name,
                        "detail": f.ty.display_name(),
                        "kind": 8,
                        "range": {
                            "start": { "line": fl0, "character": 0 },
                            "end": { "line": fl0, "character": f.name.len() + 20 }
                        },
                        "selectionRange": {
                            "start": { "line": fl0, "character": 0 },
                            "end": { "line": fl0, "character": f.name.len() }
                        }
                    }));
                }
                for m in &r.methods {
                    let ml0 = m.span.line.saturating_sub(1);
                    children.push(json!({
                        "name": m.name,
                        "detail": format!("seal -> {}", m.return_type.display_name()),
                        "kind": 6,
                        "range": {
                            "start": { "line": ml0, "character": 0 },
                            "end": { "line": ml0, "character": m.name.len() + 20 }
                        },
                        "selectionRange": {
                            "start": { "line": ml0, "character": 0 },
                            "end": { "line": ml0, "character": m.name.len() }
                        }
                    }));
                }
                symbols.push(json!({
                    "name": r.name,
                    "detail": "rune",
                    "kind": 5,
                    "range": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": r.name.len() + 10 }
                    },
                    "selectionRange": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": r.name.len() }
                    },
                    "children": children
                }));
            }
            TopLevelItem::Seal(s) => {
                let l0 = s.span.line.saturating_sub(1);
                symbols.push(json!({
                    "name": s.name,
                    "detail": format!("seal -> {}", s.return_type.display_name()),
                    "kind": 12,
                    "range": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": s.name.len() + 20 }
                    },
                    "selectionRange": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": s.name.len() }
                    }
                }));
            }
            TopLevelItem::Stmt(Stmt::VarDecl { name, ty, span, .. }) => {
                let l0 = span.line.saturating_sub(1);
                symbols.push(json!({
                    "name": name,
                    "detail": ty.display_name(),
                    "kind": 13,
                    "range": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": name.len() + 10 }
                    },
                    "selectionRange": {
                        "start": { "line": l0, "character": 0 },
                        "end": { "line": l0, "character": name.len() }
                    }
                }));
            }
            TopLevelItem::Stmt(_) => {}
        }
    }
    symbols
}

fn find_symbol_definition(source: &str, name: &str) -> Option<Span> {
    if name.is_empty() {
        return None;
    }
    let tokens = lexer::tokenize(source).ok()?;
    let mut parser = Parser::new(tokens);
    let (Some(program), _) = parser.parse_program_recovering() else {
        return None;
    };

    for item in &program.items {
        match item {
            TopLevelItem::Rune(r) => {
                if r.name == name {
                    return Some(r.span);
                }
                for f in &r.fields {
                    if f.name == name {
                        return Some(f.span);
                    }
                }
                for m in &r.methods {
                    if m.name == name {
                        return Some(m.span);
                    }
                }
            }
            TopLevelItem::Seal(s) => {
                if s.name == name {
                    return Some(s.span);
                }
                for p in &s.params {
                    if p.name == name {
                        return Some(p.span);
                    }
                }
                if let Some(sp) = find_var_in_stmts(&s.body, name) {
                    return Some(sp);
                }
            }
            TopLevelItem::Stmt(st) => {
                if let Some(sp) = find_var_in_stmts(std::slice::from_ref(st), name) {
                    return Some(sp);
                }
            }
        }
    }
    None
}

fn find_var_in_stmts(stmts: &[Stmt], name: &str) -> Option<Span> {
    for st in stmts {
        match st {
            Stmt::VarDecl {
                name: vname, span, ..
            } if vname == name => return Some(*span),
            Stmt::Branch {
                then_body,
                otherwise_body,
                ..
            } => {
                if let Some(sp) = find_var_in_stmts(then_body, name) {
                    return Some(sp);
                }
                if let Some(eb) = otherwise_body {
                    if let Some(sp) = find_var_in_stmts(eb, name) {
                        return Some(sp);
                    }
                }
            }
            Stmt::Loopforge { body, .. } | Stmt::ArenaForge { body, .. } => {
                if let Some(sp) = find_var_in_stmts(body, name) {
                    return Some(sp);
                }
            }
            Stmt::ForgeTry {
                try_body,
                faults,
                finally_body,
                ..
            } => {
                if let Some(sp) = find_var_in_stmts(try_body, name) {
                    return Some(sp);
                }
                for f in faults {
                    if let Some(sp) = find_var_in_stmts(&f.body, name) {
                        return Some(sp);
                    }
                }
                if let Some(fb) = finally_body {
                    if let Some(sp) = find_var_in_stmts(fb, name) {
                        return Some(sp);
                    }
                }
            }
            Stmt::Match { arms, .. } => {
                for a in arms {
                    if let Some(sp) = find_var_in_stmts(&a.body, name) {
                        return Some(sp);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Базовый форматтер исходного кода Malgorath v3.0 (выравнивание отступов блоков).
pub fn format_malgorath_source(source: &str) -> String {
    let mut out = String::new();
    let mut indent_level: usize = 0;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }

        let starts_closing = trimmed.starts_with("}>")
            || trimmed.starts_with('}')
            || trimmed.starts_with(')')
            || trimmed.starts_with("else")
            || trimmed.starts_with("otherwise");
        if starts_closing {
            indent_level = indent_level.saturating_sub(1);
        }

        out.push_str(&"    ".repeat(indent_level));
        out.push_str(trimmed);
        out.push('\n');

        let opens = trimmed.ends_with("<{")
            || trimmed.ends_with('{')
            || trimmed.ends_with("::")
            || (trimmed.ends_with('(') && !trimmed.contains(')'));
        let self_closing = trimmed.contains("<{") && trimmed.contains("}>");
        if (opens && !self_closing)
            || (starts_closing && (trimmed.ends_with('{') || trimmed.ends_with("<{")))
        {
            indent_level += 1;
        }
    }
    out
}

fn get_line_prefix(doc: &str, line_idx: usize, char_idx: usize) -> String {
    if let Some(line) = doc.lines().nth(line_idx) {
        line.chars().take(char_idx).collect()
    } else {
        String::new()
    }
}

fn get_word_at(doc: &str, line_idx: usize, char_idx: usize) -> String {
    let Some(line) = doc.lines().nth(line_idx) else {
        return String::new();
    };
    let chars: Vec<char> = line.chars().collect();
    let idx = char_idx.min(chars.len());
    let mut start = idx;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let mut end = idx;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    chars[start..end].iter().collect()
}

fn item(label: &str, kind: u32, detail: &str, insert: &str) -> Value {
    json!({
        "label": label,
        "kind": kind,
        "detail": detail,
        "insertText": insert,
        "insertTextFormat": 2
    })
}

fn build_completions(prefix: &str) -> Vec<Value> {
    if prefix.ends_with("File->>") {
        return vec![
            item(
                "open",
                2,
                "File->>open(path, mode): result<FileHandle, IoError>",
                "open(${1:path}, \"${2:read}\")",
            ),
            item(
                "close",
                2,
                "File->>close(handle): result<void, IoError>",
                "close(${1:h})",
            ),
            item(
                "read_all_text",
                2,
                "File->>read_all_text(path): result<string, IoError>",
                "read_all_text(${1:path})",
            ),
            item(
                "read_line",
                2,
                "File->>read_line(handle): result<option<string>, IoError>",
                "read_line(${1:h})",
            ),
            item(
                "read_bytes",
                2,
                "File->>read_bytes(handle, count): result<bytes, IoError>",
                "read_bytes(${1:h}, ${2:64})",
            ),
            item(
                "write_text",
                2,
                "File->>write_text(handle, text): result<int, IoError>",
                "write_text(${1:h}, ${2:text})",
            ),
            item(
                "write_bytes",
                2,
                "File->>write_bytes(handle, bytes): result<int, IoError>",
                "write_bytes(${1:h}, ${2:data})",
            ),
            item(
                "flush",
                2,
                "File->>flush(handle): result<void, IoError>",
                "flush(${1:h})",
            ),
            item(
                "seek",
                2,
                "File->>seek(handle, offset, origin): result<int, IoError>",
                "seek(${1:h}, ${2:0}, \"${3:start}\")",
            ),
            item(
                "tell",
                2,
                "File->>tell(handle): result<int, IoError>",
                "tell(${1:h})",
            ),
            item(
                "size",
                2,
                "File->>size(handle_or_path): result<int, IoError>",
                "size(${1:target})",
            ),
            item(
                "patch_bytes",
                2,
                "File->>patch_bytes(path, offset, bytes [, no_backup]): result<void, IoError>",
                "patch_bytes(${1:path}, ${2:0}, ${3:bytes})",
            ),
            item(
                "find_bytes",
                2,
                "File->>find_bytes(handle, pattern): result<option<int>, IoError>",
                "find_bytes(${1:h}, ${2:pattern})",
            ),
            item(
                "read_header",
                2,
                "File->>read_header(path): result<map<string, string>, IoError> (PE/ELF/ZIP/PNG)",
                "read_header(${1:path})",
            ),
            item(
                "exists",
                2,
                "File->>exists(path): result<bool, IoError>",
                "exists(${1:path})",
            ),
            item(
                "delete",
                2,
                "File->>delete(path): result<void, IoError>",
                "delete(${1:path})",
            ),
            item(
                "copy",
                2,
                "File->>copy(src, dst): result<int, IoError>",
                "copy(${1:src}, ${2:dst})",
            ),
            item(
                "move",
                2,
                "File->>move(src, dst): result<void, IoError>",
                "move(${1:src}, ${2:dst})",
            ),
            item(
                "create_dir",
                2,
                "File->>create_dir(path): result<void, IoError>",
                "create_dir(${1:path})",
            ),
            item(
                "list_dir",
                2,
                "File->>list_dir(path): result<array<string>, IoError>",
                "list_dir(${1:path})",
            ),
            item(
                "metadata",
                2,
                "File->>metadata(path): result<map<string, string>, IoError>",
                "metadata(${1:path})",
            ),
        ];
    }
    if prefix.ends_with("Path->>") {
        return vec![
            item(
                "join",
                2,
                "Path->>join(a, b): string",
                "join(${1:a}, ${2:b})",
            ),
            item(
                "parent",
                2,
                "Path->>parent(path): string",
                "parent(${1:path})",
            ),
            item(
                "extension",
                2,
                "Path->>extension(path): string",
                "extension(${1:path})",
            ),
            item(
                "normalize",
                2,
                "Path->>normalize(path): string",
                "normalize(${1:path})",
            ),
        ];
    }
    if prefix.ends_with("Win->>") || prefix.ends_with("Win32->>") || prefix.ends_with("Win64->>") {
        return vec![
            item(
                "os_info",
                2,
                "Информация о системе, разрядности и WOW64",
                "os_info()",
            ),
            item("arch", 2, "Строка архитектуры текущей библиотеки", "arch()"),
            item(
                "is_windows",
                2,
                "Возвращает true, если программа запущена в Windows",
                "is_windows()",
            ),
            item(
                "env_get",
                2,
                "Чтение переменной окружения: option<string>",
                "env_get(\"${1:PATH}\")",
            ),
            item(
                "env_set",
                2,
                "Установка переменной окружения [purity: sys]",
                "env_set(\"${1:KEY}\", \"${2:VAL}\")",
            ),
            item("current_dir", 2, "Текущий рабочий каталог", "current_dir()"),
            item(
                "set_current_dir",
                2,
                "Смена рабочего каталога [purity: sys]",
                "set_current_dir(${1:path})",
            ),
            item(
                "sleep",
                2,
                "Пауза в миллисекундах [purity: sys]",
                "sleep(${1:100})",
            ),
            item("tick_ms", 2, "Время работы программы в мс", "tick_ms()"),
            item("unix_ms", 2, "Текущее время Unix в мс", "unix_ms()"),
            item(
                "exec",
                2,
                "Запуск программы [purity: sys, clearance: kernel]",
                "exec(${1:program}, [${2}])",
            ),
            item(
                "exec_capture",
                2,
                "Запуск с захватом вывода [purity: sys, clearance: kernel]",
                "exec_capture(${1:program}, [${2}])",
            ),
            item(
                "reg_read",
                2,
                "Чтение реестра Windows [HKLM требует root]",
                "reg_read(\"HKCU\", ${1:subkey}, ${2:name})",
            ),
            item(
                "reg_write",
                2,
                "Запись в реестр Windows [HKLM требует root]",
                "reg_write(\"HKCU\", ${1:subkey}, ${2:name}, ${3:value})",
            ),
            item(
                "clipboard_get",
                2,
                "Чтение буфера обмена Windows [purity: sys]",
                "clipboard_get()",
            ),
            item(
                "clipboard_set",
                2,
                "Запись в буфер обмена Windows [purity: sys]",
                "clipboard_set(${1:text})",
            ),
            item(
                "uptime",
                2,
                "Win->>uptime(): int - время работы системы в секундах",
                "uptime()",
            ),
            item(
                "hardware_specs",
                2,
                "Win->>hardware_specs(): map<string, string> - характеристики ПК",
                "hardware_specs()",
            ),
            item(
                "process_list",
                2,
                "Win->>process_list(): array<map<string, string>> - процессы",
                "process_list()",
            ),
        ];
    }
    if prefix.ends_with("Time->>") || prefix.ends_with("Time.") {
        return vec![
            item(
                "sleep",
                2,
                "Time->>sleep(seconds): void - пауза в секундах",
                "sleep(${1:1.0})",
            ),
            item(
                "now",
                2,
                "Time->>now(): double - текущее Unix-время в секундах",
                "now()",
            ),
            item(
                "now_ms",
                2,
                "Time->>now_ms(): int - текущее Unix-время в мс",
                "now_ms()",
            ),
            item(
                "elapsed",
                2,
                "Time->>elapsed(start): double - прошло секунд",
                "elapsed(${1:start})",
            ),
            item(
                "start_stopwatch",
                2,
                "Time->>start_stopwatch(): int - запустить секундомер",
                "start_stopwatch()",
            ),
            item(
                "elapsed_stopwatch",
                2,
                "Time->>elapsed_stopwatch(id): double",
                "elapsed_stopwatch(${1:id})",
            ),
            item(
                "stop_stopwatch",
                2,
                "Time->>stop_stopwatch(id): double",
                "stop_stopwatch(${1:id})",
            ),
            item(
                "reset_stopwatch",
                2,
                "Time->>reset_stopwatch(id): double",
                "reset_stopwatch(${1:id})",
            ),
            item(
                "local_datetime",
                2,
                "Time->>local_datetime(): string [Time + Win]",
                "local_datetime()",
            ),
            item(
                "local_info",
                2,
                "Time->>local_info(): map<string, string> [Time + Win]",
                "local_info()",
            ),
            item("date", 2, "Time->>date(): string [Time + Win]", "date()"),
            item("time", 2, "Time->>time(): string [Time + Win]", "time()"),
            item(
                "timezone",
                2,
                "Time->>timezone(): string [Time + Win]",
                "timezone()",
            ),
            item(
                "weekday",
                2,
                "Time->>weekday(): string [Time + Win]",
                "weekday()",
            ),
            item(
                "format",
                2,
                "Time->>format(pattern, ts?): string",
                "format(\"${1:%Y-%m-%d %H:%M:%S}\")",
            ),
            item(
                "add_days",
                2,
                "Time->>add_days(ts, days): double",
                "add_days(${1:ts}, ${2:1})",
            ),
            item(
                "diff_days",
                2,
                "Time->>diff_days(a, b): double",
                "diff_days(${1:a}, ${2:b})",
            ),
            item(
                "diff_seconds",
                2,
                "Time->>diff_seconds(a, b): double",
                "diff_seconds(${1:a}, ${2:b})",
            ),
        ];
    }
    if prefix.ends_with("OS->>") || prefix.ends_with("OS.") {
        return vec![
            item(
                "is_admin",
                2,
                "OS->>is_admin(): bool [clearance: root]",
                "is_admin()",
            ),
            item(
                "uptime",
                2,
                "OS->>uptime(): int [clearance: root]",
                "uptime()",
            ),
            item(
                "start",
                2,
                "OS->>start(script_path): result<int, SystemError>",
                "start(\"${1:script.mlg}\")",
            ),
            item(
                "run",
                2,
                "OS->>run(program, args, wait): result<map<string, string>, SystemError>",
                "run(\"${1:cmd}\", [${2}], true)",
            ),
            item(
                "exec",
                2,
                "OS->>exec(program, args): result<int, SystemError>",
                "exec(\"${1:cmd}\", [${2}])",
            ),
            item(
                "open_path",
                2,
                "OS->>open_path(path): result<void, SystemError>",
                "open_path(\"${1:path}\")",
            ),
            item(
                "download",
                2,
                "OS->>download(url, dest, max_bytes): result<int, SystemError>",
                "download(\"${1:url}\", \"${2:file}\", 1048576)",
            ),
            item(
                "process_list",
                2,
                "OS->>process_list(): result<array<map<string, string>>, SystemError>",
                "process_list()",
            ),
            item(
                "find_process",
                2,
                "OS->>find_process(query): result<array<map<string, string>>, SystemError>",
                "find_process(\"${1:name}\")",
            ),
            item(
                "kill_process",
                2,
                "OS->>kill_process(pid, confirm): result<void, SystemError>",
                "kill_process(${1:pid}, true)",
            ),
            item(
                "env_get",
                2,
                "OS->>env_get(key): option<string>",
                "env_get(\"${1:PATH}\")",
            ),
            item(
                "env_set",
                2,
                "OS->>env_set(key, val): result<void, SystemError>",
                "env_set(\"${1:KEY}\", \"${2:VAL}\")",
            ),
            item(
                "service_status",
                2,
                "OS->>service_status(name): result<string, SystemError>",
                "service_status(\"${1:svc}\")",
            ),
            item(
                "set_audit_log",
                2,
                "OS->>set_audit_log(path): result<void, SystemError>",
                "set_audit_log(\"${1:os_audit.log}\")",
            ),
        ];
    }
    if prefix.ends_with("Bytes->>") {
        return vec![
            item(
                "new",
                2,
                "Bytes->>new(cap): bytes - создать буфер байтов",
                "new(${1:16})",
            ),
            item(
                "from_string",
                2,
                "Bytes->>from_string(s): bytes - строка в UTF-8 байты",
                "from_string(${1:s})",
            ),
            item(
                "from_array",
                2,
                "Bytes->>from_array(arr): bytes - массив байтов в буфер",
                "from_array(${1:arr})",
            ),
        ];
    }
    if prefix.ends_with("Map->>") {
        return vec![item(
            "new",
            2,
            "Map->>new(): map<string, any> - создать пустой словарь",
            "new()",
        )];
    }
    if prefix.ends_with("Algebra->>") {
        return vec![
            item(
                "solve_linear",
                2,
                "Algebra->>solve_linear(A, b): array<double> - решить СЛАУ",
                "solve_linear(${1:A}, ${2:b})",
            ),
            item(
                "solve_quadratic",
                2,
                "Algebra->>solve_quadratic(a, b, c): array<complex>",
                "solve_quadratic(${1:a}, ${2:b}, ${3:c})",
            ),
            item(
                "solve_cubic",
                2,
                "Algebra->>solve_cubic(a, b, c, d): array<complex>",
                "solve_cubic(${1:a}, ${2:b}, ${3:c}, ${4:d})",
            ),
            item(
                "mat_add",
                2,
                "Algebra->>mat_add(A, B): matrix",
                "mat_add(${1:A}, ${2:B})",
            ),
            item(
                "mat_mul",
                2,
                "Algebra->>mat_mul(A, B): matrix",
                "mat_mul(${1:A}, ${2:B})",
            ),
            item(
                "mat_transpose",
                2,
                "Algebra->>mat_transpose(A): matrix",
                "mat_transpose(${1:A})",
            ),
            item(
                "mat_det",
                2,
                "Algebra->>mat_det(A): double - определитель матрицы",
                "mat_det(${1:A})",
            ),
            item(
                "mat_inv",
                2,
                "Algebra->>mat_inv(A): matrix - обратная матрица",
                "mat_inv(${1:A})",
            ),
            item(
                "mat_rank",
                2,
                "Algebra->>mat_rank(A): int - ранг матрицы",
                "mat_rank(${1:A})",
            ),
            item(
                "mat_trace",
                2,
                "Algebra->>mat_trace(A): double - след матрицы",
                "mat_trace(${1:A})",
            ),
            item(
                "mat_identity",
                2,
                "Algebra->>mat_identity(n): matrix - единичная матрица",
                "mat_identity(${1:3})",
            ),
            item(
                "mat_eigenvalues",
                2,
                "Algebra->>mat_eigenvalues(A): array<complex>",
                "mat_eigenvalues(${1:A})",
            ),
            item(
                "mat_eigenvectors",
                2,
                "Algebra->>mat_eigenvectors(A): matrix",
                "mat_eigenvectors(${1:A})",
            ),
            item(
                "dot",
                2,
                "Algebra->>dot(u, v): double - скалярное произведение",
                "dot(${1:u}, ${2:v})",
            ),
            item(
                "cross",
                2,
                "Algebra->>cross(u, v): vector3 - векторное произведение",
                "cross(${1:u}, ${2:v})",
            ),
            item(
                "norm",
                2,
                "Algebra->>norm(v): double - длина вектора",
                "norm(${1:v})",
            ),
            item(
                "normalize",
                2,
                "Algebra->>normalize(v) - нормирование вектора",
                "normalize(${1:v})",
            ),
            item(
                "is_prime",
                2,
                "Algebra->>is_prime(n): bool - проверка на простоту",
                "is_prime(${1:n})",
            ),
            item(
                "factorize",
                2,
                "Algebra->>factorize(n): array<int> - простые множители",
                "factorize(${1:n})",
            ),
            item(
                "big_mul",
                2,
                "Algebra->>big_mul(a, b): string - длинное умножение",
                "big_mul(\"${1:a}\", \"${2:b}\")",
            ),
            item(
                "frac_add",
                2,
                "Algebra->>frac_add(a, b): array<int> - сложение дробей",
                "frac_add(${1:a}, ${2:b})",
            ),
            item(
                "mean",
                2,
                "Algebra->>mean(xs): double - среднее массива",
                "mean(${1:xs})",
            ),
        ];
    }
    if prefix.ends_with("Geometry->>") {
        return vec![
            item(
                "distance2d",
                2,
                "Geometry->>distance2d(p1, p2): double",
                "distance2d(${1:p1}, ${2:p2})",
            ),
            item(
                "distance3d",
                2,
                "Geometry->>distance3d(p1, p2): double",
                "distance3d(${1:p1}, ${2:p2})",
            ),
            item(
                "angle2d",
                2,
                "Geometry->>angle2d(u, v): double",
                "angle2d(${1:u}, ${2:v})",
            ),
            item(
                "angle3d",
                2,
                "Geometry->>angle3d(u, v): double",
                "angle3d(${1:u}, ${2:v})",
            ),
            item(
                "triangle_area",
                2,
                "Geometry->>triangle_area(a, b, c): double",
                "triangle_area(${1:a}, ${2:b}, ${3:c})",
            ),
            item(
                "polygon_area",
                2,
                "Geometry->>polygon_area(points): double",
                "polygon_area(${1:points})",
            ),
            item(
                "convex_hull",
                2,
                "Geometry->>convex_hull(points): array<vector2>",
                "convex_hull(${1:points})",
            ),
            item(
                "point_in_polygon",
                2,
                "Geometry->>point_in_polygon(p, poly): bool",
                "point_in_polygon(${1:p}, ${2:poly})",
            ),
            item(
                "intersect_segments",
                2,
                "Geometry->>intersect_segments(a1, a2, b1, b2)",
                "intersect_segments(${1:a1}, ${2:a2}, ${3:b1}, ${4:b2})",
            ),
            item(
                "volume_sphere",
                2,
                "Geometry->>volume_sphere(r): double",
                "volume_sphere(${1:r})",
            ),
            item(
                "rotate2d",
                2,
                "Geometry->>rotate2d(p, angle): vector2",
                "rotate2d(${1:p}, ${2:angle})",
            ),
        ];
    }
    if prefix.ends_with("Calculus->>") {
        return vec![
            item(
                "diff",
                2,
                "Calculus->>diff(fn, x, h): double - производная",
                "diff(${1:fn}, ${2:x}, ${3:0.0001})",
            ),
            item(
                "integrate",
                2,
                "Calculus->>integrate(fn, a, b, steps, \"simpson\"): double",
                "integrate(${1:fn}, ${2:a}, ${3:b}, ${4:1000}, \"${5:simpson}\")",
            ),
            item(
                "poly_roots",
                2,
                "Calculus->>poly_roots(coeffs): array<complex>",
                "poly_roots(${1:coeffs})",
            ),
            item(
                "solve_ode",
                2,
                "Calculus->>solve_ode(fn, x0, y0, x_end, steps, \"rk4\")",
                "solve_ode(${1:fn}, ${2:x0}, ${3:y0}, ${4:x_end}, ${5:100}, \"${6:rk4}\")",
            ),
            item(
                "solve_ode_final",
                2,
                "Calculus->>solve_ode_final(fn, x0, y0, x_end, steps, \"rk4\"): double",
                "solve_ode_final(${1:fn}, ${2:x0}, ${3:y0}, ${4:x_end}, ${5:100}, \"${6:rk4}\")",
            ),
        ];
    }
    if prefix.ends_with("Complex->>") {
        return vec![
            item(
                "new",
                2,
                "Complex->>new(re, im): complex",
                "new(${1:re}, ${2:im})",
            ),
            item(
                "from_polar",
                2,
                "Complex->>from_polar(r, theta): complex",
                "from_polar(${1:r}, ${2:theta})",
            ),
            item(
                "modulus",
                2,
                "Complex->>modulus(z): double",
                "modulus(${1:z})",
            ),
            item(
                "argument",
                2,
                "Complex->>argument(z): double",
                "argument(${1:z})",
            ),
            item(
                "to_polar",
                2,
                "Complex->>to_polar(z): vector2",
                "to_polar(${1:z})",
            ),
            item(
                "fft",
                2,
                "Complex->>fft(signal): array<complex> - БПФ сигнала",
                "fft(${1:signal})",
            ),
        ];
    }
    if prefix.ends_with("SystemCore->>") {
        return vec![
            item(
                "cpu_info",
                2,
                "SystemCore->>cpu_info() [требует kernel]",
                "cpu_info()",
            ),
            item(
                "ram_info",
                2,
                "SystemCore->>ram_info() [требует kernel]",
                "ram_info()",
            ),
            item(
                "disk_info",
                2,
                "SystemCore->>disk_info() [требует kernel]",
                "disk_info()",
            ),
            item(
                "process_memory",
                2,
                "SystemCore->>process_memory(): int [требует kernel]",
                "process_memory()",
            ),
            item(
                "process_pid",
                2,
                "SystemCore->>process_pid(): int [требует kernel]",
                "process_pid()",
            ),
            item(
                "inspect_system_dir",
                2,
                "SystemCore->>inspect_system_dir(path) [требует root]",
                "inspect_system_dir(${1:path})",
            ),
        ];
    }
    if prefix.ends_with("System->>") {
        return vec![
            item(
                "echo",
                2,
                "System->>echo(args...): void - вывод с переводом строки",
                "echo(${1:msg})",
            ),
            item(
                "echoln",
                2,
                "System->>echoln(args...): void - вывод строки",
                "echoln(${1:msg})",
            ),
            item(
                "write",
                2,
                "System->>write(args...): void - вывод без перевода строки",
                "write(${1:msg})",
            ),
            item(
                "input",
                2,
                "System->>input(prompt?): string - ввод строки с подсказкой",
                "input(\"${1:Введите значение: }\")",
            ),
            item(
                "input_int",
                2,
                "System->>input_int(prompt?, retry?): int - ввод целого числа",
                "input_int(\"${1:Введите целое число: }\")",
            ),
            item(
                "input_double",
                2,
                "System->>input_double(prompt?, retry?): double - ввод дробного числа",
                "input_double(\"${1:Введите число: }\")",
            ),
            item(
                "input_bool",
                2,
                "System->>input_bool(prompt?, retry?): bool - ввод да/нет",
                "input_bool(\"${1:Продолжить? (да/нет): }\")",
            ),
            item(
                "read_line",
                2,
                "System->>read_line(): string - чтение строки из консоли",
                "read_line()",
            ),
            item(
                "read_int",
                2,
                "System->>read_int(): result<int, ParseError>",
                "read_int()",
            ),
            item(
                "read_double",
                2,
                "System->>read_double(): result<double, ParseError>",
                "read_double()",
            ),
            item(
                "format",
                2,
                "System->>format(template, args...): string",
                "format(\"${1:{}}\", ${2:val})",
            ),
            item(
                "set_color",
                2,
                "System->>set_color(name): void (red/green/yellow/cyan...)",
                "set_color(\"${1:green}\")",
            ),
            item(
                "reset_color",
                2,
                "System->>reset_color(): void - сброс цвета",
                "reset_color()",
            ),
            item(
                "clear",
                2,
                "System->>clear(): void - очистка экрана",
                "clear()",
            ),
            item(
                "args",
                2,
                "System->>args(): array<string> - аргументы командной строки",
                "args()",
            ),
            item(
                "exit",
                2,
                "System->>exit(code): void - завершить с кодом возврата",
                "exit(${1:0})",
            ),
            item(
                "math_sin",
                2,
                "System->>math_sin(x): double",
                "math_sin(${1:x})",
            ),
            item(
                "math_cos",
                2,
                "System->>math_cos(x): double",
                "math_cos(${1:x})",
            ),
            item(
                "math_sqrt",
                2,
                "System->>math_sqrt(x): double",
                "math_sqrt(${1:x})",
            ),
            item(
                "math_exp",
                2,
                "System->>math_exp(x): double",
                "math_exp(${1:x})",
            ),
            item(
                "math_ln",
                2,
                "System->>math_ln(x): double",
                "math_ln(${1:x})",
            ),
        ];
    }

    vec![
        item("forge::entry", 14, "Обязательный заголовок входа программы", "forge::entry[\"${1:program_name}\"];"),
        item("#[lang(3.0)]", 14, "Директива версии языка Malgorath v3.0", "#[lang(3.0)]"),
        item("vault::bind", 14, "Подключение модулей стандартной библиотеки", "vault<Program@1.0, System@1.0>::bind;"),
        item("#[clearance(user)]", 14, "Уровень допуска программы (user | kernel | root)", "#[clearance(${1:user})]"),
        item("#[budget(N)]", 14, "Потолок вычислительной стоимости программы", "#[budget(${1:100})]"),
        item("if / else", 14, "Условное ветвление Malgorath v3.0", "if (${1:cond}) <{\n\t$0\n}> else <{\n\t\n}>;"),
        item("for", 14, "Цикл перебора коллекции for item in arr", "for ${1:item} in ${2:collection} <{\n\t$0\n}>;"),
        item("while", 14, "Цикл с предусловием while", "while (${1:cond}) <{\n\t$0\n}>;"),
        item("match", 14, "Сопоставление с образцом match", "match (${1:val}) <{\n\tcase Some(${2:v}) => <{ $0 }>\n\tcase None => <{ }>\n}>;"),
        item("rune", 7, "Объявление класса rune с полями и методами", "rune ${1:ClassName}(in ${2:arg}: ${3:int}) {\n\topen<mut> ${4:field}: ${3:int};\n} ::end[${1:ClassName}];"),
        item("seal", 3, "Объявление функции seal с контрактом purity и depth", "seal[purity: ${1:pure}, depth: ${2:16}] ${3:FuncName}(in ${4:x}: ${5:double}): ${5:double} <{\n\tseal_return ${4:x};\n}> ::end[${3:FuncName}];"),
        item("forge_try", 14, "Обработка ошибок ::fault и ::finally_forge", "forge_try <{\n\t$0\n}> ::fault(e: ${1:SystemError}) <{\n\tSystem->>echo(e->>message());\n}> ::seal_err;"),
        item("cast", 14, "Явное приведение типа cast<T>(x)", "cast<${1:double}>(${2:expr})"),
        item("System", 9, "Встроенный модуль консоли и ввода", "System->>"),
        item("Time", 9, "Время, паузы sleep, секундомер и дата (Time@1.0)", "Time->>"),
        item("OS", 9, "Управление ОС, процессами и скриптами [требует root] (OS@1.0)", "OS->>"),
        item("File", 9, "Файловая система и работа с байтами/заголовками (Files@1.0)", "File->>"),
        item("Path", 9, "Работа с путями файловой системы (Files@1.0)", "Path->>"),
        item("Win", 9, "Универсальный системный модуль (Win@1.0)", "Win->>"),
        item("Win64", 9, "Системный модуль строго для 64-бит (Win64@1.0)", "Win64->>"),
        item("Win32", 9, "Системный модуль строго для 32-бит (Win32@1.0)", "Win32->>"),
        item("Bytes", 9, "Буфер байтов", "Bytes->>"),
        item("Map", 9, "Ассоциативный словарь", "Map->>"),
        item("Algebra", 9, "Линейная алгебра, матрицы, дроби, статистика", "Algebra->>"),
        item("Geometry", 9, "Геометрия 2D/3D, оболочки и пересечения", "Geometry->>"),
        item("Calculus", 9, "Дифференцирование, интегралы, многочлены и ОДУ", "Calculus->>"),
        item("Complex", 9, "Комплексные числа и БПФ", "Complex->>"),
        item("SystemCore", 9, "Диагностика ОС [требует kernel]", "SystemCore->>"),
    ]
}

fn lookup_hover(word: &str) -> Option<&'static str> {
    match word {
        "forge" => Some("**`forge::entry[\"имя\"];`** - обязательная точка входа программы Malgorath."),
        "vault" => Some("**`vault<Program@1.0, System@1.0>::bind;`** - подключение библиотек (Win, Files, Time, OS, Algebra и др.)."),
        "budget" => Some("**`#[budget(N)]`** - лимит статической стоимости `~cost(M)` и времени исполнения цикла в рантайме."),
        "if" | "branch" => Some("**`if (условие) <{ ... }> else <{ ... }>;`** или **`branch (условие: ...) ::end[branch];`** - ветвление."),
        "for" | "while" | "loop" | "loopforge" => Some("**Циклы v3.0:** `for x in arr <{ ... }>;`, `while (cond) <{ ... }>;`, `loop <{ ... }>;`, `loopforge#counted`."),
        "match" => Some("**`match (значение) <{ case Образец => <{ ... }> }>;`** - сопоставление с образцом для `option`, `result` и значений."),
        "rune" => Some("**`rune Имя(...) { ... } ::end[Имя];`** - класс с полями и методами (вызов через `.` или `->>`)."),
        "seal" => Some("**`seal[purity: pure|io|sys, depth: N] Имя(...): Тип <{ ... }> ::end[Имя];`** - функция (объявленная функция должна быть вызвана явно)."),
        "arena_forge" => Some("**`arena_forge pool <{ ... }> ::purge[pool];`** - вручную управляемый блок памяти для `~mem(arena)`."),
        "cast" => Some("**`cast<Тип>(выражение)`** - явное приведение типа; неявное смешение типов запрещено."),
        "Time" => Some("**`Time`** (`Time@1.0`) - паузы `sleep`, секундомеры, арифметика времени и дата (`Time` + `Win`)."),
        "OS" => Some("**`OS`** (`OS@1.0`) - запуск программ/скриптов `start`, процессы, реестр, службы [требует `#[clearance(root)]` и прав администратора]."),
        "File" => Some("**`File`** (`Files@1.0` / `Win@1.0`) - безопасная работа с файлами, построчное чтение, блокировки, заголовки."),
        "Path" => Some("**`Path`** (`Files@1.0`) - `join`, `parent`, `extension`, `normalize`, `abs`, `rel`, `sandbox_join`."),
        "Win" => Some("**`Win`** (`Win@1.0`) - универсальный системный модуль (32/64-бит, `uptime`, `hardware_specs`, `process_list`)."),
        "Win64" => Some("**`Win64`** (`Win64@1.0`) - модуль строго для 64-битных ОС; иначе ошибка `ArchitectureError`."),
        "Win32" => Some("**`Win32`** (`Win32@1.0`) - модуль строго для 32-битных систем или систем с WOW64."),
        "Algebra" => Some("**`Algebra`** - матрицы, определитель, простые числа, дроби, многочлены, длинные числа, статистика."),
        "Geometry" => Some("**`Geometry`** - расстояния, углы, выпуклая оболочка, пересечения, объёмы и трансформации."),
        "Calculus" => Some("**`Calculus`** - численное дифференцирование, интегрирование, многочлены и решение ОДУ."),
        "Complex" => Some("**`Complex`** - комплексная арифметика, полярная форма и БПФ (`fft`)."),
        "SystemCore" => Some("**`SystemCore`** - сведения о CPU/RAM/дисках [требует `#[clearance(kernel)]`]."),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lsp_completions_and_hover() {
        let time_items = build_completions("Time->>");
        assert!(!time_items.is_empty());
        let os_items = build_completions("OS->>");
        assert!(os_items.iter().any(|v| v["label"] == "start"));
        assert!(lookup_hover("OS").is_some());
        assert!(lookup_hover("seal").is_some());
        let formatted = format_malgorath_source("if (true) <{\nSystem->>echo(1);\n}>");
        assert!(formatted.contains("    System->>echo(1);"));
    }
}
