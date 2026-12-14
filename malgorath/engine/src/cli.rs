use crate::bytecode::{
    compile_to_bytecode, decompile_to_malgorath, deserialize_bytecode, serialize_bytecode,
    MLGB_MAGIC,
};
use crate::codegen::{emit_llvm_ir, emit_native_exe, load_embedded_bundle};
use crate::dap;
use crate::lexer;
use crate::lsp;
use crate::migrate::migrate_v2_to_v3;
use crate::parser::Parser;
use crate::typecheck;
use crate::vm::{execute_bytecode_with_config, VmConfig};
use malgorath_stdlib::error::{Diagnostic, Severity};
use malgorath_win32::{HostArchCaps, TargetArch};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

pub const MALGORATH_VERSION: &str = "3.1.0";

fn print_usage() {
    eprintln!(
        "Инструментарий Malgorath v{} (malgo-raf / mlg)",
        MALGORATH_VERSION
    );
    eprintln!("Использование:");
    eprintln!("  malgo-raf <файл.mlg | файл.mlgb> [параметры] [-- аргументы_программы]");
    eprintln!("  mlg <файл.mlg | файл.mlgb> [параметры]");
    eprintln!();
    eprintln!("Параметры:");
    eprintln!("  --cost-report            Показать отчёт стоимости ~cost(N) против #[budget(N)]");
    eprintln!("  --emit=bytecode          Скомпилировать .mlg в бинарный байткод .mlgb (MLGBYTE3)");
    eprintln!("  --emit=exe               Собрать автономный исполняемый файл");
    eprintln!("  --emit=llvm-ir           [experimental] Вывести базовый LLVM IR (.ll)");
    eprintln!("  --decompile              Декомпилировать байткод .mlgb обратно в исходник .mlg");
    eprintln!("  --migrate                Преобразовать код Malgorath v2.0 в синтаксис v3.0");
    eprintln!(
        "  -o <путь>                Указать выходной файл для --emit / --decompile / --migrate"
    );
    eprintln!("  --check                  Выполнить полную статическую проверку без запуска");
    eprintln!(
        "  --max-steps=<N>          Лимит шагов исполнения VM (защита от бесконечных циклов)"
    );
    eprintln!(
        "  --max-depth=<N>          Глобальный предел глубины стека вызовов (по умолч. 10000)"
    );
    eprintln!("  --target-arch=<арх>      Целевая архитектура: x86 | x64 | auto (по умолч. auto)");
    eprintln!("  --lsp                    Запустить сервер Language Server Protocol (stdio)");
    eprintln!("  --dap                    Запустить отладчик Debug Adapter Protocol (stdio)");
    eprintln!("  --doctor                 Проверить установку, PATH, LSP, расширения IDE и права");
    eprintln!("  --version                Показать версию Malgorath");
    eprintln!("  --help                   Показать эту справку");
}

fn print_diagnostics(diags: &[Diagnostic], source: Option<&str>) {
    for d in diags {
        match source {
            Some(src) => eprintln!("{}", d.format_with_source(src)),
            None => eprintln!("{}", d),
        }
    }
}

