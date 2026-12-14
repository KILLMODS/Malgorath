use crate::bytecode::compile_to_bytecode;
use crate::lexer::tokenize;
use crate::parser::Parser;
use crate::typecheck;
use crate::vm::{execute_bytecode_with_config, VmConfig};
use malgorath_stdlib::error::Severity;
use malgorath_win32::{HostArchCaps, TargetArch};
use std::io::{self, Write};

const REPL_PRELUDE: &str = r#"forge::entry["repl"];
#[lang(3.3)]
vault<Program@1.0, System@1.0, Algebra@1.0, Calculus@1.0, Geometry@1.0, Complex@1.0, Files@1.0, Time@1.0, Os@1.0, Win@1.0, Hash@1.0, Compress@1.0, Data@1.0, Random@1.0, Net@1.0, Thread@1.0, Mem@1.0, Collections@1.0, Format@1.0, Disasm@1.0, Diff@1.0, Text@1.0, Console@1.0, Process@1.0, Crypto@1.0, Db@1.0, BigNum@1.0, Log@1.0, Image@1.0, Gui@1.0>::bind;
#[clearance(root)]
#[budget(1000000)]
#[memory(manual)]
"#;

/// Запускает интерактивный REPL языка Malgorath v3.3.
pub fn run_repl() -> i32 {
    println!(
        "Malgorath v{} - интерактивный REPL",
        env!("CARGO_PKG_VERSION")
    );
    println!("Команды: :help, :vars, :reset, :exit");

    let mut history: Vec<String> = Vec::new();
    let mut buffer = String::new();
    let mut depth: i32 = 0;

    loop {
        let prompt = if buffer.is_empty() { "mlg> " } else { "...> " };
        print!("{}", prompt);
        let _ = io::stdout().flush();

        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => {
                println!("\nВыход из REPL.");
                return 0;
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("Ошибка чтения ввода: {}", e);
                return 1;
            }
        }

        let trimmed = line.trim();
        if buffer.is_empty() {
            match trimmed {
                "" => continue,
                ":exit" | ":quit" | ":q" => {
                    println!("Сессия REPL завершена.");
                    return 0;
                }
                ":help" | ":h" => {
                    println!("Доступные команды REPL:");
                    println!("  :help   - показать эту справку");
                    println!("  :vars   - показать накопленные определения текущей сессии");
                    println!("  :reset  - очистить состояние сессии");
                    println!("  :exit   - выйти из REPL");
                    println!("Поддерживаются выражения, объявления open/locked, enum, struct, const, seal.");
                    continue;
                }
                ":vars" => {
                    if history.is_empty() {
                        println!("(история сессии пуста)");
                    } else {
                        for (idx, item) in history.iter().enumerate() {
                            println!("[{}] {}", idx + 1, item);
                        }
                    }
                    continue;
                }
                ":reset" => {
                    history.clear();
                    println!("Состояние REPL сброшено.");
                    continue;
                }
                _ => {}
            }
        }

        depth += count_delimiters_delta(&line);
        buffer.push_str(&line);

        if depth > 0 {
            continue;
        }
        depth = 0;

        let input = buffer.trim().to_string();
        buffer.clear();
        if input.is_empty() {
            continue;
        }

        let is_expr_only = !is_statement_or_decl(&input);
        let stmt_source = if is_expr_only {
            let expr_clean = input.trim_end_matches(';');
            format!("System->>echo({});", expr_clean)
        } else if input.ends_with(';') || input.ends_with("}>") || input.ends_with('}') {
            input.clone()
        } else {
            format!("{};", input)
        };

        let mut full_src = String::from(REPL_PRELUDE);
        for prev in &history {
            full_src.push_str(prev);
            full_src.push('\n');
        }
        full_src.push_str(&stmt_source);
        full_src.push('\n');

        match eval_repl_program(&full_src) {
            Ok(stdout) => {
                if let Some(last) = stdout.lines().last() {
                    if is_expr_only && !last.is_empty() {
                        println!("=> {}", last);
                    }
                }
                if !is_expr_only {
                    history.push(stmt_source);
                }
            }
            Err(err) => {
                eprintln!("{}", err);
            }
        }
    }
}

fn eval_repl_program(source: &str) -> Result<String, String> {
    let tokens = tokenize(source).map_err(|d| d.format_with_source(source))?;
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program().map_err(|d| d.format_with_source(source))?;
    let report = typecheck::check_program_with_arch(&program, TargetArch::Auto, HostArchCaps::detect());
    if report.has_errors() {
        let errs: Vec<String> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.format_with_source(source))
            .collect();
        return Err(errs.join("\n"));
    }
    let module = compile_to_bytecode(&program, report.total_cost);
    let cfg = VmConfig {
        capture_output: true,
        ..VmConfig::default()
    };
    let res = execute_bytecode_with_config(&module, cfg).map_err(|d| d.format_with_source(source))?;
    Ok(res.stdout)
}

fn is_statement_or_decl(s: &str) -> bool {
    let first = s.split_whitespace().next().unwrap_or("");
    matches!(
        first,
        "open"
            | "locked"
            | "guarded"
            | "const"
            | "enum"
            | "struct"
            | "seal"
            | "rune"
            | "branch"
            | "if"
            | "loopforge"
            | "while"
            | "for"
            | "loop"
            | "match"
            | "forge_try"
            | "arena_forge"
            | "defer"
            | "unsafe"
            | "prove"
            | "raise_fault"
            | "seal_return"
            | "return"
    ) || s.contains(":=")
}

fn count_delimiters_delta(line: &str) -> i32 {
    let mut delta = 0i32;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
        } else if ch == '<' && i + 1 < chars.len() && chars[i + 1] == '{' {
            delta += 1;
            i += 2;
            continue;
        } else if ch == '}' && i + 1 < chars.len() && chars[i + 1] == '>' {
            delta -= 1;
            i += 2;
            continue;
        } else if ch == '{' {
            delta += 1;
        } else if ch == '}' {
            delta -= 1;
        }
        i += 1;
    }
    delta
}
