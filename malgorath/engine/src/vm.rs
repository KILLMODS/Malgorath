use crate::ast::{BinOp, Mutability, UnaryOp, Visibility};
use crate::bytecode::{
    compile_to_bytecode, BytecodeModule, CompiledFunction, CompiledRune, ConstVal,
    FaultHandlerMeta, Instruction, OpCode,
};
use crate::lexer;
use crate::parser::Parser;
use crate::typecheck;
use malgorath_files::{call_file, call_path, FileRegistry};
use malgorath_os::{call_os, verify_os_access, OsState};
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::{RuneObject, Value};
use malgorath_stdlib::{algebra, calculus, complex_math, geometry, system_core};
use malgorath_time::{call_time, check_sleep_duration, TimeState};
use malgorath_win::{call_win, validate_vault_architectures};
use malgorath_win32::{HostArchCaps, TargetArch};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Действие отладчика при остановке на инструкции VM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugAction {
    Continue,
    StepOver,
    StepIn,
    StepOut,
    Stop,
}

/// Снимок переменной для отладчика DAP.
#[derive(Debug, Clone)]
pub struct DebugVarSnapshot {
    pub name: String,
    pub value: String,
    pub ty: String,
}

/// Снимок кадра стека вызовов для отладчика DAP.
#[derive(Debug, Clone)]
pub struct DebugFrameSnapshot {
    pub id: usize,
    pub name: String,
    pub line: usize,
    pub locals: Vec<DebugVarSnapshot>,
}

/// Интерфейс перехватчика отладчика (DAP).
pub trait DebugHook {
    fn on_step(
        &mut self,
        line: usize,
        call_depth: usize,
        frames: &[DebugFrameSnapshot],
    ) -> DebugAction;
    fn on_output(&mut self, text: &str, is_stderr: bool);
}

/// Конфигурация запуска стековой виртуальной машины.
#[derive(Debug, Clone)]
pub struct VmConfig {
    pub max_steps: Option<u64>,
    pub max_global_depth: usize,
    pub cli_args: Vec<String>,
    pub target_arch: TargetArch,
    pub capture_output: bool,
    pub stdin_lines: Option<Vec<String>>,
    pub force_non_admin: bool,
    pub allow_os_without_admin: bool,
    pub skip_sleep_for_test: bool,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            max_steps: None,
            max_global_depth: 10_000,
            cli_args: Vec::new(),
            target_arch: TargetArch::Auto,
            capture_output: false,
            stdin_lines: None,
            force_non_admin: false,
            allow_os_without_admin: false,
            skip_sleep_for_test: false,
        }
    }
}

/// Результат выполнения программы на VM.
#[derive(Debug, Clone)]
pub struct VmExecutionResult {
    pub exit_code: i32,
    pub stdout: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct VarSlot {
    value: Value,
    ty: String,
    mutability: Mutability,
}

#[derive(Debug, Clone)]
struct TryFrame {
    faults: Vec<FaultHandlerMeta>,
    finally_ip: Option<usize>,
    after_ip: usize,
    scope_depth: usize,
    stack_len: usize,
}

#[derive(Debug, Clone)]
enum PendingUnwind {
    Return(Value),
    Fault {
        error_type: String,
        message: String,
        line: usize,
    },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum ExecMode {
    TopLevel,
    Function {
        fn_index: usize,
        depth_key: String,
        inst_ref: Option<Rc<RefCell<RuneObject>>>,
        return_type: String,
    },
    InlineCode(Vec<Instruction>),
}

struct CallFrame {
    name: String,
    mode: ExecMode,
    ip: usize,
    scopes: Vec<HashMap<String, VarSlot>>,
    try_stack: Vec<TryFrame>,
    pending_finally: Option<(usize, PendingUnwind)>,
    prev_rune: Option<String>,
    prev_clearance: ClearanceLevel,
    prev_purity: crate::ast::PurityLevel,
    current_line: usize,
}

impl CallFrame {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn define_var(&mut self, name: String, slot: VarSlot) {
        if let Some(top) = self.scopes.last_mut() {
            top.insert(name, slot);
        }
    }

    fn get_var(&self, name: &str) -> Option<&VarSlot> {
        for sc in self.scopes.iter().rev() {
            if let Some(s) = sc.get(name) {
                return Some(s);
            }
        }
        None
    }

    fn set_var(&mut self, name: &str, value: Value, span: Span) -> MlgResult<bool> {
        for sc in self.scopes.iter_mut().rev() {
            if let Some(slot) = sc.get_mut(name) {
                if slot.mutability == Mutability::Imm {
                    return Err(Diagnostic::error(
                        ErrorKind::MutabilityError,
                        format!("Нельзя изменить неизменяемую (<imm>) переменную '{}'", name),
                        span,
                    ));
                }
                slot.value = coerce_to_type(value, &slot.ty, span)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

enum StepOutcome {
    Continue,
    Return(Value),
    ExitProgram(i32),
    Fault {
        error_type: String,
        message: String,
        span: Span,
    },
}

enum VmControl {
    None,
    FramePushed,
    Return(Value),
    Fault {
        error_type: String,
        message: String,
        span: Span,
    },
    Exit(i32),
}

struct Vm<'a> {
    module: &'a BytecodeModule,
    rune_map: HashMap<String, usize>,
    fn_map: HashMap<String, usize>,
    config: VmConfig,
    max_steps: u64,
    steps_executed: u64,
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
    call_depths: HashMap<String, usize>,
    current_rune: Option<String>,
    current_clearance: ClearanceLevel,
    current_purity: crate::ast::PurityLevel,
    file_registry: FileRegistry,
    time_state: TimeState,
    os_state: OsState,
    has_win_binding: bool,
    stdin_cursor: usize,
    start_instant: Instant,
    captured_stdout: String,
    warnings: Vec<String>,
    debug_hook: Option<&'a mut dyn DebugHook>,
    last_debug_line: Option<usize>,
    vt_enabled: bool,
}

/// Выполняет скомпилированный байткод `MLGBYTE3` в потоке с увеличенным стеком (32 МиБ).
pub fn execute_bytecode(module: &BytecodeModule) -> MlgResult<VmExecutionResult> {
    execute_bytecode_with_config(module, VmConfig::default())
}

/// Выполняет байткод с пользовательской конфигурацией VM.
pub fn execute_bytecode_with_config(
    module: &BytecodeModule,
    config: VmConfig,
) -> MlgResult<VmExecutionResult> {
    let mod_clone = module.clone();
    let handle = std::thread::Builder::new()
        .name("malgorath-vm".to_string())
        .stack_size(32 * 1024 * 1024)
        .spawn(move || execute_bytecode_inner(&mod_clone, config, None))
        .map_err(|e| {
            Diagnostic::error(
                ErrorKind::SystemError,
                format!("Не удалось запустить поток виртуальной машины: {}", e),
                Span::unknown(),
            )
        })?;

    match handle.join() {
        Ok(res) => res,
        Err(_) => Err(Diagnostic::error(
            ErrorKind::SystemError,
            "Аварийная остановка потока виртуальной машины",
            Span::unknown(),
        )),
    }
}

/// Выполняет байткод в текущем потоке с подключённым отладчиком DAP.
pub fn execute_bytecode_with_debug(
    module: &BytecodeModule,
    config: VmConfig,
    hook: &mut dyn DebugHook,
) -> MlgResult<VmExecutionResult> {
    execute_bytecode_inner(module, config, Some(hook))
}

fn execute_bytecode_inner<'a>(
    module: &'a BytecodeModule,
    config: VmConfig,
    debug_hook: Option<&'a mut dyn DebugHook>,
) -> MlgResult<VmExecutionResult> {
    #[cfg(windows)]
    enable_windows_utf8_console();

    // Обязательная проверка архитектурных контрактов Win / Win32 / Win64 и прав OS при запуске байткода
    let mods: Vec<String> = module.bindings.iter().map(|b| b.module.clone()).collect();
    let caps = HostArchCaps::detect();
    validate_vault_architectures(&mods, config.target_arch, caps, Span::unknown())?;

    let has_win_binding = mods
        .iter()
        .any(|m| matches!(m.as_str(), "Win" | "Win32" | "Win64"));
    if mods.iter().any(|m| m == "OS") {
        verify_os_access(
            module.clearance,
            config.force_non_admin,
            config.allow_os_without_admin,
            Span::unknown(),
        )?;
    }

    let mut rune_map = HashMap::new();
    for (idx, r) in module.runes.iter().enumerate() {
        rune_map.insert(r.name.clone(), idx);
    }
    let mut fn_map = HashMap::new();
    for (idx, f) in module.functions.iter().enumerate() {
        if f.owner_rune.is_none() {
            fn_map.insert(f.name.clone(), idx);
        }
    }

    let max_steps = config
        .max_steps
        .unwrap_or_else(|| module.budget.saturating_mul(10_000).max(100_000));

    let mut global_scope = HashMap::new();
    for m in [
        "System",
        "Algebra",
        "Geometry",
        "Calculus",
        "Complex",
        "SystemCore",
        "File",
        "Path",
        "Win",
        "Win32",
        "Win64",
        "Time",
        "OS",
        "Bytes",
        "Map",
    ] {
        global_scope.insert(
            m.to_string(),
            VarSlot {
                value: Value::BuiltinModule(m.to_string()),
                ty: m.to_string(),
                mutability: Mutability::Imm,
            },
        );
    }
    global_scope.insert(
        "None".to_string(),
        VarSlot {
            value: Value::OptionVal(None),
            ty: "option<any>".to_string(),
            mutability: Mutability::Imm,
        },
    );

    let root_frame = CallFrame {
        name: module.entry_name.clone(),
        mode: ExecMode::TopLevel,
        ip: 0,
        scopes: vec![global_scope],
        try_stack: Vec::new(),
        pending_finally: None,
        prev_rune: None,
        prev_clearance: module.clearance,
        prev_purity: crate::ast::PurityLevel::Sys,
        current_line: 1,
    };

    let os_state = OsState {
        force_non_admin: config.force_non_admin,
        allow_without_admin: config.allow_os_without_admin,
        ..OsState::default()
    };

    let mut vm = Vm {
        module,
        rune_map,
        fn_map,
        config,
        max_steps,
        steps_executed: 0,
        stack: Vec::with_capacity(256),
        frames: vec![root_frame],
        call_depths: HashMap::new(),
        current_rune: None,
        current_clearance: module.clearance,
        current_purity: crate::ast::PurityLevel::Sys,
        file_registry: FileRegistry::new(),
        time_state: TimeState::new(),
        os_state,
        has_win_binding,
        stdin_cursor: 0,
        start_instant: Instant::now(),
        captured_stdout: String::new(),
        warnings: Vec::new(),
        debug_hook,
        last_debug_line: None,
        vt_enabled: false,
    };

    let exec_res = vm.run_frames_until(0);

    // Автоматическое освобождение всех открытых файловых дескрипторов при выходе из VM
    let close_warnings = vm.file_registry.close_all_with_warnings();
    for w in close_warnings {
        vm.emit_warning(w);
    }

    match exec_res {
        Ok(VmControl::None) | Ok(VmControl::FramePushed) | Ok(VmControl::Return(_)) => {
            Ok(VmExecutionResult {
                exit_code: 0,
                stdout: vm.captured_stdout,
                warnings: vm.warnings,
            })
        }
        Ok(VmControl::Exit(code)) => Ok(VmExecutionResult {
            exit_code: code,
            stdout: vm.captured_stdout,
            warnings: vm.warnings,
        }),
        Ok(VmControl::Fault {
            error_type,
            message,
            span,
        }) => Err(Diagnostic::error(
            map_error_kind(&error_type),
            format!("Необработанное исключение {}: {}", error_type, message),
            span,
        )),
        Err(diag) => Err(diag),
    }
}

impl<'a> Vm<'a> {
    fn emit_stdout(&mut self, text: &str) {
        if let Some(ref mut hook) = self.debug_hook {
            hook.on_output(text, false);
        }
        if self.config.capture_output {
            self.captured_stdout.push_str(text);
        } else {
            print!("{}", text);
            let _ = io::stdout().flush();
        }
    }

    fn emit_warning(&mut self, msg: String) {
        if let Some(ref mut hook) = self.debug_hook {
            hook.on_output(&format!("{}\n", msg), true);
        } else if !self.config.capture_output {
            eprintln!("{}", msg);
        }
        self.warnings.push(msg);
    }

    fn tick_step(&mut self, span: Span) -> MlgResult<()> {
        self.steps_executed = self.steps_executed.saturating_add(1);
        if self.steps_executed > self.max_steps {
            return Err(Diagnostic::error_with_details(
                "E006",
                ErrorKind::BudgetExceededError,
                format!(
                    "Превышен лимит шагов выполнения в рантайме ({} > {}): возможен бесконечный цикл",
                    self.steps_executed, self.max_steps
                ),
                "Проверьте условие выхода из цикла либо задайте больший предел через #[budget(N)] или --max-steps N.",
                span,
            ));
        }
        Ok(())
    }

    fn build_debug_snapshots(&self) -> Vec<DebugFrameSnapshot> {
        self.frames
            .iter()
            .enumerate()
            .rev()
            .map(|(idx, fr)| {
                let mut locals = Vec::new();
                for sc in &fr.scopes {
                    for (name, slot) in sc {
                        if matches!(slot.value, Value::BuiltinModule(_)) || name.starts_with("__") {
                            continue;
                        }
                        locals.push(DebugVarSnapshot {
                            name: name.clone(),
                            value: slot.value.to_string(),
                            ty: slot.ty.clone(),
                        });
                    }
                }
                locals.sort_by(|a, b| a.name.cmp(&b.name));
                DebugFrameSnapshot {
                    id: idx,
                    name: fr.name.clone(),
                    line: fr.current_line,
                    locals,
                }
            })
            .collect()
    }

    fn pop_frame_restore(&mut self) -> Option<CallFrame> {
        let popped = self.frames.pop()?;
        self.current_rune = popped.prev_rune.clone();
        self.current_clearance = popped.prev_clearance;
        self.current_purity = popped.prev_purity;
        if let ExecMode::Function { ref depth_key, .. } = popped.mode {
            if let Some(d) = self.call_depths.get(depth_key).copied() {
                self.call_depths
                    .insert(depth_key.clone(), d.saturating_sub(1));
            }
        }
        Some(popped)
    }

    fn finish_frame_return(
        &mut self,
        val: Value,
        span: Span,
        base_len: usize,
    ) -> MlgResult<Option<VmControl>> {
        let Some(popped) = self.pop_frame_restore() else {
            return Ok(Some(VmControl::Return(val)));
        };

        let checked = match popped.mode {
            ExecMode::Function {
                inst_ref,
                return_type,
                ..
            } => {
                let checked = if return_type != "void" {
                    coerce_to_type(val, &return_type, span)?
                } else {
                    val
                };
                if let Some(rc) = inst_ref {
                    let cname = rc.borrow().class_name.clone();
                    if let Some((et, msg, sp)) = self.verify_rune_invariants(&cname, &rc)? {
                        return self.try_handle_fault(et, msg, sp, base_len);
                    }
                }
                checked
            }
            ExecMode::TopLevel | ExecMode::InlineCode(_) => val,
        };

        if self.frames.len() <= base_len {
            Ok(Some(VmControl::Return(checked)))
        } else {
            self.stack.push(checked);
            Ok(None)
        }
    }

    fn run_frames_until(&mut self, base_len: usize) -> MlgResult<VmControl> {
        loop {
            if self.frames.len() <= base_len {
                return Ok(VmControl::None);
            }

            let ip = {
                let fr = self.frames.last().ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::RuntimeError,
                        "Пустой стек кадров VM",
                        Span::unknown(),
                    )
                })?;
                fr.ip
            };

            // Проверяем отложенное завершение finally-блока
            let pending_after_ip = self
                .frames
                .last()
                .and_then(|fr| fr.pending_finally.as_ref().map(|(a, _)| *a));
            if let Some(after_ip) = pending_after_ip {
                if ip >= after_ip {
                    let pending_opt = self
                        .frames
                        .last_mut()
                        .and_then(|fr| fr.pending_finally.take())
                        .map(|(_, p)| p);
                    if let Some(pending) = pending_opt {
                        match pending {
                            PendingUnwind::Return(val) => {
                                let line = self.frames.last().map(|f| f.current_line).unwrap_or(1);
                                if let Some(ctrl) =
                                    self.finish_frame_return(val, Span::new(line, 1, 1), base_len)?
                                {
                                    return Ok(ctrl);
                                }
                                continue;
                            }
                            PendingUnwind::Fault {
                                error_type,
                                message,
                                line,
                            } => {
                                let span = Span::new(line, 1, 1);
                                if let Some(handled_cf) =
                                    self.try_handle_fault(error_type, message, span, base_len)?
                                {
                                    return Ok(handled_cf);
                                }
                                continue;
                            }
                        }
                    }
                }
            }

            let instr_opt = if let Some(fr) = self.frames.last() {
                match &fr.mode {
                    ExecMode::TopLevel => self.module.instructions.get(ip).cloned(),
                    ExecMode::Function { fn_index, .. } => self
                        .get_compiled_fn(*fn_index)
                        .and_then(|f| f.code.get(ip).cloned()),
                    ExecMode::InlineCode(code) => code.get(ip).cloned(),
                }
            } else {
                None
            };

            let Some(instr) = instr_opt else {
                let line = self.frames.last().map(|f| f.current_line).unwrap_or(1);
                if let Some(ctrl) =
                    self.finish_frame_return(Value::Void, Span::new(line, 1, 1), base_len)?
                {
                    return Ok(ctrl);
                }
                continue;
            };

            if let Some(fr) = self.frames.last_mut() {
                fr.current_line = instr.line;
                fr.ip = ip + 1;
            }

            // Хук отладчика (DAP)
            if self.debug_hook.is_some() && self.last_debug_line != Some(instr.line) {
                self.last_debug_line = Some(instr.line);
                let snapshots = self.build_debug_snapshots();
                let depth = self.frames.len();
                let action = if let Some(ref mut hook) = self.debug_hook {
                    hook.on_step(instr.line, depth, &snapshots)
                } else {
                    DebugAction::Continue
                };
                if action == DebugAction::Stop {
                    return Ok(VmControl::Exit(0));
                }
            }

            let span = Span::new(instr.line, 1, 1);
            self.tick_step(span)?;

            match self.execute_instruction(instr.op, span)? {
                StepOutcome::Continue => {}
                StepOutcome::Return(val) => {
                    // Если активен блок finally в текущем кадре, сначала выполняем его
                    let fin_opt = self.frames.last_mut().and_then(|fr| fr.try_stack.pop());
                    if let Some(tf) = fin_opt {
                        if let Some(fin_ip) = tf.finally_ip {
                            if let Some(fr) = self.frames.last_mut() {
                                while fr.scopes.len() > tf.scope_depth {
                                    fr.pop_scope();
                                }
                                fr.pending_finally =
                                    Some((tf.after_ip, PendingUnwind::Return(val)));
                                fr.ip = fin_ip;
                                continue;
                            }
                        }
                    }
                    if let Some(ctrl) = self.finish_frame_return(val, span, base_len)? {
                        return Ok(ctrl);
                    }
                }
                StepOutcome::ExitProgram(code) => return Ok(VmControl::Exit(code)),
                StepOutcome::Fault {
                    error_type,
                    message,
                    span,
                } => {
                    if let Some(unhandled) =
                        self.try_handle_fault(error_type, message, span, base_len)?
                    {
                        return Ok(unhandled);
                    }
                }
            }
        }
    }

