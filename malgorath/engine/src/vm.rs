use crate::ast::{BinOp, Mutability, ParamMode, PurityLevel, UnaryOp, Visibility};
use crate::bytecode::{
    compile_to_bytecode, BytecodeModule, CompiledConst, CompiledEnum, CompiledFunction,
    CompiledParam, CompiledRune, CompiledStruct, ConstVal, FaultHandlerMeta, Instruction, OpCode,
};
use crate::collections::CollectionRegistry;
use crate::ffi::FfiRegistry;
use crate::lexer;
use crate::parser::{is_valid_format_spec, Parser};
use crate::typecheck;
use crate::unsafe_mem::MemRegistry;
use malgorath_archive::call_archive;
use malgorath_args::{call_args, ArgsRegistry};
use malgorath_arrow::{call_arrow, ArrowRegistry};
use malgorath_audio::{call_audio, AudioRegistry};
use malgorath_bignum::call_bignum;
use malgorath_console::call_console;
use malgorath_crypto::call_crypto;
use malgorath_db::{call_db, DbRegistry};
use malgorath_diff::{call_diff, call_patch};
use malgorath_disasm::call_disasm;
use malgorath_files::{call_file, call_path, FileRegistry};
use malgorath_format::call_format;
use malgorath_gui::{call_gui, GuiRegistry};
use malgorath_image::{call_image, ImageRegistry};
use malgorath_log::{call_log, LogRegistry};
use malgorath_os::control::{call_control, ControlState};
use malgorath_os::{call_os, verify_os_access, OsState};
use malgorath_process::call_process;
use malgorath_stdlib::compress_mod::call_compress;
use malgorath_stdlib::data_mod::call_data;
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::hash_mod::call_hash;
use malgorath_stdlib::net_mod::{call_net, NetRegistry};
use malgorath_stdlib::random_mod::{call_random, RandomRegistry};
use malgorath_stdlib::thread_mod::{call_thread_basic, ThreadRegistry, ThreadSharedState};
use malgorath_stdlib::value::{RuneObject, SendValue, StructObject, Value};
use malgorath_stdlib::{algebra, calculus, complex_math, geometry, system_core};
use malgorath_test::{call_test, TestRegistry};
use malgorath_text::{call_regex, call_text, RegexRegistry};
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

const BUILTIN_MODULE_NAMES: &[&str] = &[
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
    "Control",
    "Bytes",
    "Map",
    "Mem",
    "Ffi",
    "Set",
    "Stack",
    "Queue",
    "Deque",
    "Heap",
    "SortedMap",
    "LinkedList",
    "Bitset",
    "Collections",
    "Format",
    "Disasm",
    "Diff",
    "Patch",
    "Text",
    "Regex",
    "Console",
    "Process",
    "Crypto",
    "Db",
    "BigNum",
    "Log",
    "Image",
    "Gui",
    "Hash",
    "Compress",
    "Data",
    "Random",
    "Net",
    "Thread",
    "Args",
    "Audio",
    "Archive",
    "Test",
    "Arrow",
    "Iter",
    "Env",
];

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
enum IterState {
    Range {
        cur: i64,
        end: i64,
        inclusive: bool,
        step: i64,
    },
    List {
        items: Vec<Value>,
        idx: usize,
    },
}

struct IterStore {
    next_id: u64,
    iters: HashMap<u64, IterState>,
}

impl IterStore {
    fn new() -> Self {
        Self {
            next_id: 1,
            iters: HashMap::new(),
        }
    }