/// Самодиагностика окружения Malgorath (`malgo-raf --doctor`). Возвращает `true`, если критичных ошибок нет.
pub fn run_doctor(print_output: bool) -> (bool, String) {
    let mut report = String::new();
    let mut ok = true;
    let caps = HostArchCaps::detect();

    report.push_str("=== Диагностика Malgorath (--doctor) ===\n");
    report.push_str(&format!(
        "[OK] Версия инструментария: v{}\n",
        MALGORATH_VERSION
    ));
    report.push_str(&format!(
        "[OK] ОС и архитектура: {} / {} ({}-бит), WOW64={}\n",
        caps.os,
        caps.cpu_arch,
        caps.pointer_width,
        if caps.wow64_active { "да" } else { "нет" }
    ));

    match env::current_exe() {
        Ok(exe) => {
            report.push_str(&format!("[OK] Исполняемый файл: {}\n", exe.display()));
            if let Some(dir) = exe.parent() {
                let path_var = env::var("PATH").unwrap_or_default();
                let sep = if cfg!(windows) { ';' } else { ':' };
                let in_path = path_var
                    .split(sep)
                    .any(|p| Path::new(p) == dir || p.eq_ignore_ascii_case(&dir.to_string_lossy()));
                if in_path {
                    report.push_str("[OK] Каталог bin присутствует в переменной PATH.\n");
                } else {
                    report.push_str(&format!(
                        "[ПРЕДУПРЕЖДЕНИЕ] Каталог '{}' не найден в PATH.\n  Совет: добавьте его в PATH или запустите install.ps1 / install.sh.\n",
                        dir.display()
                    ));
                }

                let lsp_name = if cfg!(windows) {
                    "malgorath-lsp.exe"
                } else {
                    "malgorath-lsp"
                };
                let lsp_candidate = dir.join(lsp_name);
                if lsp_candidate.exists() {
                    report.push_str(&format!(
                        "[OK] LSP-сервер найден: {}\n",
                        lsp_candidate.display()
                    ));
                } else {
                    report.push_str(&format!(
                        "[ПРЕДУПРЕЖДЕНИЕ] Рядом не найден '{}'.\n  Совет: соберите workspace (cargo build --release --workspace) для работы автодополнения в IDE.\n",
                        lsp_name
                    ));
                }
            }
        }
        Err(e) => {
            ok = false;
            report.push_str(&format!(
                "[ОШИБКА] Не удалось определить путь к malgo-raf: {}\n",
                e
            ));
        }
    }

    let tmp_probe = env::temp_dir().join("malgorath_doctor_probe.tmp");
    match fs::write(&tmp_probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&tmp_probe);
            report.push_str(&format!(
                "[OK] Права на запись во временный каталог: {}\n",
                env::temp_dir().display()
            ));
        }
        Err(e) => {
            ok = false;
            report.push_str(&format!(
                "[ОШИБКА] Нет прав на запись в {}: {}\n",
                env::temp_dir().display(),
                e
            ));
        }
    }

    let home = env::var("USERPROFILE")
        .or_else(|_| env::var("HOME"))
        .unwrap_or_default();
    if !home.is_empty() {
        let vscode_ext_dir = Path::new(&home).join(".vscode").join("extensions");
        let has_vscode = vscode_ext_dir.exists()
            && fs::read_dir(&vscode_ext_dir)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .to_lowercase()
                            .contains("malgorath")
                    })
                })
                .unwrap_or(false);
        if has_vscode {
            report.push_str("[OK] Расширение Malgorath для VS Code установлено.\n");
        } else {
            report.push_str("[ИНФО] Расширение VS Code не обнаружено в ~/.vscode/extensions (при необходимости установите из ide/vscode).\n");
        }
    }

    if print_output {
        print!("{}", report);
    }
    (ok, report)
}

