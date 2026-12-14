use malgorath::bytecode::{
    compile_to_bytecode, decompile_to_malgorath, deserialize_bytecode, serialize_bytecode,
    MLGB_FORMAT_VERSION, MLGB_MAGIC,
};
use malgorath::codegen::{emit_llvm_ir, emit_native_exe, load_bundle_from_path};
use malgorath::dap::{handle_dap_command, DapCommand, SharedDebugState};
use malgorath::error::{ClearanceLevel, ErrorKind, Severity, Span};
use malgorath::files_lib::call_file;
use malgorath::lexer::{self, TokenKind};
use malgorath::lsp::{analyze_source_diagnostics, handle_lsp_message};
use malgorath::migrate::migrate_v2_to_v3;
use malgorath::parser::Parser;
use malgorath::typecheck;
use malgorath::value::Value;
use malgorath::vm::{execute_bytecode, execute_bytecode_with_config, VmConfig, VmExecutionResult};
use malgorath::win32_lib::{HostArchCaps, TargetArch};
use malgorath::win_lib::validate_vault_architectures;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};

fn compile_and_run_with_config(src: &str, cfg: VmConfig) -> Result<VmExecutionResult, String> {
    let tokens = lexer::tokenize(src).map_err(|d| d.to_string())?;
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program().map_err(|d| d.to_string())?;
    let report =
        typecheck::check_program_with_arch(&program, cfg.target_arch, HostArchCaps::detect());
    if report.has_errors() {
        let errs: Vec<String> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.to_string())
            .collect();
        return Err(errs.join("\n"));
    }
    let module = compile_to_bytecode(&program, report.total_cost);
    let bytes = serialize_bytecode(&module).map_err(|d| d.to_string())?;
    let decoded = deserialize_bytecode(&bytes).map_err(|d| d.to_string())?;
    execute_bytecode_with_config(&decoded, cfg).map_err(|d| d.to_string())
}

fn compile_and_run(src: &str) -> Result<VmExecutionResult, String> {
    let cfg = VmConfig {
        capture_output: true,
        ..VmConfig::default()
    };
    compile_and_run_with_config(src, cfg)
}

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("malgorath_test_{}_{}", label, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("не удалось создать временный каталог теста");
    dir
}

// ----------------------------------------------------------------------------
// 1. Все 23 примера из examples/ (01..10, v3.0, Files, Win, проекты 01..10)
// ----------------------------------------------------------------------------

#[test]
fn test_all_23_examples_compile_to_bytecode_and_run_on_vm() {
    let examples: [(&str, &str); 23] = [
        ("01_hello.mlg", include_str!("../../examples/01_hello.mlg")),
        (
            "02_rune_visibility.mlg",
            include_str!("../../examples/02_rune_visibility.mlg"),
        ),
        (
            "03_seal_matrix_det.mlg",
            include_str!("../../examples/03_seal_matrix_det.mlg"),
        ),
        (
            "04_branch_nested.mlg",
            include_str!("../../examples/04_branch_nested.mlg"),
        ),
        (
            "05_loopforge_all.mlg",
            include_str!("../../examples/05_loopforge_all.mlg"),
        ),
        (
            "06_forge_try_cascade.mlg",
            include_str!("../../examples/06_forge_try_cascade.mlg"),
        ),
        (
            "07_simpson_integral.mlg",
            include_str!("../../examples/07_simpson_integral.mlg"),
        ),
        (
            "08_rk4_ode.mlg",
            include_str!("../../examples/08_rk4_ode.mlg"),
        ),
        (
            "09_system_core.mlg",
            include_str!("../../examples/09_system_core.mlg"),
        ),
        (
            "10_geometry_complex.mlg",
            include_str!("../../examples/10_geometry_complex.mlg"),
        ),
        (
            "11_v3_types_control.mlg",
            include_str!("../../examples/11_v3_types_control.mlg"),
        ),
        (
            "12_files_and_headers.mlg",
            include_str!("../../examples/12_files_and_headers.mlg"),
        ),
        (
            "13_win_platform.mlg",
            include_str!("../../examples/13_win_platform.mlg"),
        ),
        (
            "14_proj01_calculator.mlg",
            include_str!("../../examples/14_proj01_calculator.mlg"),
        ),
        (
            "15_proj02_guess_number.mlg",
            include_str!("../../examples/15_proj02_guess_number.mlg"),
        ),
        (
            "16_proj03_word_count.mlg",
            include_str!("../../examples/16_proj03_word_count.mlg"),
        ),
        (
            "17_proj04_verified_copy.mlg",
            include_str!("../../examples/17_proj04_verified_copy.mlg"),
        ),
        (
            "18_proj05_hex_viewer.mlg",
            include_str!("../../examples/18_proj05_hex_viewer.mlg"),
        ),
        (
            "19_proj06_pattern_search.mlg",
            include_str!("../../examples/19_proj06_pattern_search.mlg"),
        ),
        (
            "20_proj07_header_reader.mlg",
            include_str!("../../examples/20_proj07_header_reader.mlg"),
        ),
        (
            "21_proj08_rle_archiver.mlg",
            include_str!("../../examples/21_proj08_rle_archiver.mlg"),
        ),
        (
            "22_proj09_sort_benchmark.mlg",
            include_str!("../../examples/22_proj09_sort_benchmark.mlg"),
        ),
        (
            "23_proj10_mini_notepad.mlg",
            include_str!("../../examples/23_proj10_mini_notepad.mlg"),
        ),
    ];

    for (name, src) in examples {
        let res = compile_and_run(src);
        assert!(
            res.is_ok(),
            "Пример {} завершился с ошибкой: {:?}",
            name,
            res.err()
        );
        let ok_res = res.unwrap();
        assert_eq!(
            ok_res.exit_code, 0,
            "Ненулевой код выхода в примере {}",
            name
        );
        assert!(
            !ok_res.stdout.trim().is_empty(),
            "Пример {} не вывел результат в stdout",
            name
        );
    }
}