    fn alloc_range(&mut self, start: i64, end: i64, inclusive: bool, step: i64) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.iters.insert(
            id,
            IterState::Range {
                cur: start,
                end,
                inclusive,
                step: if step == 0 { 1 } else { step },
            },
        );
        id
    }

    fn alloc_list(&mut self, items: Vec<Value>) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.iters.insert(id, IterState::List { items, idx: 0 });
        id
    }

    fn next(&mut self, id: u64) -> Option<Value> {
        let st = self.iters.get_mut(&id)?;
        match st {
            IterState::Range {
                cur,
                end,
                inclusive,
                step,
            } => {
                let valid = if *step > 0 {
                    if *inclusive {
                        *cur <= *end
                    } else {
                        *cur < *end
                    }
                } else if *inclusive {
                    *cur >= *end
                } else {
                    *cur > *end
                };
                if !valid {
                    return None;
                }
                let out = *cur;
                *cur = cur.saturating_add(*step);
                Some(Value::Int(out))
            }
            IterState::List { items, idx } => {
                if *idx >= items.len() {
                    None
                } else {
                    let v = items[*idx].clone();
                    *idx += 1;
                    Some(v)
                }
            }
        }
    }

    fn to_vec(&self, id: u64) -> Option<Vec<Value>> {
        let st = self.iters.get(&id)?;
        match st {
            IterState::Range {
                cur,
                end,
                inclusive,
                step,
            } => {
                let mut out = Vec::new();
                let mut c = *cur;
                let s = if *step == 0 { 1 } else { *step };
                let max_cap = 1_000_000usize;
                while out.len() < max_cap {
                    let valid = if s > 0 {
                        if *inclusive {
                            c <= *end
                        } else {
                            c < *end
                        }
                    } else if *inclusive {
                        c >= *end
                    } else {
                        c > *end
                    };
                    if !valid {
                        break;
                    }
                    out.push(Value::Int(c));
                    c = c.saturating_add(s);
                }
                Some(out)
            }
            IterState::List { items, idx } => Some(items[*idx..].to_vec()),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum ExecMode {
    TopLevel,
    Function {
        fn_index: usize,
        depth_key: String,
        self_val: Option<Value>,
        return_type: String,
    },
    InlineCode(Vec<Instruction>),
}

struct CallFrame {
    name: String,
    mode: ExecMode,
    ip: usize,
    scopes: Vec<HashMap<String, VarSlot>>,
    defers: Vec<Vec<Vec<Instruction>>>,
    try_stack: Vec<TryFrame>,
    pending_finally: Option<(usize, PendingUnwind)>,
    prev_rune: Option<String>,
    prev_clearance: ClearanceLevel,
    prev_purity: PurityLevel,
    current_line: usize,
}

impl CallFrame {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.defers.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
        if self.defers.len() > 1 {
            self.defers.pop();
        }
    }

    fn push_defer(&mut self, code: Vec<Instruction>) {
        if let Some(top) = self.defers.last_mut() {
            top.push(code);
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
    struct_map: HashMap<String, usize>,
    enum_map: HashMap<String, usize>,
    trait_map: HashMap<String, usize>,
    impl_methods: HashMap<String, Vec<(String, usize)>>,
    fn_map: HashMap<String, usize>,
    global_consts: HashMap<String, VarSlot>,
    config: VmConfig,
    max_steps: u64,
    steps_executed: u64,
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
    call_depths: HashMap<String, usize>,
    current_rune: Option<String>,
    current_clearance: ClearanceLevel,
    current_purity: PurityLevel,
    file_registry: FileRegistry,
    time_state: TimeState,
    os_state: OsState,
    control_state: ControlState,
    collection_registry: CollectionRegistry,
    mem_registry: MemRegistry,
    ffi_registry: FfiRegistry,
    regex_registry: RegexRegistry,
    db_registry: DbRegistry,
    log_registry: LogRegistry,
    image_registry: ImageRegistry,
    gui_registry: GuiRegistry,
    args_registry: ArgsRegistry,
    audio_registry: AudioRegistry,
    arrow_registry: ArrowRegistry,
    test_registry: TestRegistry,
    random_registry: RandomRegistry,
    net_registry: NetRegistry,
    thread_registry: ThreadRegistry,
    iter_store: IterStore,
    arena_stack: Vec<String>,
    next_closure_id: u64,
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

fn populate_base_scope(
    scope: &mut HashMap<String, VarSlot>,
    module: &BytecodeModule,
    global_consts: &HashMap<String, VarSlot>,
) {
    for &m in BUILTIN_MODULE_NAMES {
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
    for ns in &module.namespaces {
        scope.insert(
            ns.clone(),
            VarSlot {
                value: Value::BuiltinModule(ns.clone()),
                ty: ns.clone(),
                mutability: Mutability::Imm,
            },
        );
    }
    for en in &module.enums {
        scope.insert(
            en.name.clone(),
            VarSlot {
                value: Value::BuiltinModule(en.name.clone()),
                ty: en.name.clone(),
                mutability: Mutability::Imm,
            },
        );
        if let Some((_, short)) = en.name.rsplit_once("::") {
            scope.entry(short.to_string()).or_insert_with(|| VarSlot {
                value: Value::BuiltinModule(en.name.clone()),
                ty: en.name.clone(),
                mutability: Mutability::Imm,
            });
        }
    }
    for st in &module.structs {
        scope.insert(
            st.name.clone(),
            VarSlot {
                value: Value::BuiltinModule(st.name.clone()),
                ty: st.name.clone(),
                mutability: Mutability::Imm,
            },
        );
    }
    for (k, v) in global_consts {
        scope.insert(k.clone(), v.clone());
    }
}

fn build_vm<'a>(
    module: &'a BytecodeModule,
    config: VmConfig,
    debug_hook: Option<&'a mut dyn DebugHook>,
    shared_thread: Option<ThreadSharedState>,
) -> MlgResult<Vm<'a>> {
    #[cfg(windows)]
    enable_windows_utf8_console();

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
    let mut struct_map = HashMap::new();
    for (idx, s) in module.structs.iter().enumerate() {
        struct_map.insert(s.name.clone(), idx);
    }
    let mut enum_map = HashMap::new();
    for (idx, e) in module.enums.iter().enumerate() {
        enum_map.insert(e.name.clone(), idx);
    }
    let mut trait_map = HashMap::new();
    for (idx, t) in module.traits.iter().enumerate() {
        trait_map.insert(t.name.clone(), idx);
    }
    let mut fn_map = HashMap::new();
    for (idx, f) in module.functions.iter().enumerate() {
        if f.owner_rune.is_none() {
            fn_map.insert(f.name.clone(), idx);
        }
    }
    let mut impl_methods: HashMap<String, Vec<(String, usize)>> = HashMap::new();
    for imp in &module.impls {
        let entry = impl_methods.entry(imp.target_type.clone()).or_default();
        for (mname, fn_idx) in &imp.method_indices {
            entry.push((mname.clone(), *fn_idx));
        }
    }

    let max_steps = config
        .max_steps
        .unwrap_or_else(|| module.budget.saturating_mul(10_000).max(100_000));

    let mut global_scope = HashMap::new();
    let empty_consts = HashMap::new();
    populate_base_scope(&mut global_scope, module, &empty_consts);

    let root_frame = CallFrame {
        name: module.entry_name.clone(),
        mode: ExecMode::TopLevel,
        ip: 0,
        scopes: vec![global_scope],
        defers: vec![Vec::new()],
        try_stack: Vec::new(),
        pending_finally: None,
        prev_rune: None,
        prev_clearance: module.clearance,
        prev_purity: PurityLevel::Sys,
        current_line: 1,
    };

    let os_state = OsState {
        force_non_admin: config.force_non_admin,
        allow_without_admin: config.allow_os_without_admin,
        ..OsState::default()
    };

    let thread_registry = match shared_thread {
        Some(st) => ThreadRegistry::with_shared(st),
        None => ThreadRegistry::new(),
    };

    let mut vm = Vm {
        module,
        rune_map,
        struct_map,
        enum_map,
        trait_map,
        impl_methods,
        fn_map,
        global_consts: HashMap::new(),
        config,
        max_steps,
        steps_executed: 0,
        stack: Vec::with_capacity(256),
        frames: vec![root_frame],
        call_depths: HashMap::new(),
        current_rune: None,
        current_clearance: module.clearance,
        current_purity: PurityLevel::Sys,
        file_registry: FileRegistry::new(),
        time_state: TimeState::new(),
        os_state,
        control_state: ControlState::new(),
        collection_registry: CollectionRegistry::new(),
        mem_registry: MemRegistry::new(),
        ffi_registry: FfiRegistry::new(),
        regex_registry: RegexRegistry::new(),
        db_registry: DbRegistry::new(),
        log_registry: LogRegistry::new(),
        image_registry: ImageRegistry::new(),
        gui_registry: GuiRegistry::new(),
        args_registry: ArgsRegistry::new(),
        audio_registry: AudioRegistry::new(),
        arrow_registry: ArrowRegistry::new(),
        test_registry: TestRegistry::new(),
        random_registry: RandomRegistry::new(),
        net_registry: NetRegistry::new(),
        thread_registry,
        iter_store: IterStore::new(),
        arena_stack: Vec::new(),
        next_closure_id: 1,
        has_win_binding,
        stdin_cursor: 0,
        start_instant: Instant::now(),
        captured_stdout: String::new(),
        warnings: Vec::new(),
        debug_hook,
        last_debug_line: None,
        vt_enabled: false,
    };

    vm.init_global_consts()?;
    Ok(vm)
}

fn execute_bytecode_inner<'a>(
    module: &'a BytecodeModule,
    config: VmConfig,
    debug_hook: Option<&'a mut dyn DebugHook>,
) -> MlgResult<VmExecutionResult> {
    let mut vm = build_vm(module, config, debug_hook, None)?;
    let exec_res = vm.run_frames_until(0);

    // Автоматическое освобождение открытых файловых дескрипторов и проверка утечек Mem при выходе из VM
    let close_warnings = vm.file_registry.close_all_with_warnings();
    for w in close_warnings {
        vm.emit_warning(w);
    }
    let leak_warnings = vm.mem_registry.leak_warnings();
    for w in leak_warnings {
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

    fn init_global_consts(&mut self) -> MlgResult<()> {
        let consts = self.module.consts.clone();
        for c in consts {
            let val = match self.exec_inline_expr(&c.expr_code, HashMap::new(), Span::unknown())? {
                Ok(v) => coerce_to_type(v, &c.ty, Span::unknown())?,
                Err((et, msg, sp)) => {
                    return Err(Diagnostic::error(
                        map_error_kind(&et),
                        format!("Ошибка инициализации константы '{}': {}", c.name, msg),
                        sp,
                    ));
                }
            };
            let slot = VarSlot {
                value: val,
                ty: c.ty.clone(),
                mutability: Mutability::Imm,
            };
            self.global_consts.insert(c.name.clone(), slot.clone());
            if let Some((_, short)) = c.name.rsplit_once("::") {
                self.global_consts
                    .entry(short.to_string())
                    .or_insert_with(|| slot.clone());
            }
            if let Some(root) = self.frames.first_mut() {
                root.define_var(c.name.clone(), slot.clone());
                if let Some((_, short)) = c.name.rsplit_once("::") {
                    if let Some(top) = root.scopes.first_mut() {
                        top.entry(short.to_string()).or_insert(slot);
                    }
                }
            }
        }
        Ok(())
    }

    fn collect_frame_vars(&self) -> HashMap<String, VarSlot> {
        let mut out = HashMap::new();
        if let Some(fr) = self.frames.last() {
            for sc in &fr.scopes {
                for (k, v) in sc {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        out
    }

    fn run_defers_list(&mut self, defers: Vec<Vec<Instruction>>, span: Span) -> MlgResult<()> {
        if defers.is_empty() {
            return Ok(());
        }
        let vars = self.collect_frame_vars();
        for code in defers.into_iter().rev() {
            if code.is_empty() {
                continue;
            }
            match self.exec_inline_expr(&code, vars.clone(), span)? {
                Ok(_) => {}
                Err((et, msg, sp)) => {
                    return Err(Diagnostic::error(
                        map_error_kind(&et),
                        format!("Ошибка внутри блока defer: {}", msg),
                        sp,
                    ));
                }
            }
        }
        Ok(())
    }

    fn pop_scope_with_defers(&mut self, span: Span) -> MlgResult<()> {
        let can_pop = self
            .frames
            .last()
            .map(|fr| fr.scopes.len() > 1)
            .unwrap_or(false);
        if !can_pop {
            return Ok(());
        }
        let defers = self
            .frames
            .last_mut()
            .and_then(|fr| fr.defers.last_mut().map(std::mem::take))
            .unwrap_or_default();
        self.run_defers_list(defers, span)?;
        if let Some(fr) = self.frames.last_mut() {
            fr.pop_scope();
        }
        Ok(())
    }

    fn unwind_frame_defers(&mut self, target_depth: usize, span: Span) -> MlgResult<()> {
        while self
            .frames
            .last()
            .map(|fr| fr.scopes.len() > target_depth && fr.scopes.len() > 1)
            .unwrap_or(false)
        {
            self.pop_scope_with_defers(span)?;
        }
        Ok(())
    }

    fn drain_all_frame_defers(&mut self, span: Span) -> MlgResult<()> {
        self.unwind_frame_defers(1, span)?;
        let base_defers = self
            .frames
            .last_mut()
            .and_then(|fr| fr.defers.first_mut().map(std::mem::take))
            .unwrap_or_default();
        self.run_defers_list(base_defers, span)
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
        self.drain_all_frame_defers(span)?;
        let Some(popped) = self.pop_frame_restore() else {
            return Ok(Some(VmControl::Return(val)));
        };

        let checked = match popped.mode {
            ExecMode::Function {
                self_val,
                return_type,
                ..
            } => {
                let checked = if return_type != "void" && return_type != "any" {
                    coerce_to_type(val, &return_type, span)?
                } else {
                    val
                };
                if let Some(Value::RuneInstance(rc)) = self_val {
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
                            self.unwind_frame_defers(tf.scope_depth, span)?;
                            if let Some(fr) = self.frames.last_mut() {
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
                self.drain_all_frame_defers(span)?;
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

            self.unwind_frame_defers(tf.scope_depth, span)?;
            self.stack.truncate(tf.stack_len);

            let Some(fr) = self.frames.last_mut() else {
                continue;
            };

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
        if let Some(fn_idx) = self.find_impl_method(rune_name, method) {
            return Some((rune_name.to_string(), fn_idx));
        }
        None
    }

    fn find_impl_method(&self, type_name: &str, method: &str) -> Option<usize> {
        if let Some(list) = self.impl_methods.get(type_name) {
            if let Some((_, idx)) = list.iter().rev().find(|(m, _)| m == method) {
                return Some(*idx);
            }
        }
        if let Some((_, short)) = type_name.rsplit_once("::") {
            if let Some(list) = self.impl_methods.get(short) {
                if let Some((_, idx)) = list.iter().rev().find(|(m, _)| m == method) {
                    return Some(*idx);
                }
            }
        }
        for (target, list) in &self.impl_methods {
            if target.ends_with(&format!("::{}", type_name)) {
                if let Some((_, idx)) = list.iter().rev().find(|(m, _)| m == method) {
                    return Some(*idx);
                }
            }
        }
        None
    }

    fn resolve_struct(&self, name: &str) -> Option<&CompiledStruct> {
        if let Some(&idx) = self.struct_map.get(name) {
            return self.module.structs.get(idx);
        }
        let suffix = format!("::{}", name);
        self.module
            .structs
            .iter()
            .find(|s| s.name == name || s.name.ends_with(&suffix))
    }

    fn resolve_enum(&self, name: &str) -> Option<&CompiledEnum> {
        if let Some(&idx) = self.enum_map.get(name) {
            return self.module.enums.get(idx);
        }
        let suffix = format!("::{}", name);
        self.module
            .enums
            .iter()
            .find(|e| e.name == name || e.name.ends_with(&suffix))
    }

    fn lookup_var_or_global(&self, name: &str) -> Option<Value> {
        if let Some(slot) = self.frames.last().and_then(|fr| fr.get_var(name)) {
            return Some(slot.value.clone());
        }
        if let Some(slot) = self.global_consts.get(name) {
            return Some(slot.value.clone());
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
                self.pop_scope_with_defers(span)?;
            }
            OpCode::EnterArena(name) => {
                self.arena_stack.push(name);
            }
            OpCode::PurgeArena(name) => {
                if self.arena_stack.last().map(|s| s == &name).unwrap_or(false) {
                    self.arena_stack.pop();
                } else if let Some(pos) = self.arena_stack.iter().rposition(|s| s == &name) {
                    self.arena_stack.remove(pos);
                }
            }
            OpCode::PushDefer(code) => {
                if let Some(fr) = self.frames.last_mut() {
                    fr.push_defer(code);
                }
            }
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
            OpCode::DestructureVar {
                names, mutability, ..
            } => {
                let raw = self.pop_val(span)?;
                let items: Vec<Value> = match raw {
                    Value::Tuple(v) => v,
                    Value::Array(rc) => rc.borrow().clone(),
                    other => vec![other],
                };
                let mutab = if mutability == "mut" {
                    Mutability::Mut
                } else {
                    Mutability::Imm
                };
                if let Some(fr) = self.frames.last_mut() {
                    for (idx, name) in names.into_iter().enumerate() {
                        if name == "_" {
                            continue;
                        }
                        let val = items.get(idx).cloned().unwrap_or(Value::Void);
                        fr.define_var(
                            name,
                            VarSlot {
                                value: val,
                                ty: "any".to_string(),
                                mutability: mutab,
                            },
                        );
                    }
                }
            }
            OpCode::LoadVar(name) => {
                if let Some(slot) = self.frames.last().and_then(|fr| fr.get_var(&name)) {
                    self.stack.push(slot.value.clone());
                    return Ok(StepOutcome::Continue);
                }
                if let Some(self_slot) = self.frames.last().and_then(|fr| fr.get_var("self")) {
                    match &self_slot.value {
                        Value::RuneInstance(rc) => {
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
                        Value::StructInstance(rc) => {
                            let val_opt = rc.borrow().fields.get(&name).cloned();
                            if let Some(val) = val_opt {
                                self.stack.push(val);
                                return Ok(StepOutcome::Continue);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(cslot) = self.global_consts.get(&name) {
                    self.stack.push(cslot.value.clone());
                    return Ok(StepOutcome::Continue);
                }
                if self.fn_map.contains_key(&name) {
                    self.stack.push(Value::FuncRef(name));
                    return Ok(StepOutcome::Continue);
                }
                if let Some((ename, vname)) = name.rsplit_once("::") {
                    if let Some(en) = self.resolve_enum(ename) {
                        if let Some(v) = en.variants.iter().find(|v| v.name == vname) {
                            if v.fields.is_empty() {
                                self.stack.push(Value::EnumVariant {
                                    enum_name: en.name.clone(),
                                    variant: v.name.clone(),
                                    discriminant: v.discriminant,
                                    fields: Vec::new(),
                                });
                            } else {
                                self.stack.push(Value::FuncRef(name));
                            }
                            return Ok(StepOutcome::Continue);
                        }
                    }
                }
                if self.rune_map.contains_key(&name)
                    || self.resolve_struct(&name).is_some()
                    || self.resolve_enum(&name).is_some()
                    || self.module.namespaces.contains(&name)
                    || BUILTIN_MODULE_NAMES.contains(&name.as_str())
                {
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
                    let self_val = self
                        .frames
                        .last()
                        .and_then(|fr| fr.get_var("self"))
                        .map(|s| s.value.clone());
                    match self_val {
                        Some(Value::RuneInstance(rc)) => {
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
                        Some(Value::StructInstance(rc)) => {
                            let sname = rc.borrow().name.clone();
                            if let Some(st) = self.resolve_struct(&sname).cloned() {
                                if let Some(fmeta) = st.fields.iter().find(|f| f.name == name) {
                                    if fmeta.mutability == Mutability::Imm {
                                        return Err(Diagnostic::error(
                                            ErrorKind::MutabilityError,
                                            format!(
                                                "Нельзя изменить неизменяемое (<imm>) поле '{}' структуры '{}'",
                                                name, st.name
                                            ),
                                            span,
                                        ));
                                    }
                                    let coerced = coerce_to_type(val, &fmeta.ty, span)?;
                                    rc.borrow_mut().fields.insert(name.clone(), coerced);
                                    stored = true;
                                }
                            } else if rc.borrow().fields.contains_key(&name) {
                                rc.borrow_mut().fields.insert(name.clone(), val);
                                stored = true;
                            }
                        }
                        _ => {}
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
            OpCode::BuildTuple(n) => {
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.pop_val(span)?);
                }
                items.reverse();
                self.stack.push(Value::Tuple(items));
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
            OpCode::BuildRange { inclusive } => {
                let end_v = self.pop_val(span)?.as_i64(span)?;
                let start_v = self.pop_val(span)?.as_i64(span)?;
                let id = self.iter_store.alloc_range(start_v, end_v, inclusive, 1);
                self.stack.push(Value::IterHandle(id));
            }
            OpCode::BuildStruct { name, field_names } => {
                let mut vals = Vec::with_capacity(field_names.len());
                for _ in 0..field_names.len() {
                    vals.push(self.pop_val(span)?);
                }
                vals.reverse();
                let mut provided: HashMap<String, Value> =
                    field_names.into_iter().zip(vals).collect();
                match self.construct_struct_from_fields(&name, &mut provided, span)? {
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
            OpCode::BuildRune { name, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                if self.rune_map.contains_key(&name) {
                    match self.construct_rune(&name, None, args, span)? {
                        Ok(v) => self.stack.push(v),
                        Err((et, msg, sp)) => {
                            return Ok(StepOutcome::Fault {
                                error_type: et,
                                message: msg,
                                span: sp,
                            });
                        }
                    }
                } else if self.resolve_struct(&name).is_some() {
                    match self.construct_struct_args(&name, None, args, span)? {
                        Ok(v) => self.stack.push(v),
                        Err((et, msg, sp)) => {
                            return Ok(StepOutcome::Fault {
                                error_type: et,
                                message: msg,
                                span: sp,
                            });
                        }
                    }
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестный класс rune или структура struct '{}'", name),
                        span,
                    ));
                }
            }
            OpCode::BuildRuneNamed { name, arg_names } => {
                let mut args = Vec::with_capacity(arg_names.len());
                for _ in 0..arg_names.len() {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                if self.rune_map.contains_key(&name) {
                    match self.construct_rune(&name, Some(arg_names), args, span)? {
                        Ok(v) => self.stack.push(v),
                        Err((et, msg, sp)) => {
                            return Ok(StepOutcome::Fault {
                                error_type: et,
                                message: msg,
                                span: sp,
                            });
                        }
                    }
                } else if self.resolve_struct(&name).is_some() {
                    match self.construct_struct_args(&name, Some(arg_names), args, span)? {
                        Ok(v) => self.stack.push(v),
                        Err((et, msg, sp)) => {
                            return Ok(StepOutcome::Fault {
                                error_type: et,
                                message: msg,
                                span: sp,
                            });
                        }
                    }
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестный класс rune или структура struct '{}'", name),
                        span,
                    ));
                }
            }
            OpCode::FormatInterp { literals, specs } => {
                let mut vals = Vec::with_capacity(specs.len());
                for _ in 0..specs.len() {
                    vals.push(self.pop_val(span)?);
                }
                vals.reverse();
                let mut out = String::new();
                for (i, val) in vals.iter().enumerate() {
                    if let Some(lit) = literals.get(i) {
                        out.push_str(lit);
                    }
                    let spec = specs.get(i).and_then(|s| s.as_deref());
                    let formatted = format_value_with_spec(val, spec, span)?;
                    out.push_str(&formatted);
                }
                if let Some(tail) = literals.get(vals.len()) {
                    out.push_str(tail);
                }
                self.stack.push(Value::String(out));
            }
            OpCode::MakeLambda {
                fn_name,
                fn_idx: _,
                is_move: _,
                captures,
            } => {
                let mut cap_vals = Vec::with_capacity(captures.len());
                for cname in captures {
                    if let Some(val) = self.lookup_var_or_global(&cname) {
                        cap_vals.push((cname, val));
                    } else if self.fn_map.contains_key(&cname) {
                        cap_vals.push((cname.clone(), Value::FuncRef(cname)));
                    } else if self.rune_map.contains_key(&cname)
                        || self.resolve_struct(&cname).is_some()
                        || self.resolve_enum(&cname).is_some()
                        || self.module.namespaces.contains(&cname)
                        || BUILTIN_MODULE_NAMES.contains(&cname.as_str())
                    {
                        cap_vals.push((cname.clone(), Value::BuiltinModule(cname)));
                    }
                }
                let id = self.next_closure_id;
                self.next_closure_id = self.next_closure_id.saturating_add(1);
                self.stack.push(Value::Closure {
                    id,
                    fn_name,
                    captures: cap_vals,
                });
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
                    Value::StructInstance(rc) => {
                        let b = rc.borrow();
                        if let Some(val) = b.fields.get(&field) {
                            self.stack.push(val.clone());
                        } else {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Поле '{}' не найдено в структуре '{}'", field, b.name),
                                span,
                            ));
                        }
                    }
                    Value::Tuple(items) => {
                        let idx = field.parse::<usize>().map_err(|_| {
                            Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("Недопустимый индекс кортежа '.{}'", field),
                                span,
                            )
                        })?;
                        let val = items.get(idx).cloned().ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!(
                                    "Индекс кортежа .{} вне границ (длина {})",
                                    idx,
                                    items.len()
                                ),
                                span,
                            )
                        })?;
                        self.stack.push(val);
                    }
                    Value::Vector2(x, y) => match field.as_str() {
                        "x" => self.stack.push(Value::Double(x)),
                        "y" => self.stack.push(Value::Double(y)),
                        _ => {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Неизвестное поле '{}' у vector2", field),
                                span,
                            ));
                        }
                    },
                    Value::Vector3(x, y, z) => match field.as_str() {
                        "x" => self.stack.push(Value::Double(x)),
                        "y" => self.stack.push(Value::Double(y)),
                        "z" => self.stack.push(Value::Double(z)),
                        _ => {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Неизвестное поле '{}' у vector3", field),
                                span,
                            ));
                        }
                    },
                    Value::Complex(re, im) => match field.as_str() {
                        "re" => self.stack.push(Value::Double(re)),
                        "im" => self.stack.push(Value::Double(im)),
                        _ => {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Неизвестное поле '{}' у complex", field),
                                span,
                            ));
                        }
                    },
                    Value::BuiltinModule(mod_name) => {
                        let qual = format!("{}::{}", mod_name, field);
                        if let Some(en) = self.resolve_enum(&mod_name) {
                            if let Some(v) = en.variants.iter().find(|v| v.name == field) {
                                if v.fields.is_empty() {
                                    self.stack.push(Value::EnumVariant {
                                        enum_name: en.name.clone(),
                                        variant: v.name.clone(),
                                        discriminant: v.discriminant,
                                        fields: Vec::new(),
                                    });
                                } else {
                                    self.stack.push(Value::FuncRef(qual));
                                }
                                return Ok(StepOutcome::Continue);
                            }
                        }
                        if let Some(cslot) = self.global_consts.get(&qual) {
                            self.stack.push(cslot.value.clone());
                        } else if self.fn_map.contains_key(&qual) {
                            self.stack.push(Value::FuncRef(qual));
                        } else if self.rune_map.contains_key(&qual)
                            || self.resolve_struct(&qual).is_some()
                            || self.resolve_enum(&qual).is_some()
                            || self.module.namespaces.contains(&qual)
                        {
                            self.stack.push(Value::BuiltinModule(qual));
                        } else {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Член '{}' не найден в '{}'", field, mod_name),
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
                    Value::StructInstance(rc) => {
                        let sname = rc.borrow().name.clone();
                        let coerced = if let Some(st) = self.resolve_struct(&sname).cloned() {
                            if let Some(fmeta) = st.fields.iter().find(|f| f.name == field) {
                                if fmeta.mutability == Mutability::Imm {
                                    return Err(Diagnostic::error(
                                        ErrorKind::MutabilityError,
                                        format!(
                                            "Нельзя изменить неизменяемое (<imm>) поле '{}' структуры '{}'",
                                            field, st.name
                                        ),
                                        span,
                                    ));
                                }
                                coerce_to_type(val, &fmeta.ty, span)?
                            } else {
                                val
                            }
                        } else {
                            val
                        };
                        rc.borrow_mut().fields.insert(field, coerced);
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Нельзя изменить поле у значения, не являющегося объектом rune или struct",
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
                    Value::Tuple(items) => {
                        let idx = idx_val.as_i64(span)?;
                        if idx < 0 || (idx as usize) >= items.len() {
                            return Ok(StepOutcome::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: format!(
                                    "Индекс кортежа {} вне границ (длина {})",
                                    idx,
                                    items.len()
                                ),
                                span,
                            });
                        }
                        self.stack.push(items[idx as usize].clone());
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Индексация применима только к array, bytes, map, tuple и string",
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
                if let Some(tr) = ty.strip_prefix("dyn ") {
                    self.stack.push(Value::TraitObj {
                        trait_name: tr.trim().to_string(),
                        inner: Box::new(v),
                    });
                } else {
                    let converted = eval_cast(v, &ty, span)?;
                    self.stack.push(converted);
                }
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
                return self.exec_direct_call(&name, None, args, span);
            }
            OpCode::CallNamed { name, arg_names } => {
                let mut args = Vec::with_capacity(arg_names.len());
                for _ in 0..arg_names.len() {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                return self.exec_direct_call(&name, Some(arg_names), args, span);
            }
            OpCode::CallMethod { method, argc } => {
                let mut args = Vec::with_capacity(argc);
                for _ in 0..argc {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                let obj = self.pop_val(span)?;
                match self.eval_method_call_named(obj, &method, None, args, span)? {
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
            OpCode::CallMethodNamed { method, arg_names } => {
                let mut args = Vec::with_capacity(arg_names.len());
                for _ in 0..arg_names.len() {
                    args.push(self.pop_val(span)?);
                }
                args.reverse();
                let obj = self.pop_val(span)?;
                match self.eval_method_call_named(obj, &method, Some(arg_names), args, span)? {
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
                return self.exec_direct_call(&target, None, args, span);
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
            OpCode::CheckRange { inclusive } => {
                let end_v = self.pop_val(span)?;
                let start_v = self.pop_val(span)?;
                let scr = self.pop_val(span)?;
                let matched = match (&scr, &start_v, &end_v) {
                    (Value::Char(c), Value::Char(s), Value::Char(e)) => {
                        if inclusive {
                            c >= s && c <= e
                        } else {
                            c >= s && c < e
                        }
                    }
                    _ if is_int_value(&scr) && is_int_value(&start_v) && is_int_value(&end_v) => {
                        let x = scr.as_i64(span)?;
                        let s = start_v.as_i64(span)?;
                        let e = end_v.as_i64(span)?;
                        if inclusive {
                            x >= s && x <= e
                        } else {
                            x >= s && x < e
                        }
                    }
                    _ => match (scr.as_f64(span), start_v.as_f64(span), end_v.as_f64(span)) {
                        (Ok(x), Ok(s), Ok(e)) => {
                            if inclusive {
                                x >= s && x <= e
                            } else {
                                x >= s && x < e
                            }
                        }
                        _ => false,
                    },
                };
                self.stack.push(Value::Bool(matched));
            }
            OpCode::CheckTuple(expected_len) => {
                let v = self.pop_val(span)?;
                self.stack.push(Value::Bool(
                    matches!(&v, Value::Tuple(items) if items.len() == expected_len),
                ));
            }
            OpCode::UnwrapTuple => {
                let v = self.pop_val(span)?;
                match v {
                    Value::Tuple(items) => {
                        for item in items.into_iter().rev() {
                            self.stack.push(item);
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::UnwrapError,
                            format!("Ожидался кортеж tuple при сопоставлении, получено '{}'", other),
                            span,
                        ));
                    }
                }
            }
            OpCode::CheckStructPat { name, fields } => {
                let v = self.pop_val(span)?;
                let ok = match &v {
                    Value::StructInstance(rc) => {
                        let b = rc.borrow();
                        (b.name == name || b.name.ends_with(&format!("::{}", name)))
                            && fields.iter().all(|f| b.fields.contains_key(f))
                    }
                    _ => false,
                };
                self.stack.push(Value::Bool(ok));
            }
            OpCode::CheckEnumVariant {
                enum_name,
                variant,
                arity,
            } => {
                let v = self.pop_val(span)?;
                let ok = match &v {
                    Value::EnumVariant {
                        enum_name: en,
                        variant: var,
                        fields,
                        ..
                    } => {
                        let ename_ok = enum_name
                            .as_ref()
                            .map(|req| en == req || en.ends_with(&format!("::{}", req)))
                            .unwrap_or(true);
                        ename_ok && var == &variant && fields.len() == arity
                    }
                    _ => false,
                };
                self.stack.push(Value::Bool(ok));
            }
            OpCode::UnwrapEnumFields(expected) => {
                let v = self.pop_val(span)?;
                match v {
                    Value::EnumVariant { fields, .. } => {
                        if fields.len() != expected {
                            return Err(Diagnostic::error(
                                ErrorKind::UnwrapError,
                                format!(
                                    "Несоответствие числа полей варианта enum: ожидалось {}, получено {}",
                                    expected,
                                    fields.len()
                                ),
                                span,
                            ));
                        }
                        for f in fields.into_iter().rev() {
                            self.stack.push(f);
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::UnwrapError,
                            format!("Ожидался вариант enum при распаковке, получено '{}'", other),
                            span,
                        ));
                    }
                }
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

    fn exec_direct_call(
        &mut self,
        name: &str,
        arg_names: Option<Vec<Option<String>>>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<StepOutcome> {
        // 1. Локальное замыкание или ссылка на функцию (переменная / захваченный параметр)
        if let Some(local_val) = self.lookup_var_or_global(name) {
            match local_val {
                Value::Closure {
                    fn_name, captures, ..
                } => {
                    if let Some(&fn_idx) = self.fn_map.get(&fn_name) {
                        return self.apply_vm_control_outcome(
                            self.push_function_frame_ext(
                                fn_idx,
                                None,
                                arg_names,
                                args,
                                Some(captures),
                                span,
                            )?,
                        );
                    }
                }
                Value::FuncRef(target_fn) => {
                    return self.exec_direct_call(&target_fn, arg_names, args, span);
                }
                _ => {}
            }
        }

        // 2. Конструктор класса rune
        if self.rune_map.contains_key(name) {
            match self.construct_rune(name, arg_names, args, span)? {
                Ok(v) => {
                    self.stack.push(v);
                    return Ok(StepOutcome::Continue);
                }
                Err((et, msg, sp)) => {
                    return Ok(StepOutcome::Fault {
                        error_type: et,
                        message: msg,
                        span: sp,
                    });
                }
            }
        }

        // 3. Конструктор структуры struct через Type(a, b) или Type(x: 1, y: 2)
        if self.resolve_struct(name).is_some() {
            match self.construct_struct_args(name, arg_names, args, span)? {
                Ok(v) => {
                    self.stack.push(v);
                    return Ok(StepOutcome::Continue);
                }
                Err((et, msg, sp)) => {
                    return Ok(StepOutcome::Fault {
                        error_type: et,
                        message: msg,
                        span: sp,
                    });
                }
            }
        }

        // 4. Конструктор варианта перечисления Enum::Variant(...)
        if let Some((ename, vname)) = name.rsplit_once("::") {
            if let Some(en) = self.resolve_enum(ename).cloned() {
                if let Some(v) = en.variants.iter().find(|v| v.name == vname) {
                    if v.fields.len() != args.len() {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Вариант '{}::{}' ожидает {} аргумент(ов), передано {}",
                                en.name,
                                v.name,
                                v.fields.len(),
                                args.len()
                            ),
                            span,
                        ));
                    }
                    let mut coerced_fields = Vec::with_capacity(args.len());
                    for (arg, (_, fty)) in args.into_iter().zip(v.fields.iter()) {
                        coerced_fields.push(coerce_to_type(arg, fty, span)?);
                    }
                    self.stack.push(Value::EnumVariant {
                        enum_name: en.name.clone(),
                        variant: v.name.clone(),
                        discriminant: v.discriminant,
                        fields: coerced_fields,
                    });
                    return Ok(StepOutcome::Continue);
                }
            }
        }

        // 5. Встроенные конструкторы (Some, None, Ok, Err, vector2, vector3, matrix, complex, ptr, byte, len)
        if arg_names.is_none() {
            if let Some(val) = eval_builtin_ctor(name, &args, span)? {
                self.stack.push(val);
                return Ok(StepOutcome::Continue);
            }
        }

        // 6. Глобальные / квалифицированные функции seal
        if let Some(&fn_idx) = self.fn_map.get(name) {
            return self.apply_vm_control_outcome(
                self.push_function_frame_ext(fn_idx, None, arg_names, args, None, span)?,
            );
        }

        // 7. Методы текущего класса rune внутри его методов
        if let Some(rname) = self.current_rune.clone() {
            if let Some((owner, fn_idx)) = self.find_method_compiled(&rname, name) {
                let self_val = self
                    .frames
                    .last()
                    .and_then(|fr| fr.get_var("self"))
                    .map(|s| (owner, s.value.clone()));
                return self.apply_vm_control_outcome(
                    self.push_function_frame_ext(fn_idx, self_val, arg_names, args, None, span)?,
                );
            }
        }

        Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестная функция '{}'", name),
            span,
        ))
    }

    fn apply_vm_control_outcome(&mut self, ctrl: VmControl) -> MlgResult<StepOutcome> {
        match ctrl {
            VmControl::FramePushed => Ok(StepOutcome::Continue),
            VmControl::Return(v) => {
                self.stack.push(v);
                Ok(StepOutcome::Continue)
            }
            VmControl::None => {
                self.stack.push(Value::Void);
                Ok(StepOutcome::Continue)
            }
            VmControl::Exit(code) => Ok(StepOutcome::ExitProgram(code)),
            VmControl::Fault {
                error_type,
                message,
                span,
            } => Ok(StepOutcome::Fault {
                error_type,
                message,
                span,
            }),
        }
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
            defers: vec![Vec::new()],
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

    #[allow(clippy::type_complexity)]
    fn resolve_call_args(
        &mut self,
        fn_name: &str,
        params: &[CompiledParam],
        arg_names: Option<Vec<Option<String>>>,
        args: Vec<Value>,
        extra_vars: &HashMap<String, VarSlot>,
        span: Span,
    ) -> MlgResult<Result<Vec<(String, String, Mutability, Value)>, (String, String, Span)>> {
        let has_variadic = params.last().map(|p| p.is_variadic).unwrap_or(false);
        let non_var_len = if has_variadic {
            params.len().saturating_sub(1)
        } else {
            params.len()
        };

        let mut bound: Vec<Option<Value>> = vec![None; non_var_len];
        let mut var_items: Vec<Value> = Vec::new();
        let mut var_explicit_array: Option<Vec<Value>> = None;

        if let Some(names) = arg_names {
            if names.len() != args.len() {
                return Err(Diagnostic::error(
                    ErrorKind::BytecodeError,
                    format!("Несогласованное число имён аргументов при вызове '{}'", fn_name),
                    span,
                ));
            }
            let mut next_pos = 0usize;
            for (opt_name, val) in names.into_iter().zip(args.into_iter()) {
                if let Some(nm) = opt_name {
                    if let Some(idx) = params.iter().position(|p| p.name == nm) {
                        if has_variadic && idx == params.len() - 1 {
                            match val {
                                Value::Array(rc) => var_explicit_array = Some(rc.borrow().clone()),
                                other => var_items.push(other),
                            }
                        } else {
                            if bound[idx].is_some() {
                                return Err(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Аргумент '{}' передан повторно при вызове '{}'",
                                        nm, fn_name
                                    ),
                                    span,
                                ));
                            }
                            bound[idx] = Some(val);
                        }
                    } else {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Неизвестный именованный аргумент '{}' в '{}'", nm, fn_name),
                            span,
                        ));
                    }
                } else {
                    while next_pos < non_var_len && bound[next_pos].is_some() {
                        next_pos += 1;
                    }
                    if next_pos < non_var_len {
                        bound[next_pos] = Some(val);
                        next_pos += 1;
                    } else if has_variadic {
                        var_items.push(val);
                    } else {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Лишний позиционный аргумент при вызове '{}': ожидалось не более {}",
                                fn_name, non_var_len
                            ),
                            span,
                        ));
                    }
                }
            }
        } else {
            if !has_variadic && args.len() > non_var_len {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Функция '{}' ожидает не более {} аргумент(ов), передано {}",
                        fn_name,
                        non_var_len,
                        args.len()
                    ),
                    span,
                ));
            }
            for (i, val) in args.into_iter().enumerate() {
                if i < non_var_len {
                    bound[i] = Some(val);
                } else if has_variadic {
                    var_items.push(val);
                }
            }
        }

        let mut scope_so_far = extra_vars.clone();
        let mut resolved = Vec::with_capacity(params.len());

        for i in 0..non_var_len {
            let p = &params[i];
            let raw_val = match bound[i].take() {
                Some(v) => v,
                None => {
                    if !p.default_code.is_empty() {
                        match self.exec_inline_expr(&p.default_code, scope_so_far.clone(), span)? {
                            Ok(v) => v,
                            Err(fault) => return Ok(Err(fault)),
                        }
                    } else {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Пропущен обязательный аргумент '{}' при вызове '{}'",
                                p.name, fn_name
                            ),
                            span,
                        ));
                    }
                }
            };
            let coerced = coerce_to_type(raw_val, &p.ty, span)?;
            let mutab = match p.mode {
                ParamMode::In => Mutability::Imm,
                ParamMode::Ref | ParamMode::Own => Mutability::Mut,
            };
            scope_so_far.insert(
                p.name.clone(),
                VarSlot {
                    value: coerced.clone(),
                    ty: p.ty.clone(),
                    mutability: mutab,
                },
            );
            resolved.push((p.name.clone(), p.ty.clone(), mutab, coerced));
        }

        if has_variadic {
            let p = params.last().unwrap();
            let final_items = match var_explicit_array {
                Some(items) => items,
                None if var_items.is_empty() && !p.default_code.is_empty() => {
                    match self.exec_inline_expr(&p.default_code, scope_so_far.clone(), span)? {
                        Ok(Value::Array(rc)) => rc.borrow().clone(),
                        Ok(v) => vec![v],
                        Err(fault) => return Ok(Err(fault)),
                    }
                }
                None => var_items,
            };
            let val = Value::Array(Rc::new(RefCell::new(final_items)));
            let mutab = match p.mode {
                ParamMode::In => Mutability::Imm,
                ParamMode::Ref | ParamMode::Own => Mutability::Mut,
            };
            resolved.push((p.name.clone(), p.ty.clone(), mutab, val));
        }

        Ok(Ok(resolved))
    }

    #[allow(dead_code)]
    fn push_function_frame(
        &mut self,
        fn_index: usize,
        self_obj: Option<(String, Rc<RefCell<RuneObject>>)>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        self.push_function_frame_ext(
            fn_index,
            self_obj.map(|(r, rc)| (r, Value::RuneInstance(rc))),
            None,
            args,
            None,
            span,
        )
    }

    fn push_function_frame_ext(
        &mut self,
        fn_index: usize,
        self_obj: Option<(String, Value)>,
        arg_names: Option<Vec<Option<String>>>,
        args: Vec<Value>,
        captures: Option<Vec<(String, Value)>>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let f = self.get_compiled_fn(fn_index).cloned().ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::BytecodeError,
                format!("Недопустимый индекс функции {}", fn_index),
                span,
            )
        })?;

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

        let mut scope = HashMap::new();
        populate_base_scope(&mut scope, self.module, &self.global_consts);

        if let Some(caps) = captures {
            for (cname, cval) in caps {
                scope.insert(
                    cname,
                    VarSlot {
                        value: cval,
                        ty: "any".to_string(),
                        mutability: Mutability::Mut,
                    },
                );
            }
        }

        let self_val = self_obj.as_ref().map(|(_, v)| v.clone());
        if let Some((ref rname, ref sval)) = self_obj {
            scope.insert(
                "self".to_string(),
                VarSlot {
                    value: sval.clone(),
                    ty: f.owner_rune.clone().unwrap_or_else(|| rname.clone()),
                    mutability: Mutability::Mut,
                },
            );
        }

        let bound_params =
            match self.resolve_call_args(&f.name, &f.params, arg_names, args, &scope, span)? {
                Ok(b) => b,
                Err((error_type, message, sp)) => {
                    return Ok(VmControl::Fault {
                        error_type,
                        message,
                        span: sp,
                    });
                }
            };

        for (pname, pty, mutab, pval) in bound_params {
            scope.insert(
                pname,
                VarSlot {
                    value: pval,
                    ty: pty,
                    mutability: mutab,
                },
            );
        }

        self.call_depths.insert(depth_key.clone(), cur_depth);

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
                self_val,
                return_type: f.return_type,
            },
            ip: 0,
            scopes: vec![scope],
            defers: vec![Vec::new()],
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
        self_obj: Option<(String, Value)>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let base_len = self.frames.len();
        match self.push_function_frame_ext(fn_index, self_obj, None, args, None, span)? {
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

    fn exec_function_with_captures(
        &mut self,
        fn_index: usize,
        captures: Option<Vec<(String, Value)>>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let base_len = self.frames.len();
        match self.push_function_frame_ext(fn_index, None, None, args, captures, span)? {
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

    fn lookup_fn_index(&self, fn_name: &str) -> Option<usize> {
        if let Some(&idx) = self.fn_map.get(fn_name) {
            return Some(idx);
        }
        self.module
            .functions
            .iter()
            .position(|f| f.name == fn_name)
    }

    fn call_callable(&mut self, callable: Value, args: Vec<Value>, span: Span) -> MlgResult<Value> {
        let ctrl = match callable {
            Value::Closure {
                fn_name, captures, ..
            } => {
                let fn_idx = self.lookup_fn_index(&fn_name).ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Функция замыкания '{}' не найдена", fn_name),
                        span,
                    )
                })?;
                self.exec_function_with_captures(fn_idx, Some(captures), args, span)?
            }
            Value::FuncRef(fname) | Value::String(fname) => {
                if let Some(&fn_idx) = self.fn_map.get(&fname) {
                    self.exec_function_by_index(fn_idx, None, args, span)?
                } else if let Some(val) = eval_builtin_ctor(&fname, &args, span)? {
                    VmControl::Return(val)
                } else {
                    return Err(Diagnostic::error(
                        ErrorKind::RuntimeError,
                        format!("Неизвестная вызываемая функция '{}'", fname),
                        span,
                    ));
                }
            }
            other => {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Ожидалась функция или замыкание, получено '{}'", other),
                    span,
                ));
            }
        };

        match ctrl {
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
                format!("Выход с кодом {} внутри обратного вызова", code),
                span,
            )),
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

    fn construct_struct_from_fields(
        &mut self,
        name: &str,
        provided: &mut HashMap<String, Value>,
        span: Span,
    ) -> MlgResult<Result<Value, (String, String, Span)>> {
        let st = self.resolve_struct(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестная структура '{}'", name),
                span,
            )
        })?;

        let mut field_order = Vec::with_capacity(st.fields.len());
        let mut fields_map = HashMap::new();
        let mut eval_vars = HashMap::new();

        for f in &st.fields {
            field_order.push(f.name.clone());
            let val = if let Some(v) = provided.remove(&f.name) {
                coerce_to_type(v, &f.ty, span)?
            } else if !f.default_code.is_empty() {
                match self.exec_inline_expr(&f.default_code, eval_vars.clone(), span)? {
                    Ok(v) => coerce_to_type(v, &f.ty, span)?,
                    Err(fault) => return Ok(Err(fault)),
                }
            } else {
                default_value_for_type(&f.ty)
            };
            eval_vars.insert(
                f.name.clone(),
                VarSlot {
                    value: val.clone(),
                    ty: f.ty.clone(),
                    mutability: f.mutability,
                },
            );
            fields_map.insert(f.name.clone(), val);
        }

        if let Some((unknown, _)) = provided.drain().next() {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестное поле '{}' в структуре '{}'", unknown, st.name),
                span,
            ));
        }

        Ok(Ok(Value::StructInstance(Rc::new(RefCell::new(
            StructObject {
                name: st.name,
                field_order,
                fields: fields_map,
                c_layout: st.c_layout,
            },
        )))))
    }

    fn construct_struct_args(
        &mut self,
        name: &str,
        arg_names: Option<Vec<Option<String>>>,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<Result<Value, (String, String, Span)>> {
        let st = self.resolve_struct(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестная структура '{}'", name),
                span,
            )
        })?;
        let params: Vec<CompiledParam> = st
            .fields
            .iter()
            .map(|f| CompiledParam {
                mode: ParamMode::In,
                name: f.name.clone(),
                ty: f.ty.clone(),
                default_code: f.default_code.clone(),
                is_variadic: false,
            })
            .collect();
        let empty = HashMap::new();
        let resolved =
            match self.resolve_call_args(&st.name, &params, arg_names, args, &empty, span)? {
                Ok(r) => r,
                Err(fault) => return Ok(Err(fault)),
            };
        let mut provided: HashMap<String, Value> = resolved
            .into_iter()
            .map(|(fname, _, _, val)| (fname, val))
            .collect();
        self.construct_struct_from_fields(&st.name, &mut provided, span)
    }

    fn construct_rune(
        &mut self,
        name: &str,
        arg_names: Option<Vec<Option<String>>>,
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
        let empty = HashMap::new();
        let bound = match self.resolve_call_args(
            name,
            &rune.constructor_params,
            arg_names,
            args,
            &empty,
            span,
        )? {
            Ok(b) => b,
            Err(fault) => return Ok(Err(fault)),
        };

        let mut ctor_vars = HashMap::new();
        let mut fields = HashMap::new();
        for (pname, pty, _, coerced) in bound {
            ctor_vars.insert(
                pname.clone(),
                VarSlot {
                    value: coerced.clone(),
                    ty: pty,
                    mutability: Mutability::Imm,
                },
            );
            fields.insert(pname, coerced);
        }

        if let Some(ref parent_name) = rune.parent {
            let mut p_args = Vec::new();
            for p_code in &rune.parent_arg_codes {
                match self.exec_inline_expr(p_code, ctor_vars.clone(), span)? {
                    Ok(v) => p_args.push(v),
                    Err(fault) => return Ok(Err(fault)),
                }
            }
            match self.construct_rune(parent_name, None, p_args, span)? {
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

    #[allow(dead_code)]
    fn eval_method_call(
        &mut self,
        obj: Value,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        self.eval_method_call_named(obj, method, None, args, span)
    }

    fn eval_method_call_named(
        &mut self,
        obj: Value,
        method: &str,
        arg_names: Option<Vec<Option<String>>>,
        mut args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        match obj {
            Value::TraitObj { inner, .. } => {
                self.eval_method_call_named(*inner, method, arg_names, args, span)
            }
            Value::BuiltinModule(mod_name) => match mod_name.as_str() {
                "System" => self.call_system(method, args, span),
                "File" => wrap_std_res(call_file(
                    &mut self.file_registry,
                    method,
                    args,
                    self.current_clearance,
                    span,
                )),
                "Path" => wrap_std_res(call_path(method, args, span)),
                "Win" | "Win32" | "Win64" => wrap_std_res(call_win(
                    &mod_name,
                    method,
                    args,
                    self.current_clearance,
                    self.start_instant,
                    span,
                )),
                "Bytes" => wrap_std_res(call_bytes_static(method, args, span)),
                "Map" => wrap_std_res(call_map_static(method, args, span)),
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
                    let mut closures: HashMap<String, Value> = HashMap::new();
                    if let Some(first) = args.first_mut() {
                        if let Value::Closure { id, .. } = first {
                            let tag = format!("__mlg_calc_closure_{}", id);
                            let cap = first.clone();
                            *first = Value::FuncRef(tag.clone());
                            closures.insert(tag, cap);
                        }
                    }
                    let vm_ptr: *mut Vm<'a> = self;
                    let mut cb = |fn_name: &str, fargs: Vec<Value>, sp: Span| -> MlgResult<Value> {
                        let vm_ref = unsafe { &mut *vm_ptr };
                        if let Some(cl) = closures.get(fn_name).cloned() {
                            return vm_ref.call_callable(cl, fargs, sp);
                        }
                        let fn_idx = vm_ref.lookup_fn_index(fn_name).ok_or_else(|| {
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
                    wrap_std_res(call_os(
                        &mut self.os_state,
                        method,
                        args,
                        self.current_clearance,
                        span,
                    ))
                }
                "Control" => wrap_std_res(call_control(
                    &mut self.os_state,
                    &mut self.control_state,
                    method,
                    args,
                    self.current_clearance,
                    span,
                )),
                "Mem" => wrap_std_res(self.mem_registry.call(method, args, span)),
                "Ffi" => wrap_std_res(self.ffi_registry.call_method(
                    method,
                    args,
                    self.current_clearance,
                    span,
                )),
                "Set" | "Stack" | "Queue" | "Deque" | "Heap" | "SortedMap" | "LinkedList"
                | "Bitset" | "Collections" => {
                    wrap_std_res(
                        self.collection_registry
                            .call_module(&mod_name, method, args, span),
                    )
                }
                "Format" => wrap_std_res(call_format(method, args, span)),
                "Disasm" => wrap_std_res(call_disasm(method, args, span)),
                "Diff" => wrap_std_res(call_diff(method, args, span)),
                "Patch" => wrap_std_res(call_patch(method, args, self.current_clearance, span)),
                "Text" => wrap_std_res(call_text(method, args, span)),
                "Regex" => wrap_std_res(call_regex(&mut self.regex_registry, method, args, span)),
                "Console" => wrap_std_res(call_console(method, args, span)),
                "Process" => wrap_std_res(call_process(method, args, self.current_clearance, span)),
                "Crypto" => wrap_std_res(call_crypto(method, args, span)),
                "Db" => wrap_std_res(call_db(&mut self.db_registry, method, args, span)),
                "BigNum" => wrap_std_res(call_bignum(method, args, span)),
                "Log" => wrap_std_res(call_log(&mut self.log_registry, method, args, span)),
                "Image" => wrap_std_res(call_image(&mut self.image_registry, method, args, span)),
                "Gui" => wrap_std_res(call_gui(&mut self.gui_registry, method, args, span)),
                "Hash" => wrap_std_res(call_hash(method, args, span)),
                "Compress" => wrap_std_res(call_compress(method, args, span)),
                "Data" => wrap_std_res(call_data(method, args, span)),
                "Random" => wrap_std_res(call_random(&mut self.random_registry, method, args, span)),
                "Net" => wrap_std_res(call_net(
                    &mut self.net_registry,
                    method,
                    args,
                    self.current_clearance,
                    span,
                )),
                "Thread" => {
                    if matches!(method, "spawn" | "async_spawn" | "parallel_map") {
                        self.call_thread_vm(method, args, span)
                    } else {
                        wrap_std_res(call_thread_basic(&mut self.thread_registry, method, args, span))
                    }
                }
                "Args" => wrap_std_res(call_args(&mut self.args_registry, method, args, span)),
                "Audio" => wrap_std_res(call_audio(&mut self.audio_registry, method, &args, span)),
                "Archive" => wrap_std_res(call_archive(method, args, span)),
                "Test" => wrap_std_res(call_test(&mut self.test_registry, method, args, span)),
                "Arrow" => wrap_std_res(call_arrow(&mut self.arrow_registry, method, &args, span)),
                "Iter" => wrap_std_res(call_iter(&mut self.iter_store, method, args, span)),
                "Env" => wrap_std_res(call_env(method, args, self.current_clearance, span)),
                _ => {
                    if let Some(en) = self.resolve_enum(&mod_name).cloned() {
                        if let Some(v) = en.variants.iter().find(|v| v.name == method) {
                            if v.fields.len() != args.len() {
                                return Err(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Вариант '{}::{}' ожидает {} аргумент(ов), передано {}",
                                        en.name,
                                        v.name,
                                        v.fields.len(),
                                        args.len()
                                    ),
                                    span,
                                ));
                            }
                            let mut fields = Vec::with_capacity(args.len());
                            for (a, (_, fty)) in args.into_iter().zip(v.fields.iter()) {
                                fields.push(coerce_to_type(a, fty, span)?);
                            }
                            return Ok(VmControl::Return(Value::EnumVariant {
                                enum_name: en.name,
                                variant: v.name.clone(),
                                discriminant: v.discriminant,
                                fields,
                            }));
                        }
                    }
                    if self.rune_map.contains_key(&mod_name) {
                        if let Some((owner, fn_idx)) = self.find_method_compiled(&mod_name, method)
                        {
                            let vis = self
                                .get_compiled_fn(fn_idx)
                                .map(|m| m.visibility)
                                .unwrap_or(Visibility::Open);
                            self.enforce_visibility(&owner, vis, method, span)?;
                            return self.push_function_frame_ext(
                                fn_idx, None, arg_names, args, None, span,
                            );
                        }
                        return Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!(
                                "Статический метод '{}' не найден в классе '{}'",
                                method, mod_name
                            ),
                            span,
                        });
                    }
                    if let Some(fn_idx) = self.find_impl_method(&mod_name, method) {
                        return self.push_function_frame_ext(
                            fn_idx, None, arg_names, args, None, span,
                        );
                    }
                    let qual = format!("{}::{}", mod_name, method);
                    if let Some(&fn_idx) = self.fn_map.get(&qual) {
                        return self.push_function_frame_ext(
                            fn_idx, None, arg_names, args, None, span,
                        );
                    }
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Неизвестный модуль или тип '{}'", mod_name),
                        span,
                    })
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
                self.push_function_frame_ext(
                    fn_idx,
                    Some((owner, Value::RuneInstance(rc))),
                    arg_names,
                    args,
                    None,
                    span,
                )
            }
            Value::StructInstance(rc) => {
                let sname = rc.borrow().name.clone();
                if let Some(fn_idx) = self.find_impl_method(&sname, method) {
                    self.push_function_frame_ext(
                        fn_idx,
                        Some((sname, Value::StructInstance(rc))),
                        arg_names,
                        args,
                        None,
                        span,
                    )
                } else {
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Метод '{}' не найден в структуре '{}'", method, sname),
                        span,
                    })
                }
            }
            Value::EnumVariant { ref enum_name, .. } => {
                let ename = enum_name.clone();
                if let Some(fn_idx) = self.find_impl_method(&ename, method) {
                    self.push_function_frame_ext(
                        fn_idx,
                        Some((ename, obj)),
                        arg_names,
                        args,
                        None,
                        span,
                    )
                } else {
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!(
                            "Метод '{}' не найден в перечислении '{}'",
                            method, ename
                        ),
                        span,
                    })
                }
            }
            Value::CollectionHandle { kind, id } => match method {
                "__to_iter_array" | "collect" => {
                    let items = self.collection_registry.to_vec(id).unwrap_or_default();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items)))))
                }
                "iter" => {
                    let items = self.collection_registry.to_vec(id).unwrap_or_default();
                    let iter_id = self.iter_store.alloc_list(items);
                    Ok(VmControl::Return(Value::IterHandle(iter_id)))
                }
                _ => wrap_std_res(
                    self.collection_registry
                        .call_instance(&kind, id, method, args, span),
                ),
            },
            Value::IterHandle(id) => self.eval_iter_instance_method(id, method, args, span),
            Value::FileHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::FileHandle(id));
                full.extend(args);
                wrap_std_res(call_file(
                    &mut self.file_registry,
                    method,
                    full,
                    self.current_clearance,
                    span,
                ))
            }
            Value::MmapHandle(id) => {
                let mapped = match method {
                    "len" | "size" => "mmap_len",
                    "read_bytes" => "mmap_read_bytes",
                    "read_u8" => "mmap_read_u8",
                    "read_u16" => "mmap_read_u16",
                    "read_u32" => "mmap_read_u32",
                    "read_u64" => "mmap_read_u64",
                    "find" => "mmap_find",
                    "close" => "mmap_close",
                    other => other,
                };
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::MmapHandle(id));
                full.extend(args);
                wrap_std_res(call_file(
                    &mut self.file_registry,
                    mapped,
                    full,
                    self.current_clearance,
                    span,
                ))
            }
            Value::DbHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::DbHandle(id));
                full.extend(args);
                wrap_std_res(call_db(&mut self.db_registry, method, full, span))
            }
            Value::RegexHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::RegexHandle(id));
                full.extend(args);
                wrap_std_res(call_regex(&mut self.regex_registry, method, full, span))
            }
            Value::RngHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::RngHandle(id));
                full.extend(args);
                wrap_std_res(call_random(&mut self.random_registry, method, full, span))
            }
            Value::ImageHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::ImageHandle(id));
                full.extend(args);
                wrap_std_res(call_image(&mut self.image_registry, method, full, span))
            }
            Value::GuiHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::GuiHandle(id));
                full.extend(args);
                wrap_std_res(call_gui(&mut self.gui_registry, method, full, span))
            }
            Value::AudioHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::AudioHandle(id));
                full.extend(args);
                wrap_std_res(call_audio(&mut self.audio_registry, method, &full, span))
            }
            Value::ArrowHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::ArrowHandle(id));
                full.extend(args);
                wrap_std_res(call_arrow(&mut self.arrow_registry, method, &full, span))
            }
            Value::ThreadHandle(id) | Value::TaskHandle(id) => {
                let mapped = match method {
                    "await" | "join" => "join",
                    other => other,
                };
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::ThreadHandle(id));
                full.extend(args);
                wrap_std_res(call_thread_basic(&mut self.thread_registry, mapped, full, span))
            }
            Value::ChannelHandle(id) => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::ChannelHandle(id));
                full.extend(args);
                wrap_std_res(call_thread_basic(&mut self.thread_registry, method, full, span))
            }
            Value::MutexHandle(id) => {
                let mapped = match method {
                    "get" | "lock" => "mutex_get",
                    "set" | "unlock" => "mutex_set",
                    other => other,
                };
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(Value::MutexHandle(id));
                full.extend(args);
                wrap_std_res(call_thread_basic(&mut self.thread_registry, mapped, full, span))
            }
            Value::BigNum { kind, raw } => match method {
                "to_string" => Ok(VmControl::Return(Value::String(raw))),
                "to_double" => {
                    wrap_std_res(call_bignum("to_double", vec![Value::BigNum { kind, raw }], span))
                }
                _ => {
                    let mapped = match (kind.as_str(), method) {
                        ("ratio", "add") => "ratio_add",
                        ("ratio", "sub") => "ratio_sub",
                        ("ratio", "mul") => "ratio_mul",
                        ("ratio", "div") => "ratio_div",
                        ("decimal", "add") => "decimal_add",
                        ("decimal", "sub") => "decimal_sub",
                        ("decimal", "mul") => "decimal_mul",
                        ("decimal", "div") => "decimal_div",
                        (_, m) => m,
                    };
                    let mut full = Vec::with_capacity(args.len() + 1);
                    full.push(Value::BigNum { kind, raw });
                    full.extend(args);
                    wrap_std_res(call_bignum(mapped, full, span))
                }
            },
            Value::Tuple(items) => match method {
                "__to_iter_array" => Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items))))),
                "len" => Ok(VmControl::Return(Value::Int(items.len() as i64))),
                "get" => {
                    let idx = args
                        .first()
                        .ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::TypeError,
                                "tuple->>get(i) ожидает индекс",
                                span,
                            )
                        })?
                        .as_i64(span)?;
                    if idx < 0 || (idx as usize) >= items.len() {
                        Ok(VmControl::Return(Value::OptionVal(None)))
                    } else {
                        Ok(VmControl::Return(Value::OptionVal(Some(Box::new(
                            items[idx as usize].clone(),
                        )))))
                    }
                }
                _ => {
                    if let Some(fn_idx) = self.find_impl_method("tuple", method) {
                        self.push_function_frame_ext(
                            fn_idx,
                            Some(("tuple".to_string(), Value::Tuple(items))),
                            arg_names,
                            args,
                            None,
                            span,
                        )
                    } else {
                        Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Неизвестный метод кортежа '{}'", method),
                            span,
                        })
                    }
                }
            },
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
                "__to_iter_array" => {
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(
                        arr.borrow().clone(),
                    )))))
                }
                "iter" => {
                    let id = self.iter_store.alloc_list(arr.borrow().clone());
                    Ok(VmControl::Return(Value::IterHandle(id)))
                }
                "len" => Ok(VmControl::Return(Value::Int(arr.borrow().len() as i64))),
                "is_empty" => Ok(VmControl::Return(Value::Bool(arr.borrow().is_empty()))),
                "first" => Ok(VmControl::Return(Value::OptionVal(
                    arr.borrow().first().cloned().map(Box::new),
                ))),
                "last" => Ok(VmControl::Return(Value::OptionVal(
                    arr.borrow().last().cloned().map(Box::new),
                ))),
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
                "join" => {
                    let sep = args.first().map(|v| v.to_string()).unwrap_or_default();
                    let parts: Vec<String> = arr.borrow().iter().map(|v| v.to_string()).collect();
                    Ok(VmControl::Return(Value::String(parts.join(&sep))))
                }
                "flatten" => {
                    let mut out = Vec::new();
                    for item in arr.borrow().iter() {
                        match item {
                            Value::Array(inner) => out.extend(inner.borrow().iter().cloned()),
                            Value::Tuple(inner) => out.extend(inner.iter().cloned()),
                            other => out.push(other.clone()),
                        }
                    }
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(out)))))
                }
                "enumerate" => {
                    let out: Vec<Value> = arr
                        .borrow()
                        .iter()
                        .enumerate()
                        .map(|(i, v)| Value::Tuple(vec![Value::Int(i as i64), v.clone()]))
                        .collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(out)))))
                }
                "zip" => {
                    let other_items: Vec<Value> = match args.into_iter().next() {
                        Some(Value::Array(o)) => o.borrow().clone(),
                        Some(Value::Tuple(t)) => t,
                        Some(Value::IterHandle(iid)) => {
                            self.iter_store.to_vec(iid).unwrap_or_default()
                        }
                        _ => Vec::new(),
                    };
                    let out: Vec<Value> = arr
                        .borrow()
                        .iter()
                        .cloned()
                        .zip(other_items)
                        .map(|(a, b)| Value::Tuple(vec![a, b]))
                        .collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(out)))))
                }
                "map" => {
                    require_arg_count(&args, 1, "array->>map", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        out.push(self.call_callable(cb.clone(), vec![item], span)?);
                    }
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(out)))))
                }
                "filter" => {
                    require_arg_count(&args, 1, "array->>filter", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    let mut out = Vec::new();
                    for item in items {
                        if self
                            .call_callable(cb.clone(), vec![item.clone()], span)?
                            .as_bool(span)?
                        {
                            out.push(item);
                        }
                    }
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(out)))))
                }
                "for_each" | "each" => {
                    require_arg_count(&args, 1, "array->>for_each", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    for item in items {
                        let _ = self.call_callable(cb.clone(), vec![item], span)?;
                    }
                    Ok(VmControl::Return(Value::Void))
                }
                "reduce" | "fold" => {
                    let items = arr.borrow().clone();
                    if args.len() == 2 {
                        let mut acc = args[0].clone();
                        let cb = args[1].clone();
                        for item in items {
                            acc = self.call_callable(cb.clone(), vec![acc, item], span)?;
                        }
                        Ok(VmControl::Return(acc))
                    } else if args.len() == 1 {
                        let cb = args[0].clone();
                        let mut it = items.into_iter();
                        let Some(mut acc) = it.next() else {
                            return Ok(VmControl::Fault {
                                error_type: "RuntimeError".to_string(),
                                message: "array->>reduce на пустом массиве без начального значения"
                                    .to_string(),
                                span,
                            });
                        };
                        for item in it {
                            acc = self.call_callable(cb.clone(), vec![acc, item], span)?;
                        }
                        Ok(VmControl::Return(acc))
                    } else {
                        Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "array->>reduce ожидает (init, fn) или (fn)",
                            span,
                        ))
                    }
                }
                "any" => {
                    require_arg_count(&args, 1, "array->>any", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    for item in items {
                        if self.call_callable(cb.clone(), vec![item], span)?.as_bool(span)? {
                            return Ok(VmControl::Return(Value::Bool(true)));
                        }
                    }
                    Ok(VmControl::Return(Value::Bool(false)))
                }
                "all" => {
                    require_arg_count(&args, 1, "array->>all", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    for item in items {
                        if !self.call_callable(cb.clone(), vec![item], span)?.as_bool(span)? {
                            return Ok(VmControl::Return(Value::Bool(false)));
                        }
                    }
                    Ok(VmControl::Return(Value::Bool(true)))
                }
                "find" => {
                    require_arg_count(&args, 1, "array->>find", span)?;
                    let cb = args.into_iter().next().unwrap();
                    let items = arr.borrow().clone();
                    for item in items {
                        if self
                            .call_callable(cb.clone(), vec![item.clone()], span)?
                            .as_bool(span)?
                        {
                            return Ok(VmControl::Return(Value::OptionVal(Some(Box::new(item)))));
                        }
                    }
                    Ok(VmControl::Return(Value::OptionVal(None)))
                }
                _ => {
                    if let Some(fn_idx) = self.find_impl_method("array", method) {
                        self.push_function_frame_ext(
                            fn_idx,
                            Some(("array".to_string(), Value::Array(arr))),
                            arg_names,
                            args,
                            None,
                            span,
                        )
                    } else {
                        Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Неизвестный метод массива '{}'", method),
                            span,
                        })
                    }
                }
            },
            Value::Bytes(bytes) => match method {
                "__to_iter_array" => {
                    let items: Vec<Value> = bytes.borrow().iter().copied().map(Value::Byte).collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items)))))
                }
                "iter" => {
                    let items: Vec<Value> = bytes.borrow().iter().copied().map(Value::Byte).collect();
                    let id = self.iter_store.alloc_list(items);
                    Ok(VmControl::Return(Value::IterHandle(id)))
                }
                "len" => Ok(VmControl::Return(Value::Int(bytes.borrow().len() as i64))),
                "is_empty" => Ok(VmControl::Return(Value::Bool(bytes.borrow().is_empty()))),
                "clear" => {
                    bytes.borrow_mut().clear();
                    Ok(VmControl::Return(Value::Void))
                }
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
                "__to_iter_array" | "entries" => {
                    let items: Vec<Value> = map
                        .borrow()
                        .iter()
                        .map(|(k, v)| Value::Tuple(vec![Value::String(k.clone()), v.clone()]))
                        .collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items)))))
                }
                "len" => Ok(VmControl::Return(Value::Int(map.borrow().len() as i64))),
                "is_empty" => Ok(VmControl::Return(Value::Bool(map.borrow().is_empty()))),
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
                "has" | "contains_key" => {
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
                "__to_iter_array" | "chars" => {
                    let items: Vec<Value> = s.chars().map(Value::Char).collect();
                    Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items)))))
                }
                "iter" => {
                    let items: Vec<Value> = s.chars().map(Value::Char).collect();
                    let id = self.iter_store.alloc_list(items);
                    Ok(VmControl::Return(Value::IterHandle(id)))
                }
                "len" => Ok(VmControl::Return(Value::Int(s.chars().count() as i64))),
                "is_empty" => Ok(VmControl::Return(Value::Bool(s.is_empty()))),
                "upper" => Ok(VmControl::Return(Value::String(s.to_uppercase()))),
                "lower" => Ok(VmControl::Return(Value::String(s.to_lowercase()))),
                "trim" => Ok(VmControl::Return(Value::String(s.trim().to_string()))),
                "trim_start" => Ok(VmControl::Return(Value::String(s.trim_start().to_string()))),
                "trim_end" => Ok(VmControl::Return(Value::String(s.trim_end().to_string()))),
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
                "find" => {
                    let needle = args.first().map(|v| v.to_string()).unwrap_or_default();
                    let pos = s
                        .find(&needle)
                        .map(|byte_idx| s[..byte_idx].chars().count() as i64);
                    Ok(VmControl::Return(Value::OptionVal(
                        pos.map(|p| Box::new(Value::Int(p))),
                    )))
                }
                "substring" | "slice" => {
                    let chars: Vec<char> = s.chars().collect();
                    let len = chars.len() as i64;
                    let st = args
                        .first()
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(0)
                        .max(0)
                        .min(len) as usize;
                    let en = args
                        .get(1)
                        .map(|v| v.as_i64(span))
                        .transpose()?
                        .unwrap_or(len)
                        .max(st as i64)
                        .min(len) as usize;
                    let sub: String = chars[st..en].iter().collect();
                    Ok(VmControl::Return(Value::String(sub)))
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
                "parse_int" => match s.trim().parse::<i64>() {
                    Ok(n) => Ok(VmControl::Return(Value::OptionVal(Some(Box::new(
                        Value::Int(n),
                    ))))),
                    Err(_) => Ok(VmControl::Return(Value::OptionVal(None))),
                },
                "parse_double" => match s.trim().parse::<f64>() {
                    Ok(n) => Ok(VmControl::Return(Value::OptionVal(Some(Box::new(
                        Value::Double(n),
                    ))))),
                    Err(_) => Ok(VmControl::Return(Value::OptionVal(None))),
                },
                "to_bytes" => Ok(VmControl::Return(Value::Bytes(Rc::new(RefCell::new(
                    s.into_bytes(),
                ))))),
                _ => {
                    if let Some(fn_idx) = self.find_impl_method("string", method) {
                        self.push_function_frame_ext(
                            fn_idx,
                            Some(("string".to_string(), Value::String(s))),
                            arg_names,
                            args,
                            None,
                            span,
                        )
                    } else {
                        Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: format!("Неизвестный метод строки '{}'", method),
                            span,
                        })
                    }
                }
            },
            v if is_int_value(&v) => {
                let tname = match &v {
                    Value::I8(_) => "i8",
                    Value::I16(_) => "i16",
                    Value::I32(_) => "i32",
                    Value::I64(_) => "i64",
                    Value::U8(_) => "u8",
                    Value::U16(_) => "u16",
                    Value::U32(_) => "u32",
                    Value::U64(_) => "u64",
                    Value::Byte(_) => "byte",
                    _ => "int",
                };
                if let Some(fn_idx) = self.find_impl_method(tname, method) {
                    return self.push_function_frame_ext(
                        fn_idx,
                        Some((tname.to_string(), v)),
                        arg_names,
                        args,
                        None,
                        span,
                    );
                }
                if tname != "int" {
                    if let Some(fn_idx) = self.find_impl_method("int", method) {
                        return self.push_function_frame_ext(
                            fn_idx,
                            Some(("int".to_string(), v)),
                            arg_names,
                            args,
                            None,
                            span,
                        );
                    }
                }
                eval_int_method(v, method, &args, span)
            }
            v @ Value::Double(_) | v @ Value::Float(_) => {
                let tname = if matches!(v, Value::Float(_)) {
                    "float"
                } else {
                    "double"
                };
                if let Some(fn_idx) = self.find_impl_method(tname, method) {
                    self.push_function_frame_ext(
                        fn_idx,
                        Some((tname.to_string(), v)),
                        arg_names,
                        args,
                        None,
                        span,
                    )
                } else {
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Неизвестный метод числа '{}'", method),
                        span,
                    })
                }
            }
            v @ Value::Bool(_) => {
                if let Some(fn_idx) = self.find_impl_method("bool", method) {
                    self.push_function_frame_ext(
                        fn_idx,
                        Some(("bool".to_string(), v)),
                        arg_names,
                        args,
                        None,
                        span,
                    )
                } else {
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Неизвестный метод bool '{}'", method),
                        span,
                    })
                }
            }
            v @ Value::Char(_) => {
                if let Some(fn_idx) = self.find_impl_method("char", method) {
                    self.push_function_frame_ext(
                        fn_idx,
                        Some(("char".to_string(), v)),
                        arg_names,
                        args,
                        None,
                        span,
                    )
                } else {
                    Ok(VmControl::Fault {
                        error_type: "RuntimeError".to_string(),
                        message: format!("Неизвестный метод char '{}'", method),
                        span,
                    })
                }
            }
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

    fn eval_iter_instance_method(
        &mut self,
        id: u64,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        match method {
            "__to_iter_array" | "collect" => {
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(items)))))
            }
            "next" => Ok(VmControl::Return(Value::OptionVal(
                self.iter_store.next(id).map(Box::new),
            ))),
            "len" | "count" => {
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                Ok(VmControl::Return(Value::Int(items.len() as i64)))
            }
            "take" => {
                require_arg_count(&args, 1, "iter->>take", span)?;
                let n = args[0].as_i64(span)?.max(0) as usize;
                let items: Vec<Value> = self
                    .iter_store
                    .to_vec(id)
                    .unwrap_or_default()
                    .into_iter()
                    .take(n)
                    .collect();
                let new_id = self.iter_store.alloc_list(items);
                Ok(VmControl::Return(Value::IterHandle(new_id)))
            }
            "skip" => {
                require_arg_count(&args, 1, "iter->>skip", span)?;
                let n = args[0].as_i64(span)?.max(0) as usize;
                let items: Vec<Value> = self
                    .iter_store
                    .to_vec(id)
                    .unwrap_or_default()
                    .into_iter()
                    .skip(n)
                    .collect();
                let new_id = self.iter_store.alloc_list(items);
                Ok(VmControl::Return(Value::IterHandle(new_id)))
            }
            "enumerate" => {
                let items: Vec<Value> = self
                    .iter_store
                    .to_vec(id)
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| Value::Tuple(vec![Value::Int(i as i64), v]))
                    .collect();
                let new_id = self.iter_store.alloc_list(items);
                Ok(VmControl::Return(Value::IterHandle(new_id)))
            }
            "map" => {
                require_arg_count(&args, 1, "iter->>map", span)?;
                let cb = args.into_iter().next().unwrap();
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.call_callable(cb.clone(), vec![item], span)?);
                }
                let new_id = self.iter_store.alloc_list(out);
                Ok(VmControl::Return(Value::IterHandle(new_id)))
            }
            "filter" => {
                require_arg_count(&args, 1, "iter->>filter", span)?;
                let cb = args.into_iter().next().unwrap();
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                let mut out = Vec::new();
                for item in items {
                    if self
                        .call_callable(cb.clone(), vec![item.clone()], span)?
                        .as_bool(span)?
                    {
                        out.push(item);
                    }
                }
                let new_id = self.iter_store.alloc_list(out);
                Ok(VmControl::Return(Value::IterHandle(new_id)))
            }
            "for_each" | "each" => {
                require_arg_count(&args, 1, "iter->>for_each", span)?;
                let cb = args.into_iter().next().unwrap();
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                for item in items {
                    let _ = self.call_callable(cb.clone(), vec![item], span)?;
                }
                Ok(VmControl::Return(Value::Void))
            }
            "reduce" | "fold" => {
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                if args.len() == 2 {
                    let mut acc = args[0].clone();
                    let cb = args[1].clone();
                    for item in items {
                        acc = self.call_callable(cb.clone(), vec![acc, item], span)?;
                    }
                    Ok(VmControl::Return(acc))
                } else if args.len() == 1 {
                    let cb = args[0].clone();
                    let mut it = items.into_iter();
                    let Some(mut acc) = it.next() else {
                        return Ok(VmControl::Fault {
                            error_type: "RuntimeError".to_string(),
                            message: "iter->>reduce на пустом итераторе без начального значения"
                                .to_string(),
                            span,
                        });
                    };
                    for item in it {
                        acc = self.call_callable(cb.clone(), vec![acc, item], span)?;
                    }
                    Ok(VmControl::Return(acc))
                } else {
                    Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "iter->>reduce ожидает (init, fn) или (fn)",
                        span,
                    ))
                }
            }
            "any" => {
                require_arg_count(&args, 1, "iter->>any", span)?;
                let cb = args.into_iter().next().unwrap();
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                for item in items {
                    if self.call_callable(cb.clone(), vec![item], span)?.as_bool(span)? {
                        return Ok(VmControl::Return(Value::Bool(true)));
                    }
                }
                Ok(VmControl::Return(Value::Bool(false)))
            }
            "all" => {
                require_arg_count(&args, 1, "iter->>all", span)?;
                let cb = args.into_iter().next().unwrap();
                let items = self.iter_store.to_vec(id).unwrap_or_default();
                for item in items {
                    if !self.call_callable(cb.clone(), vec![item], span)?.as_bool(span)? {
                        return Ok(VmControl::Return(Value::Bool(false)));
                    }
                }
                Ok(VmControl::Return(Value::Bool(true)))
            }
            _ => Ok(VmControl::Fault {
                error_type: "RuntimeError".to_string(),
                message: format!("Неизвестный метод итератора '{}'", method),
                span,
            }),
        }
    }

    fn call_thread_vm(
        &mut self,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<VmControl> {
        let extract_target =
            |val: &Value, span: Span| -> MlgResult<(String, Vec<(String, SendValue)>)> {
                match val {
                    Value::Closure {
                        fn_name, captures, ..
                    } => {
                        let mut send_caps = Vec::with_capacity(captures.len());
                        for (k, v) in captures {
                            send_caps.push((k.clone(), v.to_send_value(span)?));
                        }
                        Ok((fn_name.clone(), send_caps))
                    }
                    Value::FuncRef(fname) | Value::String(fname) => Ok((fname.clone(), Vec::new())),
                    other => Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Ожидалась функция или замыкание, получено '{}'", other),
                        span,
                    )),
                }
            };

        match method {
            "spawn" | "async_spawn" => {
                if args.is_empty() {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Thread->>{} ожидает функцию первым аргументом", method),
                        span,
                    ));
                }
                let (fn_name, send_caps) = extract_target(&args[0], span)?;
                let mut send_args = Vec::with_capacity(args.len() - 1);
                for a in &args[1..] {
                    send_args.push(a.to_send_value(span)?);
                }

                let child_mod = self.module.clone();
                let mut child_cfg = self.config.clone();
                child_cfg.capture_output = false;
                let shared = self.thread_registry.shared.clone();

                let handle = std::thread::Builder::new()
                    .name(format!("mlg-thread-{}", fn_name))
                    .stack_size(16 * 1024 * 1024)
                    .spawn(move || -> MlgResult<SendValue> {
                        let mut vm = build_vm(&child_mod, child_cfg, None, Some(shared))?;
                        let fn_idx = vm.lookup_fn_index(&fn_name).ok_or_else(|| {
                            Diagnostic::error(
                                ErrorKind::RuntimeError,
                                format!("Функция '{}' не найдена в дочернем потоке", fn_name),
                                span,
                            )
                        })?;
                        let cap_vals: Vec<(String, Value)> = send_caps
                            .into_iter()
                            .map(|(k, v)| (k, Value::from_send_value(v)))
                            .collect();
                        let run_args: Vec<Value> =
                            send_args.into_iter().map(Value::from_send_value).collect();
                        let ctrl = vm.exec_function_with_captures(
                            fn_idx,
                            if cap_vals.is_empty() {
                                None
                            } else {
                                Some(cap_vals)
                            },
                            run_args,
                            span,
                        )?;
                        match ctrl {
                            VmControl::Return(v) => v.to_send_value(span),
                            VmControl::None | VmControl::FramePushed => Ok(SendValue::Void),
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
                                format!("Поток завершился с exit({})", code),
                                span,
                            )),
                        }
                    })
                    .map_err(|e| {
                        Diagnostic::error(
                            ErrorKind::SystemError,
                            format!("Не удалось создать поток ОС: {}", e),
                            span,
                        )
                    })?;

                let id = self.thread_registry.register_thread(handle);
                if method == "async_spawn" {
                    Ok(VmControl::Return(Value::TaskHandle(id)))
                } else {
                    Ok(VmControl::Return(Value::ThreadHandle(id)))
                }
            }
            "parallel_map" => {
                require_arg_count(&args, 2, "Thread->>parallel_map", span)?;
                let items: Vec<SendValue> = match &args[0] {
                    Value::Array(rc) => {
                        let mut out = Vec::with_capacity(rc.borrow().len());
                        for v in rc.borrow().iter() {
                            out.push(v.to_send_value(span)?);
                        }
                        out
                    }
                    other => {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Thread->>parallel_map ожидает array первым аргументом, получено '{}'",
                                other
                            ),
                            span,
                        ));
                    }
                };
                if items.is_empty() {
                    return Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(
                        Vec::new(),
                    )))));
                }
                let (fn_name, send_caps) = extract_target(&args[1], span)?;
                let workers = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(2)
                    .min(items.len())
                    .max(1);
                let chunk_size = items.len().div_ceil(workers);
                let mut handles = Vec::new();

                for chunk in items.chunks(chunk_size) {
                    let chunk_owned = chunk.to_vec();
                    let child_mod = self.module.clone();
                    let mut child_cfg = self.config.clone();
                    child_cfg.capture_output = false;
                    let shared = self.thread_registry.shared.clone();
                    let fname = fn_name.clone();
                    let caps = send_caps.clone();

                    let h = std::thread::Builder::new()
                        .stack_size(16 * 1024 * 1024)
                        .spawn(move || -> MlgResult<Vec<SendValue>> {
                            let mut vm = build_vm(&child_mod, child_cfg, None, Some(shared))?;
                            let fn_idx = vm.lookup_fn_index(&fname).ok_or_else(|| {
                                Diagnostic::error(
                                    ErrorKind::RuntimeError,
                                    format!("Функция '{}' не найдена в parallel_map", fname),
                                    span,
                                )
                            })?;
                            let cap_vals: Vec<(String, Value)> = caps
                                .into_iter()
                                .map(|(k, v)| (k, Value::from_send_value(v)))
                                .collect();
                            let cap_opt = if cap_vals.is_empty() {
                                None
                            } else {
                                Some(cap_vals)
                            };
                            let mut out = Vec::with_capacity(chunk_owned.len());
                            for item in chunk_owned {
                                let v = Value::from_send_value(item);
                                match vm.exec_function_with_captures(
                                    fn_idx,
                                    cap_opt.clone(),
                                    vec![v],
                                    span,
                                )? {
                                    VmControl::Return(res) => out.push(res.to_send_value(span)?),
                                    VmControl::None | VmControl::FramePushed => {
                                        out.push(SendValue::Void)
                                    }
                                    VmControl::Fault {
                                        error_type,
                                        message,
                                        span,
                                    } => {
                                        return Err(Diagnostic::error(
                                            map_error_kind(&error_type),
                                            message,
                                            span,
                                        ));
                                    }
                                    VmControl::Exit(code) => {
                                        return Err(Diagnostic::error(
                                            ErrorKind::SystemError,
                                            format!("Поток parallel_map завершился с exit({})", code),
                                            span,
                                        ));
                                    }
                                }
                            }
                            Ok(out)
                        })
                        .map_err(|e| {
                            Diagnostic::error(
                                ErrorKind::SystemError,
                                format!("Ошибка создания рабочего потока parallel_map: {}", e),
                                span,
                            )
                        })?;
                    handles.push(h);
                }

                let mut collected = Vec::with_capacity(items.len());
                for h in handles {
                    match h.join() {
                        Ok(Ok(part)) => {
                            for sv in part {
                                collected.push(Value::from_send_value(sv));
                            }
                        }
                        Ok(Err(diag)) => return Err(diag),
                        Err(_) => {
                            return Err(Diagnostic::error(
                                ErrorKind::RuntimeError,
                                "Аварийное завершение рабочего потока parallel_map",
                                span,
                            ));
                        }
                    }
                }
                Ok(VmControl::Return(Value::Array(Rc::new(RefCell::new(
                    collected,
                )))))
            }
            _ => wrap_std_res(call_thread_basic(&mut self.thread_registry, method, args, span)),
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
        "LexError" => ErrorKind::LexError,
        "ParseError" => ErrorKind::ParseError,
        "PrologueError" => ErrorKind::PrologueError,
        "TerminatorMismatch" => ErrorKind::TerminatorMismatch,
        "MissingCostAnnotation" => ErrorKind::MissingCostAnnotation,
        "BudgetExceededError" => ErrorKind::BudgetExceededError,
        "MutabilityError" => ErrorKind::MutabilityError,
        "MemoryTierError" => ErrorKind::MemoryTierError,
        "PurityViolationError" => ErrorKind::PurityViolationError,
        "StackDepthFault" => ErrorKind::StackDepthFault,
        "InvariantViolationError" => ErrorKind::InvariantViolationError,
        "CastRequiredError" => ErrorKind::CastRequiredError,
        "ArenaError" => ErrorKind::ArenaError,
        "MissingSealErr" => ErrorKind::MissingSealErr,
        "TypeError" => ErrorKind::TypeError,
        "ClearanceError" => ErrorKind::ClearanceError,
        "VisibilityError" => ErrorKind::VisibilityError,
        "MathError" => ErrorKind::MathError,
        "SystemError" => ErrorKind::SystemError,
        "BytecodeError" => ErrorKind::BytecodeError,
        "IoError" => ErrorKind::IoError,
        "OverflowError" => ErrorKind::OverflowError,
        "ArchitectureError" => ErrorKind::ArchitectureError,
        "ConflictingArchitectureError" => ErrorKind::ConflictingArchitectureError,
        "UnwrapError" => ErrorKind::UnwrapError,
        "VersionError" => ErrorKind::VersionError,
        "AccessDenied" => ErrorKind::AccessDenied,
        "TraitError" => ErrorKind::TraitError,
        "TraitConflict" => ErrorKind::TraitConflict,
        "MemoryError" => ErrorKind::MemoryError,
        "PackageError" => ErrorKind::PackageError,
        "NetworkError" => ErrorKind::NetworkError,
        "AudioError" => ErrorKind::AudioError,
        "ArchiveError" => ErrorKind::ArchiveError,
        "ControlError" => ErrorKind::ControlError,
        "TimeoutError" => ErrorKind::TimeoutError,
        "FormatError" => ErrorKind::FormatError,
        "RegexError" => ErrorKind::RegexError,
        "DatabaseError" => ErrorKind::DatabaseError,
        "GuiError" => ErrorKind::GuiError,
        "ArrowError" => ErrorKind::ArrowError,
        "UnsupportedError" => ErrorKind::UnsupportedError,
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