    fn try_handle_fault(
        &mut self,
        error_type: String,
        message: String,
        span: Span,
        base_len: usize,
    ) -> MlgResult<Option<VmControl>> {
        loop {
            if self.frames.len() <= base_len {
                return Ok(Some(VmControl::Fault {
                    error_type,
                    message,
                    span,
                }));
            }

            let tf_opt = self.frames.last_mut().and_then(|fr| fr.try_stack.pop());
            let Some(tf) = tf_opt else {
                let _ = self.pop_frame_restore();
                if self.frames.len() <= base_len {
                    return Ok(Some(VmControl::Fault {
                        error_type,
                        message,
                        span,
                    }));
                }
                continue;
            };

            let Some(fr) = self.frames.last_mut() else {
                continue;
            };
            while fr.scopes.len() > tf.scope_depth {
                fr.pop_scope();
            }
            self.stack.truncate(tf.stack_len);

            if let Some(clause) = tf.faults.iter().find(|f| {
                f.error_type == error_type || f.error_type == "AnyError" || f.error_type == "Fault"
            }) {
                // Повторно сохраняем finally в стеке try на случай нормального выхода из fault
                if let Some(fin_ip) = tf.finally_ip {
                    fr.try_stack.push(TryFrame {
                        faults: Vec::new(),
                        finally_ip: Some(fin_ip),
                        after_ip: tf.after_ip,
                        scope_depth: tf.scope_depth,
                        stack_len: tf.stack_len,
                    });
                }
                fr.push_scope();
                fr.define_var(
                    clause.var_name.clone(),
                    VarSlot {
                        value: Value::FaultObj {
                            error_type,
                            message,
                        },
                        ty: clause.error_type.clone(),
                        mutability: Mutability::Imm,
                    },
                );
                fr.ip = clause.handler_ip;
                return Ok(None);
            } else if let Some(fin_ip) = tf.finally_ip {
                fr.pending_finally = Some((
                    tf.after_ip,
                    PendingUnwind::Fault {
                        error_type,
                        message,
                        line: span.line,
                    },
                ));
                fr.ip = fin_ip;
                return Ok(None);
            }
        }
    }

    fn get_compiled_fn(&self, idx: usize) -> Option<&CompiledFunction> {
        if idx < self.module.functions.len() {
            return Some(&self.module.functions[idx]);
        }
        let mut cursor = self.module.functions.len();
        for r in &self.module.runes {
            if idx < cursor + r.methods.len() {
                return Some(&r.methods[idx - cursor]);
            }
            cursor += r.methods.len();
        }
        None
    }

    fn find_method_compiled(&self, rune_name: &str, method: &str) -> Option<(String, usize)> {
        let mut cur = Some(rune_name.to_string());
        while let Some(name) = cur {
            let Some(&r_idx) = self.rune_map.get(&name) else {
                break;
            };
            let mut base_fn_idx = self.module.functions.len();
            for r in &self.module.runes[..r_idx] {
                base_fn_idx += r.methods.len();
            }
            let r = &self.module.runes[r_idx];
            if let Some(m_pos) = r.methods.iter().position(|m| m.name == method) {
                return Some((r.name.clone(), base_fn_idx + m_pos));
            }
            cur = r.parent.clone();
        }
        None
    }