// ----------------------------------------------------------------------------
// 2. Лексер, парсер (строка:столбец + восстановление), миграция v2 -> v3
// ----------------------------------------------------------------------------

#[test]
fn test_lexer_literals_and_russian_error_location() {
    let tokens = lexer::tokenize("0b1010 'Я' 0xFF 12.5").unwrap();
    assert!(matches!(tokens[0].kind, TokenKind::IntLit(10)));
    assert!(matches!(tokens[1].kind, TokenKind::CharLit('Я')));
    assert!(matches!(tokens[2].kind, TokenKind::IntLit(255)));
    assert!(
        matches!(tokens[3].kind, TokenKind::FloatLit { value, .. } if (value - 12.5).abs() < 1e-9)
    );

    let err = lexer::tokenize("open<imm> s := \"незакрытая строка").unwrap_err();
    assert_eq!(err.kind, ErrorKind::LexError);
    assert_eq!(err.span.line, 1);
    assert!(err.span.column >= 15);
    let formatted = err.format_with_source("open<imm> s := \"незакрытая строка");
    assert!(formatted.contains("строке 1, столбце"));
}

#[test]
fn test_parser_error_positions_and_multi_error_recovery() {
    let bad_src = r#"
#[lang(3.0)]
forge::entry["recovery_test"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
open<imm> a: int := 10 ~cost(1) ~mem(stack)
open<imm> b: int := ~cost(1) ~mem(stack);
"#;
    let tokens = lexer::tokenize(bad_src).unwrap();
    let mut parser = Parser::new(tokens);
    let (_prog, errors) = parser.parse_program_recovering();
    assert!(
        errors.len() >= 2,
        "Ожидалось >= 2 восстановленных ошибок парсера, получено {}",
        errors.len()
    );
    for e in &errors {
        assert!(e.span.line >= 1 && e.span.column >= 1);
        let formatted = e.format_with_source(bad_src);
        assert!(formatted.contains('^'));
    }
}

#[test]
fn test_migrate_v2_to_v3() {
    let v2_src = r#"forge::entry["old_app"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(10)]
System->>println("Привет");
"#;
    let (migrated, changes) = migrate_v2_to_v3(v2_src);
    assert!(migrated.contains("#[lang(3.0)]"));
    assert!(migrated.contains("System->>echoln(\"Привет\");"));
    assert!(!changes.is_empty());
    let run = compile_and_run(&migrated).unwrap();
    assert_eq!(run.stdout.trim(), "Привет");
}

// ----------------------------------------------------------------------------
// 3. Проверка типов: позитивные и негативные кейсы для каждого «жёсткого» правила
// ----------------------------------------------------------------------------

#[test]
fn test_typecheck_prologue_and_terminator_rules() {
    // Отсутствует budget -> PrologueError
    let no_budget = r#"
forge::entry["no_budget"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
locked<imm> x: int := 5 ~cost(1) ~mem(stack);
"#;
    let err = Parser::new(lexer::tokenize(no_budget).unwrap())
        .parse_program()
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PrologueError);

    // Несовпадение ::end[...] -> TerminatorMismatch
    let bad_end = r#"
forge::entry["bad_end"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(10)]
seal[purity: io, depth: 4] Alpha(): void <{
    System->>echo("x");
}> ::end[Beta];
"#;
    let err2 = Parser::new(lexer::tokenize(bad_end).unwrap())
        .parse_program()
        .unwrap_err();
    assert_eq!(err2.kind, ErrorKind::TerminatorMismatch);
}

#[test]
fn test_typecheck_cost_budget_mutability_mem_arena_purity_cast_err_clearance() {
    // MissingCostAnnotation
    let no_cost = r#"
forge::entry["bad_cost"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(10)]
locked<imm> x: int := 5 ~mem(stack);
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(no_cost).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::MissingCostAnnotation));

    // BudgetExceededError (статическая стоимость)
    let over_budget = r#"
forge::entry["over_budget"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(3)]
locked<imm> x: int := 5 ~cost(10) ~mem(stack);
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(over_budget).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::BudgetExceededError));

    // MutabilityError (<imm>)
    let bad_mut = r#"
forge::entry["bad_mut"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(10)]
locked<imm> x: int := 5 ~cost(1) ~mem(stack);
x := 6;
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_mut).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::MutabilityError));

    // MemoryTierError (строка на стеке) и ArenaError (арена вне forge_arena)
    let bad_mem = r#"
forge::entry["bad_mem"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
locked<imm> s: string := "oops" ~cost(1) ~mem(stack);
locked<imm> n: int := 42 ~cost(1) ~mem(arena);
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_mem).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::MemoryTierError));
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::ArenaError));

    // PurityViolationError и CastRequiredError
    let bad_pure = r#"
forge::entry["bad_pure"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
seal[purity: pure, depth: 4] BadFn(in x: int): string <{
    System->>echo("illegal io");
    seal_return "x=" + x;
}> ::end[BadFn];
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_pure).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::PurityViolationError));
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::CastRequiredError));

    // MissingSealErr
    let bad_try = r#"
forge::entry["bad_try"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(10)]
forge_try <{
    System->>echo("hi");
}> ::fault(e: SystemError) <{
    System->>echo(e->>message());
}>
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_try).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::MissingSealErr));

    // ClearanceError (недостаточный допуск для SystemCore)
    let bad_clr = r#"
forge::entry["bad_clr"];
vault<Program@1.0, System@1.0, SystemCore@1.0>::bind;
#[clearance(user)]
#[budget(100)]
open<imm> cpu: string := SystemCore->>cpu_info()->>summary() ~cost(50) ~mem(heap);
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_clr).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(rep
        .diagnostics
        .iter()
        .any(|d| d.kind == ErrorKind::ClearanceError));
}

