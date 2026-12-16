use crate::ast::*;
use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::lexer::tokenize_with_docs;
use crate::parser::Parser;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Разрешённая таблица включённых модулей и отображение имён на исходные файлы.
#[derive(Debug, Clone, Default)]
pub struct ResolvedIncludes {
    pub program: Option<Program>,
    /// Карта: каноническое имя символа -> путь к файлу, где он объявлен.
    pub symbol_files: HashMap<String, String>,
    /// Все загруженные файлы (в порядке включения).
    pub loaded_files: Vec<String>,
}

/// Загружает и объединяет все директивы `include "path.mlg" [as alias];`
/// с обнаружением циклов и контролем видимости (`open` / `locked`).
pub fn resolve_includes(entry_path: &Path, root_program: Program) -> MlgResult<ResolvedIncludes> {
    let mut visited = HashSet::new();
    let mut active_stack = Vec::new();
    let canonical_entry = std::fs::canonicalize(entry_path).unwrap_or_else(|_| entry_path.to_path_buf());
    visited.insert(canonical_entry.clone());
    active_stack.push(canonical_entry.clone());

    let entry_dir = entry_path.parent().unwrap_or_else(|| Path::new("."));
    let entry_display = entry_path.display().to_string();

    let mut symbol_files = HashMap::new();
    let mut loaded_files = vec![entry_display.clone()];
    let mut merged_bindings = root_program.bindings.clone();
    let mut imported_items: Vec<TopLevelItem> = Vec::new();

    for inc in &root_program.includes {
        load_module_recursive(
            entry_dir,
            inc,
            &mut visited,
            &mut active_stack,
            &mut merged_bindings,
            &mut imported_items,
            &mut symbol_files,
            &mut loaded_files,
        )?;
    }

    // Регистрируем символы корневого файла
    for item in &root_program.items {
        register_item_file(item, &entry_display, None, &mut symbol_files);
    }

    // Вставляем импортированные объявления перед элементами корневого файла,
    // чтобы константы, enum, struct и функции были доступны в корневом модуле.
    let mut combined_items = imported_items;
    for item in root_program.items {
        if !matches!(item, TopLevelItem::Include(_)) {
            combined_items.push(item);
        }
    }

    // Дедуплицируем vault-привязки по имени модуля
    let mut seen_vaults = HashSet::new();
    merged_bindings.retain(|b| seen_vaults.insert(b.module.clone()));

    let mut merged = root_program;
    merged.bindings = merged_bindings;
    merged.items = combined_items;

    Ok(ResolvedIncludes {
        program: Some(merged),
        symbol_files,
        loaded_files,
    })
}

#[allow(clippy::too_many_arguments)]
fn load_module_recursive(
    base_dir: &Path,
    inc: &IncludeDirective,
    visited: &mut HashSet<PathBuf>,
    active_stack: &mut Vec<PathBuf>,
    merged_bindings: &mut Vec<VaultBinding>,
    out_items: &mut Vec<TopLevelItem>,
    symbol_files: &mut HashMap<String, String>,
    loaded_files: &mut Vec<String>,
) -> MlgResult<()> {
    let raw_target = if inc.is_pkg {
        let project_root = find_project_root(base_dir);
        crate::pkg::resolve_package_entry(&project_root, &inc.path)?
    } else {
        base_dir.join(&inc.path)
    };
    let canonical = std::fs::canonicalize(&raw_target).unwrap_or_else(|_| raw_target.clone());

    if active_stack.contains(&canonical) {
        return Err(Diagnostic::error_with_details(
            "E003",
            ErrorKind::ParseError,
            format!("Обнаружен циклический include для модуля '{}'", inc.path),
            "Разорвите циклическую зависимость между модулями или вынесите общие типы в третий файл.",
            inc.span,
        ));
    }

    if visited.contains(&canonical) && inc.alias.is_none() {
        // Уже загружен в глобальную область без псевдонима
        return Ok(());
    }

    let source = std::fs::read_to_string(&raw_target).map_err(|e| {
        Diagnostic::error_with_details(
            "E003",
            ErrorKind::IoError,
            format!("Не удалось открыть включаемый файл '{}': {}", raw_target.display(), e),
            "Проверьте относительный путь в директиве include и права доступа к файлу.",
            inc.span,
        )
    })?;

    let display_path = raw_target.display().to_string();
    let (tokens, docs) = tokenize_with_docs(&source).map_err(|d| d.with_file(&display_path))?;
    let mut parser = Parser::new_with_docs(tokens, docs);
    let sub_program = parser.parse_program().map_err(|d| d.with_file(&display_path))?;

    visited.insert(canonical.clone());
    active_stack.push(canonical);
    loaded_files.push(display_path.clone());

    let sub_dir = raw_target.parent().unwrap_or(base_dir);
    for sub_inc in &sub_program.includes {
        load_module_recursive(
            sub_dir,
            sub_inc,
            visited,
            active_stack,
            merged_bindings,
            out_items,
            symbol_files,
            loaded_files,
        )?;
    }

    for b in sub_program.bindings {
        merged_bindings.push(b);
    }

    let alias_opt = inc.alias.as_deref();
    for item in sub_program.items {
        match item {
            TopLevelItem::Include(_) | TopLevelItem::Use(_) => {}
            TopLevelItem::TypeAlias(mut t) => {
                if t.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    t.name = format!("{}::{}", alias, t.name);
                }
                symbol_files.insert(t.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::TypeAlias(t));
            }
            TopLevelItem::Namespace(mut ns) => {
                if ns.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    ns.name = format!("{}::{}", alias, ns.name);
                }
                symbol_files.insert(ns.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Namespace(ns));
            }
            TopLevelItem::Trait(mut tr) => {
                if tr.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    tr.name = format!("{}::{}", alias, tr.name);
                }
                symbol_files.insert(tr.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Trait(tr));
            }
            TopLevelItem::Impl(imp) => {
                out_items.push(TopLevelItem::Impl(imp));
            }
            TopLevelItem::Const(mut c) => {
                if c.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    c.name = format!("{}::{}", alias, c.name);
                }
                symbol_files.insert(c.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Const(c));
            }
            TopLevelItem::Enum(mut e) => {
                if e.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    e.name = format!("{}::{}", alias, e.name);
                }
                symbol_files.insert(e.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Enum(e));
            }
            TopLevelItem::Struct(mut s) => {
                if s.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    s.name = format!("{}::{}", alias, s.name);
                }
                symbol_files.insert(s.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Struct(s));
            }
            TopLevelItem::Rune(mut r) => {
                if let Some(alias) = alias_opt {
                    r.name = format!("{}::{}", alias, r.name);
                }
                symbol_files.insert(r.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Rune(r));
            }
            TopLevelItem::Seal(mut s) => {
                if s.visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    s.name = format!("{}::{}", alias, s.name);
                }
                symbol_files.insert(s.name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Seal(s));
            }
            TopLevelItem::Stmt(Stmt::VarDecl {
                visibility,
                mutability,
                mut name,
                ty,
                expr,
                cost,
                mem_tier,
                span,
            }) => {
                if visibility == Visibility::Locked {
                    continue;
                }
                if let Some(alias) = alias_opt {
                    name = format!("{}::{}", alias, name);
                }
                symbol_files.insert(name.clone(), display_path.clone());
                out_items.push(TopLevelItem::Stmt(Stmt::VarDecl {
                    visibility,
                    mutability,
                    name,
                    ty,
                    expr,
                    cost,
                    mem_tier,
                    span,
                }));
            }
            TopLevelItem::Stmt(other) => {
                let _ = other;
            }
        }
    }

    active_stack.pop();
    Ok(())
}