/// Главная точка входа CLI `malgo-raf` и `mlg`.
pub fn run_cli() {
    let raw_args: Vec<String> = env::args().skip(1).collect();

    match load_embedded_bundle() {
        Ok(Some(module)) => {
            let cfg = VmConfig {
                cli_args: raw_args,
                ..VmConfig::default()
            };
            match execute_bytecode_with_config(&module, cfg) {
                Ok(res) => {
                    if res.exit_code != 0 {
                        process::exit(res.exit_code);
                    }
                    return;
                }
                Err(err) => {
                    eprintln!("{}", err);
                    process::exit(1);
                }
            }
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("{}", err);
            process::exit(1);
        }
    }

    if raw_args.is_empty() {
        print_usage();
        process::exit(1);
    }

    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;
    let mut emit_mode: Option<String> = None;
    let mut cost_report = false;
    let mut decompile = false;
    let mut migrate_mode = false;
    let mut check_only = false;
    let mut lsp_mode = false;
    let mut dap_mode = false;
    let mut doctor_mode = false;
    let mut max_steps: Option<u64> = None;
    let mut max_depth: usize = 10_000;
    let mut target_arch = TargetArch::Auto;
    let mut script_args: Vec<String> = Vec::new();
    let mut passthrough = false;

    let mut i = 0;
    while i < raw_args.len() {
        if passthrough {
            script_args.push(raw_args[i].clone());
            i += 1;
            continue;
        }
        match raw_args[i].as_str() {
            "--" => passthrough = true,
            "--help" | "-h" => {
                print_usage();
                return;
            }
            "--version" | "-v" => {
                println!(
                    "Компилятор и стековая VM Malgorath v{} (stdlib@1.0)",
                    MALGORATH_VERSION
                );
                return;
            }
            "--lsp" => lsp_mode = true,
            "--dap" => dap_mode = true,
            "--doctor" => doctor_mode = true,
            "--cost-report" => cost_report = true,
            "--decompile" => decompile = true,
            "--migrate" => migrate_mode = true,
            "--check" => check_only = true,
            arg if arg.starts_with("--emit=") => {
                emit_mode = Some(arg.trim_start_matches("--emit=").to_string());
            }
            arg if arg.starts_with("--max-steps=") => {
                let val_s = arg.trim_start_matches("--max-steps=");
                match val_s.parse::<u64>() {
                    Ok(n) if n > 0 => max_steps = Some(n),
                    _ => {
                        eprintln!("ошибка: флаг --max-steps ожидает положительное целое число");
                        process::exit(1);
                    }
                }
            }
            arg if arg.starts_with("--max-depth=") => {
                let val_s = arg.trim_start_matches("--max-depth=");
                match val_s.parse::<usize>() {
                    Ok(n) if n > 0 => max_depth = n,
                    _ => {
                        eprintln!("ошибка: флаг --max-depth ожидает положительное целое число");
                        process::exit(1);
                    }
                }
            }
            arg if arg.starts_with("--target-arch=") => {
                let arch_s = arg.trim_start_matches("--target-arch=");
                match TargetArch::parse(arch_s) {
                    Some(a) => target_arch = a,
                    None => {
                        eprintln!(
                            "ошибка: неизвестная архитектура '{}' (допустимы x86, x64, auto)",
                            arch_s
                        );
                        process::exit(1);
                    }
                }
            }
            "-o" => {
                i += 1;
                if i >= raw_args.len() {
                    eprintln!("ошибка: после '-o' необходимо указать путь к выходному файлу");
                    process::exit(1);
                }
                output_path = Some(raw_args[i].clone());
            }
            arg if arg.starts_with('-') => {
                eprintln!("ошибка: неизвестный параметр '{}'", arg);
                process::exit(1);
            }
            path => {
                if input_path.is_none() {
                    input_path = Some(path.to_string());
                } else {
                    script_args.push(path.to_string());
                }
            }
        }
        i += 1;
    }

    if lsp_mode {
        lsp::run_lsp_server();
        return;
    }
    if dap_mode {
        dap::run_dap_server();
        return;
    }
    if doctor_mode {
        let (ok, _) = run_doctor(true);
        if !ok {
            process::exit(1);
        }
        return;
    }

    let Some(file_path) = input_path else {
        eprintln!("ошибка: не указан входной файл .mlg или .mlgb");
        process::exit(1);
    };

    if migrate_mode {
        let source = match fs::read_to_string(&file_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ошибка: не удалось прочитать '{}': {}", file_path, e);
                process::exit(1);
            }
        };
        let (migrated, _notes) = migrate_v2_to_v3(&source);
        if let Some(out) = output_path {
            if let Err(e) = fs::write(&out, &migrated) {
                eprintln!("ошибка: не удалось записать '{}': {}", out, e);
                process::exit(1);
            }
            println!(
                "Выполнена миграция v2.0 -> v3.0: '{}' -> '{}'",
                file_path, out
            );
        } else {
            print!("{}", migrated);
        }
        return;
    }

    if decompile {
        let bytes = match fs::read(&file_path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("ошибка: не удалось прочитать '{}': {}", file_path, e);
                process::exit(1);
            }
        };
        let module = match deserialize_bytecode(&bytes) {
            Ok(m) => m,
            Err(diag) => {
                eprintln!("{}", diag);
                process::exit(1);
            }
        };
        let src = decompile_to_malgorath(&module);
        if let Some(out) = output_path {
            if let Err(e) = fs::write(&out, &src) {
                eprintln!("ошибка: не удалось записать '{}': {}", out, e);
                process::exit(1);
            }
            println!("Байткод '{}' декомпилирован в '{}'", file_path, out);
        } else {
            print!("{}", src);
        }
        return;
    }

    if let Ok(raw_bytes) = fs::read(&file_path) {
        if raw_bytes.starts_with(MLGB_MAGIC) || raw_bytes.starts_with(b"MLGBYTE") {
            let module = match deserialize_bytecode(&raw_bytes) {
                Ok(m) => m,
                Err(diag) => {
                    eprintln!("{}", diag);
                    process::exit(1);
                }
            };
            if cost_report {
                println!(
                    "=== Отчёт стоимости Malgorath (Байткод: {}) ===",
                    module.entry_name
                );
                println!(
                    "Общая стоимость: ~cost({}) / #[budget({})]",
                    module.total_cost, module.budget
                );
            }
            let cfg = VmConfig {
                max_steps,
                max_global_depth: max_depth,
                cli_args: script_args,
                target_arch,
                capture_output: false,
                ..VmConfig::default()
            };
            match execute_bytecode_with_config(&module, cfg) {
                Ok(res) => {
                    if res.exit_code != 0 {
                        process::exit(res.exit_code);
                    }
                    return;
                }
                Err(diag) => {
                    eprintln!("{}", diag);
                    process::exit(1);
                }
            }
        }
    }

    let source = match fs::read_to_string(&file_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ошибка: не удалось прочитать '{}': {}", file_path, e);
            process::exit(1);
        }
    };

    let tokens = match lexer::tokenize(&source) {
        Ok(t) => t,
        Err(diag) => {
            eprintln!("{}", diag.format_with_source(&source));
            process::exit(1);
        }
    };

    let mut parser = Parser::new(tokens);
    let program = match parser.parse_program() {
        Ok(p) => p,
        Err(diag) => {
            eprintln!("{}", diag.format_with_source(&source));
            process::exit(1);
        }
    };

    let report = typecheck::check_program_with_arch(&program, target_arch, HostArchCaps::detect());
    for w in report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
    {
        eprintln!("{}", w.format_with_source(&source));
    }

    if report.has_errors() {
        let errs: Vec<Diagnostic> = report
            .diagnostics
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        print_diagnostics(&errs, Some(&source));
        process::exit(1);
    }

    if cost_report {
        println!(
            "=== Отчёт вычислительной стоимости Malgorath: {} ===",
            program.entry_name
        );
        for entry in &report.cost_entries {
            println!(
                "  стр. {:>4} | {:<32} | ~cost({})",
                entry.line, entry.label, entry.cost
            );
        }
        println!("------------------------------------------------------------");
        println!(
            "  ИТОГОВАЯ СТОИМОСТЬ: ~cost({}) / #[budget({})]",
            report.total_cost, report.budget
        );
        println!("------------------------------------------------------------");
    }

    let module = compile_to_bytecode(&program, report.total_cost);

    if let Some(mode) = emit_mode {
        let in_p = Path::new(&file_path);
        match mode.as_str() {
            "bytecode" => {
                let out_p = output_path
                    .map(PathBuf::from)
                    .unwrap_or_else(|| in_p.with_extension("mlgb"));
                let bytes = match serialize_bytecode(&module) {
                    Ok(b) => b,
                    Err(d) => {
                        eprintln!("{}", d);
                        process::exit(1);
                    }
                };
                if let Err(e) = fs::write(&out_p, &bytes) {
                    eprintln!(
                        "ошибка: не удалось записать байткод '{}': {}",
                        out_p.display(),
                        e
                    );
                    process::exit(1);
                }
                println!(
                    "Скомпилирован байткод '{}' ({} инструкций, ~cost({}))",
                    out_p.display(),
                    module.instructions.len(),
                    module.total_cost
                );
            }
            "exe" => {
                let default_ext = if cfg!(windows) { "exe" } else { "out" };
                let out_p = output_path
                    .map(PathBuf::from)
                    .unwrap_or_else(|| in_p.with_extension(default_ext));
                if let Err(d) = emit_native_exe(&module, &out_p) {
                    eprintln!("{}", d);
                    process::exit(1);
                }
                println!(
                    "Собран автономный исполняемый файл '{}' (~cost({}))",
                    out_p.display(),
                    module.total_cost
                );
            }
            "llvm-ir" => {
                let out_p = output_path
                    .map(PathBuf::from)
                    .unwrap_or_else(|| in_p.with_extension("ll"));
                let ir = emit_llvm_ir(&program, report.total_cost);
                if let Err(e) = fs::write(&out_p, &ir) {
                    eprintln!(
                        "ошибка: не удалось записать LLVM IR '{}': {}",
                        out_p.display(),
                        e
                    );
                    process::exit(1);
                }
                println!("Сформирован [experimental] LLVM IR '{}'", out_p.display());
            }
            other => {
                eprintln!(
                    "ошибка: неподдерживаемая цель --emit={} (ожидается bytecode, exe или llvm-ir)",
                    other
                );
                process::exit(1);
            }
        }
        return;
    }

    if check_only {
        println!(
            "Проверка пройдена: '{}' (версия {}, допуск: {}, ~cost({}) / #[budget({})])",
            program.entry_name,
            program.lang_version,
            program.file_clearance.as_str(),
            report.total_cost,
            report.budget
        );
        return;
    }

    let cfg = VmConfig {
        max_steps,
        max_global_depth: max_depth,
        cli_args: script_args,
        target_arch,
        capture_output: false,
        ..VmConfig::default()
    };
    match execute_bytecode_with_config(&module, cfg) {
        Ok(res) => {
            if res.exit_code != 0 {
                process::exit(res.exit_code);
            }
        }
        Err(diag) => {
            eprintln!("{}", diag.format_with_source(&source));
            process::exit(1);
        }
    }
}