#[test]
fn test_typecheck_visibility_violation_and_positive_passes() {
    let bad_vis = r#"
#[lang(3.0)]
forge::entry["bad_vis"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
rune SecretBox() {
    locked<imm> code: int := 777 ~cost(1) ~mem(stack);
} ::end[SecretBox];
open<imm> box: SecretBox := forge SecretBox() ~cost(1) ~mem(heap);
System->>echoln(box->>code);
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_vis).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.kind == ErrorKind::VisibilityError),
        "Доступ к locked полю снаружи должен вызывать VisibilityError"
    );

    // Позитивный случай с open полем проходит без ошибок
    let good_vis = r#"
#[lang(3.0)]
forge::entry["good_vis"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
rune OpenBox() {
    open<imm> code: int := 777 ~cost(1) ~mem(stack);
} ::end[OpenBox];
open<imm> box: OpenBox := forge OpenBox() ~cost(1) ~mem(heap);
System->>echoln(box->>code);
"#;
    let ok_res = compile_and_run(good_vis).unwrap();
    assert_eq!(ok_res.stdout.trim(), "777");
}

#[test]
fn test_v3_types_overflow_and_result_option_propagation() {
    let src = r#"
#[lang(3.0)]
forge::entry["types_overflow"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(40)]

seal[purity: pure, depth: 8] safe_step(in a: int, in b: int): result<int, MathError> <{
    if (b == 0) <{
        seal_return Err("ноль");
    }>
    seal_return Ok(a / b);
}> ::end[safe_step];

seal[purity: pure, depth: 8] double_div(in x: int, in d: int): result<int, MathError> <{
    open<imm> q: int := safe_step(x, d)? ~cost(1) ~mem(stack);
    seal_return Ok(q * 2);
}> ::end[double_div];

open<imm> w: u8 := cast<u8>(250) ~cost(1) ~mem(stack);
open<imm> wrapped: u8 := w->>wrapping_add(10) ~cost(1) ~mem(stack);
open<imm> r1: result<int, MathError> := double_div(100, 5) ~cost(1) ~mem(stack);
open<imm> r2: result<int, MathError> := double_div(100, 0) ~cost(1) ~mem(stack);
System->>echoln(System->>format("wrap={} r1={} r2_err={}", wrapped, r1->>unwrap(), r2->>err_message()));
"#;
    let res = compile_and_run(src).unwrap();
    let out = res.stdout.trim();
    assert!(out.starts_with("wrap=4 r1=40 r2_err=") && out.contains("ноль"));

    // Переполнение без wrapping_add останавливает VM ошибкой OverflowError
    let overflow_src = r#"
#[lang(3.0)]
forge::entry["overflow_trap"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
open<imm> x: u8 := cast<u8>(255) ~cost(1) ~mem(stack);
open<imm> y: u8 := x + cast<u8>(1) ~cost(1) ~mem(stack);
System->>echoln(y);
"#;
    let err = compile_and_run(overflow_src).unwrap_err();
    assert!(err.contains("E023") || err.contains("OverflowError") || err.contains("переполн"));
}

// ----------------------------------------------------------------------------
// 4. Настоящий байткод MLGBYTE3, round-trip, повреждение CRC32 и fuzz-тест
// ----------------------------------------------------------------------------

#[test]
fn test_bytecode_mlgbyte3_header_crc_and_full_roundtrip() {
    let src = include_str!("../../examples/03_seal_matrix_det.mlg");
    let orig_run = compile_and_run(src).unwrap();

    let tokens = lexer::tokenize(src).unwrap();
    let program = Parser::new(tokens).parse_program().unwrap();
    let report = typecheck::check_program(&program);
    let module = compile_to_bytecode(&program, report.total_cost);
    let bytes = serialize_bytecode(&module).unwrap();

    // Проверка заголовка MLGBYTE3 и версии 3
    assert_eq!(&bytes[0..8], MLGB_MAGIC);
    let ver = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    assert_eq!(ver, MLGB_FORMAT_VERSION);

    // Повреждение любого байта полезной нагрузки должно отвергаться по CRC32
    let mut corrupted = bytes.clone();
    let last = corrupted.len() - 1;
    corrupted[last] ^= 0xAA;
    let corrupt_err = deserialize_bytecode(&corrupted).unwrap_err();
    assert_eq!(corrupt_err.kind, ErrorKind::BytecodeError);

    // Декомпиляция из опкодов и повторное исполнение (round-trip)
    let decoded = deserialize_bytecode(&bytes).unwrap();
    let decompiled = decompile_to_malgorath(&decoded);
    let rt_run = compile_and_run(&decompiled)
        .expect("Декомпилированный код должен компилироваться и выполняться");
    assert_eq!(orig_run.stdout, rt_run.stdout);
}

#[test]
fn test_bytecode_deserializer_fuzz_no_panics() {
    // Разные повреждённые, укороченные и псевдослучайные буферы не должны вызывать panic!
    let seed_hello = {
        let p = Parser::new(lexer::tokenize(include_str!("../../examples/01_hello.mlg")).unwrap())
            .parse_program()
            .unwrap();
        let r = typecheck::check_program(&p);
        serialize_bytecode(&compile_to_bytecode(&p, r.total_cost)).unwrap()
    };

    // Все префиксы (усечённые буферы)
    for len in 0..seed_hello.len().min(96) {
        let _ = deserialize_bytecode(&seed_hello[..len]);
    }

    // Детерминированные псевдослучайные мутации и длинные мусорные заголовки
    let mut state: u64 = 0x1234_5678_9ABC_DEF0;
    for case_idx in 0..120 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let len = ((state >> 32) as usize % 256).saturating_add(1);
        let mut buf = Vec::with_capacity(len);
        if case_idx % 3 == 0 {
            buf.extend_from_slice(MLGB_MAGIC);
        }
        while buf.len() < len {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            buf.push((state >> 56) as u8);
        }
        let _ = deserialize_bytecode(&buf);
    }
}