fn iter_extract_vec(store: &IterStore, val: &Value, span: Span) -> MlgResult<Vec<Value>> {
    match val {
        Value::Array(arr) => Ok(arr.borrow().clone()),
        Value::Tuple(t) => Ok(t.clone()),
        Value::Bytes(b) => Ok(b.borrow().iter().copied().map(Value::Byte).collect()),
        Value::String(s) => Ok(s.chars().map(Value::Char).collect()),
        Value::Map(m) => Ok(m
            .borrow()
            .iter()
            .map(|(k, v)| Value::Tuple(vec![Value::String(k.clone()), v.clone()]))
            .collect()),
        Value::IterHandle(id) => Ok(store.to_vec(*id).unwrap_or_default()),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Значение '{}' не является итерируемым", other),
            span,
        )),
    }
}

fn call_iter(store: &mut IterStore, method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "range" | "range_inclusive" => {
            let inclusive = method == "range_inclusive";
            let (start, end, step) = match args.len() {
                1 => (0i64, args[0].as_i64(span)?, 1i64),
                2 => (args[0].as_i64(span)?, args[1].as_i64(span)?, 1i64),
                3 => (
                    args[0].as_i64(span)?,
                    args[1].as_i64(span)?,
                    args[2].as_i64(span)?,
                ),
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Iter->>{} ожидает 1..3 аргумента", method),
                        span,
                    ));
                }
            };
            if step == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Шаг в Iter->>range не может быть равен 0",
                    span,
                ));
            }
            let mut out = Vec::new();
            let mut cur = start;
            let max_cap = 1_000_000usize;
            while out.len() < max_cap {
                let valid = if step > 0 {
                    if inclusive {
                        cur <= end
                    } else {
                        cur < end
                    }
                } else if inclusive {
                    cur >= end
                } else {
                    cur > end
                };
                if !valid {
                    break;
                }
                out.push(Value::Int(cur));
                match cur.checked_add(step) {
                    Some(next) => cur = next,
                    None => break,
                }
            }
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
        "range_iter" | "lazy_range" => {
            let (start, end, step) = match args.len() {
                1 => (0i64, args[0].as_i64(span)?, 1i64),
                2 => (args[0].as_i64(span)?, args[1].as_i64(span)?, 1i64),
                3 => (
                    args[0].as_i64(span)?,
                    args[1].as_i64(span)?,
                    args[2].as_i64(span)?,
                ),
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Iter->>{} ожидает 1..3 аргумента", method),
                        span,
                    ));
                }
            };
            if step == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Шаг итератора диапазона не может быть равен 0",
                    span,
                ));
            }
            let id = store.alloc_range(start, end, false, step);
            Ok(Value::IterHandle(id))
        }
        "from_array" | "iter" | "new" => {
            require_arg_count(&args, 1, &format!("Iter->>{}", method), span)?;
            if let Value::IterHandle(id) = args[0] {
                return Ok(Value::IterHandle(id));
            }
            let items = iter_extract_vec(store, &args[0], span)?;
            let id = store.alloc_list(items);
            Ok(Value::IterHandle(id))
        }
        "empty" => {
            let id = store.alloc_list(Vec::new());
            Ok(Value::IterHandle(id))
        }
        "repeat" => {
            require_arg_count(&args, 2, "Iter->>repeat", span)?;
            let val = args[0].clone();
            let count = args[1].as_i64(span)?.max(0).min(1_000_000) as usize;
            let items = vec![val; count];
            let id = store.alloc_list(items);
            Ok(Value::IterHandle(id))
        }
        "enumerate" => {
            require_arg_count(&args, 1, "Iter->>enumerate", span)?;
            let items = iter_extract_vec(store, &args[0], span)?;
            let out: Vec<Value> = items
                .into_iter()
                .enumerate()
                .map(|(i, v)| Value::Tuple(vec![Value::Int(i as i64), v]))
                .collect();
            let id = store.alloc_list(out);
            Ok(Value::IterHandle(id))
        }
        "zip" => {
            require_arg_count(&args, 2, "Iter->>zip", span)?;
            let left = iter_extract_vec(store, &args[0], span)?;
            let right = iter_extract_vec(store, &args[1], span)?;
            let out: Vec<Value> = left
                .into_iter()
                .zip(right)
                .map(|(a, b)| Value::Tuple(vec![a, b]))
                .collect();
            let id = store.alloc_list(out);
            Ok(Value::IterHandle(id))
        }
        "chain" => {
            let mut out = Vec::new();
            for a in &args {
                out.extend(iter_extract_vec(store, a, span)?);
            }
            let id = store.alloc_list(out);
            Ok(Value::IterHandle(id))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Iter->>{}'", method),
            span,
        )),
    }
}

