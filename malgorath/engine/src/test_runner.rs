use crate::ast::{Expr, Stmt, TopLevelItem};
use crate::bytecode::compile_to_bytecode;
use crate::lexer::tokenize_with_docs;
use crate::modules::resolve_includes;
use crate::parser::Parser;
use crate::typecheck;
use crate::vm::{execute_bytecode_with_config, VmConfig};
use malgorath_stdlib::error::Severity;
use malgorath_win32::{HostArchCaps, TargetArch};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Запускает все функции `#[test] seal ...` в указанном файле или каталоге.
/// Возвращает 0 при успехе всех тестов, 1 при наличии провалов или ошибок.
pub fn run_tests(target: &Path) -> i32 {
    let mut files = Vec::new();
    if target.is_dir() {
        collect_mlg_files(target, &mut files);
    } else if target.exists() {
        files.push(target.to_path_buf());
    } else {
        eprintln!("Путь для тестирования не найден: {}", target.display());
        return 1;
    }
    files.sort();

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut failed = 0usize;

    for file in files {
        let src = match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Ошибка чтения '{}': {}", file.display(), e);
                failed += 1;
                continue;
            }
        };

        let display = file.display().to_string();
        let (tokens, docs) = match tokenize_with_docs(&src) {
            Ok(v) => v,
            Err(d) => {
                eprintln!("{}", d.with_file(&display).format_with_source(&src));
                failed += 1;
                continue;
            }
        };
        let mut parser = Parser::new_with_docs(tokens, docs);
        let parsed = match parser.parse_program() {
            Ok(p) => p,
            Err(d) => {
                eprintln!("{}", d.with_file(&display).format_with_source(&src));
                failed += 1;
                continue;
            }
        };
        let resolved = match resolve_includes(&file, parsed) {
            Ok(r) => r,
            Err(d) => {
                eprintln!("{}", d.with_file(&display).format_with_source(&src));
                failed += 1;
                continue;
            }
        };
        let mut program = match resolved.program {
            Some(p) => p,
            None => continue,
        };

        let test_names: Vec<String> = program
            .items
            .iter()
            .filter_map(|item| match item {
                TopLevelItem::Seal(s) if s.is_test => Some(s.name.clone()),
                _ => None,
            })
            .collect();

        if test_names.is_empty() {
            continue;
        }

        let decl_items: Vec<TopLevelItem> = program
            .items
            .drain(..)
            .filter(|it| !matches!(it, TopLevelItem::Stmt(_)))
            .collect();

        println!("Тесты файла: {}", display);
        for test_name in test_names {
            total += 1;
            let mut single_prog = program.clone();
            single_prog.items = decl_items.clone();
            single_prog.items.push(TopLevelItem::Stmt(Stmt::ExprStmt {
                expr: Expr::Call {
                    callee: test_name.clone(),
                    args: Vec::new(),
                    span: program.entry_span,
                },
                span: program.entry_span,
            }));

            let t0 = Instant::now();
            let report = typecheck::check_program_with_arch(
                &single_prog,
                TargetArch::Auto,
                HostArchCaps::detect(),
            );
            if report.has_errors() {
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                failed += 1;
                println!("  [FAIL] {} ({:.2} мс)", test_name, ms);
                for d in report
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                {
                    eprintln!("    {}", d.clone().with_file(&display).format_with_source(&src));
                }
                continue;
            }

            let mut module = compile_to_bytecode(&single_prog, report.total_cost);
            module.symbol_files = resolved.symbol_files.clone();
            let cfg = VmConfig {
                capture_output: true,
                ..VmConfig::default()
            };
            let res = execute_bytecode_with_config(&module, cfg);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;

            match res {
                Ok(exec_res) if exec_res.exit_code == 0 => {
                    passed += 1;
                    println!("  [PASS] {} ({:.2} мс)", test_name, ms);
                }
                Ok(exec_res) => {
                    failed += 1;
                    println!(
                        "  [FAIL] {} (код выхода {}, {:.2} мс)",
                        test_name, exec_res.exit_code, ms
                    );
                }
                Err(d) => {
                    failed += 1;
                    println!("  [FAIL] {} ({:.2} мс)", test_name, ms);
                    eprintln!("    {}", d.with_file(&display).format_with_source(&src));
                }
            }
        }
    }

    println!(
        "\nИтог тестирования: всего {}, пройдено {}, провалено {}.",
        total, passed, failed
    );
    if failed > 0 { 1 } else { 0 }
}

fn collect_mlg_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_mlg_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("mlg") {
            out.push(p);
        }
    }
}
