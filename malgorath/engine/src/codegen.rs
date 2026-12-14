use crate::ast::{BinOp, Expr, LoopKind, Program, Stmt, TopLevelItem, UnaryOp};
use crate::bytecode::{crc32_ieee, deserialize_bytecode, serialize_bytecode, BytecodeModule};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const EXE_BUNDLE_MAGIC: &[u8; 16] = b"MALGORATH_EXE_V3";
/// Размер трейлера: [8 байт payload_len LE] [4 байта CRC32 LE] [16 байт magic] = 28 байт.
pub const EXE_TRAILER_LEN: usize = 28;
const MAX_BUNDLE_PAYLOAD_SIZE: u64 = 256 * 1024 * 1024;

struct BundleTrailer {
    payload_start: u64,
    payload_len: usize,
    expected_crc: u32,
}

/// Читает только 28-байтовый трейлер из конца файла без загрузки всего исполняемого файла в память.
fn read_bundle_trailer_from_file(file: &mut File) -> MlgResult<Option<BundleTrailer>> {
    let file_len = file
        .metadata()
        .map_err(|e| {
            Diagnostic::error(
                ErrorKind::SystemError,
                format!("Не удалось получить метаданные исполняемого файла: {}", e),
                Span::unknown(),
            )
        })?
        .len();

    if file_len < EXE_TRAILER_LEN as u64 {
        return Ok(None);
    }

    file.seek(SeekFrom::End(-(EXE_TRAILER_LEN as i64)))
        .map_err(|e| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                format!("Ошибка позиционирования в трейлере exe-файла: {}", e),
                Span::unknown(),
            )
        })?;

    let mut trailer = [0u8; EXE_TRAILER_LEN];
    file.read_exact(&mut trailer).map_err(|e| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            format!("Не удалось прочитать трейлер exe-файла: {}", e),
            Span::unknown(),
        )
    })?;

    if &trailer[12..28] != EXE_BUNDLE_MAGIC {
        return Ok(None);
    }

    let len_bytes: [u8; 8] = trailer[0..8].try_into().map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Повреждено поле длины в трейлере exe-файла",
            Span::unknown(),
        )
    })?;
    let crc_bytes: [u8; 4] = trailer[8..12].try_into().map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Повреждена контрольная сумма в трейлере exe-файла",
            Span::unknown(),
        )
    })?;

    let payload_len_u64 = u64::from_le_bytes(len_bytes);
    let expected_crc = u32::from_le_bytes(crc_bytes);

    if payload_len_u64 == 0 || payload_len_u64 > MAX_BUNDLE_PAYLOAD_SIZE {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            format!(
                "Недопустимый размер встроенной секции байткода ({} байт)",
                payload_len_u64
            ),
            Span::unknown(),
        ));
    }

    let total_bundle_len = payload_len_u64
        .checked_add(EXE_TRAILER_LEN as u64)
        .ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                "Переполнение при вычислении границ встроенного байткода",
                Span::unknown(),
            )
        })?;

    if total_bundle_len > file_len {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            "Встроенная секция байткода в exe-файле обрезана или повреждена",
            Span::unknown(),
        ));
    }

    let payload_len = usize::try_from(payload_len_u64).map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Размер секции байткода превышает адресное пространство платформы",
            Span::unknown(),
        )
    })?;

    let payload_start = file_len - total_bundle_len;
    Ok(Some(BundleTrailer {
        payload_start,
        payload_len,
        expected_crc,
    }))
}

/// Загружает встроенный байткод из указанного exe-файла, читая только трейлер и полезную нагрузку.
pub fn load_bundle_from_path(path: &Path) -> MlgResult<Option<BytecodeModule>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let Some(info) = read_bundle_trailer_from_file(&mut file)? else {
        return Ok(None);
    };

    file.seek(SeekFrom::Start(info.payload_start))
        .map_err(|e| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                format!("Не удалось перейти к секции байткода: {}", e),
                Span::unknown(),
            )
        })?;

    let mut payload = vec![0u8; info.payload_len];
    file.read_exact(&mut payload).map_err(|e| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            format!("Ошибка чтения секции байткода из exe-файла: {}", e),
            Span::unknown(),
        )
    })?;

    let actual_crc = crc32_ieee(&payload);
    if actual_crc != info.expected_crc {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            format!(
                "Повреждён встроенный байткод в exe-файле: CRC32 не совпадает (0x{:08X} != 0x{:08X})",
                actual_crc, info.expected_crc
            ),
            Span::unknown(),
        ));
    }

    let module = deserialize_bytecode(&payload)?;
    Ok(Some(module))
}