    fn execute_instruction(&mut self, op: OpCode, span: Span) -> MlgResult<StepOutcome> {
        match op {
            OpCode::LoadConst(idx) => {
                let c = self.module.constants.get(idx).cloned().ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::BytecodeError,
                        format!("Недопустимый индекс константы {}", idx),
                        span,
                    )
                })?;
                let val = match c {
                    ConstVal::Int(v) => Value::Int(v),
                    ConstVal::Double(v) => Value::Double(v),
                    ConstVal::Bool(v) => Value::Bool(v),
                    ConstVal::Char(ch) => Value::Char(ch),
                    ConstVal::String(s) => Value::String(s),
                    ConstVal::Void => Value::Void,
                };
                self.stack.push(val);
            }
            OpCode::PushVoid => self.stack.push(Value::Void),
            OpCode::Pop => {
                self.stack.pop();
            }
            OpCode::Dup => {
                if let Some(top) = self.stack.last().cloned() {
                    self.stack.push(top);
                }
            }
            OpCode::EnterScope => {
                if let Some(fr) = self.frames.last_mut() {
                    fr.push_scope();
                }
            }
            OpCode::ExitScope => {
                if let Some(fr) = self.frames.last_mut() {
                    fr.pop_scope();
                }
            }
            OpCode::EnterArena(_) | OpCode::PurgeArena(_) => {}
            OpCode::DeclareVar {
                name,
                ty,
                mutability,
                ..
            } => {
                let raw = self.pop_val(span)?;
                let val = coerce_to_type(raw, &ty, span)?;
                let mutab = if mutability == "mut" {
                    Mutability::Mut
                } else {
                    Mutability::Imm
                };
                if let Some(fr) = self.frames.last_mut() {
                    fr.define_var(
                        name,
                        VarSlot {
                            value: val,
                            ty,
                            mutability: mutab,
                        },
                    );
                }
            }
            OpCode::LoadVar(name) => {
                if let Some(slot) = self.frames.last().and_then(|fr| fr.get_var(&name)) {
                    self.stack.push(slot.value.clone());
                    return Ok(StepOutcome::Continue);
                }
                if let Some(self_slot) = self.frames.last().and_then(|fr| fr.get_var("self")) {
                    if let Value::RuneInstance(rc) = &self_slot.value {
                        let cname = rc.borrow().class_name.clone();
                        let val_opt = rc.borrow().fields.get(&name).cloned();
                        if let Some(val) = val_opt {
                            if let Some((owner, vis, _)) = self.find_field_meta(&cname, &name) {
                                self.enforce_visibility(&owner, vis, &name, span)?;
                            }
                            self.stack.push(val);
                            return Ok(StepOutcome::Continue);
                        }
                    }
                }
                if self.fn_map.contains_key(&name) {
                    self.stack.push(Value::FuncRef(name));
                } else if self.rune_map.contains_key(&name) {
                    self.stack.push(Value::BuiltinModule(name));
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неопределённый идентификатор '{}'", name),
                        span,
                    ));
                }
            }
            OpCode::StoreVar(name) => {
                let val = self.pop_val(span)?;
                let updated = if let Some(fr) = self.frames.last_mut() {
                    fr.set_var(&name, val.clone(), span)?
                } else {
                    false
                };
                if !updated {
                    let mut stored = false;
                    if let Some(Value::RuneInstance(rc)) = self
                        .frames
                        .last()
                        .and_then(|fr| fr.get_var("self"))
                        .map(|s| s.value.clone())
                    {
                        let cname = rc.borrow().class_name.clone();
                        if let Some((owner, vis, mutab)) = self.find_field_meta(&cname, &name) {
                            self.enforce_visibility(&owner, vis, &name, span)?;
                            if mutab == Mutability::Imm {
                                return Err(Diagnostic::error(
                                    ErrorKind::MutabilityError,
                                    format!(
                                        "Нельзя изменить неизменяемое (<imm>) поле '{}' класса '{}'",
                                        name, owner
                                    ),
                                    span,
                                ));
                            }
                            rc.borrow_mut().fields.insert(name.clone(), val);
                            stored = true;
                        }
                    }
                    if !stored {
                        return Err(Diagnostic::error(
                            ErrorKind::RuntimeError,
                            format!("Переменная '{}' не найдена", name),
                            span,
                        ));
                    }
                }
            }
            OpCode::LoadSelf => {
                let val = self
                    .frames
                    .last()
                    .and_then(|fr| fr.get_var("self"))
                    .map(|s| s.value.clone())
                    .ok_or_else(|| {
                        Diagnostic::error(
                            ErrorKind::RuntimeError,
                            "Контекст 'self' не привязан",
                            span,
                        )
                    })?;
                self.stack.push(val);
            }
            OpCode::BuildArray(n) => {
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.pop_val(span)?);
                }
                items.reverse();
                self.stack.push(Value::Array(Rc::new(RefCell::new(items))));
            }
            OpCode::BuildMap(n) => {
                let mut pairs = Vec::with_capacity(n);
                for _ in 0..n {
                    let v = self.pop_val(span)?;
                    let k = self.pop_val(span)?;
                    pairs.push((k.as_map_key(), v));
                }
                pairs.reverse();
                let mut map = BTreeMap::new();
                for (k, v) in pairs {
                    map.insert(k, v);
                }
                self.stack.push(Value::Map(Rc::new(RefCell::new(map))));
            }
            OpCode::BuildRune { name, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                match self.construct_rune(&name, args, span)? {
                    Ok(v) => self.stack.push(v),
                    Err((et, msg, sp)) => {
                        return Ok(StepOutcome::Fault {
                            error_type: et,
                            message: msg,
                            span: sp,
                        });
                    }
                }
            }
            OpCode::GetField(field) => {
                let obj = self.pop_val(span)?;
                match obj {
                    Value::RuneInstance(rc) => {
                        let b = rc.borrow();
                        if let Some((owner, vis, _)) = self.find_field_meta(&b.class_name, &field) {
                            self.enforce_visibility(&owner, vis, &field, span)?;
                        }
                        if let Some(val) = b.fields.get(&field) {
                            self.stack.push(val.clone());
                        } else {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Поле '{}' не найдено в '{}'", field, b.class_name),
                                span,
                            ));
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Нельзя обратиться к полю '{}' значения '{}'", field, other),
                            span,
                        ));
                    }
                }
            }
            OpCode::SetField(field) => {
                let val = self.pop_val(span)?;
                let obj = self.pop_val(span)?;
                match obj {
                    Value::RuneInstance(rc) => {
                        let cname = rc.borrow().class_name.clone();
                        if let Some((owner, vis, mutab)) = self.find_field_meta(&cname, &field) {
                            self.enforce_visibility(&owner, vis, &field, span)?;
                            if mutab == Mutability::Imm {
                                return Err(Diagnostic::error(
                                    ErrorKind::MutabilityError,
                                    format!(
                                        "Нельзя изменить неизменяемое (<imm>) поле '{}' класса '{}'",
                                        field, owner
                                    ),
                                    span,
                                ));
                            }
                        }
                        rc.borrow_mut().fields.insert(field, val);
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Нельзя изменить поле у значения, не являющегося классом rune",
                            span,
                        ));
                    }
                }
            }
            OpCode::GetIndex => {
                let idx_val = self.pop_val(span)?;
                let obj = self.pop_val(span)?;
                match obj {
                    Value::Array(arr) => {
                        let idx = idx_val.as_i64(span)?;
                        let b = arr.borrow();
                        if idx < 0 || (idx as usize) >= b.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс массива {} вне границ (длина {})",
                                    idx,
                                    b.len()
                                ),
                                span,
                            });
                        }
                        self.stack.push(b[idx as usize].clone());
                    }
                    Value::Bytes(bytes) => {
                        let idx = idx_val.as_i64(span)?;
                        let b = bytes.borrow();
                        if idx < 0 || (idx as usize) >= b.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс буфера bytes {} вне границ (длина {})",
                                    idx,
                                    b.len()
                                ),
                                span,
                            });
                        }
                        self.stack.push(Value::Byte(b[idx as usize]));
                    }
                    Value::Map(map) => {
                        let key = idx_val.as_map_key();
                        let b = map.borrow();
                        if let Some(v) = b.get(&key) {
                            self.stack.push(v.clone());
                        } else {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!("Ключ '{}' отсутствует в словаре map", key),
                                span,
                            });
                        }
                    }
                    Value::String(s) => {
                        let idx = idx_val.as_i64(span)?;
                        let chars: Vec<char> = s.chars().collect();
                        if idx < 0 || (idx as usize) >= chars.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс строки {} вне границ (длина {})",
                                    idx,
                                    chars.len()
                                ),
                                span,
                            });
                        }
                        self.stack.push(Value::Char(chars[idx as usize]));
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Индексация применима только к array, bytes, map и string",
                            span,
                        ));
                    }
                }
            }
            OpCode::SetIndex => {
                let val = self.pop_val(span)?;
                let idx_val = self.pop_val(span)?;
                let obj = self.pop_val(span)?;
                match obj {
                    Value::Array(arr) => {
                        let idx = idx_val.as_i64(span)?;
                        let mut b = arr.borrow_mut();
                        if idx < 0 || (idx as usize) >= b.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс массива {} вне границ (длина {})",
                                    idx,
                                    b.len()
                                ),
                                span,
                            });
                        }
                        b[idx as usize] = val;
                    }
                    Value::Bytes(bytes) => {
                        let idx = idx_val.as_i64(span)?;
                        let byte_val = val.as_i64(span)?;
                        if !(0..=255).contains(&byte_val) {
                            return Err(Diagnostic::error(
                                ErrorKind::OverflowError,
                                format!("Значение байта должно быть 0..255, получено {}", byte_val),
                                span,
                            ));
                        }
                        let mut b = bytes.borrow_mut();
                        if idx < 0 || (idx as usize) >= b.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс буфера bytes {} вне границ (длина {})",
                                    idx,
                                    b.len()
                                ),
                                span,
                            });
                        }
                        b[idx as usize] = byte_val as u8;
                    }
                    Value::Map(map) => {
                        let key = idx_val.as_map_key();
                        map.borrow_mut().insert(key, val);
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Нельзя выполнить присваивание по индексу для этого типа",
                            span,
                        ));
                    }
                }
            }
            OpCode::Slice { has_start, has_end } => {
                let end_val = if has_end {
                    Some(self.pop_val(span)?.as_i64(span)?)
                } else {
                    None
                };
                let start_val = if has_start {
                    Some(self.pop_val(span)?.as_i64(span)?)
                } else {
                    None
                };
                let obj = self.pop_val(span)?;
                match obj {
                    Value::Array(arr) => {
                        let b = arr.borrow();
                        let len = b.len() as i64;
                        let s = start_val.unwrap_or(0).max(0).min(len) as usize;
                        let e = end_val.unwrap_or(len).max(s as i64).min(len) as usize;
                        self.stack
                            .push(Value::Array(Rc::new(RefCell::new(b[s..e].to_vec()))));
                    }
                    Value::Bytes(bytes) => {
                        let b = bytes.borrow();
                        let len = b.len() as i64;
                        let s = start_val.unwrap_or(0).max(0).min(len) as usize;
                        let e = end_val.unwrap_or(len).max(s as i64).min(len) as usize;
                        self.stack
                            .push(Value::Bytes(Rc::new(RefCell::new(b[s..e].to_vec()))));
                    }
                    Value::String(text) => {
                        let chars: Vec<char> = text.chars().collect();
                        let len = chars.len() as i64;
                        let s = start_val.unwrap_or(0).max(0).min(len) as usize;
                        let e = end_val.unwrap_or(len).max(s as i64).min(len) as usize;
                        let sliced: String = chars[s..e].iter().collect();
                        self.stack.push(Value::String(sliced));
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Срезы '[a..b]' поддерживаются для array, bytes и string",
                            span,
                        ));
                    }
                }
            }
            OpCode::Unary(uop) => {
                let v = self.pop_val(span)?;
                let out = match uop {
                    UnaryOp::Neg => match v {
                        Value::Int(x) => Value::Int(x.checked_neg().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::OverflowError,
                                "Переполнение при унарном '-'",
                                span,
                            )
                        })?),
                        Value::I8(x) => Value::I8(x.checked_neg().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::OverflowError,
                                "Переполнение i8 при унарном '-'",
                                span,
                            )
                        })?),
                        Value::I16(x) => Value::I16(x.checked_neg().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::OverflowError,
                                "Переполнение i16 при унарном '-'",
                                span,
                            )
                        })?),
                        Value::I32(x) => Value::I32(x.checked_neg().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::OverflowError,
                                "Переполнение i32 при унарном '-'",
                                span,
                            )
                        })?),
                        Value::I64(x) => Value::I64(x.checked_neg().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::OverflowError,
                                "Переполнение i64 при унарном '-'",
                                span,
                            )
                        })?),
                        Value::Float(x) => Value::Float(-x),
                        Value::Double(x) => Value::Double(-x),
                        Value::Complex(r, i) => Value::Complex(-r, -i),
                        Value::Vector2(x, y) => Value::Vector2(-x, -y),
                        Value::Vector3(x, y, z) => Value::Vector3(-x, -y, -z),
                        _ => {
                            return Err(Diagnostic::error(
                                ErrorKind::TypeError,
                                "Недопустимый операнд для унарного '-'",
                                span,
                            ));
                        }
                    },
                    UnaryOp::Not => Value::Bool(!v.as_bool(span)?),
                };
                self.stack.push(out);
            }
            OpCode::Binary(bop) => {
                let rv = self.pop_val(span)?;
                let lv = self.pop_val(span)?;
                match eval_binary(lv, bop, rv, span)? {
                    Ok(v) => self.stack.push(v),
                    Err((et, msg, sp)) => {
                        return Ok(StepOutcome::Fault {
                            error_type: et,
                            message: msg,
                            span: sp,
                        });
                    }
                }
            }
            OpCode::Cast(ty) => {
                let v = self.pop_val(span)?;
                let converted = eval_cast(v, &ty, span)?;
                self.stack.push(converted);
            }
            OpCode::TryPropagate => {
                let v = self.pop_val(span)?;
                match v {
                    Value::ResultVal(Ok(inner)) => self.stack.push(*inner),
                    err_res @ Value::ResultVal(Err(_)) => {
                        if matches!(
                            self.frames.last().map(|f| &f.mode),
                            Some(ExecMode::Function { .. })
                        ) {
                            return Ok(StepOutcome::Return(err_res));
                        } else {
                            return Ok(StepOutcome::Fault {
                                error_type: "UnwrapError".to_string(),
                                message: format!(
                                    "Оператор '?' получил ошибку на верхнем уровне: {}",
                                    err_res
                                ),
                                span,
                            });
                        }
                    }
                    Value::OptionVal(Some(inner)) => self.stack.push(*inner),
                    Value::OptionVal(None) => {
                        if matches!(
                            self.frames.last().map(|f| &f.mode),
                            Some(ExecMode::Function { .. })
                        ) {
                            return Ok(StepOutcome::Return(Value::OptionVal(None)));
                        } else {
                            return Ok(StepOutcome::Fault {
                                error_type: "UnwrapError".to_string(),
                                message: "Оператор '?' получил None на верхнем уровне".to_string(),
                                span,
                            });
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Оператор '?' ожидал result или option, получено '{}'",
                                other
                            ),
                            span,
                        ));
                    }
                }
            }
            OpCode::JumpIfFalse(target) => {
                let v = self.pop_val(span)?;
                if !v.as_bool(span)? {
                    if let Some(fr) = self.frames.last_mut() {
                        fr.ip = target;
                    }
                }
            }
            OpCode::JumpIfTrue(target) => {
                let v = self.pop_val(span)?;
                if v.as_bool(span)? {
                    if let Some(fr) = self.frames.last_mut() {
                        fr.ip = target;
                    }
                }
            }
            OpCode::Jump(target) => {
                if let Some(fr) = self.frames.last_mut() {
                    fr.ip = target;
                }
            }
            OpCode::LoopStepCheck => {
                // Дополнительный учёт итерации цикла для мгновенной остановки бесконечных циклов
                self.tick_step(span)?;
            }
            OpCode::PushTry {
                faults,
                finally_ip,
                after_ip,
            } => {
                let stack_len = self.stack.len();
                if let Some(fr) = self.frames.last_mut() {
                    let scope_depth = fr.scopes.len();
                    fr.try_stack.push(TryFrame {
                        faults,
                        finally_ip,
                        after_ip,
                        scope_depth,
                        stack_len,
                    });
                }
            }
            OpCode::PopTry => {
                if let Some(fr) = self.frames.last_mut() {
                    fr.try_stack.pop();
                }
            }
            OpCode::RaiseFault(error_type) => {
                let msg = self.pop_val(span)?.to_string();
                return Ok(StepOutcome::Fault {
                    error_type,
                    message: msg,
                    span,
                });
            }
            OpCode::Prove(message) => {
                let cond = self.pop_val(span)?.as_bool(span)?;
                if !cond {
                    return Ok(StepOutcome::Fault {
                        error_type: "InvariantViolationError".to_string(),
                        message: format!("Утверждение prove не выполнено: {}", message),
                        span,
                    });
                }
            }
            OpCode::Call { name, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();

                if self.rune_map.contains_key(&name) {
                    match self.construct_rune(&name, args, span)? {
                        Ok(v) => self.stack.push(v),
                        Err((et, msg, sp)) => {
                            return Ok(StepOutcome::Fault {
                                error_type: et,
                                message: msg,
                                span: sp,
                            });
                        }
                    }
                    return Ok(StepOutcome::Continue);
                }

                if let Some(val) = eval_builtin_ctor(&name, &args, span)? {
                    self.stack.push(val);
                    return Ok(StepOutcome::Continue);
                }

                if let Some(&fn_idx) = self.fn_map.get(&name) {
                    match self.push_function_frame(fn_idx, None, args, span)? {
                        VmControl::FramePushed => {}
                        VmControl::Return(v) => self.stack.push(v),
                        VmControl::None => self.stack.push(Value::Void),
                        VmControl::Exit(code) => return Ok(StepOutcome::ExitProgram(code)),
                        VmControl::Fault {
                            error_type,
                            message,
                            span,
                        } => {
                            return Ok(StepOutcome::Fault {
                                error_type,
                                message,
                                span,
                            });
                        }
                    }
                    return Ok(StepOutcome::Continue);
                }

                if let Some(rname) = self.current_rune.clone() {
                    if let Some((owner, fn_idx)) = self.find_method_compiled(&rname, &name) {
                        let self_rc = self
                            .frames
                            .last()
                            .and_then(|fr| fr.get_var("self"))
                            .and_then(|s| match &s.value {
                                Value::RuneInstance(rc) => Some(rc.clone()),
                                _ => None,
                            });
                        match self.push_function_frame(
                            fn_idx,
                            self_rc.map(|rc| (owner, rc)),
                            args,
                            span,
                        )? {
                            VmControl::FramePushed => {}
                            VmControl::Return(v) => self.stack.push(v),
                            VmControl::None => self.stack.push(Value::Void),
                            VmControl::Exit(code) => return Ok(StepOutcome::ExitProgram(code)),
                            VmControl::Fault {
                                error_type,
                                message,
                                span,
                            } => {
                                return Ok(StepOutcome::Fault {
                                    error_type,
                                    message,
                                    span,
                                });
                            }
                        }
                        return Ok(StepOutcome::Continue);
                    }
                }

                return Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестная функция '{}'", name),
                    span,
                ));
            }
            OpCode::CallMethod { method, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                let obj = self.pop_val(span)?;
                match self.eval_method_call(obj, &method, args, span)? {
                    VmControl::FramePushed => {}
                    VmControl::Return(v) => self.stack.push(v),
                    VmControl::None => self.stack.push(Value::Void),
                    VmControl::Exit(code) => return Ok(StepOutcome::ExitProgram(code)),
                    VmControl::Fault {
                        error_type,
                        message,
                        span,
                    } => {
                        return Ok(StepOutcome::Fault {
                            error_type,
                            message,
                            span,
                        });
                    }
                }
            }
            OpCode::CallPipeline { target, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                let Some(&fn_idx) = self.fn_map.get(&target) else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестная функция конвейера '{}'", target),
                        span,
                    ));
                };
                match self.push_function_frame(fn_idx, None, args, span)? {
                    VmControl::FramePushed => {}
                    VmControl::Return(v) => self.stack.push(v),
                    VmControl::None => self.stack.push(Value::Void),
                    VmControl::Exit(code) => return Ok(StepOutcome::ExitProgram(code)),
                    VmControl::Fault {
                        error_type,
                        message,
                        span,
                    } => {
                        return Ok(StepOutcome::Fault {
                            error_type,
                            message,
                            span,
                        });
                    }
                }
            }
            OpCode::CheckSome => {
                let v = self.pop_val(span)?;
                self.stack
                    .push(Value::Bool(matches!(v, Value::OptionVal(Some(_)))));
            }
            OpCode::CheckNone => {
                let v = self.pop_val(span)?;
                self.stack
                    .push(Value::Bool(matches!(v, Value::OptionVal(None))));
            }
            OpCode::CheckOk => {
                let v = self.pop_val(span)?;
                self.stack
                    .push(Value::Bool(matches!(v, Value::ResultVal(Ok(_)))));
            }
            OpCode::CheckErr => {
                let v = self.pop_val(span)?;
                self.stack
                    .push(Value::Bool(matches!(v, Value::ResultVal(Err(_)))));
            }
            OpCode::UnwrapInner => {
                let v = self.pop_val(span)?;
                match v {
                    Value::OptionVal(Some(inner)) => self.stack.push(*inner),
                    Value::ResultVal(Ok(inner)) => self.stack.push(*inner),
                    Value::ResultVal(Err(inner)) => self.stack.push(*inner),
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::UnwrapError,
                            format!("Невозможно извлечь внутреннее значение из '{}'", other),
                            span,
                        ));
                    }
                }
            }
            OpCode::Return => {
                let val = self.pop_val(span)?;
                return Ok(StepOutcome::Return(val));
            }
            OpCode::ReturnVoid => return Ok(StepOutcome::Return(Value::Void)),
            OpCode::Halt => return Ok(StepOutcome::Return(Value::Void)),
        }
        Ok(StepOutcome::Continue)
    }

    fn pop_val(&mut self, span: Span) -> MlgResult<Value> {
        self.stack.pop().ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                "Опустошение стека операндов виртуальной машины",
                span,
            )
        })
    }

    fn exec_inline_expr(
        &mut self,
        code: &[Instruction],
        extra_vars: HashMap<String, VarSlot>,
        span: Span,
    ) -> MlgResult<Result<Value, (String, String, Span)>> {
        if code.is_empty() {
            return Ok(Ok(Value::Void));
        }
        let prev_stack_len = self.stack.len();
        let base_len = self.frames.len();
        let frame = CallFrame {
            name: "<expr>".to_string(),
            mode: ExecMode::InlineCode(code.to_vec()),
            ip: 0,
            scopes: vec![extra_vars],
            try_stack: Vec::new(),
            pending_finally: None,
            prev_rune: self.current_rune.clone(),
            prev_clearance: self.current_clearance,
            prev_purity: self.current_purity,
            current_line: span.line,
        };
        self.frames.push(frame);
        let res = self.run_frames_until(base_len);
        if self.frames.len() > base_len {
            while self.frames.len() > base_len {
                let _ = self.pop_frame_restore();
            }
        }
        match res? {
            VmControl::Return(_) | VmControl::None | VmControl::FramePushed => {
                let v = if self.stack.len() > prev_stack_len {
                    self.stack.pop().unwrap_or(Value::Void)
                } else {
                    Value::Void
                };
                Ok(Ok(v))
            }
            VmControl::Fault {
                error_type,
                message,
                span,
            } => Ok(Err((error_type, message, span))),
            VmControl::Exit(code) => Ok(Err((
                "SystemError".to_string(),
                format!("Преждевременный выход с кодом {}", code),
                span,
            ))),
        }
    }

    fn push_function_frame(
        &mut self,
        fn_index: usize,
        self_obj: Option<(String, Rc<RefCell<RuneObject>>)>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let f = self.get_compiled_fn(fn_index).cloned().ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                format!("Недопустимый индекс функции {}", fn_index),
                span,
            )
        })?;

        if f.params.len() != args.len() {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!(
                    "Функция '{}' ожидает {} аргумент(ов), передано {}",
                    f.name,
                    f.params.len(),
                    args.len()
                ),
                span,
            ));
        }

        // Проверка глобальной глубины стека вызовов (по умолчанию 10 000)
        let global_depth = self.frames.len();
        if global_depth >= self.config.max_global_depth {
            return Ok(VmControl::Fault {
                error_type: "StackDepthFault".to_string(),
                message: format!(
                    "Превышена глобальная глубина стека вызовов ({} >= {}) в '{}'",
                    global_depth, self.config.max_global_depth, f.name
                ),
                span,
            });
        }

        let depth_key = match &self_obj {
            Some((r, _)) => format!("{}::{}", r, f.name),
            None => f.name.clone(),
        };
        let cur_depth = *self.call_depths.get(&depth_key).unwrap_or(&0) + 1;
        if cur_depth > f.max_depth {
            return Ok(VmControl::Fault {
                error_type: "StackDepthFault".to_string(),
                message: format!(
                    "Функция '{}' превысила контракт глубины рекурсии [depth: {}]",
                    f.name, f.max_depth
                ),
                span,
            });
        }

        if f.is_danger {
            let req = f.danger_clearance.unwrap_or(ClearanceLevel::Kernel);
            if self.current_clearance < req {
                return Ok(VmControl::Fault {
                    error_type: "ClearanceError".to_string(),
                    message: format!(
                        "Доступ к опасной функции '{}' запрещён: требуется допуск '{}'",
                        f.name,
                        req.as_str()
                    ),
                    span,
                });
            }
        }

        self.call_depths.insert(depth_key.clone(), cur_depth);

        let mut scope = HashMap::new();
        for m in [
            "System",
            "Algebra",
            "Geometry",
            "Calculus",
            "Complex",
            "SystemCore",
            "File",
            "Path",
            "Win",
            "Win32",
            "Win64",
            "Time",
            "OS",
            "Bytes",
            "Map",
        ] {
            scope.insert(
                m.to_string(),
                VarSlot {
                    value: Value::BuiltinModule(m.to_string()),
                    ty: m.to_string(),
                    mutability: Mutability::Imm,
                },
            );
        }
        scope.insert(
            "None".to_string(),
            VarSlot {
                value: Value::OptionVal(None),
                ty: "option<any>".to_string(),
                mutability: Mutability::Imm,
            },
        );

        let inst_ref = self_obj.as_ref().map(|(_, rc)| rc.clone());
        if let Some((_, rc)) = &self_obj {
            scope.insert(
                "self".to_string(),
                VarSlot {
                    value: Value::RuneInstance(rc.clone()),
                    ty: f.owner_rune.clone().unwrap_or_else(|| "any".to_string()),
                    mutability: Mutability::Mut,
                },
            );
        }

        for (p, a) in f.params.iter().zip(args) {
            let coerced = coerce_to_type(a, &p.ty, span)?;
            let mutab = match p.mode {
                crate::ast::ParamMode::In => Mutability::Imm,
                crate::ast::ParamMode::Ref | crate::ast::ParamMode::Own => Mutability::Mut,
            };
            scope.insert(
                p.name.clone(),
                VarSlot {
                    value: coerced,
                    ty: p.ty.clone(),
                    mutability: mutab,
                },
            );
        }

        let prev_rune = self.current_rune.clone();
        let prev_clr = self.current_clearance;
        let prev_purity = self.current_purity;

        if let Some((rname, _)) = self_obj {
            self.current_rune = Some(rname);
        } else if let Some(ref owner) = f.owner_rune {
            self.current_rune = Some(owner.clone());
        }
        if let Some(c) = f.clearance {
            self.current_clearance = c.min(self.module.clearance);
        }
        self.current_purity = f.purity;

        let frame = CallFrame {
            name: f.name.clone(),
            mode: ExecMode::Function {
                fn_index,
                depth_key,
                inst_ref,
                return_type: f.return_type,
            },
            ip: 0,
            scopes: vec![scope],
            try_stack: Vec::new(),
            pending_finally: None,
            prev_rune,
            prev_clearance: prev_clr,
            prev_purity,
            current_line: span.line,
        };
        self.frames.push(frame);
        Ok(VmControl::FramePushed)
    }

    fn exec_function_by_index(
        &mut self,
        fn_index: usize,
        self_obj: Option<(String, Rc<RefCell<RuneObject>>)>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let base_len = self.frames.len();
        match self.push_function_frame(fn_index, self_obj, args, span)? {
            VmControl::FramePushed => {
                let res = self.run_frames_until(base_len);
                if self.frames.len() > base_len {
                    while self.frames.len() > base_len {
                        let _ = self.pop_frame_restore();
                    }
                }
                res
            }
            other => Ok(other),
        }
    }

    fn verify_rune_invariants(
        &mut self,
        rune_name: &str,
        rc: &Rc<RefCell<RuneObject>>,
    ) -> MlgResult<Option<(String, String, Span)>> {
        let mut chain: Vec<CompiledRune> = Vec::new();
        let mut cur = Some(rune_name.to_string());
        while let Some(name) = cur {
            if let Some(&idx) = self.rune_map.get(&name) {
                let r = self.module.runes[idx].clone();
                cur = r.parent.clone();
                chain.push(r);
            } else {
                break;
            }
        }
        let prev_rune = self.current_rune.clone();
        for r in chain {
            if r.invariants.is_empty() {
                continue;
            }
            self.current_rune = Some(r.name.clone());
            let mut vars = HashMap::new();
            vars.insert(
                "self".to_string(),
                VarSlot {
                    value: Value::RuneInstance(rc.clone()),
                    ty: r.name.clone(),
                    mutability: Mutability::Imm,
                },
            );
            for inv in &r.invariants {
                let inv_span = Span::new(inv.line, 1, 1);
                match self.exec_inline_expr(&inv.cond_code, vars.clone(), inv_span)? {
                    Ok(v) => {
                        if !v.as_bool(inv_span)? {
                            self.current_rune = prev_rune;
                            return Ok(Some((
                                "InvariantViolationError".to_string(),
                                format!("Нарушен инвариант класса '{}': {}", r.name, inv.message),
                                inv_span,
                            )));
                        }
                    }
                    Err(fault) => {
                        self.current_rune = prev_rune;
                        return Ok(Some(fault));
                    }
                }
            }
        }
        self.current_rune = prev_rune;
        Ok(None)
    }

    fn construct_rune(
        &mut self,
        name: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<Result<Value, (String, String, Span)>> {
        let &r_idx = self.rune_map.get(name).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный класс rune '{}'", name),
                span,
            )
        })?;
        let rune = self.module.runes[r_idx].clone();
        if rune.constructor_params.len() != args.len() {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!(
                    "Конструктор класса '{}' ожидает {} аргумент(ов), передано {}",
                    name,
                    rune.constructor_params.len(),
                    args.len()
                ),
                span,
            ));
        }

        let mut ctor_vars = HashMap::new();
        let mut fields = HashMap::new();
        for (p, a) in rune.constructor_params.iter().zip(args.iter()) {
            let coerced = coerce_to_type(a.clone(), &p.ty, span)?;
            ctor_vars.insert(
                p.name.clone(),
                VarSlot {
                    value: coerced.clone(),
                    ty: p.ty.clone(),
                    mutability: Mutability::Imm,
                },
            );
            fields.insert(p.name.clone(), coerced);
        }

        if let Some(ref parent_name) = rune.parent {
            let mut p_args = Vec::new();
            for p_code in &rune.parent_arg_codes {
                match self.exec_inline_expr(p_code, ctor_vars.clone(), span)? {
                    Ok(v) => p_args.push(v),
                    Err(fault) => return Ok(Err(fault)),
                }
            }
            match self.construct_rune(parent_name, p_args, span)? {
                Ok(Value::RuneInstance(parent_rc)) => {
                    for (k, v) in parent_rc.borrow().fields.clone() {
                        fields.entry(k).or_insert(v);
                    }
                }
                Ok(_) => {}
                Err(fault) => return Ok(Err(fault)),
            }
        }

        for f in &rune.fields {
            if !f.default_code.is_empty() {
                match self.exec_inline_expr(&f.default_code, ctor_vars.clone(), span)? {
                    Ok(v) => {
                        let coerced = coerce_to_type(v, &f.ty, span)?;
                        fields.insert(f.name.clone(), coerced);
                    }
                    Err(fault) => return Ok(Err(fault)),
                }
            } else if !fields.contains_key(&f.name) {
                fields.insert(f.name.clone(), default_value_for_type(&f.ty));
            }
        }

        let inst = Rc::new(RefCell::new(RuneObject {
            class_name: rune.name.clone(),
            fields,
        }));
        if let Some(fault) = self.verify_rune_invariants(&rune.name, &inst)? {
            return Ok(Err(fault));
        }
        Ok(Ok(Value::RuneInstance(inst)))
    }

    fn find_field_meta(
        &self,
        rune_name: &str,
        field: &str,
    ) -> Option<(String, Visibility, Mutability)> {
        let mut cur = Some(rune_name.to_string());
        while let Some(name) = cur {
            if let Some(&idx) = self.rune_map.get(&name) {
                let r = &self.module.runes[idx];
                if let Some(f) = r.fields.iter().find(|f| f.name == field) {
                    return Some((r.name.clone(), f.visibility, f.mutability));
                }
                cur = r.parent.clone();
            } else {
                break;
            }
        }
        None
    }

    fn is_descendant(&self, child: &str, ancestor: &str) -> bool {
        if child == ancestor {
            return true;
        }
        let mut cur = Some(child.to_string());
        while let Some(name) = cur {
            if let Some(&idx) = self.rune_map.get(&name) {
                let r = &self.module.runes[idx];
                if r.parent.as_deref() == Some(ancestor) {
                    return true;
                }
                cur = r.parent.clone();
            } else {
                break;
            }
        }
        false
    }

    fn enforce_visibility(
        &self,
        owner: &str,
        vis: Visibility,
        member: &str,
        span: Span,
    ) -> MlgResult<()> {
        match vis {
            Visibility::Open => Ok(()),
            Visibility::Locked => {
                if self.current_rune.as_deref() != Some(owner) {
                    return Err(Diagnostic::error(
                        ErrorKind::VisibilityError,
                        format!(
                            "Нет доступа к закрытому ('locked') члену '{}' класса '{}'",
                            member, owner
                        ),
                        span,
                    ));
                }
                Ok(())
            }
            Visibility::Guarded => {
                let ok = self
                    .current_rune
                    .as_deref()
                    .map(|c| self.is_descendant(c, owner))
                    .unwrap_or(false);
                if !ok {
                    return Err(Diagnostic::error(
                        ErrorKind::VisibilityError,
                        format!(
                            "Нет доступа к защищённому ('guarded') члену '{}' класса '{}'",
                            member, owner
                        ),
                        span,
                    ));
                }
                Ok(())
            }
        }
    }

    fn eval_method_call(
        &mut self,
        obj: Value,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        match obj {
            Value::BuiltinModule(mod_name) => match mod_name.as_str() {
                "System" => self.call_system(method, args, span),
                "File" => {
                    match call_file(
                        &mut self.file_registry,
                        method,
                        args,
                        self.current_clearance,
                        span,
                    ) {
                        Ok(v) => Ok(VmControl::Return(v)),
                        Err(diag) => Ok(VmControl::Fault {
                            error_type: diag.kind.to_string(),
                            message: diag.message,
                            span: diag.span,
                        }),
                    }
                }
                "Path" => match call_path(method, args, span) {
                    Ok(v) => Ok(VmControl::Return(v)),
                    Err(diag) => Ok(VmControl::Fault {
                        error_type: diag.kind.to_string(),
                        message: diag.message,
                        span: diag.span,
                    }),
                },
                "Win" | "Win32" | "Win64" => match call_win(
                    &mod_name,
                    method,
                    args,
                    self.current_clearance,
                    self.start_instant,
                    span,
                ) {
                    Ok(v) => Ok(VmControl::Return(v)),
                    Err(diag) => Ok(VmControl::Fault {
                        error_type: diag.kind.to_string(),
                        message: diag.message,
                        span: diag.span,
                    }),
                },
                "Bytes" => match call_bytes_static(method, args, span) {
                    Ok(v) => Ok(VmControl::Return(v)),
                    Err(diag) => Ok(VmControl::Fault {
                        error_type: diag.kind.to_string(),
                        message: diag.message,
                        span: diag.span,
                    }),
                },
                "Map" => match call_map_static(method, args, span) {
                    Ok(v) => Ok(VmControl::Return(v)),
                    Err(diag) => Ok(VmControl::Fault {
                        error_type: diag.kind.to_string(),
                        message: diag.message,
                        span: diag.span,
                    }),
                },
                "Algebra" => wrap_std_res(algebra::call(method, args, span)),
                "Geometry" => wrap_std_res(geometry::call(method, args, span)),
                "Complex" => wrap_std_res(complex_math::call(method, args, span)),
                "SystemCore" => wrap_std_res(system_core::call(
                    method,
                    args,
                    self.current_clearance,
                    span,
                )),
                "Calculus" => {
                    let vm_ptr: *mut Vm<'a> = self;
                    let mut cb = |fn_name: &str, fargs: Vec<Value>, sp: Span| -> MlgResult<Value> {
                        // Безопасный рекурсивный обратный вызов функции пользователя из модуля Calculus
                        let vm_ref = unsafe { &mut *vm_ptr };
                        let &fn_idx = vm_ref.fn_map.get(fn_name).ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Функция '{}' не найдена для вызова из Calculus", fn_name),
                                sp,
                            )
                        })?;
                        match vm_ref.exec_function_by_index(fn_idx, None, fargs, sp)? {
                            VmControl::Return(v) => Ok(v),
                            VmControl::None | VmControl::FramePushed => Ok(Value::Void),
                            VmControl::Fault {
                                error_type,
                                message,
                                span,
                            } => Err(Diagnostic::error(
                                map_error_kind(&error_type),
                                message,
                                span,
                            )),
                            VmControl::Exit(code) => Err(Diagnostic::error(
                                ErrorKind::SystemError,
                                format!("Выход с кодом {} внутри обратного вызова Calculus", code),
                                sp,
                            )),
                        }
                    };
                    wrap_std_res(calculus::call(method, args, span, &mut cb))
                }
                "Time" => {
                    if method == "sleep" && self.config.skip_sleep_for_test {
                        if args.len() != 1 {
                            return Err(Diagnostic::error(
                                ErrorKind::TypeError,
                                "Time->>sleep ожидает 1 аргумент (seconds)",
                                span,
                            ));
                        }
                        let secs = args[0].as_f64(span)?;
                        if let Some(w) = check_sleep_duration(secs, span)? {
                            self.emit_warning(w);
                        }
                        return Ok(VmControl::Return(Value::Void));
                    }
                    let mut warns = Vec::new();
                    let res = call_time(
                        &mut self.time_state,
                        method,
                        args,
                        self.has_win_binding,
                        &mut warns,
                        span,
                    );
                    for w in warns {
                        self.emit_warning(w);
                    }
                    wrap_std_res(res)
                }
                "OS" => {
                    if method == "start" {
                        return self.call_os_start(args, span);
                    }
                    match call_os(
                        &mut self.os_state,
                        method,
                        args,
                        self.current_clearance,
                        span,
                    ) {
                        Ok(v) => Ok(VmControl::Return(v)),
                        Err(diag) => Ok(VmControl::Fault {
                            error_type: diag.kind.to_string(),
                            message: diag.message,
                            span: diag.span,
                        }),
                    }
                }
                _ => {
                    if self.rune_map.contains_key(&mod_name) {
                        let Some((owner, fn_idx)) = self.find_method_compiled(&mod_name, method)
                        else {
                            return Ok(VmControl::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Статический метод '{}' не найден в классе '{}'",
                                    method, mod_name
                                ),
                                span,
                            });
                        };
                        let vis = self
                            .get_compiled_fn(fn_idx)
                            .map(|m| m.visibility)
                            .unwrap_or(Visibility::Open);
                        self.enforce_visibility(&owner, vis, method, span)?;
                        self.push_function_frame(fn_idx, None, args, span)
                    } else {
                        Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Неизвестный модуль '{}'", mod_name),
                            span,
                        })
                    }
                }
            },
            Value::RuneInstance(rc) => {
                let cname = rc.borrow().class_name.clone();
                let Some((owner, fn_idx)) = self.find_method_compiled(&cname, method) else {
                    return Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Метод '{}' не найден в классе '{}'", method, cname),
                        span,
                    });
                };
                let vis = self
                    .get_compiled_fn(fn_idx)
                    .map(|m| m.visibility)
                    .unwrap_or(Visibility::Open);
                self.enforce_visibility(&owner, vis, method, span)?;
                self.push_function_frame(fn_idx, Some((owner, rc)), args, span)
            }
            Value::Matrix { rows, cols, data } => {
                let mval = Value::Matrix {
                    rows,
                    cols,
                    data: data.clone(),
                };
                let res = match method {
                    "determinant" => algebra::mat_det(vec![mval], span),
                    "inverse" => algebra::mat_inv(vec![mval], span),
                    "transpose" => algebra::call("mat_transpose", vec![mval], span),
                    "eigenvalues" => algebra::mat_eigenvalues(vec![mval], span),
                    "eigenvectors" => algebra::mat_eigenvectors(vec![mval], span),
                    "rows" => Ok(Value::Int(rows as i64)),
                    "cols" => Ok(Value::Int(cols as i64)),
                    "get" => {
                        if args.len() != 2 {
                            Err(Diagnostic::error(
                                ErrorKind::TypeError,
                                "matrix->>get(r, c) ожидает 2 аргумента",
                                span,
                            ))
                        } else {
                            let r = args[0].as_i64(span)?;
                            let c = args[1].as_i64(span)?;
                            if r < 0 || c < 0 || (r as usize) >= rows || (c as usize) >= cols {
                                Err(Diagnostic::error(
                                    ErrorKind::MathError,
                                    "Индекс матрицы вне границ",
                                    span,
                                ))
                            } else {
                                Ok(Value::Double(data[(r as usize) * cols + (c as usize)]))
                            }
                        }
                    }
                    _ => Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестный метод матрицы '{}'", method),
                        span,
                    )),
                };
                wrap_std_res(res)
            }
            v @ Value::Vector2(_, _) | v @ Value::Vector3(_, _, _) => {
                let res = match method {
                    "dot" => {
                        let other = args.into_iter().next().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::TypeError,
                                "vec->>dot(other) ожидает 1 аргумент",
                                span,
                            )
                        })?;
                        algebra::dot(vec![v, other], span)
                    }
                    "cross" => {
                        let other = args.into_iter().next().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::TypeError,
                                "vec->>cross(other) ожидает 1 аргумент",
                                span,
                            )
                        })?;
                        algebra::cross(vec![v, other], span)
                    }
                    "norm" => algebra::norm(vec![v], span),
                    "normalize" => algebra::normalize(vec![v], span),
                    "x" => match v {
                        Value::Vector2(x, _) | Value::Vector3(x, _, _) => Ok(Value::Double(x)),
                        _ => unreachable!(),
                    },
                    "y" => match v {
                        Value::Vector2(_, y) | Value::Vector3(_, y, _) => Ok(Value::Double(y)),
                        _ => unreachable!(),
                    },
                    "z" => match v {
                        Value::Vector3(_, _, z) => Ok(Value::Double(z)),
                        _ => Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "У vector2 нет координаты z",
                            span,
                        )),
                    },
                    _ => Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестный метод вектора '{}'", method),
                        span,
                    )),
                };
                wrap_std_res(res)
            }
            Value::Complex(re, im) => {
                let c = Value::Complex(re, im);
                let res = match method {
                    "modulus" => complex_math::call("modulus", vec![c], span),
                    "argument" => complex_math::call("argument", vec![c], span),
                    "to_polar" => complex_math::call("to_polar", vec![c], span),
                    "re" => Ok(Value::Double(re)),
                    "im" => Ok(Value::Double(im)),
                    "conj" => Ok(Value::Complex(re, -im)),
                    _ => Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестный метод комплексного числа '{}'", method),
                        span,
                    )),
                };
                wrap_std_res(res)
            }
            Value::Array(arr) => match method {
                "len" => Ok(VmControl::Return(Value::Int(arr.borrow().len() as i64))),
                "push" => {
                    if let Some(v) = args.into_iter().next() {
                        arr.borrow_mut().push(v);
                    }
                    Ok(VmControl::Return(Value::Void))
                }
                "pop" => {
                    let item = arr.borrow_mut().pop();
                    Ok(VmControl::Return(Value::OptionVal(item.map(Box::new))))
                }
                "sort" => {
                    arr.borrow_mut().sort_by(|a, b| a.cmp_order(b));
                    Ok(VmControl::Return(Value::Void))
                }
                "contains" => {
                    let needle = args.first();
                    let found = needle
                        .map(|n| arr.borrow().iter().any(|x| x.value_eq(n)))
                        .unwrap_or(false);
                    Ok(VmControl::Return(Value::Bool(found)))
                }
                "clear" => {
                    arr.borrow_mut().clear();
                    Ok(VmControl::Return(Value::Void))
                }
                "reverse" => {
                    arr.borrow_mut().reverse();
                    Ok(VmControl::Return(Value::Void))
                }
                "slice" => {
                    let b = arr.borrow();
                    let len = b.len() as i64;
                    let s = args
                        .first()
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(0)
                        .max(0)
                        .min(len) as usize;
                    let e = args
                        .get(1)
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(len)
                        .max(s as i64)
                        .min(len) as usize;
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(
                        b[s..e].to_vec(),
                    )))))
                }
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод массива '{}'", method),
                    span,
                }),
            },
            Value::Bytes(bytes) => match method {
                "len" => Ok(VmControl::Return(Value::Int(bytes.borrow().len() as i64))),
                "push" => {
                    if let Some(v) = args.first() {
                        let b = v.as_i64(span)?;
                        if !(0..=255).contains(&b) {
                            return Err(Diagnostic::error(
                                ErrorKind::OverflowError,
                                format!("Байт должен быть в диапазоне 0..255, получено {}", b),
                                span,
                            ));
                        }
                        bytes.borrow_mut().push(b as u8);
                    }
                    Ok(VmControl::Return(Value::Void))
                }
                "get" => {
                    let idx = args
                        .first()
                        .ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::TypeError,
                                "bytes->>get(i) ожидает индекс",
                                span,
                            )
                        })?
                        .as_i64(span)?;
                    let b = bytes.borrow();
                    if idx < 0 || (idx as usize) >= b.len() {
                        return Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Индекс bytes {} вне границ", idx),
                            span,
                        });
                    }
                    Ok(VmControl::Return(Value::Byte(b[idx as usize])))
                }
                "set" => {
                    if args.len() != 2 {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "bytes->>set(i, b) ожидает 2 аргумента",
                            span,
                        ));
                    }
                    let idx = args[0].as_i64(span)?;
                    let val = args[1].as_i64(span)?;
                    if !(0..=255).contains(&val) {
                        return Err(Diagnostic::error(
                            ErrorKind::OverflowError,
                            format!("Байт должен быть 0..255, получено {}", val),
                            span,
                        ));
                    }
                    let mut b = bytes.borrow_mut();
                    if idx < 0 || (idx as usize) >= b.len() {
                        return Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Индекс bytes {} вне границ", idx),
                            span,
                        });
                    }
                    b[idx as usize] = val as u8;
                    Ok(VmControl::Return(Value::Void))
                }
                "slice" => {
                    let b = bytes.borrow();
                    let len = b.len() as i64;
                    let s = args
                        .first()
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(0)
                        .max(0)
                        .min(len) as usize;
                    let e = args
                        .get(1)
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(len)
                        .max(s as i64)
                        .min(len) as usize;
                    Ok(VmControl::Return(Value::Bytes(Rc::new(RefCell::new(
                        b[s..e].to_vec(),
                    )))))
                }
                "to_string" => {
                    let s = String::from_utf8_lossy(&bytes.borrow()).to_string();
                    Ok(VmControl::Return(Value::String(s)))
                }
                "to_hex" => {
                    let hex: Vec<String> = bytes
                        .borrow()
                        .iter()
                        .map(|b| format!("{:02X}", b))
                        .collect();
                    Ok(VmControl::Return(Value::String(hex.join(" "))))
                }
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод буфера bytes '{}'", method),
                    span,
                }),
            },
            Value::Map(map) => match method {
                "len" => Ok(VmControl::Return(Value::Int(map.borrow().len() as i64))),
                "set" => {
                    if args.len() != 2 {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "map->>set(k, v) ожидает 2 аргумента",
                            span,
                        ));
                    }
                    let k = args[0].as_map_key();
                    let v = args[1].clone();
                    map.borrow_mut().insert(k, v);
                    Ok(VmControl::Return(Value::Void))
                }
                "get" => {
                    if args.len() != 1 {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "map->>get(k) ожидает 1 аргумент",
                            span,
                        ));
                    }
                    let k = args[0].as_map_key();
                    let v = map.borrow().get(&k).cloned();
                    Ok(VmControl::Return(Value::OptionVal(v.map(Box::new))))
                }
                "has" => {
                    let k = args.first().map(|v| v.as_map_key()).unwrap_or_default();
                    Ok(VmControl::Return(Value::Bool(
                        map.borrow().contains_key(&k),
                    )))
                }
                "remove" => {
                    let k = args.first().map(|v| v.as_map_key()).unwrap_or_default();
                    let removed = map.borrow_mut().remove(&k);
                    Ok(VmControl::Return(Value::OptionVal(removed.map(Box::new))))
                }
                "keys" => {
                    let ks: Vec<Value> = map
                        .borrow()
                        .keys()
                        .map(|k| Value::String(k.clone()))
                        .collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(ks)))))
                }
                "values" => {
                    let vs: Vec<Value> = map.borrow().values().cloned().collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(vs)))))
                }
                "clear" => {
                    map.borrow_mut().clear();
                    Ok(VmControl::Return(Value::Void))
                }
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод map '{}'", method),
                    span,
                }),
            },
            Value::OptionVal(opt) => match method {
                "is_some" => Ok(VmControl::Return(Value::Bool(opt.is_some()))),
                "is_none" => Ok(VmControl::Return(Value::Bool(opt.is_none()))),
                "unwrap" => match opt {
                    Some(v) => Ok(VmControl::Return(*v)),
                    None => Ok(VmControl::Fault {
                        error_type: "UnwrapError".to_string(),
                        message: "Попытка unwrap() пустого значения None".to_string(),
                        span,
                    }),
                },
                "unwrap_or" => {
                    let def = args.into_iter().next().unwrap_or(Value::Void);
                    Ok(VmControl::Return(opt.map(|b| *b).unwrap_or(def)))
                }
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод option '{}'", method),
                    span,
                }),
            },
            Value::ResultVal(res) => match method {
                "is_ok" => Ok(VmControl::Return(Value::Bool(res.is_ok()))),
                "is_err" => Ok(VmControl::Return(Value::Bool(res.is_err()))),
                "unwrap" => match res {
                    Ok(v) => Ok(VmControl::Return(*v)),
                    Err(e) => Ok(VmControl::Fault {
                        error_type: "UnwrapError".to_string(),
                        message: format!("Попытка unwrap() ошибочного result: {}", e),
                        span,
                    }),
                },
                "unwrap_or" => {
                    let def = args.into_iter().next().unwrap_or(Value::Void);
                    Ok(VmControl::Return(match res {
                        Ok(v) => *v,
                        Err(_) => def,
                    }))
                }
                "err_message" => match res {
                    Ok(_) => Ok(VmControl::Return(Value::String(String::new()))),
                    Err(e) => Ok(VmControl::Return(Value::String(e.to_string()))),
                },
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод result '{}'", method),
                    span,
                }),
            },
            Value::String(s) => match method {
                "len" => Ok(VmControl::Return(Value::Int(s.chars().count() as i64))),
                "upper" => Ok(VmControl::Return(Value::String(s.to_uppercase()))),
                "lower" => Ok(VmControl::Return(Value::String(s.to_lowercase()))),
                "trim" => Ok(VmControl::Return(Value::String(s.trim().to_string()))),
                "contains" => {
                    let sub = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(VmControl::Return(Value::Bool(s.contains(&sub))))
                }
                "starts_with" => {
                    let p = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(VmControl::Return(Value::Bool(s.starts_with(&p))))
                }
                "ends_with" => {
                    let p = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(VmControl::Return(Value::Bool(s.ends_with(&p))))
                }
                "split" => {
                    let sep = args
                        .first()
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| " ".to_string());
                    let parts: Vec<Value> = s
                        .split(&sep)
                        .map(|p| Value::String(p.to_string()))
                        .collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(
                        parts,
                    )))))
                }
                "replace" => {
                    if args.len() != 2 {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "string->>replace(from, to) ожидает 2 аргумента",
                            span,
                        ));
                    }
                    let from = args[0].to_string();
                    let to = args[1].to_string();
                    Ok(VmControl::Return(Value::String(s.replace(&from, &to))))
                }
                "to_bytes" => Ok(VmControl::Return(Value::Bytes(Rc::new(RefCell::new(
                    s.into_bytes(),
                ))))),
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод строки '{}'", method),
                    span,
                }),
            },
            v if is_int_value(&v) => eval_int_method(v, method, &args, span),
            Value::GeoResult {
                status,
                points,
                direction,
            } => match method {
                "status" => Ok(VmControl::Return(Value::String(status))),
                "exists" => Ok(VmControl::Return(Value::Bool(
                    status == "intersect" || status == "tangent" || status == "coincident",
                ))),
                "count" => Ok(VmControl::Return(Value::Int(points.len() as i64))),
                "point" => {
                    let idx = args
                        .first()
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(0);
                    if idx < 0 || (idx as usize) >= points.len() {
                        Ok(VmControl::Fault {
                            error_type: "MathError".to_string(),
                            message: "Индекс точки пересечения вне границ".to_string(),
                            span,
                        })
                    } else {
                        Ok(VmControl::Return(points[idx as usize].clone()))
                    }
                }
                "direction" => match direction {
                    Some((dx, dy, dz)) => Ok(VmControl::Return(Value::Vector3(dx, dy, dz))),
                    None => Ok(VmControl::Fault {
                        error_type: "MathError".to_string(),
                        message: "В результате GeoResult отсутствует направляющий вектор"
                            .to_string(),
                        span,
                    }),
                },
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод GeoResult '{}'", method),
                    span,
                }),
            },
            Value::HardwareInfo { summary, props } => match method {
                "summary" => Ok(VmControl::Return(Value::String(summary))),
                other => {
                    if let Some(v) = props.get(other) {
                        Ok(VmControl::Return(v.clone()))
                    } else {
                        Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Неизвестное свойство HardwareInfo '{}'", other),
                            span,
                        })
                    }
                }
            },
            Value::FaultObj {
                error_type,
                message,
            } => match method {
                "message" => Ok(VmControl::Return(Value::String(message))),
                "kind" => Ok(VmControl::Return(Value::String(error_type))),
                _ => Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод объекта ошибки '{}'", method),
                    span,
                }),
            },
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!(
                    "Нельзя вызвать метод '->>{}' у значения '{}'",
                    method, other
                ),
                span,
            )),
        }
    }

    fn call_system(&mut self, method: &str, args: Vec<Value>, span: Span) -> MlgResult<VmControl> {
        match method {
            "echo" | "echoln" | "println" | "print" => {
                let text: Vec<String> = args.iter().map(|v| v.to_string()).collect();
                let line = format!("{}\n", text.join(" "));
                self.emit_stdout(&line);
                Ok(VmControl::Return(Value::Void))
            }
            "write" => {
                let text: Vec<String> = args.iter().map(|v| v.to_string()).collect();
                let s = text.join(" ");
                self.emit_stdout(&s);
                Ok(VmControl::Return(Value::Void))
            }
            "format" => {
                if let Some(Value::String(template)) = args.first() {
                    if template.contains("{}") && args.len() > 1 {
                        let mut res = template.clone();
                        for arg in &args[1..] {
                            if let Some(pos) = res.find("{}") {
                                res.replace_range(pos..pos + 2, &arg.to_string());
                            }
                        }
                        return Ok(VmControl::Return(Value::String(res)));
                    }
                }
                let text: Vec<String> = args.iter().map(|v| v.to_string()).collect();
                Ok(VmControl::Return(Value::String(text.join(""))))
            }
            "read_line" => match self.read_next_input_line(None) {
                Ok(Some(line)) => Ok(VmControl::Return(Value::String(line))),
                Ok(None) => Ok(VmControl::Fault {
                    error_type: "IoError".to_string(),
                    message: "Достигнут конец входного потока (EOF)".to_string(),
                    span,
                }),
                Err(e) => Ok(VmControl::Fault {
                    error_type: "IoError".to_string(),
                    message: format!("Ошибка чтения ввода: {}", e),
                    span,
                }),
            },
            "read_int" => match self.read_next_input_line(None) {
                Ok(Some(line)) => match line.trim().parse::<i64>() {
                    Ok(n) => Ok(VmControl::Return(Value::ResultVal(Ok(Box::new(
                        Value::Int(n),
                    ))))),
                    Err(_) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                        Value::FaultObj {
                            error_type: "ParseError".to_string(),
                            message: format!("Ожидалось целое число, получено '{}'", line.trim()),
                        },
                    ))))),
                },
                Ok(None) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                    Value::FaultObj {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF)".to_string(),
                    },
                ))))),
                Err(e) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                    Value::FaultObj {
                        error_type: "ParseError".to_string(),
                        message: format!("Ошибка ввода: {}", e),
                    },
                ))))),
            },
            "read_double" => match self.read_next_input_line(None) {
                Ok(Some(line)) => match line.trim().parse::<f64>() {
                    Ok(n) => Ok(VmControl::Return(Value::ResultVal(Ok(Box::new(
                        Value::Double(n),
                    ))))),
                    Err(_) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                        Value::FaultObj {
                            error_type: "ParseError".to_string(),
                            message: format!(
                                "Ожидалось вещественное число, получено '{}'",
                                line.trim()
                            ),
                        },
                    ))))),
                },
                Ok(None) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                    Value::FaultObj {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF)".to_string(),
                    },
                ))))),
                Err(e) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                    Value::FaultObj {
                        error_type: "ParseError".to_string(),
                        message: format!("Ошибка ввода: {}", e),
                    },
                ))))),
            },
            "input" => {
                if args.len() > 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "System->>input([prompt]) ожидает 0 или 1 аргумент",
                        span,
                    ));
                }
                let prompt = args.first().map(|v| v.to_string());
                match self.read_next_input_line(prompt.as_deref()) {
                    Ok(Some(s)) => Ok(VmControl::Return(Value::String(s))),
                    Ok(None) => Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF) при вызове System->>input"
                            .to_string(),
                        span,
                    }),
                    Err(e) => Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: format!("Ошибка чтения ввода: {}", e),
                        span,
                    }),
                }
            }
            "input_int" => {
                if args.len() > 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "System->>input_int([prompt [, retry]]) ожидает от 0 до 2 аргументов",
                        span,
                    ));
                }
                let prompt = args.first().map(|v| v.to_string());
                let retry = if let Some(r) = args.get(1) {
                    r.as_bool(span)?
                } else {
                    true
                };
                self.read_typed_input_int(prompt.as_deref(), retry, span)
            }
            "input_double" => {
                if args.len() > 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "System->>input_double([prompt [, retry]]) ожидает от 0 до 2 аргументов",
                        span,
                    ));
                }
                let prompt = args.first().map(|v| v.to_string());
                let retry = if let Some(r) = args.get(1) {
                    r.as_bool(span)?
                } else {
                    true
                };
                self.read_typed_input_double(prompt.as_deref(), retry, span)
            }
            "input_bool" => {
                if args.len() > 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "System->>input_bool([prompt [, retry]]) ожидает от 0 до 2 аргументов",
                        span,
                    ));
                }
                let prompt = args.first().map(|v| v.to_string());
                let retry = if let Some(r) = args.get(1) {
                    r.as_bool(span)?
                } else {
                    true
                };
                self.read_typed_input_bool(prompt.as_deref(), retry, span)
            }
            "set_color" => {
                self.enable_vt_if_needed();
                let color = args.first().map(|v| v.to_string()).unwrap_or_default();
                let code = match color.as_str() {
                    "red" => "\x1b[31m",
                    "green" => "\x1b[32m",
                    "yellow" => "\x1b[33m",
                    "blue" => "\x1b[34m",
                    "magenta" => "\x1b[35m",
                    "cyan" => "\x1b[36m",
                    "white" => "\x1b[37m",
                    "bold" => "\x1b[1m",
                    _ => "\x1b[0m",
                };
                self.emit_stdout(code);
                Ok(VmControl::Return(Value::Void))
            }
            "reset_color" => {
                self.enable_vt_if_needed();
                self.emit_stdout("\x1b[0m");
                Ok(VmControl::Return(Value::Void))
            }
            "clear" => {
                self.enable_vt_if_needed();
                self.emit_stdout("\x1b[2J\x1b[H");
                Ok(VmControl::Return(Value::Void))
            }
            "args" => {
                let arr: Vec<Value> = self
                    .config
                    .cli_args
                    .iter()
                    .map(|a| Value::String(a.clone()))
                    .collect();
                Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(arr)))))
            }
            "exit" => {
                let code = args
                    .first()
                    .map(|v| v.as_i64(span))
                    .transpose()?
                    .unwrap_or(0) as i32;
                Ok(VmControl::Exit(code))
            }
            "math_sin" => {
                require_arg_count(&args, 1, "System->>math_sin", span)?;
                Ok(VmControl::Return(Value::Double(
                    args[0].as_f64(span)?.sin(),
                )))
            }
            "math_cos" => {
                require_arg_count(&args, 1, "System->>math_cos", span)?;
                Ok(VmControl::Return(Value::Double(
                    args[0].as_f64(span)?.cos(),
                )))
            }
            "math_sqrt" => {
                require_arg_count(&args, 1, "System->>math_sqrt", span)?;
                let v = args[0].as_f64(span)?;
                if v < 0.0 {
                    return Ok(VmControl::Fault {
                        error_type: "MathError".to_string(),
                        message: "Квадратный корень из отрицательного числа".to_string(),
                        span,
                    });
                }
                Ok(VmControl::Return(Value::Double(v.sqrt())))
            }
            "math_abs" => {
                require_arg_count(&args, 1, "System->>math_abs", span)?;
                Ok(VmControl::Return(Value::Double(
                    args[0].as_f64(span)?.abs(),
                )))
            }
            "math_pow" => {
                require_arg_count(&args, 2, "System->>math_pow", span)?;
                Ok(VmControl::Return(Value::Double(
                    args[0].as_f64(span)?.powf(args[1].as_f64(span)?),
                )))
            }
            "math_exp" => {
                require_arg_count(&args, 1, "System->>math_exp", span)?;
                Ok(VmControl::Return(Value::Double(
                    args[0].as_f64(span)?.exp(),
                )))
            }
            "math_ln" => {
                require_arg_count(&args, 1, "System->>math_ln", span)?;
                let v = args[0].as_f64(span)?;
                if v <= 0.0 {
                    return Ok(VmControl::Fault {
                        error_type: "MathError".to_string(),
                        message: "Натуральный логарифм от неположительного числа".to_string(),
                        span,
                    });
                }
                Ok(VmControl::Return(Value::Double(v.ln())))
            }
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'System->>{}'", method),
                span,
            )),
        }
    }

    fn enable_vt_if_needed(&mut self) {
        if self.vt_enabled {
            return;
        }
        self.vt_enabled = true;
        #[cfg(windows)]
        {
            enable_windows_virtual_terminal();
        }
    }

    fn read_next_input_line(&mut self, prompt: Option<&str>) -> io::Result<Option<String>> {
        if let Some(p) = prompt {
            if !p.is_empty() {
                self.emit_stdout(p);
            }
        }
        if let Some(ref lines) = self.config.stdin_lines {
            if self.stdin_cursor >= lines.len() {
                return Ok(None);
            }
            let mut s = lines[self.stdin_cursor].clone();
            self.stdin_cursor += 1;
            while s.ends_with('\n') || s.ends_with('\r') {
                s.pop();
            }
            return Ok(Some(s));
        }
        let mut line = String::new();
        let n = io::stdin().read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        Ok(Some(line))
    }

    fn read_typed_input_int(
        &mut self,
        prompt: Option<&str>,
        retry: bool,
        span: Span,
    ) -> MlgResult<VmControl> {
        let mut cur_prompt = prompt.map(|s| s.to_string());
        loop {
            match self.read_next_input_line(cur_prompt.as_deref()) {
                Ok(Some(line)) => {
                    if let Ok(n) = line.trim().parse::<i64>() {
                        return Ok(VmControl::Return(Value::Int(n)));
                    }
                    if !retry {
                        return Ok(VmControl::Fault {
                            error_type: "ParseError".to_string(),
                            message: format!("Ожидалось целое число, получено '{}'", line.trim()),
                            span,
                        });
                    }
                    self.emit_stdout("Ошибка: введите целое число.\n");
                    cur_prompt = Some("Повторите ввод целого числа: ".to_string());
                }
                Ok(None) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF) при чтении целого числа"
                            .to_string(),
                        span,
                    });
                }
                Err(e) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: format!("Ошибка чтения ввода: {}", e),
                        span,
                    });
                }
            }
        }
    }

    fn read_typed_input_double(
        &mut self,
        prompt: Option<&str>,
        retry: bool,
        span: Span,
    ) -> MlgResult<VmControl> {
        let mut cur_prompt = prompt.map(|s| s.to_string());
        loop {
            match self.read_next_input_line(cur_prompt.as_deref()) {
                Ok(Some(line)) => {
                    let norm = line.trim().replace(',', ".");
                    if let Ok(x) = norm.parse::<f64>() {
                        if x.is_finite() {
                            return Ok(VmControl::Return(Value::Double(x)));
                        }
                    }
                    if !retry {
                        return Ok(VmControl::Fault {
                            error_type: "ParseError".to_string(),
                            message: format!(
                                "Ожидалось вещественное число, получено '{}'",
                                line.trim()
                            ),
                            span,
                        });
                    }
                    self.emit_stdout("Ошибка: введите число.\n");
                    cur_prompt = Some("Повторите ввод числа: ".to_string());
                }
                Ok(None) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF) при чтении числа"
                            .to_string(),
                        span,
                    });
                }
                Err(e) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: format!("Ошибка чтения ввода: {}", e),
                        span,
                    });
                }
            }
        }
    }

    fn read_typed_input_bool(
        &mut self,
        prompt: Option<&str>,
        retry: bool,
        span: Span,
    ) -> MlgResult<VmControl> {
        let mut cur_prompt = prompt.map(|s| s.to_string());
        loop {
            match self.read_next_input_line(cur_prompt.as_deref()) {
                Ok(Some(line)) => {
                    let lowered = line.trim().to_lowercase();
                    match lowered.as_str() {
                        "true" | "1" | "да" | "д" | "yes" | "y" => {
                            return Ok(VmControl::Return(Value::Bool(true)));
                        }
                        "false" | "0" | "нет" | "н" | "no" | "n" => {
                            return Ok(VmControl::Return(Value::Bool(false)));
                        }
                        _ => {
                            if !retry {
                                return Ok(VmControl::Fault {
                                    error_type: "ParseError".to_string(),
                                    message: format!(
                                        "Ожидалось да/нет или true/false, получено '{}'",
                                        line.trim()
                                    ),
                                    span,
                                });
                            }
                            self.emit_stdout("Ошибка: введите 'да'/'нет' или 'true'/'false'.\n");
                            cur_prompt = Some("Повторите ввод: ".to_string());
                        }
                    }
                }
                Ok(None) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: "Достигнут конец входного потока (EOF) при чтении bool"
                            .to_string(),
                        span,
                    });
                }
                Err(e) => {
                    return Ok(VmControl::Fault {
                        error_type: "IoError".to_string(),
                        message: format!("Ошибка чтения ввода: {}", e),
                        span,
                    });
                }
            }
        }
    }

    fn call_os_start(&mut self, args: Vec<Value>, span: Span) -> MlgResult<VmControl> {
        verify_os_access(
            self.current_clearance,
            self.config.force_non_admin,
            self.config.allow_os_without_admin,
            span,
        )?;
        if args.is_empty() || args.len() > 2 {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                "OS->>start(script_path [, args]) ожидает 1 или 2 аргумента",
                span,
            ));
        }
        let script_path = args[0].as_string(span)?;
        let cli_args = if let Some(Value::Array(arr)) = args.get(1) {
            arr.borrow().iter().map(|v| v.to_string()).collect()
        } else {
            Vec::new()
        };

        self.os_state
            .log_action("start", &format!("{} {:?}", script_path, cli_args));

        let path_obj = Path::new(&script_path);
        let source = match fs::read_to_string(path_obj) {
            Ok(s) => s,
            Err(e) => {
                return Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                    Value::FaultObj {
                        error_type: "SystemError".to_string(),
                        message: format!("Не удалось открыть скрипт '{}': {}", script_path, e),
                    },
                )))));
            }
        };

        let tokens = lexer::tokenize(&source)?;
        let mut parser = Parser::new(tokens);
        let program = parser.parse_program()?;
        let report = typecheck::check_program(&program);
        if let Some(first_err) = report
            .diagnostics
            .iter()
            .find(|d| d.severity == malgorath_stdlib::error::Severity::Error)
        {
            return Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                Value::FaultObj {
                    error_type: "SystemError".to_string(),
                    message: first_err.message.clone(),
                },
            )))));
        }

        let child_mod = compile_to_bytecode(&program, report.total_cost);
        let child_cfg = VmConfig {
            cli_args,
            target_arch: self.config.target_arch,
            capture_output: self.config.capture_output,
            force_non_admin: self.config.force_non_admin,
            allow_os_without_admin: self.config.allow_os_without_admin,
            skip_sleep_for_test: self.config.skip_sleep_for_test,
            ..VmConfig::default()
        };

        match execute_bytecode_inner(&child_mod, child_cfg, None) {
            Ok(res) => {
                if self.config.capture_output {
                    self.captured_stdout.push_str(&res.stdout);
                }
                for w in res.warnings {
                    self.emit_warning(w);
                }
                Ok(VmControl::Return(Value::ResultVal(Ok(Box::new(
                    Value::Int(res.exit_code as i64),
                )))))
            }
            Err(d) => Ok(VmControl::Return(Value::ResultVal(Err(Box::new(
                Value::FaultObj {
                    error_type: d.kind.to_string(),
                    message: d.message,
                },
            ))))),
        }
    }
}