fn call_env(
    method: &str,
    args: Vec<Value>,
    _clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "get" => {
            require_arg_count(&args, 1, "Env->>get", span)?;
            let key = args[0].as_string(span)?;
            Ok(Value::OptionVal(
                std::env::var(&key).ok().map(|s| Box::new(Value::String(s))),
            ))
        }
        "has" => {
            require_arg_count(&args, 1, "Env->>has", span)?;
            let key = args[0].as_string(span)?;
            Ok(Value::Bool(std::env::var_os(&key).is_some()))
        }
        "keys" => {
            let keys: Vec<Value> = std::env::vars()
                .map(|(k, _)| Value::String(k))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(keys))))
        }
        "set" => {
            require_arg_count(&args, 2, "Env->>set", span)?;
            let key = args[0].as_string(span)?;
            let val = args[1].as_string(span)?;
            std::env::set_var(&key, &val);
            Ok(Value::Void)
        }
        "remove" => {
            require_arg_count(&args, 1, "Env->>remove", span)?;
            let key = args[0].as_string(span)?;
            std::env::remove_var(&key);
            Ok(Value::Void)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Env->>{}'", method),
            span,
        )),
    }
}

fn format_scientific(val: f64, prec: usize, upper: bool) -> String {
    if val == 0.0 {
        let zeros = if prec > 0 {
            format!(".{}", "0".repeat(prec))
        } else {
            String::new()
        };
        let e = if upper { 'E' } else { 'e' };
        return format!("0{}{}0", zeros, e);
    }
    let sign = if val.is_sign_negative() { "-" } else { "" };
    let abs = val.abs();
    let exp = abs.log10().floor() as i32;
    let mant = abs / 10f64.powi(exp);
    let factor = 10f64.powi(prec as i32);
    let rounded_mant = (mant * factor).round() / factor;
    let (final_mant, final_exp) = if rounded_mant >= 10.0 {
        (rounded_mant / 10.0, exp + 1)
    } else {
        (rounded_mant, exp)
    };
    let e = if upper { 'E' } else { 'e' };
    if prec == 0 {
        format!("{}{:.0}{}{}", sign, final_mant, e, final_exp)
    } else {
        format!("{}{:.*}{}{}", sign, prec, final_mant, e, final_exp)
    }
}