// ----------------------------------------------------------------------------
// 5. VM: защита от бесконечных циклов, глубина рекурсии 10_000, очистка областей видимости
// ----------------------------------------------------------------------------

#[test]
fn test_vm_infinite_loop_stops_with_budget_exceeded() {
    let inf_src = r#"
#[lang(3.0)]
forge::entry["infinite_loop"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]
open<mut> c: int := 0 ~cost(1) ~mem(stack);
loopforge#infinite <{
    c := c + 1;
    if (c < 0) <{
        break_forge;
    }>
}> ::end[loopforge];
"#;
    let tokens = lexer::tokenize(inf_src).unwrap();
    let program = Parser::new(tokens).parse_program().unwrap();
    let report = typecheck::check_program(&program);
    let module = compile_to_bytecode(&program, report.total_cost);
    let cfg = VmConfig {
        max_steps: Some(250),
        capture_output: true,
        ..VmConfig::default()
    };
    let err = execute_bytecode_with_config(&module, cfg).unwrap_err();
    assert_eq!(err.kind, ErrorKind::BudgetExceededError);
}

#[test]
fn test_vm_recursion_limit_10000_triggers_stack_depth_fault_without_rust_overflow() {
    let rec_src = r#"
#[lang(3.0)]
forge::entry["deep_recursion"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(100)]
seal[purity: pure, depth: 20000] dive(in n: int): int <{
    if (n <= 0) <{
        seal_return 0;
    }>
    seal_return 1 + dive(n - 1);
}> ::end[dive];

open<imm> res: int := dive(12000) ~cost(1) ~mem(stack);
System->>echoln(res);
"#;
    let tokens = lexer::tokenize(rec_src).unwrap();
    let program = Parser::new(tokens).parse_program().unwrap();
    let report = typecheck::check_program(&program);
    assert!(!report.has_errors());
    let module = compile_to_bytecode(&program, report.total_cost);
    let cfg = VmConfig {
        max_steps: Some(1_000_000),
        max_global_depth: 10_000,
        capture_output: true,
        ..VmConfig::default()
    };
    let err = execute_bytecode_with_config(&module, cfg).unwrap_err();
    assert_eq!(err.kind, ErrorKind::StackDepthFault);
}

#[test]
fn test_vm_scope_cleanup_on_early_return_and_try_propagate() {
    let src = r#"
#[lang(3.0)]
forge::entry["scope_cleanup"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(60)]
seal[purity: pure, depth: 8] fail_inner(in flag: bool): result<int, MathError> <{
    if (flag) <{
        seal_return Err("сбой внутри");
    }>
    seal_return Ok(10);
}> ::end[fail_inner];

seal[purity: pure, depth: 8] outer(in flag: bool): result<int, MathError> <{
    if (true) <{
        open<imm> local_shadow: int := 777 ~cost(1) ~mem(stack);
        open<imm> v: int := fail_inner(flag)? ~cost(1) ~mem(stack);
        seal_return Ok(v + local_shadow);
    }>
    seal_return Ok(0);
}> ::end[outer];

open<imm> local_shadow: int := 123 ~cost(1) ~mem(stack);
open<imm> e: result<int, MathError> := outer(true) ~cost(1) ~mem(stack);
prove(e->>is_err(), "Ожидалась ошибка через ?");
prove(local_shadow == 123, "Внешняя переменная не должна быть перезаписана при раскрутке");
System->>echoln("ok_scope");
"#;
    let res = compile_and_run(src).unwrap();
    assert_eq!(res.stdout.trim(), "ok_scope");
}

// ----------------------------------------------------------------------------
// 6. --emit=exe (трейлер MALGORATH_EXE_V3 + отказ при порче) и LLVM IR
// ----------------------------------------------------------------------------

#[test]
fn test_emit_native_exe_trailer_crc_and_llvm_ir() {
    let dir = make_temp_dir("exe_bundle");
    let exe_out = dir.join("test_bundle.bin");

    let src = include_str!("../../examples/01_hello.mlg");
    let program = Parser::new(lexer::tokenize(src).unwrap())
        .parse_program()
        .unwrap();
    let report = typecheck::check_program(&program);
    let module = compile_to_bytecode(&program, report.total_cost);

    emit_native_exe(&module, &exe_out).unwrap();
    let loaded = load_bundle_from_path(&exe_out)
        .unwrap()
        .expect("Трейлер MALGORATH_EXE_V3 должен обнаружиться");
    let vm_res = execute_bytecode(&loaded).unwrap();
    assert_eq!(vm_res.exit_code, 0);

    // Повреждаем байт полезной нагрузки прямо перед 28-байтным трейлером
    let mut raw = fs::read(&exe_out).unwrap();
    let corrupt_idx = raw.len() - 32;
    raw[corrupt_idx] ^= 0x5A;
    fs::write(&exe_out, &raw).unwrap();
    let err = load_bundle_from_path(&exe_out).unwrap_err();
    assert_eq!(err.kind, ErrorKind::BytecodeError);

    // Проверка генерации базового LLVM IR [experimental]
    let ir_src = r#"
#[lang(3.0)]
forge::entry["llvm_sample"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(30)]
seal[purity: pure, depth: 4] add_two(in a: int, in b: int): int <{
    seal_return a + b;
}> ::end[add_two];
open<imm> s: int := add_two(3, 4) ~cost(1) ~mem(stack);
if (s > 5) <{
    System->>echoln(s);
}>
"#;
    let ir_prog = Parser::new(lexer::tokenize(ir_src).unwrap())
        .parse_program()
        .unwrap();
    let ir = emit_llvm_ir(&ir_prog, 5);
    assert!(ir.contains("experimental"));
    assert!(ir.contains("define i64 @mlg_seal_add_two"));
    assert!(ir.contains("define i32 @main()"));
    assert!(ir.contains("call i32 (i8*, ...) @printf"));

    let _ = fs::remove_dir_all(&dir);
}