#[cfg(windows)]
fn enable_windows_utf8_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCP(w_code_page_id: u32) -> i32;
        fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
    }
    unsafe {
        let _ = SetConsoleCP(65001);
        let _ = SetConsoleOutputCP(65001);
    }
}

#[cfg(windows)]
fn enable_windows_virtual_terminal() {
    type Handle = *mut core::ffi::c_void;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> Handle;
        fn GetConsoleMode(h_console_handle: Handle, lp_mode: *mut u32) -> i32;
        fn SetConsoleMode(h_console_handle: Handle, dw_mode: u32) -> i32;
    }
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if !h.is_null() {
            let mut mode: u32 = 0;
            if GetConsoleMode(h, &mut mode) != 0 {
                let _ = SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}

fn wrap_std_res(res: MlgResult<Value>) -> MlgResult<VmControl> {
    match res {
        Ok(v) => Ok(VmControl::Return(v)),
        Err(diag) => Ok(VmControl::Fault {
            error_type: diag.kind.to_string(),
            message: diag.message,
            span: diag.span,
        }),
    }
}

fn require_arg_count(args: &[Value], expected: usize, fn_name: &str, span: Span) -> MlgResult<()> {
    if args.len() != expected {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "{} ожидает {} аргумент(ов), передано {}",
                fn_name,
                expected,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

fn map_error_kind(err_type: &str) -> ErrorKind {
    match err_type {
        "MathError" => ErrorKind::MathError,
        "SystemError" => ErrorKind::SystemError,
        "ClearanceError" => ErrorKind::ClearanceError,
        "VisibilityError" => ErrorKind::VisibilityError,
        "StackDepthFault" => ErrorKind::StackDepthFault,
        "InvariantViolationError" => ErrorKind::InvariantViolationError,
        "BudgetExceededError" => ErrorKind::BudgetExceededError,
        "IoError" => ErrorKind::IoError,
        "OverflowError" => ErrorKind::OverflowError,
        "ArchitectureError" => ErrorKind::ArchitectureError,
        "ConflictingArchitectureError" => ErrorKind::ConflictingArchitectureError,
        "UnwrapError" => ErrorKind::UnwrapError,
        "AccessDenied" => ErrorKind::AccessDenied,
        "MutabilityError" => ErrorKind::MutabilityError,
        _ => ErrorKind::RuntimeError,
    }
}

fn call_bytes_static(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "new" => {
            let cap = args
                .first()
                .map(|v| v.as_i64(span))
                .transpose()?
                .unwrap_or(0)
                .max(0) as usize;
            Ok(Value::Bytes(Rc::new(RefCell::new(Vec::with_capacity(cap)))))
        }
        "from_string" => {
            require_arg_count(&args, 1, "Bytes->>from_string", span)?;
            let s = args[0].as_string(span)?;
            Ok(Value::Bytes(Rc::new(RefCell::new(s.into_bytes()))))
        }
        "from_array" => {
            require_arg_count(&args, 1, "Bytes->>from_array", span)?;
            let vec = args[0].as_bytes_vec(span)?;
            Ok(Value::Bytes(Rc::new(RefCell::new(vec))))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Bytes->>{}'", method),
            span,
        )),
    }
}

fn call_map_static(method: &str, _args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "new" => Ok(Value::Map(Rc::new(RefCell::new(BTreeMap::new())))),
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Map->>{}'", method),
            span,
        )),
    }
}