fn apply_align_pad(s: String, width: usize, align: Option<char>) -> String {
    let char_len = s.chars().count();
    if char_len >= width {
        return s;
    }
    let diff = width - char_len;
    match align.unwrap_or('<') {
        '>' => format!("{}{}", " ".repeat(diff), s),
        '^' => {
            let left = diff / 2;
            let right = diff - left;
            format!("{}{}{}", " ".repeat(left), s, " ".repeat(right))
        }
        _ => format!("{}{}", s, " ".repeat(diff)),
    }
}

fn format_value_with_spec(val: &Value, spec: Option<&str>, span: Span) -> MlgResult<String> {
    let Some(raw_spec) = spec else {
        return Ok(val.to_string());
    };
    if raw_spec.is_empty() {
        return Ok(val.to_string());
    }
    if !is_valid_format_spec(raw_spec) {
        return Err(Diagnostic::error(
            ErrorKind::FormatError,
            format!("Неверный спецификатор форматирования ':{}'", raw_spec),
            span,
        ));
    }

    let bytes = raw_spec.as_bytes();
    let mut i = 0usize;
    let align = if matches!(bytes[0], b'<' | b'>' | b'^') {
        i += 1;
        Some(bytes[0] as char)
    } else {
        None
    };
    let mut sign_plus = false;
    let mut alt_form = false;
    if i < bytes.len() && matches!(bytes[i], b'+' | b'-' | b'#') {
        match bytes[i] {
            b'+' => sign_plus = true,
            b'#' => alt_form = true,
            _ => {}
        }
        i += 1;
    }
    let zero_pad = if i < bytes.len() && bytes[i] == b'0' {
        i += 1;
        true
    } else {
        false
    };
    let w_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let width = if i > w_start {
        raw_spec[w_start..i].parse::<usize>().ok()
    } else {
        None
    };
    let precision = if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let p_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        raw_spec[p_start..i].parse::<usize>().ok()
    } else {
        None
    };
    let kind = if i < bytes.len() {
        Some(bytes[i] as char)
    } else {
        None
    };

    let is_numeric_val = is_int_value(val) || matches!(val, Value::Float(_) | Value::Double(_));
    let mut base_str = match kind {
        Some('x') | Some('X') | Some('b') | Some('o') | Some('d') => {
            let (neg, mag_u64): (bool, u64) = match val {
                Value::U64(u) => (false, *u),
                other => {
                    let n = other.as_i64(span)?;
                    (n < 0, n.unsigned_abs())
                }
            };
            let prefix_sign = if neg {
                "-"
            } else if sign_plus {
                "+"
            } else {
                ""
            };
            let (alt_prefix, digits) = match kind.unwrap() {
                'x' => (
                    if alt_form { "0x" } else { "" },
                    format!("{:x}", mag_u64),
                ),
                'X' => (
                    if alt_form { "0X" } else { "" },
                    format!("{:X}", mag_u64),
                ),
                'b' => (
                    if alt_form { "0b" } else { "" },
                    format!("{:b}", mag_u64),
                ),
                'o' => (
                    if alt_form { "0o" } else { "" },
                    format!("{:o}", mag_u64),
                ),
                _ => ("", format!("{}", mag_u64)),
            };
            if zero_pad && align.is_none() {
                if let Some(w) = width {
                    let plen = prefix_sign.len() + alt_prefix.len();
                    let pad = w.saturating_sub(plen + digits.len());
                    return Ok(format!(
                        "{}{}{}{}",
                        prefix_sign,
                        alt_prefix,
                        "0".repeat(pad),
                        digits
                    ));
                }
            }
            format!("{}{}{}", prefix_sign, alt_prefix, digits)
        }
        Some('f') => {
            let x = val.as_f64(span)?;
            let prec = precision.unwrap_or(6);
            let s = format!("{:.*}", prec, x);
            if sign_plus && !x.is_sign_negative() && !s.starts_with('+') {
                format!("+{}", s)
            } else {
                s
            }
        }
        Some('e') => {
            let x = val.as_f64(span)?;
            let prec = precision.unwrap_or(6);
            let s = format_scientific(x, prec, false);
            if sign_plus && !x.is_sign_negative() && !s.starts_with('+') {
                format!("+{}", s)
            } else {
                s
            }
        }
        Some('E') => {
            let x = val.as_f64(span)?;
            let prec = precision.unwrap_or(6);
            let s = format_scientific(x, prec, true);
            if sign_plus && !x.is_sign_negative() && !s.starts_with('+') {
                format!("+{}", s)
            } else {
                s
            }
        }
        Some('s') | None => {
            if let Some(prec) = precision {
                if matches!(val, Value::Float(_) | Value::Double(_)) || is_int_value(val) {
                    let x = val.as_f64(span)?;
                    let s = format!("{:.*}", prec, x);
                    if sign_plus && !x.is_sign_negative() {
                        format!("+{}", s)
                    } else {
                        s
                    }
                } else {
                    val.to_string().chars().take(prec).collect()
                }
            } else {
                let s = val.to_string();
                if sign_plus && is_numeric_val && !s.starts_with('-') && !s.starts_with('+') {
                    format!("+{}", s)
                } else {
                    s
                }
            }
        }
        _ => val.to_string(),
    };

    if zero_pad && align.is_none() && is_numeric_val {
        if let Some(w) = width {
            let char_len = base_str.chars().count();
            if char_len < w {
                let pad = w - char_len;
                if base_str.starts_with('-') || base_str.starts_with('+') {
                    let sign_ch = base_str.chars().next().unwrap();
                    let rest: String = base_str.chars().skip(1).collect();
                    base_str = format!("{}{}{}", sign_ch, "0".repeat(pad), rest);
                } else {
                    base_str = format!("{}{}", "0".repeat(pad), base_str);
                }
                return Ok(base_str);
            }
        }
    }

    if let Some(w) = width {
        let effective_align = align.or(if is_numeric_val { Some('>') } else { Some('<') });
        Ok(apply_align_pad(base_str, w, effective_align))
    } else {
        Ok(base_str)
    }
}