// ----------------------------------------------------------------------------
// 7. Win / Win32 / Win64 правила разрядности и Files (.bak, read_header, auto-close)
// ----------------------------------------------------------------------------

#[test]
fn test_win_win32_win64_architecture_matrix() {
    let caps_64_with_wow = HostArchCaps {
        os: "windows",
        cpu_arch: "x86_64",
        pointer_width: 64,
        supports_32bit: true,
        supports_64bit: true,
        wow64_active: false,
    };
    let caps_pure_64_no_wow = HostArchCaps {
        os: "windows",
        cpu_arch: "aarch64",
        pointer_width: 64,
        supports_32bit: false,
        supports_64bit: true,
        wow64_active: false,
    };
    let caps_32_only = HostArchCaps {
        os: "windows",
        cpu_arch: "x86",
        pointer_width: 32,
        supports_32bit: true,
        supports_64bit: false,
        wow64_active: false,
    };

    // Универсальный Win разрешён всегда
    assert!(validate_vault_architectures(
        &["Win".to_string()],
        TargetArch::Auto,
        caps_32_only,
        Span::unknown()
    )
    .is_ok());
    assert!(validate_vault_architectures(
        &["Win".to_string()],
        TargetArch::Auto,
        caps_64_with_wow,
        Span::unknown()
    )
    .is_ok());

    // Win64 на 32-битной системе -> ArchitectureError
    let err64 = validate_vault_architectures(
        &["Win64".to_string()],
        TargetArch::Auto,
        caps_32_only,
        Span::unknown(),
    )
    .unwrap_err();
    assert_eq!(err64.kind, ErrorKind::ArchitectureError);
    assert!(err64.message.contains("64-разрядн"));

    // Win32 на чистой 64-битной без WOW64 -> ArchitectureError
    let err32 = validate_vault_architectures(
        &["Win32".to_string()],
        TargetArch::Auto,
        caps_pure_64_no_wow,
        Span::unknown(),
    )
    .unwrap_err();
    assert_eq!(err32.kind, ErrorKind::ArchitectureError);
    assert!(err32.message.contains("32-разрядн"));

    // Win32 + Win64 одновременно -> ConflictingArchitectureError
    let conflict = validate_vault_architectures(
        &["Win32".to_string(), "Win64".to_string()],
        TargetArch::Auto,
        caps_64_with_wow,
        Span::unknown(),
    )
    .unwrap_err();
    assert_eq!(conflict.kind, ErrorKind::ConflictingArchitectureError);
}

#[test]
fn test_files_patch_backup_headers_and_system_dir_clearance() {
    let dir = make_temp_dir("files_api");
    let target = dir.join("firmware.bin");
    fs::write(
        &target,
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x20\x00\x00\x00\x10\x08\x06",
    )
    .unwrap();

    let mut reg = malgorath::files_lib::FileRegistry::new();

    // Проверка read_header PNG
    let hdr_val = call_file(
        &mut reg,
        "read_header",
        vec![Value::String(target.to_string_lossy().to_string())],
        ClearanceLevel::User,
        Span::unknown(),
    )
    .unwrap();
    match hdr_val {
        Value::ResultVal(Ok(inner)) => {
            if let Value::Map(m) = *inner {
                let borrow = m.borrow();
                assert_eq!(
                    borrow.get("format").map(|v| v.to_string()),
                    Some("PNG".to_string())
                );
            } else {
                panic!("Ожидался Map от read_header");
            }
        }
        other => panic!("Ожидался Ok от read_header, получено {:?}", other),
    }

    // Проверка patch_bytes с обязательным созданием .bak
    let patch_res = call_file(
        &mut reg,
        "patch_bytes",
        vec![
            Value::String(target.to_string_lossy().to_string()),
            Value::Int(19),
            Value::Bytes(Rc::new(RefCell::new(vec![0x40]))),
        ],
        ClearanceLevel::User,
        Span::unknown(),
    )
    .unwrap();
    assert!(matches!(patch_res, Value::ResultVal(Ok(_))));
    let bak = PathBuf::from(format!("{}.bak", target.display()));
    assert!(
        bak.exists(),
        "patch_bytes обязан создавать резервную копию .bak"
    );

    // Системный путь при user-допуске должен отвергаться через ClearanceError
    let sys_err = call_file(
        &mut reg,
        "open",
        vec![
            Value::String("/etc/malgorath_forbidden.txt".to_string()),
            Value::String("write".to_string()),
        ],
        ClearanceLevel::User,
        Span::unknown(),
    )
    .unwrap_err();
    assert_eq!(sys_err.kind, ErrorKind::ClearanceError);

    // Проверка предупреждения при автоматическом закрытии незакрытого дескриптора
    let opened = call_file(
        &mut reg,
        "open",
        vec![
            Value::String(target.to_string_lossy().to_string()),
            Value::String("read".to_string()),
        ],
        ClearanceLevel::User,
        Span::unknown(),
    )
    .unwrap();
    assert!(matches!(opened, Value::ResultVal(Ok(_))));
    let warns = reg.close_all_with_warnings();
    assert_eq!(warns.len(), 1);
    assert!(warns[0].contains("W001"));

    let _ = fs::remove_dir_all(&dir);
}

// ----------------------------------------------------------------------------
// 8. LSP (диагностика, completion, hover, definition, symbol, formatting) и DAP
// ----------------------------------------------------------------------------