fn is_int_value(v: &Value) -> bool {
    matches!(
        v,
        Value::Int(_)
            | Value::I8(_)
            | Value::I16(_)
            | Value::I32(_)
            | Value::I64(_)
            | Value::U8(_)
            | Value::U16(_)
            | Value::U32(_)
            | Value::U64(_)
            | Value::Byte(_)
    )
}

fn default_value_for_type(ty: &str) -> Value {
    match ty {
        "int" => Value::Int(0),
        "i8" => Value::I8(0),
        "i16" => Value::I16(0),
        "i32" => Value::I32(0),
        "i64" => Value::I64(0),
        "u8" => Value::U8(0),
        "u16" => Value::U16(0),
        "u32" => Value::U32(0),
        "u64" => Value::U64(0),
        "float" => Value::Float(0.0),
        "double" => Value::Double(0.0),
        "bool" => Value::Bool(false),
        "char" => Value::Char('\0'),
        "string" => Value::String(String::new()),
        "vector2" => Value::Vector2(0.0, 0.0),
        "vector3" => Value::Vector3(0.0, 0.0, 0.0),
        "complex" => Value::Complex(0.0, 0.0),
        "ptr" => Value::Ptr(0),
        "byte" => Value::Byte(0),
        "bytes" => Value::Bytes(Rc::new(RefCell::new(Vec::new()))),
        t if t.starts_with("array<") => Value::Array(Rc::new(RefCell::new(Vec::new()))),
        t if t.starts_with("map<") => Value::Map(Rc::new(RefCell::new(BTreeMap::new()))),
        t if t.starts_with("option<") => Value::OptionVal(None),
        _ => Value::Void,
    }
}