/// Проверяет, содержит ли текущий исполняемый файл встроенный байткод Malgorath.
pub fn load_embedded_bundle() -> MlgResult<Option<BytecodeModule>> {
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return Ok(None),
    };
    load_bundle_from_path(&exe_path)
}

/// Создаёт автономный исполняемый файл, прикрепляя скомпилированный байткод `MLGBYTE3` и 28-байтовый трейлер.
pub fn emit_native_exe(module: &BytecodeModule, out_path: &Path) -> MlgResult<()> {
    let bytecode_bytes = serialize_bytecode(module)?;

    let current_exe = std::env::current_exe().map_err(|e| {
        Diagnostic::error(
            ErrorKind::SystemError,
            format!("Не удалось определить путь к рантайму Malgorath: {}", e),
            Span::unknown(),
        )
    })?;

    let mut stub_len = fs::metadata(&current_exe)
        .map_err(|e| {
            Diagnostic::error(
                ErrorKind::SystemError,
                format!(
                    "Не удалось прочитать рантайм '{}': {}",
                    current_exe.display(),
                    e
                ),
                Span::unknown(),
            )
        })?
        .len();

    if let Ok(mut exe_file) = File::open(&current_exe) {
        if let Ok(Some(trailer)) = read_bundle_trailer_from_file(&mut exe_file) {
            stub_len = trailer.payload_start;
        }
    }

    let mut stub_file = File::open(&current_exe).map_err(|e| {
        Diagnostic::error(
            ErrorKind::SystemError,
            format!(
                "Не удалось открыть рантайм '{}': {}",
                current_exe.display(),
                e
            ),
            Span::unknown(),
        )
    })?;

    let stub_cap = usize::try_from(stub_len).map_err(|_| {
        Diagnostic::error(
            ErrorKind::SystemError,
            "Размер исполняемого файла превышает предел памяти",
            Span::unknown(),
        )
    })?;
    let mut stub_bytes = vec![0u8; stub_cap];
    stub_file.read_exact(&mut stub_bytes).map_err(|e| {
        Diagnostic::error(
            ErrorKind::SystemError,
            format!(
                "Ошибка чтения базового рантайма '{}': {}",
                current_exe.display(),
                e
            ),
            Span::unknown(),
        )
    })?;

    let payload_len = bytecode_bytes.len() as u64;
    let payload_crc = crc32_ieee(&bytecode_bytes);

    let mut out_bytes = stub_bytes;
    out_bytes.extend_from_slice(&bytecode_bytes);
    out_bytes.extend_from_slice(&payload_len.to_le_bytes());
    out_bytes.extend_from_slice(&payload_crc.to_le_bytes());
    out_bytes.extend_from_slice(EXE_BUNDLE_MAGIC);

    fs::write(out_path, &out_bytes).map_err(|e| {
        Diagnostic::error(
            ErrorKind::SystemError,
            format!(
                "Не удалось записать исполняемый файл '{}': {}",
                out_path.display(),
                e
            ),
            Span::unknown(),
        )
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(out_path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = fs::set_permissions(out_path, perms);
        }
    }

    Ok(())
}

struct LlvmBuilder {
    tmp_id: usize,
    lbl_id: usize,
    globals: String,
    str_pool: HashMap<String, (String, usize)>,
}

impl LlvmBuilder {
    fn new() -> Self {
        Self {
            tmp_id: 0,
            lbl_id: 0,
            globals: String::new(),
            str_pool: HashMap::new(),
        }
    }

    fn next_tmp(&mut self) -> String {
        self.tmp_id += 1;
        format!("%t{}", self.tmp_id)
    }

    fn next_lbl(&mut self, prefix: &str) -> String {
        self.lbl_id += 1;
        format!("{}_{}", prefix, self.lbl_id)
    }

    fn intern_str(&mut self, s: &str) -> (String, usize) {
        if let Some(found) = self.str_pool.get(s) {
            return found.clone();
        }
        let name = format!("@.str.{}", self.str_pool.len());
        let mut escaped = String::new();
        let bytes = s.as_bytes();
        for &b in bytes {
            if (0x20..=0x7E).contains(&b) && b != b'"' && b != b'\\' {
                escaped.push(b as char);
            } else {
                escaped.push_str(&format!("\\{:02X}", b));
            }
        }
        escaped.push_str("\\00");
        let len = bytes.len() + 1;
        self.globals.push_str(&format!(
            "{} = private unnamed_addr constant [{} x i8] c\"{}\"\n",
            name, len, escaped
        ));
        let pair = (name, len);
        self.str_pool.insert(s.to_string(), pair.clone());
        pair
    }

    fn emit_expr(
        &mut self,
        expr: &Expr,
        vars: &HashMap<String, String>,
        body: &mut String,
    ) -> (String, &'static str) {
        match expr {
            Expr::Int(v, _) => (v.to_string(), "i64"),
            Expr::Float(v, _) => (format!("{:.6}", v), "double"),
            Expr::Bool(b, _) => ((if *b { "1" } else { "0" }).to_string(), "i1"),
            Expr::Char(c, _) => ((*c as u32).to_string(), "i64"),
            Expr::String(s, _) => {
                let (g, len) = self.intern_str(s);
                let ptr = self.next_tmp();
                body.push_str(&format!(
                    "  {} = getelementptr inbounds [{} x i8], [{} x i8]* {}, i64 0, i64 0\n",
                    ptr, len, len, g
                ));
                (ptr, "i8*")
            }
            Expr::Ident(name, _) => {
                if let Some(ptr) = vars.get(name) {
                    let t = self.next_tmp();
                    body.push_str(&format!("  {} = load i64, i64* {}\n", t, ptr));
                    (t, "i64")
                } else {
                    ("0".to_string(), "i64")
                }
            }
            Expr::Unary { op, expr, .. } => {
                let (v, _) = self.emit_expr(expr, vars, body);
                let t = self.next_tmp();
                match op {
                    UnaryOp::Neg => {
                        body.push_str(&format!("  {} = sub i64 0, {}\n", t, v));
                        (t, "i64")
                    }
                    UnaryOp::Not => {
                        body.push_str(&format!("  {} = xor i1 {}, true\n", t, v));
                        (t, "i1")
                    }
                    UnaryOp::BitNot => {
                        body.push_str(&format!("  {} = xor i64 {}, -1\n", t, v));
                        (t, "i64")
                    }
                }
            }
            Expr::Binary {
                left, op, right, ..
            } => {
                let (l, _) = self.emit_expr(left, vars, body);
                let (r, _) = self.emit_expr(right, vars, body);
                let t = self.next_tmp();
                match op {
                    BinOp::Add => {
                        body.push_str(&format!("  {} = add i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                    BinOp::Sub => {
                        body.push_str(&format!("  {} = sub i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                    BinOp::Mul => {
                        body.push_str(&format!("  {} = mul i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                    BinOp::Div => {
                        body.push_str(&format!("  {} = sdiv i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                    BinOp::Mod => {
                        body.push_str(&format!("  {} = srem i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let pred = match op {
                            BinOp::Eq => "eq",
                            BinOp::Ne => "ne",
                            BinOp::Lt => "slt",
                            BinOp::Le => "sle",
                            BinOp::Gt => "sgt",
                            BinOp::Ge => "sge",
                            _ => "eq",
                        };
                        body.push_str(&format!("  {} = icmp {} i64 {}, {}\n", t, pred, l, r));
                        (t, "i1")
                    }
                    BinOp::And => {
                        body.push_str(&format!("  {} = and i1 {}, {}\n", t, l, r));
                        (t, "i1")
                    }
                    BinOp::Or => {
                        body.push_str(&format!("  {} = or i1 {}, {}\n", t, l, r));
                        (t, "i1")
                    }
                    _ => {
                        body.push_str(&format!("  {} = add i64 {}, {}\n", t, l, r));
                        (t, "i64")
                    }
                }
            }
            Expr::Call { callee, args, .. } => {
                let mut evals = Vec::new();
                for a in args {
                    let (v, _) = self.emit_expr(a, vars, body);
                    evals.push(format!("i64 {}", v));
                }
                let t = self.next_tmp();
                body.push_str(&format!(
                    "  {} = call i64 @mlg_seal_{}({})\n",
                    t,
                    callee,
                    evals.join(", ")
                ));
                (t, "i64")
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                if let Expr::Ident(m, _) = object.as_ref() {
                    if m == "System"
                        && matches!(method.as_str(), "echo" | "echoln" | "println" | "print")
                    {
                        for a in args {
                            let (val, ty) = self.emit_expr(a, vars, body);
                            if ty == "i8*" {
                                let (g, len) = self.intern_str("%s\n");
                                let fmt = self.next_tmp();
                                body.push_str(&format!(
                                    "  {} = getelementptr inbounds [{} x i8], [{} x i8]* {}, i64 0, i64 0\n",
                                    fmt, len, len, g
                                ));
                                let call_t = self.next_tmp();
                                body.push_str(&format!(
                                    "  {} = call i32 (i8*, ...) @printf(i8* {}, i8* {})\n",
                                    call_t, fmt, val
                                ));
                            } else {
                                let (g, len) = self.intern_str("%lld\n");
                                let fmt = self.next_tmp();
                                body.push_str(&format!(
                                    "  {} = getelementptr inbounds [{} x i8], [{} x i8]* {}, i64 0, i64 0\n",
                                    fmt, len, len, g
                                ));
                                let call_t = self.next_tmp();
                                body.push_str(&format!(
                                    "  {} = call i32 (i8*, ...) @printf(i8* {}, i64 {})\n",
                                    call_t, fmt, val
                                ));
                            }
                        }
                        return ("0".to_string(), "i64");
                    }
                }
                ("0".to_string(), "i64")
            }
            _ => ("0".to_string(), "i64"),
        }
    }

    fn emit_stmts(
        &mut self,
        stmts: &[Stmt],
        vars: &mut HashMap<String, String>,
        body: &mut String,
        loop_end_lbl: Option<&str>,
    ) {
        for st in stmts {
            match st {
                Stmt::VarDecl { name, expr, .. } => {
                    let (v, _) = self.emit_expr(expr, vars, body);
                    let ptr = format!("%var_{}_{}", name, self.tmp_id + 1);
                    self.tmp_id += 1;
                    body.push_str(&format!("  {} = alloca i64\n", ptr));
                    body.push_str(&format!("  store i64 {}, i64* {}\n", v, ptr));
                    vars.insert(name.clone(), ptr);
                }
                Stmt::Assign {
                    target: crate::ast::AssignTarget::Var(name),
                    expr,
                    ..
                } => {
                    let (v, _) = self.emit_expr(expr, vars, body);
                    if let Some(ptr) = vars.get(name) {
                        body.push_str(&format!("  store i64 {}, i64* {}\n", v, ptr));
                    }
                }
                Stmt::ExprStmt { expr, .. } => {
                    let _ = self.emit_expr(expr, vars, body);
                }
                Stmt::Branch {
                    condition,
                    then_body,
                    otherwise_body,
                    ..
                } => {
                    let (cond, _) = self.emit_expr(condition, vars, body);
                    let then_l = self.next_lbl("if_then");
                    let else_l = self.next_lbl("if_else");
                    let end_l = self.next_lbl("if_end");
                    body.push_str(&format!(
                        "  br i1 {}, label %{}, label %{}\n",
                        cond, then_l, else_l
                    ));
                    body.push_str(&format!("{}:\n", then_l));
                    self.emit_stmts(then_body, vars, body, loop_end_lbl);
                    body.push_str(&format!("  br label %{}\n", end_l));
                    body.push_str(&format!("{}:\n", else_l));
                    if let Some(eb) = otherwise_body {
                        self.emit_stmts(eb, vars, body, loop_end_lbl);
                    }
                    body.push_str(&format!("  br label %{}\n", end_l));
                    body.push_str(&format!("{}:\n", end_l));
                }
                Stmt::Loopforge {
                    kind, body: lbody, ..
                } => {
                    let cond_l = self.next_lbl("loop_cond");
                    let body_l = self.next_lbl("loop_body");
                    let end_l = self.next_lbl("loop_end");
                    match kind {
                        LoopKind::Counted {
                            var_name,
                            init_expr,
                            condition,
                            step_target,
                            step_expr,
                            ..
                        } => {
                            let (init_v, _) = self.emit_expr(init_expr, vars, body);
                            let ptr = format!("%var_{}_{}", var_name, self.tmp_id + 1);
                            self.tmp_id += 1;
                            body.push_str(&format!("  {} = alloca i64\n", ptr));
                            body.push_str(&format!("  store i64 {}, i64* {}\n", init_v, ptr));
                            vars.insert(var_name.clone(), ptr);
                            body.push_str(&format!("  br label %{}\n", cond_l));
                            body.push_str(&format!("{}:\n", cond_l));
                            let (c, _) = self.emit_expr(condition, vars, body);
                            body.push_str(&format!(
                                "  br i1 {}, label %{}, label %{}\n",
                                c, body_l, end_l
                            ));
                            body.push_str(&format!("{}:\n", body_l));
                            self.emit_stmts(lbody, vars, body, Some(&end_l));
                            let (sv, _) = self.emit_expr(step_expr, vars, body);
                            if let Some(p) = vars.get(step_target) {
                                body.push_str(&format!("  store i64 {}, i64* {}\n", sv, p));
                            }
                            body.push_str(&format!("  br label %{}\n", cond_l));
                            body.push_str(&format!("{}:\n", end_l));
                        }
                        LoopKind::Conditioned { condition } => {
                            body.push_str(&format!("  br label %{}\n", cond_l));
                            body.push_str(&format!("{}:\n", cond_l));
                            let (c, _) = self.emit_expr(condition, vars, body);
                            body.push_str(&format!(
                                "  br i1 {}, label %{}, label %{}\n",
                                c, body_l, end_l
                            ));
                            body.push_str(&format!("{}:\n", body_l));
                            self.emit_stmts(lbody, vars, body, Some(&end_l));
                            body.push_str(&format!("  br label %{}\n", cond_l));
                            body.push_str(&format!("{}:\n", end_l));
                        }
                        _ => {
                            body.push_str(&format!("  br label %{}\n", body_l));
                            body.push_str(&format!("{}:\n", body_l));
                            self.emit_stmts(lbody, vars, body, Some(&end_l));
                            body.push_str(&format!("  br label %{}\n", end_l));
                            body.push_str(&format!("{}:\n", end_l));
                        }
                    }
                }
                Stmt::BreakForge { .. } => {
                    if let Some(el) = loop_end_lbl {
                        body.push_str(&format!("  br label %{}\n", el));
                    }
                }
                Stmt::SealReturn { expr, .. } => {
                    if let Some(e) = expr {
                        let (v, _) = self.emit_expr(e, vars, body);
                        body.push_str(&format!("  ret i64 {}\n", v));
                    } else {
                        body.push_str("  ret i64 0\n");
                    }
                }
                _ => {}
            }
        }
    }
}

/// Генерирует текстовый LLVM IR для базового подмножества языка (арифметика, переменные, if/loop, seal, вывод).
/// Помечено как [experimental] для базовых сценариев LLVM/Clang.
pub fn emit_llvm_ir(program: &Program, total_cost: u64) -> String {
    let mut b = LlvmBuilder::new();
    let mut funcs_ir = String::new();
    let mut top_stmts = Vec::new();

    for item in &program.items {
        match item {
            TopLevelItem::Seal(s) => {
                let mut vars = HashMap::new();
                let mut fbody = String::new();
                let sig_params: Vec<String> = s
                    .params
                    .iter()
                    .map(|p| format!("i64 %arg_{}", p.name))
                    .collect();
                for p in &s.params {
                    let ptr = format!("%var_{}", p.name);
                    fbody.push_str(&format!("  {} = alloca i64\n", ptr));
                    fbody.push_str(&format!("  store i64 %arg_{}, i64* {}\n", p.name, ptr));
                    vars.insert(p.name.clone(), ptr);
                }
                b.emit_stmts(&s.body, &mut vars, &mut fbody, None);
                if !fbody.trim_end().ends_with("ret i64 0") && !fbody.contains("  ret i64 ") {
                    fbody.push_str("  ret i64 0\n");
                }
                funcs_ir.push_str(&format!(
                    "define i64 @mlg_seal_{}({}) {{\nentry:\n{}}}\n\n",
                    s.name,
                    sig_params.join(", "),
                    fbody
                ));
            }
            TopLevelItem::Stmt(st) => top_stmts.push(st.clone()),
            TopLevelItem::Const(c) => {
                top_stmts.push(Stmt::ConstDecl(c.clone()));
            }
            TopLevelItem::Rune(_)
            | TopLevelItem::Include(_)
            | TopLevelItem::Enum(_)
            | TopLevelItem::Struct(_) => {}
        }
    }

    let mut main_vars = HashMap::new();
    let mut main_body = String::new();
    b.emit_stmts(&top_stmts, &mut main_vars, &mut main_body, None);
    main_body.push_str("  ret i32 0\n");

    let mut ir = String::new();
    ir.push_str(&format!(
        "; ModuleID = 'malgorath_{}'\n",
        program.entry_name
    ));
    ir.push_str("; Статус: [experimental] базовое подмножество LLVM IR (арифметика, переменные, if, циклы, seal, вывод)\n");
    ir.push_str(&format!("; Версия языка = {}\n", program.lang_version));
    ir.push_str(&format!("; Допуск = {}\n", program.file_clearance.as_str()));
    ir.push_str(&format!(
        "; Статическая стоимость = ~cost({})\n\n",
        total_cost
    ));
    ir.push_str("declare i32 @printf(i8*, ...)\n");
    ir.push_str(&b.globals);
    ir.push('\n');
    ir.push_str(&funcs_ir);
    ir.push_str("define i32 @main() {\nentry:\n");
    ir.push_str(&main_body);
    ir.push_str("}\n");
    ir
}