#[test]
fn test_lsp_diagnostics_completion_hover_definition_symbols_formatting() {
    let sample = r#"#[lang(3.0)]
forge::entry["lsp_test"];
vault<Program@1.0, System@1.0, Win@1.0>::bind;
#[clearance(user)]
#[budget(40)]
seal[purity: pure, depth: 4] helper(in x: int): int <{
    seal_return x + 1;
}> ::end[helper];
open<imm> v: int := helper(5) ~cost(1) ~mem(stack);
Win->>
"#;
    let uri = "file:///test.mlg";
    let mut docs = HashMap::new();

    let init = handle_lsp_message(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        &mut docs,
    )
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "malgorath-lsp");

    handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "text": sample } }
        }),
        &mut docs,
    );

    // Completion на Win->>
    let comp = handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 9, "character": 6 } }
        }),
        &mut docs,
    )
    .unwrap();
    let items = comp["result"]["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["label"] == "os_info"));

    // Hover на слове seal
    let hov = handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 5, "character": 1 } }
        }),
        &mut docs,
    )
    .unwrap();
    assert!(hov["result"]["contents"]["value"]
        .as_str()
        .unwrap()
        .contains("seal"));

    // Definition для helper
    let def = handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 8, "character": 22 } }
        }),
        &mut docs,
    )
    .unwrap();
    assert_eq!(def["result"]["range"]["start"]["line"], 5);

    // Document symbols
    let syms = handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "textDocument/documentSymbol",
            "params": { "textDocument": { "uri": uri } }
        }),
        &mut docs,
    )
    .unwrap();
    let sym_arr = syms["result"].as_array().unwrap();
    assert!(sym_arr.iter().any(|s| s["name"] == "helper"));

    // Formatting
    let fmt = handle_lsp_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "textDocument/formatting",
            "params": { "textDocument": { "uri": uri } }
        }),
        &mut docs,
    )
    .unwrap();
    assert!(!fmt["result"].as_array().unwrap().is_empty());

    // Несколько диагностик при восстановлении парсера
    let broken = "#[lang(3.0)]\nforge::entry[\"x\"];\nvault<Program@1.0, System@1.0>::bind;\n#[clearance(user)]\n#[budget(10)]\nopen<imm> a: int := 1 ~cost(1) ~mem(stack)\nopen<imm> b: int := ~cost(1) ~mem(stack);\n";
    let diags = analyze_source_diagnostics(broken);
    assert!(diags.len() >= 2);
}

#[test]
fn test_dap_protocol_initialize_launch_breakpoints_threads() {
    let breakpoints = Arc::new(Mutex::new(HashMap::<String, HashSet<usize>>::new()));
    let shared_state = Arc::new(Mutex::new(SharedDebugState::default()));
    let mut cmd_tx: Option<mpsc::Sender<DapCommand>> = None;
    let (evt_tx, _evt_rx) = mpsc::channel();
    let mut launch_program: Option<String> = None;
    let mut launch_args = Vec::new();
    let mut stop_on_entry = false;
    let mut seq = 1u64;

    let init = handle_dap_command(
        "initialize",
        &json!({}),
        1,
        &mut seq,
        &breakpoints,
        &shared_state,
        &mut cmd_tx,
        &evt_tx,
        &mut launch_program,
        &mut launch_args,
        &mut stop_on_entry,
    );
    assert_eq!(init.reply["success"], true);
    assert!(!init.extra_events.is_empty());

    let launch = handle_dap_command(
        "launch",
        &json!({ "program": "examples/01_hello.mlg", "stopOnEntry": true }),
        2,
        &mut seq,
        &breakpoints,
        &shared_state,
        &mut cmd_tx,
        &evt_tx,
        &mut launch_program,
        &mut launch_args,
        &mut stop_on_entry,
    );
    assert_eq!(launch.reply["success"], true);
    assert!(stop_on_entry);

    let bps = handle_dap_command(
        "setBreakpoints",
        &json!({
            "source": { "path": "examples/01_hello.mlg" },
            "breakpoints": [{ "line": 12 }]
        }),
        3,
        &mut seq,
        &breakpoints,
        &shared_state,
        &mut cmd_tx,
        &evt_tx,
        &mut launch_program,
        &mut launch_args,
        &mut stop_on_entry,
    );
    assert_eq!(bps.reply["body"]["breakpoints"][0]["verified"], true);

    let threads = handle_dap_command(
        "threads",
        &json!({}),
        4,
        &mut seq,
        &breakpoints,
        &shared_state,
        &mut cmd_tx,
        &evt_tx,
        &mut launch_program,
        &mut launch_args,
        &mut stop_on_entry,
    );
    assert_eq!(threads.reply["body"]["threads"][0]["id"], 1);
}

// ----------------------------------------------------------------------------
// 9. Malgorath v3.1: Этапы 2-8 (функции без вызова, классы/точка, input, Time, OS)
// ----------------------------------------------------------------------------