fn coerce_to_type(val: Value, target: &str, span: Span) -> MlgResult<Value> {
    if !is_int_value(&val) {
        return Ok(val);
    }
    match target {
        "i8" => {
            let n = val.as_i64(span)?;
            i8::try_from(n).map(Value::I8).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы i8 (-128..127)", n),
                    span,
                )
            })
        }
        "i16" => {
            let n = val.as_i64(span)?;
            i16::try_from(n).map(Value::I16).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы i16", n),
                    span,
                )
            })
        }
        "i32" => {
            let n = val.as_i64(span)?;
            i32::try_from(n).map(Value::I32).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы i32", n),
                    span,
                )
            })
        }
        "i64" => Ok(Value::I64(val.as_i64(span)?)),
        "int" => Ok(Value::Int(val.as_i64(span)?)),
        "u8" => {
            let n = val.as_i64(span)?;
            u8::try_from(n).map(Value::U8).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы u8 (0..255)", n),
                    span,
                )
            })
        }
        "byte" => {
            let n = val.as_i64(span)?;
            u8::try_from(n).map(Value::Byte).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы byte (0..255)", n),
                    span,
                )
            })
        }
        "u16" => {
            let n = val.as_i64(span)?;
            u16::try_from(n).map(Value::U16).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы u16", n),
                    span,
                )
            })
        }
        "u32" => {
            let n = val.as_i64(span)?;
            u32::try_from(n).map(Value::U32).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение {} выходит за границы u32", n),
                    span,
                )
            })
        }
        "u64" => Ok(Value::U64(val.as_u64(span)?)),
        _ => Ok(val),
    }
}

