use crate::ast::*;
use crate::lexer::tokenize_with_docs;
use crate::parser::Parser;
use std::path::{Path, PathBuf};

/// Извлекает `///`-комментарии из `.mlg` файла или каталога и формирует
/// документацию в форматах Markdown и HTML.
pub fn generate_docs(input: &Path, out_dir: &Path) -> Result<usize, String> {
    let mut files = Vec::new();
    if input.is_dir() {
        collect_mlg(input, &mut files);
    } else if input.exists() {
        files.push(input.to_path_buf());
    } else {
        return Err(format!("Входной путь не найден: {}", input.display()));
    }
    files.sort();

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("Не удалось создать каталог '{}': {}", out_dir.display(), e))?;

    let mut index_entries: Vec<(String, String, String)> = Vec::new();
    let mut generated = 0usize;

    for file in files {
        let source = std::fs::read_to_string(&file)
            .map_err(|e| format!("Ошибка чтения '{}': {}", file.display(), e))?;
        let (tokens, docs) = tokenize_with_docs(&source).map_err(|d| d.format_with_source(&source))?;
        let mut parser = Parser::new_with_docs(tokens, docs);
        let program = parser.parse_program().map_err(|d| d.format_with_source(&source))?;

        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module")
            .to_string();
        let md = render_markdown(&stem, &program);
        let html = render_html(&stem, &program);

        let md_name = format!("{}.md", stem);
        let html_name = format!("{}.html", stem);
        std::fs::write(out_dir.join(&md_name), md)
            .map_err(|e| format!("Ошибка записи '{}': {}", md_name, e))?;
        std::fs::write(out_dir.join(&html_name), html)
            .map_err(|e| format!("Ошибка записи '{}': {}", html_name, e))?;

        index_entries.push((stem, md_name, html_name));
        generated += 1;
    }

    let mut index_md = format!(
        "# Документация Malgorath v{}\n\nМодулей: {}\n\n",
        env!("CARGO_PKG_VERSION"),
        index_entries.len()
    );
    let mut index_html_items = String::new();
    for (stem, md_name, html_name) in &index_entries {
        index_md.push_str(&format!("- [{}]({}) ([HTML]({}))\n", stem, md_name, html_name));
        index_html_items.push_str(&format!(
            "<li><a href=\"{}\">{}</a> (<a href=\"{}\">Markdown</a>)</li>\n",
            escape_html(html_name),
            escape_html(stem),
            escape_html(md_name)
        ));
    }

    std::fs::write(out_dir.join("INDEX.md"), index_md)
        .map_err(|e| format!("Ошибка записи INDEX.md: {}", e))?;
    let index_html = format!(
        "<!DOCTYPE html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\"><title>Документация Malgorath v{}</title>\n<style>body{{font-family:system-ui,sans-serif;max-width:900px;margin:2rem auto;padding:0 1rem;background:#0f1419;color:#e6edf3}}a{{color:#58a6ff}}code,pre{{background:#161b22;padding:2px 6px;border-radius:4px}}</style></head>\n<body><h1>Документация Malgorath v{}</h1><ul>{}</ul></body></html>\n",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_VERSION"),
        index_html_items
    );
    std::fs::write(out_dir.join("index.html"), index_html)
        .map_err(|e| format!("Ошибка записи index.html: {}", e))?;

    Ok(generated)
}

fn collect_mlg(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_mlg(&p, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some("mlg") {
                out.push(p);
            }
        }
    }
}

fn render_markdown(title: &str, program: &Program) -> String {
    let mut out = format!(
        "# Модуль `{}` (entry: `{}`, lang: `{}`)\n\n",
        title, program.entry_name, program.lang_version
    );
    for item in &program.items {
        match item {
            TopLevelItem::Const(c) => {
                out.push_str(&format!("## const `{}`: `{}`\n\n", c.name, c.ty.display_name()));
                if let Some(doc) = &c.doc {
                    out.push_str(&format!("{}\n\n", doc));
                }
            }
            TopLevelItem::Enum(e) => {
                out.push_str(&format!("## enum `{}`\n\n", e.name));
                if let Some(doc) = &e.doc {
                    out.push_str(&format!("{}\n\n", doc));
                }
                for v in &e.variants {
                    out.push_str(&format!("- `{}`", v.name));
                    if !v.fields.is_empty() {
                        let fs: Vec<String> = v
                            .fields
                            .iter()
                            .map(|(fnm, ft)| format!("{}: {}", fnm, ft.display_name()))
                            .collect();
                        out.push_str(&format!("({})", fs.join(", ")));
                    }
                    if let Some(d) = v.discriminant {
                        out.push_str(&format!(" = {}", d));
                    }
                    out.push('\n');
                }
                out.push('\n');
            }
            TopLevelItem::Struct(s) => {
                out.push_str(&format!("## struct `{}`\n\n", s.name));
                if let Some(doc) = &s.doc {
                    out.push_str(&format!("{}\n\n", doc));
                }
                for f in &s.fields {
                    out.push_str(&format!(
                        "- `{} {} {}: {}`\n",
                        f.visibility.as_str(),
                        f.mutability.as_str(),
                        f.name,
                        f.ty.display_name()
                    ));
                }
                out.push('\n');
            }
            TopLevelItem::Rune(r) => {
                out.push_str(&format!("## rune `{}`\n\n", r.name));
                if let Some(doc) = &r.doc {
                    out.push_str(&format!("{}\n\n", doc));
                }
                for m in &r.methods {
                    out.push_str(&format!("### метод `{}`\n\n{}\n\n", m.name, format_seal_sig(m)));
                    if let Some(doc) = &m.doc {
                        out.push_str(&format!("{}\n\n", doc));
                    }
                }
            }
            TopLevelItem::Seal(s) => {
                out.push_str(&format!("## seal `{}`\n\n{}\n\n", s.name, format_seal_sig(s)));
                if let Some(doc) = &s.doc {
                    out.push_str(&format!("{}\n\n", doc));
                }
            }
            _ => {}
        }
    }
    out
}