#[test]
fn test_stage2_functions_and_methods_never_run_without_call() {
    // 1) Объявлена seal main и другие функции, но ни одна не вызвана -> пустой вывод
    let uncalled = r#"
#[lang(3.0)]
forge::entry["uncalled_only"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(30)]

seal[purity: io, depth: 4] main(): void <{
    System->>echoln("SHOULD_NOT_RUN_MAIN");
}> ::end[main];

seal[purity: io, depth: 4] greet(): void <{
    System->>echoln("SHOULD_NOT_RUN_GREET");
}> ::end[greet];

rune SilentBox() {
    open<imm> v: int := 1 ~cost(1) ~mem(stack);
    open seal[purity: io, depth: 4] ping(): void <{
        System->>echoln("SHOULD_NOT_RUN_METHOD");
    }> ::end[ping];
} ::end[SilentBox];

open<imm> box: SilentBox := forge SilentBox() ~cost(1) ~mem(heap);
"#;
    let res = compile_and_run(uncalled).unwrap();
    assert_eq!(
        res.stdout, "",
        "Невызванные seal main, greet и метод rune не должны ничего выводить"
    );

    // 2) Функция вызвана один раз -> вывод один раз
    let once = r#"
#[lang(3.0)]
forge::entry["called_once"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
seal[purity: io, depth: 4] say(): void <{
    System->>echoln("ONE");
}> ::end[say];
say();
"#;
    assert_eq!(compile_and_run(once).unwrap().stdout.trim(), "ONE");

    // 3) Функция вызвана дважды -> вывод дважды
    let twice = r#"
#[lang(3.0)]
forge::entry["called_twice"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
seal[purity: io, depth: 4] say(): void <{
    System->>echoln("TWO");
}> ::end[say];
say();
say();
"#;
    let two_out = compile_and_run(twice).unwrap().stdout;
    let lines: Vec<&str> = two_out.lines().collect();
    assert_eq!(lines, vec!["TWO", "TWO"]);
}

#[test]
fn test_stage3_rune_dot_static_visibility_mutability_and_arrays() {
    // Позитивный прогон примера 25 (точка, статика, конструктор, передача в функцию, массив)
    let ex25 = include_str!("../../examples/25_rune_oop_points.mlg");
    let res = compile_and_run(ex25).unwrap();
    assert!(res.stdout.contains("pt(7,15)"));
    assert!(res.stdout.contains("norm2[1] = 25"));

    // Запрет изменения <imm> поля снаружи и внутри -> MutabilityError
    let bad_imm_field = r#"
#[lang(3.0)]
forge::entry["imm_field"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
rune Pair(in a: int) {
    open<imm> id: int := a ~cost(1) ~mem(stack);
} ::end[Pair];
open<mut> p: Pair := Pair(5) ~cost(1) ~mem(heap);
p.id := 9;
"#;
    let rep = typecheck::check_program(
        &Parser::new(lexer::tokenize(bad_imm_field).unwrap())
            .parse_program()
            .unwrap(),
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.kind == ErrorKind::MutabilityError),
        "Изменение <imm> поля через точку должно давать MutabilityError"
    );
}

#[test]
fn test_stage4_system_input_variants_retry_and_eof() {
    // Проверяем пример 24 с корректными и ошибочными строками (повторный ввод при retry=true)
    let ex24 = include_str!("../../examples/24_input_calculator_survey.mlg");
    let cfg = VmConfig {
        capture_output: true,
        stdin_lines: Some(vec![
            "Алексей".to_string(),
            "не_число".to_string(),
            "3.5".to_string(),
            "2.0".to_string(),
            "может_быть".to_string(),
            "да".to_string(),
        ]),
        ..VmConfig::default()
    };
    let res = compile_and_run_with_config(ex24, cfg).unwrap();
    assert!(res.stdout.contains("Привет, Алексей!"));
    assert!(res.stdout.contains("Сумма = 5.5"));
    assert!(res.stdout.contains("Произведение = 7"));

    // При retry=false неверный int вызывает ParseError без паники
    let no_retry = r#"
#[lang(3.0)]
forge::entry["input_no_retry"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
open<imm> n: int := System->>input_int("Число: ", false) ~cost(1) ~mem(stack);
System->>echoln(n);
"#;
    let err_no_retry = compile_and_run_with_config(
        no_retry,
        VmConfig {
            capture_output: true,
            stdin_lines: Some(vec!["abc".to_string()]),
            ..VmConfig::default()
        },
    )
    .unwrap_err();
    assert!(err_no_retry.contains("ParseError") || err_no_retry.contains("Ожидалось целое число"));

    // Конец ввода (EOF) не роняет VM паникой, а возвращает IoError и ловится forge_try
    let eof_catch = r#"
#[lang(3.0)]
forge::entry["input_eof"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(30)]
forge_try <{
    open<imm> line: string := System->>input("Ввод: ") ~cost(1) ~mem(heap);
    System->>echoln(line);
}> ::fault(e: IoError) <{
    System->>echoln("EOF:" + e->>message());
}> ::seal_err;
"#;
    let eof_res = compile_and_run_with_config(
        eof_catch,
        VmConfig {
            capture_output: true,
            stdin_lines: Some(vec![]),
            ..VmConfig::default()
        },
    )
    .unwrap();
    assert!(eof_res.stdout.contains("EOF:"));
}

#[test]
fn test_stage5_6_files_and_math_parity_in_vm() {
    let dir = make_temp_dir("stage5_6_vm");
    let test_file = dir.join("lines.txt");
    let walk_file = dir.join("sub").join("inner.txt");
    fs::create_dir_all(walk_file.parent().unwrap()).unwrap();
    fs::write(&walk_file, "hello").unwrap();

    let test_file_esc = test_file.to_string_lossy().replace('\\', "\\\\");
    let dir_esc = dir.to_string_lossy().replace('\\', "\\\\");

    let src = r#"
#[lang(3.0)]
forge::entry["stage5_6_parity"];
vault<Program@1.0, System@1.0, Files@1.0, Algebra@1.0, Geometry@1.0, Complex@1.0, Calculus@1.0>::bind;
#[clearance(user)]
#[budget(120)]

open<imm> hf: FileHandle := File->>open("__PATH__", "write")->>unwrap() ~cost(1) ~mem(stack);
File->>write_fmt(hf, "Строка {}: {}\n", [1, "привет"])->>unwrap();
File->>close(hf)->>unwrap();
open<imm> all_text: string := File->>read_all_text("__PATH__")->>unwrap() ~cost(1) ~mem(heap);
open<imm> walked: array<string> := File->>walk_dir("__DIR__")->>unwrap() ~cost(1) ~mem(heap);

open<imm> p97: bool := Algebra->>is_prime(97) ~cost(1) ~mem(stack);
open<imm> m_mean: double := Algebra->>mean([2.0, 4.0, 6.0]) ~cost(1) ~mem(stack);
open<imm> poly_v: double := Calculus->>poly_eval([1.0, 2.0, 3.0], 2.0) ~cost(1) ~mem(stack);
open<imm> frac: array<int> := Algebra->>frac_add([1, 2], [1, 3]) ~cost(1) ~mem(heap);
open<imm> hull: array<vector2> := Geometry->>convex_hull([vector2(0.0, 0.0), vector2(2.0, 0.0), vector2(1.0, 0.5), vector2(0.0, 2.0)]) ~cost(1) ~mem(heap);
open<imm> fft_res: array<complex> := Complex->>fft([1.0, 0.0, 0.0, 0.0]) ~cost(1) ~mem(heap);
open<imm> roots: array<complex> := Calculus->>poly_roots([-4.0, 0.0, 1.0]) ~cost(1) ~mem(heap);

System->>echoln(System->>format("text_ok={} walked={} prime={} mean={} poly={} frac={}/{} hull={} fft={} roots={}",
    all_text->>contains("привет"), walked->>len(), p97, m_mean, poly_v, frac[0], frac[1], hull->>len(), fft_res->>len(), roots->>len()));
"#
    .replace("__PATH__", &test_file_esc)
    .replace("__DIR__", &dir_esc);
    let res = compile_and_run(&src).unwrap();
    let out = res.stdout.trim();
    assert!(out.contains("text_ok=true"));
    assert!(out.contains("prime=true"));
    assert!(out.contains("mean=4"));
    assert!(out.contains("poly=17"));
    assert!(out.contains("frac=5/6"));
    assert!(out.contains("hull=3"));
    assert!(out.contains("fft=4"));
    assert!(out.contains("roots=2"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_stage7_time_and_win_integration() {
    // Проверка примера 26 целиком
    let ex26 = include_str!("../../examples/26_time_stopwatch.mlg");
    let res26 = compile_and_run(ex26).unwrap();
    assert!(res26.stdout.contains("Дата:"));
    assert!(res26.stdout.contains("uptime="));

    // Большая пауза не тратит max_steps, но даёт предупреждение W001
    let big_sleep = r#"
#[lang(3.0)]
forge::entry["time_budget_sleep"];
vault<Program@1.0, System@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(10)]
Time->>sleep(120);
System->>echoln("done_sleep");
"#;
    let res = compile_and_run_with_config(
        big_sleep,
        VmConfig {
            capture_output: true,
            max_steps: Some(15),
            skip_sleep_for_test: true,
            ..VmConfig::default()
        },
    )
    .unwrap();
    assert_eq!(res.stdout.trim(), "done_sleep");
    assert!(res.warnings.iter().any(|w| w.contains("W001")));

    // Отрицательное время сна -> MathError
    let neg_sleep = r#"
#[lang(3.0)]
forge::entry["neg_sleep"];
vault<Program@1.0, System@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(20)]
Time->>sleep(-0.5);
"#;
    let err = compile_and_run(neg_sleep).unwrap_err();
    assert!(err.contains("MathError"));
}

#[test]
fn test_stage8_os_clearance_admin_start_script_and_audit() {
    let ex27 = include_str!("../../examples/27_os_root_admin.mlg");

    // 1) Принудительный отказ для не-администратора (без паники, AccessDenied)
    let denied = compile_and_run_with_config(
        ex27,
        VmConfig {
            capture_output: true,
            force_non_admin: true,
            ..VmConfig::default()
        },
    )
    .unwrap_err();
    assert!(
        denied.contains("Отказано в доступе"),
        "Ожидался отказ в доступе OS, получено: {}",
        denied
    );

    // 2) OS->>start("child.mlg") из топ-уровня и из функции + журнал аудита
    let dir = make_temp_dir("os_start_child");
    let child_path = dir.join("child.mlg");
    let audit_path = dir.join("os_audit.log");
    fs::write(
        &child_path,
        r#"#[lang(3.0)]
forge::entry["child_script"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
System->>echoln("CHILD_SCRIPT_OK");
"#,
    )
    .unwrap();

    let child_esc = child_path.to_string_lossy().replace('\\', "\\\\");
    let audit_esc = audit_path.to_string_lossy().replace('\\', "\\\\");
    let missing_esc = dir
        .join("missing.mlg")
        .to_string_lossy()
        .replace('\\', "\\\\");

    let parent_src = r#"
#[lang(3.0)]
forge::entry["os_parent"];
vault<Program@1.0, System@1.0, OS@1.0>::bind;
#[clearance(root)]
#[budget(60)]

seal[purity: sys, depth: 4] launch_from_fn(in p: string): int <{
    seal_return OS->>start(p)->>unwrap();
}> ::end[launch_from_fn];

OS->>set_audit_log("__AUDIT__")->>unwrap();
open<imm> c1: int := OS->>start("__CHILD__")->>unwrap() ~cost(1) ~mem(stack);
open<imm> c2: int := launch_from_fn("__CHILD__") ~cost(1) ~mem(stack);
open<imm> bad: result<int, SystemError> := OS->>start("__MISSING__") ~cost(1) ~mem(stack);
open<imm> kill_no: result<void, SystemError> := OS->>kill_process(999999, false) ~cost(1) ~mem(stack);
System->>echoln(System->>format("c1={} c2={} bad={} kill_err={}", c1, c2, bad->>is_err(), kill_no->>is_err()));
"#
    .replace("__AUDIT__", &audit_esc)
    .replace("__CHILD__", &child_esc)
    .replace("__MISSING__", &missing_esc);

    let ok = compile_and_run_with_config(
        &parent_src,
        VmConfig {
            capture_output: true,
            allow_os_without_admin: true,
            ..VmConfig::default()
        },
    )
    .unwrap();
    assert!(ok.stdout.contains("c1=0 c2=0 bad=true kill_err=true"));
    let log_text = fs::read_to_string(&audit_path).unwrap();
    assert!(log_text.contains("start"));

    let _ = fs::remove_dir_all(&dir);
}