fn eval_int_method(val: Value, method: &str, args: &[Value], span: Span) -> MlgResult<VmControl> {
    let rhs = args
        .first()
        .ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::TypeError,
                format!("Метод '{}' ожидает 1 числовой аргумент", method),
                span,
            )
        })?
        .as_i64(span)?;

    let out = match val {
        Value::U8(a) => match method {
            "wrapping_add" => Value::U8(a.wrapping_add(rhs as u8)),
            "wrapping_sub" => Value::U8(a.wrapping_sub(rhs as u8)),
            "wrapping_mul" => Value::U8(a.wrapping_mul(rhs as u8)),
            "checked_add" => Value::OptionVal(
                u8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_add(b))
                    .map(|v| Box::new(Value::U8(v))),
            ),
            "checked_sub" => Value::OptionVal(
                u8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_sub(b))
                    .map(|v| Box::new(Value::U8(v))),
            ),
            "checked_mul" => Value::OptionVal(
                u8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_mul(b))
                    .map(|v| Box::new(Value::U8(v))),
            ),
            _ => {
                return Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод числа '{}'", method),
                    span,
                });
            }
        },
        Value::I8(a) => match method {
            "wrapping_add" => Value::I8(a.wrapping_add(rhs as i8)),
            "wrapping_sub" => Value::I8(a.wrapping_sub(rhs as i8)),
            "wrapping_mul" => Value::I8(a.wrapping_mul(rhs as i8)),
            "checked_add" => Value::OptionVal(
                i8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_add(b))
                    .map(|v| Box::new(Value::I8(v))),
            ),
            "checked_sub" => Value::OptionVal(
                i8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_sub(b))
                    .map(|v| Box::new(Value::I8(v))),
            ),
            "checked_mul" => Value::OptionVal(
                i8::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_mul(b))
                    .map(|v| Box::new(Value::I8(v))),
            ),
            _ => {
                return Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод числа '{}'", method),
                    span,
                });
            }
        },
        Value::I32(a) => match method {
            "wrapping_add" => Value::I32(a.wrapping_add(rhs as i32)),
            "wrapping_sub" => Value::I32(a.wrapping_sub(rhs as i32)),
            "wrapping_mul" => Value::I32(a.wrapping_mul(rhs as i32)),
            "checked_add" => Value::OptionVal(
                i32::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_add(b))
                    .map(|v| Box::new(Value::I32(v))),
            ),
            "checked_sub" => Value::OptionVal(
                i32::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_sub(b))
                    .map(|v| Box::new(Value::I32(v))),
            ),
            "checked_mul" => Value::OptionVal(
                i32::try_from(rhs)
                    .ok()
                    .and_then(|b| a.checked_mul(b))
                    .map(|v| Box::new(Value::I32(v))),
            ),
            _ => {
                return Ok(VmControl::Fault {
                    error_type: "RuntimeError".to_string(),
                    message: format!("Неизвестный метод числа '{}'", method),
                    span,
                });
            }
        },
        other => {
            let a = other.as_i64(span)?;
            match method {
                "wrapping_add" => Value::Int(a.wrapping_add(rhs)),
                "wrapping_sub" => Value::Int(a.wrapping_sub(rhs)),
                "wrapping_mul" => Value::Int(a.wrapping_mul(rhs)),
                "checked_add" => {
                    Value::OptionVal(a.checked_add(rhs).map(|v| Box::new(Value::Int(v))))
                }
                "checked_sub" => {
                    Value::OptionVal(a.checked_sub(rhs).map(|v| Box::new(Value::Int(v))))
                }
                "checked_mul" => {
                    Value::OptionVal(a.checked_mul(rhs).map(|v| Box::new(Value::Int(v))))
                }
                _ => {
                    return Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Неизвестный метод числа '{}'", method),
                        span,
                    });
                }
            }
        }
    };
    Ok(VmControl::Return(out))
}

fn eval_builtin_ctor(name: &str, args: &[Value], span: Span) -> MlgResult<Option<Value>> {
    match name {
        "Some" => {
            require_arg_count(args, 1, "Some", span)?;
            Ok(Some(Value::OptionVal(Some(Box::new(args[0].clone())))))
        }
        "None" => Ok(Some(Value::OptionVal(None))),
        "Ok" => {
            let v = args.first().cloned().unwrap_or(Value::Void);
            Ok(Some(Value::ResultVal(Ok(Box::new(v)))))
        }
        "Err" => {
            let v = args
                .first()
                .cloned()
                .unwrap_or_else(|| Value::String("Ошибка".to_string()));
            let wrapped = match v {
                Value::String(msg) => Value::FaultObj {
                    error_type: "Error".to_string(),
                    message: msg,
                },
                other => other,
            };
            Ok(Some(Value::ResultVal(Err(Box::new(wrapped)))))
        }
        "vector2" => {
            require_arg_count(args, 2, "vector2", span)?;
            Ok(Some(Value::Vector2(
                args[0].as_f64(span)?,
                args[1].as_f64(span)?,
            )))
        }
        "vector3" => {
            require_arg_count(args, 3, "vector3", span)?;
            Ok(Some(Value::Vector3(
                args[0].as_f64(span)?,
                args[1].as_f64(span)?,
                args[2].as_f64(span)?,
            )))
        }
        "matrix" => {
            require_arg_count(args, 1, "matrix", span)?;
            let outer = match &args[0] {
                Value::Array(arr) => arr.borrow().clone(),
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "matrix([[...]]) ожидает двумерный массив",
                        span,
                    ));
                }
            };
            if outer.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Матрица не может быть пустой",
                    span,
                ));
            }
            let rows = outer.len();
            let mut cols = 0usize;
            let mut data = Vec::new();
            for (r_idx, row_val) in outer.iter().enumerate() {
                let row = row_val.as_f64_vec(span)?;
                if r_idx == 0 {
                    cols = row.len();
                } else if row.len() != cols {
                    return Err(Diagnostic::error(
                        ErrorKind::MathError,
                        "Все строки матрицы должны иметь одинаковую длину",
                        span,
                    ));
                }
                data.extend(row);
            }
            Ok(Some(Value::Matrix { rows, cols, data }))
        }
        "complex" => {
            require_arg_count(args, 2, "complex", span)?;
            Ok(Some(Value::Complex(
                args[0].as_f64(span)?,
                args[1].as_f64(span)?,
            )))
        }
        "ptr" => {
            require_arg_count(args, 1, "ptr", span)?;
            Ok(Some(Value::Ptr(args[0].as_i64(span)? as usize)))
        }
        "byte" => {
            require_arg_count(args, 1, "byte", span)?;
            Ok(Some(Value::Byte((args[0].as_i64(span)? & 0xFF) as u8)))
        }
        "len" => {
            require_arg_count(args, 1, "len", span)?;
            match &args[0] {
                Value::Array(a) => Ok(Some(Value::Int(a.borrow().len() as i64))),
                Value::Bytes(b) => Ok(Some(Value::Int(b.borrow().len() as i64))),
                Value::Map(m) => Ok(Some(Value::Int(m.borrow().len() as i64))),
                Value::String(s) => Ok(Some(Value::Int(s.chars().count() as i64))),
                _ => Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "len() применим к array, bytes, map или string",
                    span,
                )),
            }
        }
        _ => Ok(None),
    }
}