fn format_seal_sig(s: &SealDef) -> String {
    let params: Vec<String> = s
        .params
        .iter()
        .map(|p| format!("{} {}: {}", p.mode.as_str(), p.name, p.ty.display_name()))
        .collect();
    format!(
        "```mlg\n{} seal {}({}): {} ~{}\n```",
        s.visibility.as_str(),
        s.name,
        params.join(", "),
        s.return_type.display_name(),
        s.purity.as_str()
    )
}

fn render_html(title: &str, program: &Program) -> String {
    let mut body = format!(
        "<h1>Модуль {}</h1><p>Точка входа: <code>{}</code> | Версия языка: <code>{}</code></p>",
        escape_html(title),
        escape_html(&program.entry_name),
        escape_html(&program.lang_version)
    );
    for item in &program.items {
        match item {
            TopLevelItem::Const(c) => {
                body.push_str(&format!(
                    "<section><h2>const {}: {}</h2><p>{}</p></section>",
                    escape_html(&c.name),
                    escape_html(&c.ty.display_name()),
                    escape_html(c.doc.as_deref().unwrap_or(""))
                ));
            }
            TopLevelItem::Enum(e) => {
                let vars: String = e
                    .variants
                    .iter()
                    .map(|v| format!("<li><code>{}</code></li>", escape_html(&v.name)))
                    .collect();
                body.push_str(&format!(
                    "<section><h2>enum {}</h2><p>{}</p><ul>{}</ul></section>",
                    escape_html(&e.name),
                    escape_html(e.doc.as_deref().unwrap_or("")),
                    vars
                ));
            }
            TopLevelItem::Struct(s) => {
                let fs: String = s
                    .fields
                    .iter()
                    .map(|f| {
                        format!(
                            "<li><code>{}: {}</code></li>",
                            escape_html(&f.name),
                            escape_html(&f.ty.display_name())
                        )
                    })
                    .collect();
                body.push_str(&format!(
                    "<section><h2>struct {}</h2><p>{}</p><ul>{}</ul></section>",
                    escape_html(&s.name),
                    escape_html(s.doc.as_deref().unwrap_or("")),
                    fs
                ));
            }
            TopLevelItem::Rune(r) => {
                body.push_str(&format!(
                    "<section><h2>rune {}</h2><p>{}</p></section>",
                    escape_html(&r.name),
                    escape_html(r.doc.as_deref().unwrap_or(""))
                ));
            }
            TopLevelItem::Seal(s) => {
                let params: Vec<String> = s
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.ty.display_name()))
                    .collect();
                body.push_str(&format!(
                    "<section><h2>seal {}</h2><pre><code>seal {}({}): {} ~{}</code></pre><p>{}</p></section>",
                    escape_html(&s.name),
                    escape_html(&s.name),
                    escape_html(&params.join(", ")),
                    escape_html(&s.return_type.display_name()),
                    escape_html(s.purity.as_str()),
                    escape_html(s.doc.as_deref().unwrap_or(""))
                ));
            }
            _ => {}
        }
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\"><title>{} - Malgorath Docs</title>\n<style>body{{font-family:system-ui,sans-serif;max-width:900px;margin:2rem auto;padding:0 1rem;background:#0f1419;color:#e6edf3}}section{{border-bottom:1px solid #30363d;padding:1rem 0}}code,pre{{background:#161b22;padding:2px 6px;border-radius:4px}}</style></head>\n<body>{}</body></html>\n",
        escape_html(title),
        body
    )
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