fn vm_value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::TraitObj { inner, .. }, other) | (other, Value::TraitObj { inner, .. }) => {
            vm_value_eq(inner, other)
        }
        (Value::Ptr(x), Value::Ptr(y)) => x == y,
        (Value::RuneInstance(ra), Value::RuneInstance(rb)) => Rc::ptr_eq(ra, rb),
        (Value::StructInstance(sa), Value::StructInstance(sb)) => {
            if Rc::ptr_eq(sa, sb) {
                return true;
            }
            let a_ref = sa.borrow();
            let b_ref = sb.borrow();
            a_ref.name == b_ref.name
                && a_ref.fields.len() == b_ref.fields.len()
                && a_ref.fields.iter().all(|(k, v)| {
                    b_ref
                        .fields
                        .get(k)
                        .map(|bv| vm_value_eq(v, bv))
                        .unwrap_or(false)
                })
        }
        (Value::FuncRef(fa), Value::FuncRef(fb)) => fa == fb,
        (
            Value::FaultObj {
                error_type: ea,
                message: ma,
            },
            Value::FaultObj {
                error_type: eb,
                message: mb,
            },
        ) => ea == eb && ma == mb,
        (
            Value::CollectionHandle { kind: ka, id: ia },
            Value::CollectionHandle { kind: kb, id: ib },
        ) => ka == kb && ia == ib,
        (Value::IterHandle(ia), Value::IterHandle(ib)) => ia == ib,
        (Value::ThreadHandle(ia), Value::ThreadHandle(ib)) => ia == ib,
        (Value::TaskHandle(ia), Value::TaskHandle(ib)) => ia == ib,
        (Value::ChannelHandle(ia), Value::ChannelHandle(ib)) => ia == ib,
        (Value::MutexHandle(ia), Value::MutexHandle(ib)) => ia == ib,
        (Value::MmapHandle(ia), Value::MmapHandle(ib)) => ia == ib,
        (Value::RegexHandle(ia), Value::RegexHandle(ib)) => ia == ib,
        (Value::RngHandle(ia), Value::RngHandle(ib)) => ia == ib,
        _ => a.value_eq(b),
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
        "void" => Value::Void,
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
    if let (Value::Ptr(a), Value::Ptr(b)) = (&lv, &rv) {
        return match op {
            BinOp::Eq => Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => Ok(Ok(Value::Bool(a != b))),
            BinOp::Lt => Ok(Ok(Value::Bool(a < b))),
            BinOp::Le => Ok(Ok(Value::Bool(a <= b))),
            BinOp::Gt => Ok(Ok(Value::Bool(a > b))),
            BinOp::Ge => Ok(Ok(Value::Bool(a >= b))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Недопустимый оператор для ptr",
                span,
            )),
        };
    }

    if let (Value::String(a), Value::String(b)) = (&lv, &rv) {
        return match op {
            BinOp::Eq => Ok(Ok(Value::Bool(a == b))),
            BinOp::Ne => Ok(Ok(Value::Bool(a != b))),
            BinOp::Lt => Ok(Ok(Value::Bool(a < b))),
            BinOp::Le => Ok(Ok(Value::Bool(a <= b))),
            BinOp::Gt => Ok(Ok(Value::Bool(a > b))),
            BinOp::Ge => Ok(Ok(Value::Bool(a >= b))),
            _ => Err(Diagnostic::error(
                ErrorKind::TypeError,
                "Недопустимый оператор для string",
                span,
            )),
        };
    }

    let is_num = |v: &Value| is_int_value(v) || matches!(v, Value::Float(_) | Value::Double(_));
    if matches!(op, BinOp::Eq | BinOp::Ne) && !(is_num(&lv) && is_num(&rv)) {
        let eq = vm_value_eq(&lv, &rv);
        return Ok(Ok(Value::Bool(if op == BinOp::Eq { eq } else { !eq })));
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
    use crate::typecheck;

    fn run_checked_vm(src: &str, cfg: VmConfig) -> VmExecutionResult {
        let toks = tokenize(src).unwrap();
        let prog = Parser::new(toks).parse_program().unwrap();
        let rep = typecheck::check_program(&prog);
        assert!(
            !rep.has_errors(),
            "Ошибки проверки типов: {:?}",
            rep.diagnostics
        );
        let module = compile_to_bytecode(&prog, rep.total_cost);
        execute_bytecode_with_config(&module, cfg).unwrap()
    }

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

    #[test]
    fn test_vm_struct_impl_named_and_default_args() {
        let src = r#"
#[lang(3.4)]
forge::entry["struct_impl_named"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(100)]

open struct Point {
    x: int;
    y: int := 10;
}

impl Point {
    open seal[purity: pure, depth: 4] sum(): int <{
        seal_return self.x + self.y;
    }> ::end[sum];
}

seal[purity: pure, depth: 4] calc(in a: int, in b: int := 5, in c: int := 2): int <{
    seal_return a * b + c;
}> ::end[calc];

open<imm> p: Point := Point { x: 7 } ~cost(1) ~mem(heap);
open<imm> r1: int := calc(3) ~cost(1) ~mem(stack);
open<imm> r2: int := calc(c: 10, a: 2) ~cost(1) ~mem(stack);
System->>echoln("{p.sum()}:{r1}:{r2}");
"#;
        let res = run_checked_vm(
            src,
            VmConfig {
                capture_output: true,
                ..VmConfig::default()
            },
        );
        assert_eq!(res.stdout.trim(), "17:17:20");
    }

    #[test]
    fn test_vm_enum_match_patterns_tuples_and_format_interp() {
        let src = r#"
#[lang(3.4)]
forge::entry["enum_match_fmt"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(100)]

open enum Shape {
    Unit,
    Circle(r: int),
    Rect(w: int, h: int),
}

seal[purity: pure, depth: 4] describe(in s: Shape): string <{
    match (s) {
        case Shape::Unit => <{ seal_return "unit"; }>
        case Shape::Circle(rad) => <{ seal_return "c:{rad:04x}"; }>
        case Shape::Rect(w, h) => <{ seal_return "r:{w}x{h}"; }>
    }
    seal_return "other";
}> ::end[describe];

open<imm> pair: (int, string) := (42, "ok") ~cost(1) ~mem(heap);
open<imm> same: bool := pair == (42, "ok") ~cost(1) ~mem(stack);
open<imm> n: int := 26 ~cost(1) ~mem(stack);
open<imm> c: Shape := Shape::Circle(n) ~cost(1) ~mem(heap);
System->>echoln("{describe(c)}|same={same}|pi={3.14159:.2f}");
"#;
        let res = run_checked_vm(
            src,
            VmConfig {
                capture_output: true,
                ..VmConfig::default()
            },
        );
        assert_eq!(res.stdout.trim(), "c:001a|same=true|pi=3.14");
    }

    #[test]
    fn test_vm_closures_array_hofs_iter_and_collections() {
        let src = r#"
#[lang(3.4)]
forge::entry["closures_hofs"];
vault<Program@1.0, System@1.0, Set@1.0, Iter@1.0>::bind;
#[clearance(user)]
#[budget(150)]

open<imm> factor: int := 3 ~cost(1) ~mem(stack);
open<imm> nums: array<int> := Iter->>range(1, 5) ~cost(1) ~mem(heap);
open<imm> scaled: array<int> := nums->>map((x: int) => x * factor) ~cost(1) ~mem(heap);
open<imm> evens: array<int> := scaled->>filter((x: int) => x % 2 == 0) ~cost(1) ~mem(heap);
open<imm> total: int := evens->>reduce(0, (acc: int, x: int) => acc + x) ~cost(1) ~mem(stack);

open<mut> s: set<int> := Set->>new([10, 20, 10]) ~cost(1) ~mem(heap);
open<mut> idx_sum: int := 0 ~cost(1) ~mem(stack);
loopforge#each ((i, v) in nums->>enumerate()) <{
    idx_sum := idx_sum + i + v;
}> ::end[loopforge];

System->>echoln("total={total}|set={s->>len()}|idx={idx_sum}");
"#;
        let res = run_checked_vm(
            src,
            VmConfig {
                capture_output: true,
                ..VmConfig::default()
            },
        );
        assert_eq!(res.stdout.trim(), "total=18|set=2|idx=16");
    }

    #[test]
    fn test_vm_defer_lifo_and_unsafe_mem_env() {
        let src = r#"
#[lang(3.4)]
forge::entry["defer_mem_env"];
vault<Program@1.0, System@1.0, Mem@1.0, Env@1.0>::bind;
#[clearance(kernel)]
#[budget(150)]

open<mut> trace: string := "" ~cost(1) ~mem(heap);
seal[purity: io, depth: 4] run_defer(): void <{
    defer <{ trace := trace + "1"; }>
    defer <{ trace := trace + "2"; }>
    trace := trace + "body-";
}> ::end[run_defer];

run_defer();

unsafe <{
    open<imm> p: ptr := Mem->>alloc(16) ~cost(1) ~mem(stack);
    Mem->>write_i64(p, 0, 98765);
    open<imm> v: int := Mem->>read_i64(p, 0) ~cost(1) ~mem(stack);
    Mem->>free(p);
    trace := trace + "|mem={v}";
}> ::end[unsafe];

Env->>set("MLG_TEST_ENV", "ready");
open<imm> env_v: string := Env->>get("MLG_TEST_ENV")->>unwrap_or("none") ~cost(1) ~mem(heap);
Env->>remove("MLG_TEST_ENV");
System->>echoln("{trace}|env={env_v}");
"#;
        let res = run_checked_vm(
            src,
            VmConfig {
                capture_output: true,
                ..VmConfig::default()
            },
        );
        assert_eq!(res.stdout.trim(), "body-21|mem=98765|env=ready");
        assert!(
            res.warnings.is_empty(),
            "Не должно быть предупреждений об утечках памяти: {:?}",
            res.warnings
        );
    }

    #[test]
    fn test_vm_thread_spawn_and_join() {
        let src = r#"
#[lang(3.4)]
forge::entry["thread_vm"];
vault<Program@1.0, System@1.0, Thread@1.0>::bind;
#[clearance(user)]
#[budget(150)]

seal[purity: pure, depth: 4] square(in x: int): int <{
    seal_return x * x;
}> ::end[square];

open<imm> h: ThreadHandle := Thread->>spawn(square, 9) ~cost(1) ~mem(heap);
open<imm> ans: int := h->>join()->>unwrap() ~cost(1) ~mem(stack);
System->>echoln("sq={ans}");
"#;
        let res = run_checked_vm(
            src,
            VmConfig {
                capture_output: true,
                ..VmConfig::default()
            },
        );
        assert_eq!(res.stdout.trim(), "sq=81");
    }
}