fn eval_cast(v: Value, target: &str, span: Span) -> MlgResult<Value> {
    match target {
        "int" | "i64" => {
            let res = match v {
                Value::Int(x) | Value::I64(x) => x,
                Value::I8(x) => x as i64,
                Value::I16(x) => x as i64,
                Value::I32(x) => x as i64,
                Value::U8(x) | Value::Byte(x) => x as i64,
                Value::U16(x) => x as i64,
                Value::U32(x) => x as i64,
                Value::U64(x) => i64::try_from(x).map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::OverflowError,
                        "Переполнение при cast в int/i64",
                        span,
                    )
                })?,
                Value::Float(x) => x as i64,
                Value::Double(x) => x as i64,
                Value::Ptr(x) => x as i64,
                Value::Char(c) => c as i64,
                Value::Bool(b) => {
                    if b {
                        1
                    } else {
                        0
                    }
                }
                Value::String(s) => s.trim().parse::<i64>().map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Невозможно привести строку '{}' к '{}'", s, target),
                        span,
                    )
                })?,
                other => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Невозможно привести '{}' к '{}'", other, target),
                        span,
                    ));
                }
            };
            Ok(if target == "i64" {
                Value::I64(res)
            } else {
                Value::Int(res)
            })
        }
        "i8" => coerce_to_type(Value::Int(v.as_i64(span)?), "i8", span),
        "i16" => coerce_to_type(Value::Int(v.as_i64(span)?), "i16", span),
        "i32" => coerce_to_type(Value::Int(v.as_i64(span)?), "i32", span),
        "u8" => coerce_to_type(Value::Int(v.as_i64(span)?), "u8", span),
        "u16" => coerce_to_type(Value::Int(v.as_i64(span)?), "u16", span),
        "u32" => coerce_to_type(Value::Int(v.as_i64(span)?), "u32", span),
        "u64" => match v {
            Value::Double(d) if d >= 0.0 => Ok(Value::U64(d as u64)),
            Value::Float(f) if f >= 0.0 => Ok(Value::U64(f as u64)),
            other => Ok(Value::U64(other.as_u64(span)?)),
        },
        "float" => Ok(Value::Float(v.as_f64(span)? as f32)),
        "double" => Ok(Value::Double(v.as_f64(span)?)),
        "byte" => Ok(Value::Byte((v.as_i64(span)? & 0xFF) as u8)),
        "ptr" => Ok(Value::Ptr(v.as_i64(span)? as usize)),
        "char" => match v {
            Value::Char(c) => Ok(Value::Char(c)),
            Value::Byte(b) | Value::U8(b) => Ok(Value::Char(b as char)),
            other => {
                let code = u32::try_from(other.as_i64(span)?).map_err(|_| {
                    Diagnostic::error(ErrorKind::TypeError, "Недопустимый код символа", span)
                })?;
                let ch = char::from_u32(code).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::TypeError, "Некорректный код Unicode", span)
                })?;
                Ok(Value::Char(ch))
            }
        },
        "bool" => match v {
            Value::Bool(b) => Ok(Value::Bool(b)),
            other if is_int_value(&other) => Ok(Value::Bool(other.as_i64(span)? != 0)),
            _ => Ok(Value::Bool(false)),
        },
        "string" => Ok(Value::String(v.to_string())),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Неподдерживаемый целевой тип приведения '{}'", other),
            span,
        )),
    }
}

fn eval_binary(
    lv: Value,
    op: BinOp,
    rv: Value,
    span: Span,
) -> MlgResult<Result<Value, (String, String, Span)>> {
    if op == BinOp::Add && (matches!(lv, Value::String(_)) || matches!(rv, Value::String(_))) {
        return Ok(Ok(Value::String(format!("{}{}", lv, rv))));
    }

    if (matches!(lv, Value::Complex(_, _)) || matches!(rv, Value::Complex(_, _)))
        && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div)
    {
        let (ar, ai) = lv.as_complex(span)?;
        let (br, bi) = rv.as_complex(span)?;
        let res = match op {
            BinOp::Add => Value::Complex(ar + br, ai + bi),
            BinOp::Sub => Value::Complex(ar - br, ai - bi),
            BinOp::Mul => Value::Complex(ar * br - ai * bi, ar * bi + ai * br),
            BinOp::Div => {
                let denom = br * br + bi * bi;
                if denom < 1e-15 {
                    return Ok(Err((
                        "MathError".to_string(),
                        "Деление комплексного числа на ноль".to_string(),
                        span,
                    )));
                }
                Value::Complex((ar * br + ai * bi) / denom, (ai * br - ar * bi) / denom)
            }
            _ => unreachable!(),
        };
        return Ok(Ok(res));
    }

    if let (Value::Matrix { .. }, Value::Matrix { .. }) = (&lv, &rv) {
        let a = lv.as_dmatrix(span)?;
        let b = rv.as_dmatrix(span)?;
        return match op {
            BinOp::Add => Ok(Ok(Value::from_dmatrix(&(a + b)))),
            BinOp::Sub => Ok(Ok(Value::from_dmatrix(&(a - b)))),
            BinOp::Mul => Ok(Ok(Value::from_dmatrix(&(a * b)))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Неподдерживаемая операция над матрицами",
                span,
            )),
        };
    }

    if let (Value::Vector2(x1, y1), Value::Vector2(x2, y2)) = (&lv, &rv) {
        return match op {
            BinOp::Add => Ok(Ok(Value::Vector2(x1 + x2, y1 + y2))),
            BinOp::Sub => Ok(Ok(Value::Vector2(x1 - x2, y1 - y2))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Неподдерживаемая операция над vector2",
                span,
            )),
        };
    }
    if let (Value::Vector3(x1, y1, z1), Value::Vector3(x2, y2, z2)) = (&lv, &rv) {
        return match op {
            BinOp::Add => Ok(Ok(Value::Vector3(x1 + x2, y1 + y2, z1 + z2))),
            BinOp::Sub => Ok(Ok(Value::Vector3(x1 - x2, y1 - y2, z1 - z2))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Неподдерживаемая операция над vector3",
                span,
            )),
        };
    }

    if let (Value::Bool(a), Value::Bool(b)) = (&lv, &rv) {
        return match op {
            BinOp::Eq => Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => Ok(Ok(Value::Bool(a != b))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Недопустимый оператор для bool",
                span,
            )),
        };
    }
    if let (Value::Char(a), Value::Char(b)) = (&lv, &rv) {
        return match op {
            BinOp::Eq => Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => Ok(Ok(Value::Bool(a != b))),
            BinOp::Lt => Ok(Ok(Value::Bool(a < b))),
            BinOp::Le => Ok(Ok(Value::Bool(a <= b))),
            BinOp::Gt => Ok(Ok(Value::Bool(a > b))),
            BinOp::Ge => Ok(Ok(Value::Bool(a >= b))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Недопустимый оператор для char",
                span,
            )),
        };
    }
    if let (Value::String(a), Value::String(b)) = (&lv, &rv) {
        return match op {
            BinOp::Eq => Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => Ok(Ok(Value::Bool(a != b))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Недопустимый оператор для string",
                span,
            )),
        };
    }

    if is_int_value(&lv) && is_int_value(&rv) {
        if let (Value::U64(a), Value::U64(b)) = (&lv, &rv) {
            return eval_u64_binary(*a, op, *b, span);
        }
        let a = lv.as_i64(span)?;
        let b = rv.as_i64(span)?;
        let raw = match op {
            BinOp::Add => a.checked_add(b).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    "Переполнение при сложении целых",
                    span,
                )
            })?,
            BinOp::Sub => a.checked_sub(b).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    "Переполнение при вычитании целых",
                    span,
                )
            })?,
            BinOp::Mul => a.checked_mul(b).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    "Переполнение при умножении целых",
                    span,
                )
            })?,
            BinOp::Div => {
                if b == 0 {
                    return Ok(Err((
                        "MathError".to_string(),
                        "Деление на ноль".to_string(),
                        span,
                    )));
                }
                a.checked_div(b).ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::OverflowError,
                        "Переполнение при делении целых",
                        span,
                    )
                })?
            }
            BinOp::Mod => {
                if b == 0 {
                    return Ok(Err((
                        "MathError".to_string(),
                        "Остаток от деления на ноль".to_string(),
                        span,
                    )));
                }
                a % b
            }
            BinOp::BitAnd => a & b,
            BinOp::BitOr => a | b,
            BinOp::BitXor => a ^ b,
            BinOp::Shl => a.wrapping_shl(b as u32),
            BinOp::Shr => a.wrapping_shr(b as u32),
            BinOp::Eq => return Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => return Ok(Ok(Value::Bool(a != b))),
            BinOp::Lt => return Ok(Ok(Value::Bool(a < b))),
            BinOp::Le => return Ok(Ok(Value::Bool(a <= b))),
            BinOp::Gt => return Ok(Ok(Value::Bool(a > b))),
            BinOp::Ge => return Ok(Ok(Value::Bool(a >= b))),
            BinOp::And | BinOp::Or => return Ok(Ok(Value::Bool(a != 0 && b != 0))),
        };
        let typed = preserve_int_variant(&lv, &rv, raw, span)?;
        return Ok(Ok(typed));
    }

    let a = lv.as_f64(span)?;
    let b = rv.as_f64(span)?;
    match op {
        BinOp::Add => Ok(Ok(Value::Double(a + b))),
        BinOp::Sub => Ok(Ok(Value::Double(a - b))),
        BinOp::Mul => Ok(Ok(Value::Double(a * b))),
        BinOp::Div => {
            if b.abs() < 1e-15 {
                Ok(Err((
                    "MathError".to_string(),
                    "Деление вещественного числа на ноль".to_string(),
                    span,
                )))
            } else {
                Ok(Ok(Value::Double(a / b)))
            }
        }
        BinOp::Mod => Ok(Ok(Value::Double(a % b))),
        BinOp::Eq => Ok(Ok(Value::Bool((a - b).abs() < 1e-12))),
        BinOp::Ne => Ok(Ok(Value::Bool((a - b).abs() >= 1e-12))),
        BinOp::Lt => Ok(Ok(Value::Bool(a < b))),
        BinOp::Le => Ok(Ok(Value::Bool(a <= b))),
        BinOp::Gt => Ok(Ok(Value::Bool(a > b))),
        BinOp::Ge => Ok(Ok(Value::Bool(a >= b))),
        _ => Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Побитовый оператор применим только к целым числам",
            span,
        )),
    }
}

fn eval_u64_binary(
    a: u64,
    op: BinOp,
    b: u64,
    span: Span,
) -> MlgResult<Result<Value, (String, String, Span)>> {
    let val = match op {
        BinOp::Add => Value::U64(a.checked_add(b).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::OverflowError,
                "Переполнение u64 при сложении",
                span,
            )
        })?),
        BinOp::Sub => Value::U64(a.checked_sub(b).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::OverflowError,
                "Переполнение u64 при вычитании",
                span,
            )
        })?),
        BinOp::Mul => Value::U64(a.checked_mul(b).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::OverflowError,
                "Переполнение u64 при умножении",
                span,
            )
        })?),
        BinOp::Div => {
            if b == 0 {
                return Ok(Err((
                    "MathError".to_string(),
                    "Деление u64 на ноль".to_string(),
                    span,
                )));
            }
            Value::U64(a / b)
        }
        BinOp::Mod => {
            if b == 0 {
                return Ok(Err((
                    "MathError".to_string(),
                    "Остаток u64 от деления на ноль".to_string(),
                    span,
                )));
            }
            Value::U64(a % b)
        }
        BinOp::BitAnd => Value::U64(a & b),
        BinOp::BitOr => Value::U64(a | b),
        BinOp::BitXor => Value::U64(a ^ b),
        BinOp::Shl => Value::U64(a.wrapping_shl(b as u32)),
        BinOp::Shr => Value::U64(a.wrapping_shr(b as u32)),
        BinOp::Eq => Value::Bool(a == b),
        BinOp::Ne => Value::Bool(a != b),
        BinOp::Lt => Value::Bool(a < b),
        BinOp::Le => Value::Bool(a <= b),
        BinOp::Gt => Value::Bool(a > b),
        BinOp::Ge => Value::Bool(a >= b),
        _ => Value::Bool(false),
    };
    Ok(Ok(val))
}

fn preserve_int_variant(lv: &Value, rv: &Value, raw: i64, span: Span) -> MlgResult<Value> {
    let tag = match (lv, rv) {
        (Value::I8(_), _) | (_, Value::I8(_)) => "i8",
        (Value::U8(_), _) | (_, Value::U8(_)) => "u8",
        (Value::Byte(_), _) | (_, Value::Byte(_)) => "byte",
        (Value::I16(_), _) | (_, Value::I16(_)) => "i16",
        (Value::U16(_), _) | (_, Value::U16(_)) => "u16",
        (Value::I32(_), _) | (_, Value::I32(_)) => "i32",
        (Value::U32(_), _) | (_, Value::U32(_)) => "u32",
        (Value::I64(_), _) | (_, Value::I64(_)) => "i64",
        (Value::U64(_), _) | (_, Value::U64(_)) => "u64",
        _ => "int",
    };
    coerce_to_type(Value::Int(raw), tag, span)
}

/// Удобный вспомогательный буфер вывода для тестов отладчика.
#[derive(Clone, Default)]
pub struct SharedDebugBuffer(pub Arc<Mutex<String>>);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::compile_to_bytecode;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    #[test]
    fn test_vm_unit_input_and_dot_method() {
        let src = r#"
#[lang(3.0)]
forge::entry["vm_unit"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]

rune Box(in v: int) {
    open<mut> val: int := v ~cost(1) ~mem(stack);
    open seal[purity: pure, depth: 4] add(in d: int): int <{
        val := val + d;
        seal_return val;
    }> ::end[add];
} ::end[Box];

open<imm> n: int := System->>input_int("n: ", false) ~cost(1) ~mem(stack);
open<mut> b: Box := Box(n) ~cost(1) ~mem(heap);
System->>echo(b.add(5));
"#;
        let toks = tokenize(src).unwrap();
        let prog = Parser::new(toks).parse_program().unwrap();
        let module = compile_to_bytecode(&prog, 10);
        let cfg = VmConfig {
            capture_output: true,
            stdin_lines: Some(vec!["37".to_string()]),
            ..VmConfig::default()
        };
        let res = execute_bytecode_with_config(&module, cfg).unwrap();
        assert_eq!(res.exit_code, 0);
        assert!(res.stdout.contains("42"));
    }
}