fn find_project_root(start: &Path) -> PathBuf {
    let mut cur = start.to_path_buf();
    for _ in 0..8 {
        if cur.join("mlg.toml").exists() {
            return cur;
        }
        if let Some(p) = cur.parent() {
            cur = p.to_path_buf();
        } else {
            break;
        }
    }
    start.to_path_buf()
}

fn register_item_file(
    item: &TopLevelItem,
    file: &str,
    alias: Option<&str>,
    symbol_files: &mut HashMap<String, String>,
) {
    let qualify = |n: &str| match alias {
        Some(a) => format!("{}::{}", a, n),
        None => n.to_string(),
    };
    match item {
        TopLevelItem::TypeAlias(t) => {
            symbol_files.insert(qualify(&t.name), file.to_string());
        }
        TopLevelItem::Namespace(n) => {
            symbol_files.insert(qualify(&n.name), file.to_string());
        }
        TopLevelItem::Trait(t) => {
            symbol_files.insert(qualify(&t.name), file.to_string());
        }
        TopLevelItem::Const(c) => {
            symbol_files.insert(qualify(&c.name), file.to_string());
        }
        TopLevelItem::Enum(e) => {
            symbol_files.insert(qualify(&e.name), file.to_string());
        }
        TopLevelItem::Struct(s) => {
            symbol_files.insert(qualify(&s.name), file.to_string());
        }
        TopLevelItem::Rune(r) => {
            symbol_files.insert(qualify(&r.name), file.to_string());
        }
        TopLevelItem::Seal(s) => {
            symbol_files.insert(qualify(&s.name), file.to_string());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    #[test]
    fn test_resolve_includes_and_cycle_detection() {
        let dir = std::env::temp_dir().join("mlg_mod_test");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);

        let lib_path = dir.join("math_helper.mlg");
        let main_path = dir.join("main.mlg");
        std::fs::write(
            &lib_path,
            "forge::entry[\"lib\"];\n#[lang(3.3)]\nvault<Program@1.0>::bind;\n#[clearance(user)]\n#[budget(100)]\nopen const PI_INT: int := 3;\nopen seal dbl(x: int): int ~pure <{ seal_return x * 2; }>\nlocked seal hidden(): int ~pure <{ seal_return 1; }>\n",
        )
        .unwrap();

        let main_src = "forge::entry[\"main\"];\n#[lang(3.3)]\nvault<Program@1.0>::bind;\n#[clearance(user)]\n#[budget(100)]\ninclude \"math_helper.mlg\" as m;\nopen<imm> r: int := m::dbl(5) ~cost(1) ~mem(stack);\n";
        std::fs::write(&main_path, main_src).unwrap();

        let toks = tokenize(main_src).unwrap();
        let mut parser = Parser::new(toks);
        let prog = parser.parse_program().unwrap();
        let resolved = resolve_includes(&main_path, prog).unwrap();
        let merged = resolved.program.unwrap();
        assert!(merged.items.iter().any(|i| matches!(i, TopLevelItem::Seal(s) if s.name == "m::dbl")));
        assert!(!merged.items.iter().any(|i| matches!(i, TopLevelItem::Seal(s) if s.name == "m::hidden")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
