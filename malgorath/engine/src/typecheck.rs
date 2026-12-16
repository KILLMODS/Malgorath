use crate::ast::*;
use crate::error::{suggest_similar, ClearanceLevel, Diagnostic, ErrorKind, Severity, Span};
use crate::layout::type_size_align;
use malgorath_win::validate_vault_architectures;
use malgorath_win32::{HostArchCaps, TargetArch};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct CostEntry {
    pub label: String,
    pub line: usize,
    pub cost: u64,
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub diagnostics: Vec<Diagnostic>,
    pub cost_entries: Vec<CostEntry>,
    pub total_cost: u64,
    pub budget: u64,
}

impl CheckReport {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

#[derive(Debug, Clone)]
struct VarBindingInfo {
    ty: MlgType,
    mutability: Mutability,
}

const BUILTIN_MODULES: &[&str] = &[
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

struct TypeChecker<'a> {
    program: &'a Program,
    runes: HashMap<String, &'a RuneDef>,
    seals: HashMap<String, &'a SealDef>,
    enums: HashMap<String, EnumDef>,
    structs: HashMap<String, StructDef>,
    consts: HashMap<String, MlgType>,
    type_aliases: HashMap<String, TypeAliasDef>,
    traits: HashMap<String, TraitDef>,
    impls: Vec<ImplDef>,
    trait_impl_pairs: HashSet<(String, String)>,
    namespaces: HashMap<String, NamespaceDef>,
    bound_modules: HashSet<String>,
    scopes: Vec<HashMap<String, VarBindingInfo>>,
    diagnostics: Vec<Diagnostic>,
    cost_entries: Vec<CostEntry>,
    total_cost: u64,
    current_rune: Option<String>,
    current_clearance: ClearanceLevel,
    current_seal_has_explicit_clearance: bool,
    current_purity: PurityLevel,
    current_return_type: Option<MlgType>,
    loop_labels: Vec<Option<String>>,
    arena_depth: usize,
    unsafe_depth: usize,
    active_generics: HashMap<String, Vec<String>>,
}

pub fn check_program(program: &Program) -> CheckReport {
    check_program_with_arch(program, TargetArch::Auto, HostArchCaps::detect())
}

pub fn check_program_with_arch(
    program: &Program,
    target_arch: TargetArch,
    host_caps: HostArchCaps,
) -> CheckReport {
    let mut runes = HashMap::new();
    let mut seals = HashMap::new();
    let mut enums = HashMap::new();
    let mut structs = HashMap::new();
    let mut consts = HashMap::new();
    let mut type_aliases = HashMap::new();
    let mut traits = HashMap::new();
    let mut impls = Vec::new();
    let mut trait_impl_pairs = HashSet::new();
    let mut namespaces = HashMap::new();
    let mut bound_modules = HashSet::new();
    let mut arch_libs = Vec::new();
    let mut diagnostics = Vec::new();

    for b in &program.bindings {
        bound_modules.insert(b.module.clone());
        arch_libs.push(b.module.clone());
    }
    for u in &program.uses {
        if let Some(root) = u.path.first() {
            bound_modules.insert(root.clone());
        }
    }

    for item in &program.items {
        match item {
            TopLevelItem::Rune(r) => {
                runes.insert(r.name.clone(), r);
            }
            TopLevelItem::Seal(s) => {
                seals.insert(s.name.clone(), s);
            }
            TopLevelItem::Enum(e) => {
                enums.insert(e.name.clone(), e.clone());
            }
            TopLevelItem::Struct(s) => {
                structs.insert(s.name.clone(), s.clone());
            }
            TopLevelItem::Const(c) => {
                consts.insert(c.name.clone(), c.ty.clone());
            }
            TopLevelItem::TypeAlias(ta) => {
                type_aliases.insert(ta.name.clone(), ta.clone());
            }
            TopLevelItem::Trait(tr) => {
                traits.insert(tr.name.clone(), tr.clone());
            }
            TopLevelItem::Impl(im) => {
                if let Some(ref tn) = im.trait_name {
                    let pair = (tn.clone(), im.target_type.clone());
                    if !trait_impl_pairs.insert(pair) {
                        diagnostics.push(Diagnostic::error_with_details(
                            "E030",
                            ErrorKind::TraitConflict,
                            format!(
                                "Повторная реализация интерфейса '{}' для типа '{}'",
                                tn, im.target_type
                            ),
                            "Удалите дублирующий блок impl Trait for Type.",
                            im.span,
                        ));
                    }
                }
                impls.push(im.clone());
            }
            TopLevelItem::Namespace(ns) => {
                namespaces.insert(ns.name.clone(), ns.clone());
                for sub in &ns.items {
                    match sub {
                        TopLevelItem::Enum(e) => {
                            let mut q = e.clone();
                            q.name = format!("{}::{}", ns.name, e.name);
                            enums.insert(q.name.clone(), q);
                        }
                        TopLevelItem::Struct(s) => {
                            let mut q = s.clone();
                            q.name = format!("{}::{}", ns.name, s.name);
                            structs.insert(q.name.clone(), q);
                        }
                        TopLevelItem::Const(c) => {
                            consts.insert(format!("{}::{}", ns.name, c.name), c.ty.clone());
                        }
                        TopLevelItem::TypeAlias(ta) => {
                            let mut q = ta.clone();
                            q.name = format!("{}::{}", ns.name, ta.name);
                            type_aliases.insert(q.name.clone(), q);
                        }
                        _ => {}
                    }
                }
            }
            TopLevelItem::Use(u) => {
                if let Some(root) = u.path.first() {
                    bound_modules.insert(root.clone());
                }
            }
            TopLevelItem::Include(_) | TopLevelItem::Stmt(_) => {}
        }
    }

    if program.lang_version != "3.4" {
        diagnostics.push(Diagnostic::warning(
            format!(
                "[W001] Версия языка '#[lang({})]' устарела; рекомендуется обновить до '#[lang(3.4)]' (malgo-raf --migrate)",
                program.lang_version
            ),
            program.entry_span,
        ));
    }

    if let Err(arch_err) =
        validate_vault_architectures(&arch_libs, target_arch, host_caps, program.entry_span)
    {
        diagnostics.push(arch_err);
    }

    let mut tc = TypeChecker {
        program,
        runes,
        seals,
        enums,
        structs,
        consts,
        type_aliases,
        traits,
        impls,
        trait_impl_pairs,
        namespaces,
        bound_modules,
        scopes: vec![HashMap::new()],
        diagnostics,
        cost_entries: Vec::new(),
        total_cost: 0,
        current_rune: None,
        current_clearance: program.file_clearance,
        current_seal_has_explicit_clearance: true,
        current_purity: PurityLevel::Sys,
        current_return_type: None,
        loop_labels: Vec::new(),
        arena_depth: 0,
        unsafe_depth: 0,
        active_generics: HashMap::new(),
    };

    tc.check_all();

    if tc.total_cost > program.budget {
        tc.diagnostics.push(Diagnostic::error_with_details(
            "E006",
            ErrorKind::BudgetExceededError,
            format!(
                "Суммарная стоимость программы ~cost({}) превышает заявленный лимит #[budget({})]",
                tc.total_cost, program.budget
            ),
            format!(
                "Увеличьте лимит до #[budget({})] или уменьшите ~cost(...) тяжёлых операций.",
                tc.total_cost
            ),
            program.budget_span,
        ));
    }

    CheckReport {
        diagnostics: tc.diagnostics,
        cost_entries: tc.cost_entries,
        total_cost: tc.total_cost,
        budget: program.budget,
    }
}

impl<'a> TypeChecker<'a> {
    /// RAII-обёртка области видимости: гарантирует вызов `pop()` даже при раннем выходе.
    fn with_scope<R, F: FnOnce(&mut Self) -> R>(&mut self, f: F) -> R {
        self.scopes.push(HashMap::new());
        let res = f(self);
        self.scopes.pop();
        res
    }

    fn declare_var(&mut self, name: String, ty: MlgType, mutability: Mutability) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, VarBindingInfo { ty, mutability });
        }
    }

    fn lookup_var(&self, name: &str) -> Option<VarBindingInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info.clone());
            }
        }
        None
    }

    fn known_ident_candidates(&self) -> Vec<String> {
        let mut out = Vec::new();
        for scope in &self.scopes {
            for k in scope.keys() {
                out.push(k.clone());
            }
        }
        for k in self.seals.keys() {
            out.push(k.clone());
        }
        for k in self.runes.keys() {
            out.push(k.clone());
        }
        for k in self.structs.keys() {
            out.push(k.clone());
        }
        for k in self.enums.keys() {
            out.push(k.clone());
        }
        for k in self.consts.keys() {
            out.push(k.clone());
        }
        for k in self.traits.keys() {
            out.push(k.clone());
        }
        for k in self.namespaces.keys() {
            out.push(k.clone());
        }
        for m in BUILTIN_MODULES {
            out.push((*m).to_string());
        }
        out
    }

    fn normalize_generic_type(&self, ty: &MlgType) -> MlgType {
        match ty {
            MlgType::Rune(name) | MlgType::Struct(name) if self.active_generics.contains_key(name) => {
                MlgType::Generic(name.clone())
            }
            MlgType::Array(inner) => MlgType::Array(Box::new(self.normalize_generic_type(inner))),
            MlgType::Tuple(elems) => {
                MlgType::Tuple(elems.iter().map(|t| self.normalize_generic_type(t)).collect())
            }
            MlgType::Option(inner) => MlgType::Option(Box::new(self.normalize_generic_type(inner))),
            MlgType::Result(o, e) => MlgType::Result(
                Box::new(self.normalize_generic_type(o)),
                Box::new(self.normalize_generic_type(e)),
            ),
            MlgType::Map(k, v) => MlgType::Map(
                Box::new(self.normalize_generic_type(k)),
                Box::new(self.normalize_generic_type(v)),
            ),
            MlgType::Set(inner) => MlgType::Set(Box::new(self.normalize_generic_type(inner))),
            MlgType::Stack(inner) => MlgType::Stack(Box::new(self.normalize_generic_type(inner))),
            MlgType::Queue(inner) => MlgType::Queue(Box::new(self.normalize_generic_type(inner))),
            MlgType::Deque(inner) => MlgType::Deque(Box::new(self.normalize_generic_type(inner))),
            MlgType::Heap(inner) => MlgType::Heap(Box::new(self.normalize_generic_type(inner))),
            MlgType::LinkedList(inner) => {
                MlgType::LinkedList(Box::new(self.normalize_generic_type(inner)))
            }
            MlgType::SortedMap(k, v) => MlgType::SortedMap(
                Box::new(self.normalize_generic_type(k)),
                Box::new(self.normalize_generic_type(v)),
            ),
            MlgType::FnType {
                params,
                ret,
                purity,
                clearance,
            } => MlgType::FnType {
                params: params.iter().map(|t| self.normalize_generic_type(t)).collect(),
                ret: Box::new(self.normalize_generic_type(ret)),
                purity: *purity,
                clearance: *clearance,
            },
            other => other.clone(),
        }
    }

    fn normalize_type_with_defs(&self, ty: &MlgType) -> MlgType {
        let mut visited = HashSet::new();
        self.normalize_type_inner(ty, &mut visited)
    }

    fn normalize_type_inner(&self, ty: &MlgType, visited: &mut HashSet<String>) -> MlgType {
        match ty {
            MlgType::Rune(name) => {
                if self.active_generics.contains_key(name) {
                    return MlgType::Generic(name.clone());
                }
                if let Some(ta) = self.type_aliases.get(name) {
                    if visited.insert(name.clone()) {
                        return self.normalize_type_inner(&ta.target, visited);
                    }
                }
                if self.structs.contains_key(name) {
                    MlgType::Struct(name.clone())
                } else if self.enums.contains_key(name) {
                    MlgType::Enum(name.clone())
                } else if self.traits.contains_key(name) {
                    MlgType::TraitObj(name.clone())
                } else {
                    MlgType::Rune(name.clone())
                }
            }
            MlgType::Tuple(elems) => MlgType::Tuple(
                elems
                    .iter()
                    .map(|e| self.normalize_type_inner(e, visited))
                    .collect(),
            ),
            MlgType::Array(inner) => {
                MlgType::Array(Box::new(self.normalize_type_inner(inner, visited)))
            }
            MlgType::Option(inner) => {
                MlgType::Option(Box::new(self.normalize_type_inner(inner, visited)))
            }
            MlgType::Result(o, e) => MlgType::Result(
                Box::new(self.normalize_type_inner(o, visited)),
                Box::new(self.normalize_type_inner(e, visited)),
            ),
            MlgType::Map(k, v) => MlgType::Map(
                Box::new(self.normalize_type_inner(k, visited)),
                Box::new(self.normalize_type_inner(v, visited)),
            ),
            other => self.normalize_generic_type(other),
        }
    }

    fn has_trait_impl(&self, ty_name: &str, trait_name: &str) -> bool {
        if matches!(
            trait_name,
            "numeric" | "comparable" | "Debug" | "Display" | "Clone" | "Eq" | "Ord"
        ) && self.is_builtin_trait_satisfied(ty_name, trait_name)
        {
            return true;
        }
        if self
            .trait_impl_pairs
            .contains(&(trait_name.to_string(), ty_name.to_string()))
        {
            return true;
        }
        // Наследование rune
        let mut cur = ty_name;
        let mut seen = HashSet::new();
        while let Some(r) = self.runes.get(cur) {
            if let Some(ref parent) = r.parent {
                if self
                    .trait_impl_pairs
                    .contains(&(trait_name.to_string(), parent.clone()))
                {
                    return true;
                }
                if !seen.insert(parent.clone()) {
                    break;
                }
                cur = parent;
            } else {
                break;
            }
        }
        false
    }

    fn is_builtin_trait_satisfied(&self, ty_name: &str, trait_name: &str) -> bool {
        let is_prim_num = matches!(
            ty_name,
            "int" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "float" | "double" | "byte"
        );
        match trait_name {
            "numeric" => is_prim_num || matches!(ty_name, "bigint" | "ratio" | "decimal"),
            "comparable" | "Eq" | "Ord" => {
                is_prim_num || matches!(ty_name, "string" | "char" | "bool" | "bigint" | "ratio" | "decimal")
            }
            "Display" | "Debug" | "Clone" => {
                is_prim_num
                    || matches!(
                        ty_name,
                        "string" | "char" | "bool" | "vector2" | "vector3" | "complex" | "bytes"
                    )
            }
            _ => false,
        }
    }

    fn type_satisfies_bound(&self, ty: &MlgType, bound: &str) -> bool {
        if *ty == MlgType::Any || matches!(ty, MlgType::Generic(_)) {
            return true;
        }
        match bound {
            "numeric" => ty.is_numeric(),
            "comparable" => ty.is_comparable(),
            other => {
                let tname = ty.display_name();
                self.has_trait_impl(&tname, other)
            }
        }
    }

    fn is_descendant(&self, child: &str, ancestor: &str) -> bool {
        if child == ancestor {
            return true;
        }
        let mut cur = child;
        let mut visited = HashSet::new();
        while let Some(r) = self.runes.get(cur) {
            if let Some(ref parent) = r.parent {
                if parent == ancestor {
                    return true;
                }
                if !visited.insert(parent.clone()) {
                    break;
                }
                cur = parent;
            } else {
                break;
            }
        }
        false
    }

    fn check_all(&mut self) {
        if self.bound_modules.contains("OS") && self.program.file_clearance < ClearanceLevel::Root {
            self.diagnostics.push(Diagnostic::error_with_details(
                "E028",
                ErrorKind::AccessDenied,
                malgorath_os::ROOT_ACCESS_DENIED_MSG,
                "Запустите программу от имени администратора (root) и добавьте #[clearance(root)] в заголовок файла.",
                self.program.entry_span,
            ));
        }

        let mut top_consts = Vec::new();
        let mut top_enums = Vec::new();
        let mut top_structs = Vec::new();
        let mut top_traits = Vec::new();
        let mut top_impls = Vec::new();
        let mut top_namespaces = Vec::new();
        for item in &self.program.items {
            match item {
                TopLevelItem::Const(c) => top_consts.push(c.clone()),
                TopLevelItem::Enum(e) => top_enums.push(e.clone()),
                TopLevelItem::Struct(s) => top_structs.push(s.clone()),
                TopLevelItem::Trait(t) => top_traits.push(t.clone()),
                TopLevelItem::Impl(im) => top_impls.push(im.clone()),
                TopLevelItem::Namespace(ns) => top_namespaces.push(ns.clone()),
                _ => {}
            }
        }
        for e in &top_enums {
            self.check_enum(e);
        }
        for s in &top_structs {
            self.check_struct(s);
        }
        for c in &top_consts {
            self.check_const(c);
        }
        for tr in &top_traits {
            self.check_trait(tr);
        }
        for im in &top_impls {
            self.check_impl(im);
        }
        for ns in &top_namespaces {
            self.check_namespace(ns);
        }

        let rune_list: Vec<&RuneDef> = self.runes.values().copied().collect();
        for r in rune_list {
            self.check_rune(r);
        }

        let seal_list: Vec<&SealDef> = self.seals.values().copied().collect();
        for s in seal_list {
            self.check_seal(s, None);
        }

        for item in &self.program.items {
            if let TopLevelItem::Stmt(st) = item {
                self.check_stmt(st);
            }
        }
    }

    fn check_trait(&mut self, tr: &TraitDef) {
        for sup in &tr.super_traits {
            if !self.traits.contains_key(sup)
                && !matches!(sup.as_str(), "Eq" | "Ord" | "Clone" | "Display" | "Debug" | "numeric" | "comparable")
            {
                self.diagnostics.push(Diagnostic::error_with_details(
                    "E029",
                    ErrorKind::TraitError,
                    format!("Неизвестный базовый интерфейс '{}' в trait '{}'", sup, tr.name),
                    "Объявите базовый trait выше в файле или подключите модуль.",
                    tr.span,
                ));
            }
        }
        let mut seen_methods = HashSet::new();
        for m in &tr.methods {
            if !seen_methods.insert(m.name.clone()) {
                self.diagnostics.push(Diagnostic::error_with_details(
                    "E030",
                    ErrorKind::TraitConflict,
                    format!("Дублирующийся метод '{}' в trait '{}'", m.name, tr.name),
                    "Удалите или переименуйте дублирующийся метод в интерфейсе.",
                    m.span,
                ));
            }
            if let Some(ref body) = m.default_body {
                let prev_ret = self.current_return_type.clone();
                let prev_purity = self.current_purity;
                self.current_return_type = Some(self.normalize_type_with_defs(&m.return_type));
                self.current_purity = m.purity;
                self.with_scope(|tc| {
                    tc.declare_var("self".to_string(), MlgType::Any, Mutability::Imm);
                    for p in &m.params {
                        let pty = tc.normalize_type_with_defs(&p.ty);
                        tc.declare_var(p.name.clone(), pty, Mutability::Imm);
                    }
                    for st in body {
                        tc.check_stmt(st);
                    }
                });
                self.current_return_type = prev_ret;
                self.current_purity = prev_purity;
            }
        }
    }

    fn check_impl(&mut self, im: &ImplDef) {
        let prev_generics = self.active_generics.clone();
        for gp in &im.type_params {
            let mut b = gp.bounds.clone();
            if let Some(ref single) = gp.bound {
                if !b.contains(single) {
                    b.push(single.clone());
                }
            }
            self.active_generics.insert(gp.name.clone(), b);
        }

        if let Some(ref tname) = im.trait_name {
            if let Some(tr) = self.traits.get(tname).cloned() {
                let mut impl_methods: HashMap<String, &SealDef> = HashMap::new();
                for m in &im.methods {
                    if impl_methods.insert(m.name.clone(), m).is_some() {
                        self.diagnostics.push(Diagnostic::error_with_details(
                            "E030",
                            ErrorKind::TraitConflict,
                            format!(
                                "Повторная реализация метода '{}' в impl {} for {}",
                                m.name, tname, im.target_type
                            ),
                            "Оставьте единственную реализацию метода.",
                            m.span,
                        ));
                    }
                }
                for req_const in &tr.consts {
                    if req_const.default_expr.is_none()
                        && !im.consts.iter().any(|c| c.name == req_const.name)
                    {
                        self.diagnostics.push(Diagnostic::error_with_details(
                            "E029",
                            ErrorKind::TraitError,
                            format!(
                                "В impl {} for {} не определена обязательная константа '{}'",
                                tname, im.target_type, req_const.name
                            ),
                            format!("Добавьте: const {}: {} := ...;", req_const.name, req_const.ty.display_name()),
                            im.span,
                        ));
                    }
                }
                for req_m in &tr.methods {
                    match impl_methods.get(&req_m.name) {
                        None if req_m.default_body.is_none() => {
                            self.diagnostics.push(Diagnostic::error_with_details(
                                "E029",
                                ErrorKind::TraitError,
                                format!(
                                    "В impl {} for {} не реализован обязательный метод '{}'",
                                    tname, im.target_type, req_m.name
                                ),
                                format!("Реализуйте метод seal {}(...) -> {} в блоке impl.", req_m.name, req_m.return_type.display_name()),
                                im.span,
                            ));
                        }
                        Some(m_def) => {
                            if m_def.params.len() != req_m.params.len() {
                                self.diagnostics.push(Diagnostic::error_with_details(
                                    "E029",
                                    ErrorKind::TraitError,
                                    format!(
                                        "Метод '{}::{}' имеет {} параметр(ов), а интерфейс '{}' требует {}",
                                        im.target_type,
                                        req_m.name,
                                        m_def.params.len(),
                                        tname,
                                        req_m.params.len()
                                    ),
                                    "Приведите список параметров к сигнатуре trait.",
                                    m_def.span,
                                ));
                            }
                            let exp_ret = self.normalize_type_with_defs(&req_m.return_type);
                            let act_ret = self.normalize_type_with_defs(&m_def.return_type);
                            if exp_ret != act_ret
                                && exp_ret != MlgType::Any
                                && act_ret != MlgType::Any
                                && !matches!(exp_ret, MlgType::Generic(_))
                            {
                                self.diagnostics.push(Diagnostic::error_with_details(
                                    "E029",
                                    ErrorKind::TraitError,
                                    format!(
                                        "Возвращаемый тип метода '{}::{}' ('{}') не совпадает с trait '{}' ('{}')",
                                        im.target_type,
                                        req_m.name,
                                        act_ret.display_name(),
                                        tname,
                                        exp_ret.display_name()
                                    ),
                                    "Измените возвращаемый тип на ожидаемый интерфейсом.",
                                    m_def.span,
                                ));
                            }
                        }
                        None => {}
                    }
                }
            } else if !matches!(
                tname.as_str(),
                "Add" | "Sub" | "Mul" | "Div" | "Mod" | "Eq" | "Ord" | "Display" | "Debug" | "Clone"
            ) {
                self.diagnostics.push(Diagnostic::error_with_details(
                    "E029",
                    ErrorKind::TraitError,
                    format!("Неизвестный интерфейс trait '{}' в блоке impl", tname),
                    "Проверьте имя trait или подключите модуль.",
                    im.span,
                ));
            }
        }

        for c in &im.consts {
            self.check_const(c);
        }
        let target_owner = im.target_type.clone();
        for m in &im.methods {
            self.check_seal(m, Some(&target_owner));
        }

        self.active_generics = prev_generics;
    }

    fn check_namespace(&mut self, ns: &NamespaceDef) {
        for item in &ns.items {
            match item {
                TopLevelItem::Enum(e) => self.check_enum(e),
                TopLevelItem::Struct(s) => self.check_struct(s),
                TopLevelItem::Const(c) => self.check_const(c),
                TopLevelItem::Trait(t) => self.check_trait(t),
                TopLevelItem::Impl(im) => self.check_impl(im),
                TopLevelItem::Rune(r) => self.check_rune(r),
                TopLevelItem::Seal(s) => self.check_seal(s, None),
                TopLevelItem::Namespace(inner) => self.check_namespace(inner),
                TopLevelItem::Stmt(st) => self.check_stmt(st),
                TopLevelItem::TypeAlias(_) | TopLevelItem::Include(_) | TopLevelItem::Use(_) => {}
            }
        }
    }

    fn check_const(&mut self, c: &ConstDef) {
        let actual = self.check_expr(&c.expr);
        let expected = self.normalize_type_with_defs(&c.ty);
        self.check_assignable_expr(&expected, &c.expr, &actual, c.span);
        self.declare_var(c.name.clone(), expected, Mutability::Imm);
    }

    fn check_enum(&mut self, e: &EnumDef) {
        let mut seen = HashSet::new();
        for v in &e.variants {
            if !seen.insert(v.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Дублирующийся вариант '{}' в перечислении '{}'",
                        v.name, e.name
                    ),
                    v.span,
                ));
            }
        }
        self.enums.insert(e.name.clone(), e.clone());
    }

    fn check_struct(&mut self, s: &StructDef) {
        let mut seen = HashSet::new();
        for f in &s.fields {
            if !seen.insert(f.name.clone()) {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Дублирующееся поле '{}' в структуре '{}'",
                        f.name, s.name
                    ),
                    f.span,
                ));
            }
            if let Some(ref def) = f.default_expr {
                let dt = self.check_expr(def);
                let expected = self.normalize_type_with_defs(&f.ty);
                self.check_assignable_expr(&expected, def, &dt, f.span);
            }
        }
        self.structs.insert(s.name.clone(), s.clone());
    }

    fn check_memory_tier(
        &mut self,
        label: &str,
        ty: &MlgType,
        tier: Option<MemoryTier>,
        span: Span,
    ) {
        let Some(t) = tier else {
            self.diagnostics.push(Diagnostic::error_with_details(
                "E008",
                ErrorKind::MemoryTierError,
                format!(
                    "В объявлении '{}' отсутствует обязательный уровень памяти '~mem(stack|heap|arena)'",
                    label
                ),
                "Добавьте ~mem(stack) для чисел/bool/byte/char/FileHandle или ~mem(heap) для строк/array/bytes/map/matrix/rune.",
                span,
            ));
            return;
        };

        if t == MemoryTier::Arena && self.arena_depth == 0 {
            self.diagnostics.push(Diagnostic::error_with_details(
                "E013",
                ErrorKind::ArenaError,
                format!(
                    "Объявление '{}' использует '~mem(arena)' вне блока 'arena_forge имя <{{ ... }}> ::purge[имя];'",
                    label
                ),
                "Поместите объявление внутрь блока arena_forge либо смените уровень памяти на stack/heap.",
                span,
            ));
            return;
        }

        let norm = self.normalize_type_with_defs(ty);
        if norm != MlgType::Any && !norm.allows_any_tier() {
            if norm.requires_heap_or_arena() && t == MemoryTier::Stack {
                self.diagnostics.push(Diagnostic::error_with_details(
                    "E008",
                    ErrorKind::MemoryTierError,
                    format!(
                        "Тип '{}' для '{}' не может размещаться в '~mem(stack)' - требуется '~mem(heap)' или '~mem(arena)'",
                        norm.display_name(),
                        label
                    ),
                    "Замените '~mem(stack)' на '~mem(heap)' (или '~mem(arena)' внутри arena_forge).",
                    span,
                ));
            } else if !norm.requires_heap_or_arena() && t == MemoryTier::Heap {
                self.diagnostics.push(Diagnostic::error_with_details(
                    "E008",
                    ErrorKind::MemoryTierError,
                    format!(
                        "Примитивный тип '{}' для '{}' не должен тратить '~mem(heap)' - используйте '~mem(stack)' или '~mem(arena)'",
                        norm.display_name(),
                        label
                    ),
                    "Замените '~mem(heap)' на '~mem(stack)'.",
                    span,
                ));
            }
        }
    }

    fn check_rune(&mut self, rune: &RuneDef) {
        if let Some(ref parent_name) = rune.parent {
            if !self.runes.contains_key(parent_name) {
                let mut err = Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Неизвестный родительский класс rune '{}' при наследовании '{}'",
                        parent_name, rune.name
                    ),
                    rune.span,
                );
                if let Some(sugg) = suggest_similar(
                    parent_name,
                    self.runes.keys().map(|s| s.as_str()),
                ) {
                    err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", sugg));
                }
                self.diagnostics.push(err);
            }
        }

        let prev_generics = self.active_generics.clone();
        for gp in &rune.type_params {
            let mut b = gp.bounds.clone();
            if let Some(ref single) = gp.bound {
                if !b.contains(single) {
                    b.push(single.clone());
                }
            }
            self.active_generics.insert(gp.name.clone(), b);
        }

        self.current_rune = Some(rune.name.clone());
        self.with_scope(|tc| {
            for p in &rune.constructor_params {
                let mutab = match p.mode {
                    ParamMode::In => Mutability::Imm,
                    ParamMode::Ref | ParamMode::Own => Mutability::Mut,
                };
                let pty = tc.normalize_type_with_defs(&p.ty);
                tc.declare_var(p.name.clone(), pty, mutab);
            }

            for f in &rune.fields {
                let fty = tc.normalize_type_with_defs(&f.ty);
                if let Some(ref expr) = f.default_expr {
                    let expr_ty = tc.check_expr(expr);
                    tc.check_assignable_expr(&fty, expr, &expr_ty, f.span);
                    match f.cost {
                        Some(c) if c > 0 => {
                            tc.total_cost = tc.total_cost.saturating_add(c);
                            tc.cost_entries.push(CostEntry {
                                label: format!("{}::{}", rune.name, f.name),
                                line: f.span.line,
                                cost: c,
                            });
                        }
                        _ => {
                            tc.diagnostics.push(Diagnostic::error_with_details(
                                "E005",
                                ErrorKind::MissingCostAnnotation,
                                format!(
                                    "Инициализированное поле '{}' класса '{}' требует обязательную аннотацию '~cost(N)'",
                                    f.name, rune.name
                                ),
                                "Добавьте ~cost(1) (или большую стоимость) после значения по умолчанию.",
                                f.span,
                            ));
                        }
                    }
                    tc.check_memory_tier(&f.name, &fty, f.mem_tier, f.span);
                }
                tc.declare_var(f.name.clone(), fty, f.mutability);
            }

            for inv in &rune.invariants {
                let ct = tc.check_expr(&inv.condition);
                if ct != MlgType::Bool && ct != MlgType::Any {
                    tc.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Условие 'invariant(...)' в rune должно иметь тип 'bool'",
                        inv.span,
                    ));
                }
            }

            for m in &rune.methods {
                tc.check_seal(m, Some(&rune.name));
            }
        });
        self.current_rune = None;
        self.active_generics = prev_generics;
    }

    fn check_seal(&mut self, seal: &SealDef, owner_rune: Option<&str>) {
        let prev_rune = self.current_rune.clone();
        let prev_clr = self.current_clearance;
        let prev_explicit = self.current_seal_has_explicit_clearance;
        let prev_purity = self.current_purity;
        let prev_ret = self.current_return_type.clone();
        let prev_generics = self.active_generics.clone();

        for gp in &seal.type_params {
            let mut b = gp.bounds.clone();
            if let Some(ref single) = gp.bound {
                if !b.contains(single) {
                    b.push(single.clone());
                }
            }
            self.active_generics.insert(gp.name.clone(), b);
        }
        for wb in &seal.where_bounds {
            let entry = self
                .active_generics
                .entry(wb.type_param.clone())
                .or_default();
            for b in &wb.bounds {
                if !entry.contains(b) {
                    entry.push(b.clone());
                }
            }
        }

        self.current_rune = owner_rune.map(|s| s.to_string());
        let seal_clr = seal.clearance.unwrap_or(self.program.file_clearance);
        if seal_clr > self.program.file_clearance {
            self.diagnostics.push(Diagnostic::error(
                ErrorKind::ClearanceError,
                format!(
                    "Функция '{}' запрашивает допуск '{}', превышающий уровень файла '#[clearance({})]'",
                    seal.name,
                    seal_clr.as_str(),
                    self.program.file_clearance.as_str()
                ),
                seal.span,
            ));
        }
        self.current_clearance = seal_clr;
        self.current_seal_has_explicit_clearance = seal.clearance.is_some();
        self.current_purity = seal.purity;
        self.current_return_type = Some(self.normalize_type_with_defs(&seal.return_type));

        for (idx, p) in seal.params.iter().enumerate() {
            if p.is_variadic && idx + 1 != seal.params.len() {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Вариативный параметр '...{}' в функции '{}' обязан быть последним",
                        p.name, seal.name
                    ),
                    p.span,
                ));
            }
            if let Some(ref def_expr) = p.default_expr {
                let dt = self.check_expr(def_expr);
                let pty = self.normalize_type_with_defs(&p.ty);
                self.check_assignable_expr(&pty, def_expr, &dt, p.span);
            }
        }

        self.with_scope(|tc| {
            if let Some(owner) = owner_rune {
                tc.declare_var(
                    "self".to_string(),
                    MlgType::Rune(owner.to_string()),
                    Mutability::Mut,
                );
            }
            for p in &seal.params {
                let mutab = match p.mode {
                    ParamMode::In => Mutability::Imm,
                    ParamMode::Ref | ParamMode::Own => Mutability::Mut,
                };
                let base_ty = tc.normalize_type_with_defs(&p.ty);
                let effective_ty = if p.is_variadic {
                    MlgType::Array(Box::new(base_ty))
                } else {
                    base_ty
                };
                tc.declare_var(p.name.clone(), effective_ty, mutab);
            }
            for st in &seal.body {
                tc.check_stmt(st);
            }
        });

        self.current_rune = prev_rune;
        self.current_clearance = prev_clr;
        self.current_seal_has_explicit_clearance = prev_explicit;
        self.current_purity = prev_purity;
        self.current_return_type = prev_ret;
        self.active_generics = prev_generics;
    }

    fn bind_match_pattern(
        &mut self,
        pat: &MatchPattern,
        scr_ty: &MlgType,
        arm_span: Span,
    ) {
        match pat {
            MatchPattern::SomeBind(var) => {
                let inner = match scr_ty {
                    MlgType::Option(t) => (**t).clone(),
                    _ => MlgType::Any,
                };
                self.declare_var(var.clone(), inner, Mutability::Imm);
            }
            MatchPattern::OkBind(var) => {
                let inner = match scr_ty {
                    MlgType::Result(ok, _) => (**ok).clone(),
                    _ => MlgType::Any,
                };
                self.declare_var(var.clone(), inner, Mutability::Imm);
            }
            MatchPattern::ErrBind(var) => {
                let inner = match scr_ty {
                    MlgType::Result(_, err) => (**err).clone(),
                    _ => MlgType::Rune("Fault".to_string()),
                };
                self.declare_var(var.clone(), inner, Mutability::Imm);
            }
            MatchPattern::IdentBind(var) => {
                if let Some((enum_name, variant_name)) = var.split_once("::") {
                    if let Some(edef) = self.enums.get(enum_name).cloned() {
                        if !edef.variants.iter().any(|v| v.name == variant_name) {
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "В перечислении '{}' нет варианта '{}'",
                                    enum_name, variant_name
                                ),
                                arm_span,
                            );
                            if let Some(s) = suggest_similar(
                                variant_name,
                                edef.variants.iter().map(|v| v.name.as_str()),
                            ) {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                        }
                    }
                } else {
                    self.declare_var(var.clone(), scr_ty.clone(), Mutability::Imm);
                }
            }
            MatchPattern::Literal(lit_expr) => {
                let _ = self.check_expr(lit_expr);
            }
            MatchPattern::Range { start, end, .. } => {
                let _ = self.check_expr(start);
                let _ = self.check_expr(end);
            }
            MatchPattern::Or(pats) => {
                for p in pats {
                    self.bind_match_pattern(p, scr_ty, arm_span);
                }
            }
            MatchPattern::EnumVariant {
                enum_name,
                variant,
                bindings,
            } => {
                let resolved_enum = enum_name.clone().or_else(|| match scr_ty {
                    MlgType::Enum(en) | MlgType::Rune(en) => Some(en.clone()),
                    _ => None,
                });
                let mut bound_types: Vec<MlgType> = Vec::new();
                if let Some(ref ename) = resolved_enum {
                    if let Some(edef) = self.enums.get(ename).cloned() {
                        if let Some(vdef) = edef.variants.iter().find(|v| v.name == *variant) {
                            if !bindings.is_empty() && bindings.len() != vdef.fields.len() {
                                self.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Вариант '{}::{}' имеет {} поля(ей), а в шаблоне указано {}",
                                        ename,
                                        variant,
                                        vdef.fields.len(),
                                        bindings.len()
                                    ),
                                    arm_span,
                                ));
                            }
                            bound_types = vdef.fields.iter().map(|(_, t)| t.clone()).collect();
                        } else {
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("У перечисления '{}' нет варианта '{}'", ename, variant),
                                arm_span,
                            );
                            if let Some(s) = suggest_similar(
                                variant,
                                edef.variants.iter().map(|v| v.name.as_str()),
                            ) {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                        }
                    }
                }
                for (i, b) in bindings.iter().enumerate() {
                    let bty = bound_types.get(i).cloned().unwrap_or(MlgType::Any);
                    self.declare_var(b.clone(), bty, Mutability::Imm);
                }
            }
            MatchPattern::Tuple(pats) => {
                let elem_tys: Vec<MlgType> = match scr_ty {
                    MlgType::Tuple(v) => v.clone(),
                    _ => vec![MlgType::Any; pats.len()],
                };
                for (i, sub) in pats.iter().enumerate() {
                    let st = elem_tys.get(i).cloned().unwrap_or(MlgType::Any);
                    self.bind_match_pattern(sub, &st, arm_span);
                }
            }
            MatchPattern::StructPat { name, fields, span } => {
                if let Some(st) = self.structs.get(name).cloned() {
                    for (fname, fpat) in fields {
                        if let Some(fdef) = st.fields.iter().find(|f| f.name == *fname) {
                            let fty = self.normalize_type_with_defs(&fdef.ty);
                            self.bind_match_pattern(fpat, &fty, *span);
                        } else {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("В структуре '{}' нет поля '{}'", name, fname),
                                *span,
                            ));
                        }
                    }
                } else {
                    for (_, fpat) in fields {
                        self.bind_match_pattern(fpat, &MlgType::Any, *span);
                    }
                }
            }
            MatchPattern::Wildcard | MatchPattern::NonePat => {}
        }
    }

    fn collect_match_coverage(
        pat: &MatchPattern,
        covered_variants: &mut HashSet<String>,
        covered_bools: &mut HashSet<bool>,
        has_some: &mut bool,
        has_none: &mut bool,
        has_ok: &mut bool,
        has_err: &mut bool,
        has_wildcard: &mut bool,
    ) {
        match pat {
            MatchPattern::Wildcard => *has_wildcard = true,
            MatchPattern::IdentBind(name) => {
                if let Some((_, v)) = name.split_once("::") {
                    covered_variants.insert(v.to_string());
                } else {
                    *has_wildcard = true;
                }
            }
            MatchPattern::EnumVariant { variant, .. } => {
                covered_variants.insert(variant.clone());
            }
            MatchPattern::Literal(Expr::Bool(b, _)) => {
                covered_bools.insert(*b);
            }
            MatchPattern::Literal(Expr::Ident(name, _)) => {
                if let Some((_, v)) = name.split_once("::") {
                    covered_variants.insert(v.to_string());
                }
            }
            MatchPattern::SomeBind(_) => *has_some = true,
            MatchPattern::NonePat => *has_none = true,
            MatchPattern::OkBind(_) => *has_ok = true,
            MatchPattern::ErrBind(_) => *has_err = true,
            MatchPattern::Or(pats) => {
                for p in pats {
                    Self::collect_match_coverage(
                        p,
                        covered_variants,
                        covered_bools,
                        has_some,
                        has_none,
                        has_ok,
                        has_err,
                        has_wildcard,
                    );
                }
            }
            _ => {}
        }
    }

    fn check_match_exhaustiveness(&mut self, scr_ty: &MlgType, arms: &[MatchArm], span: Span) {
        let mut covered_variants = HashSet::new();
        let mut covered_bools = HashSet::new();
        let mut has_some = false;
        let mut has_none = false;
        let mut has_ok = false;
        let mut has_err = false;
        let mut has_wildcard = false;

        for arm in arms {
            if arm.guard.is_some() {
                continue;
            }
            Self::collect_match_coverage(
                &arm.pattern,
                &mut covered_variants,
                &mut covered_bools,
                &mut has_some,
                &mut has_none,
                &mut has_ok,
                &mut has_err,
                &mut has_wildcard,
            );
        }

        if has_wildcard {
            return;
        }

        match scr_ty {
            MlgType::Bool => {
                if !(covered_bools.contains(&true) && covered_bools.contains(&false)) {
                    self.diagnostics.push(Diagnostic::warning(
                        "[W002] Неисчерпывающий match для bool: покройте true и false либо добавьте '_'",
                        span,
                    ));
                }
            }
            MlgType::Option(_) => {
                if !(has_some && has_none) {
                    self.diagnostics.push(Diagnostic::warning(
                        "[W002] Неисчерпывающий match для option<T>: покройте Some(...) и None либо добавьте '_'",
                        span,
                    ));
                }
            }
            MlgType::Result(_, _) => {
                if !(has_ok && has_err) {
                    self.diagnostics.push(Diagnostic::warning(
                        "[W002] Неисчерпывающий match для result<T, E>: покройте Ok(...) и Err(...) либо добавьте '_'",
                        span,
                    ));
                }
            }
            MlgType::Enum(en) | MlgType::Rune(en) => {
                if let Some(edef) = self.enums.get(en) {
                    let missing: Vec<String> = edef
                        .variants
                        .iter()
                        .filter(|v| !covered_variants.contains(&v.name))
                        .map(|v| v.name.clone())
                        .collect();
                    if !missing.is_empty() {
                        self.diagnostics.push(Diagnostic::warning(
                            format!(
                                "[W002] Неисчерпывающий match для enum '{}': не обработаны варианты [{}]",
                                en,
                                missing.join(", ")
                            ),
                            span,
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl {
                mutability,
                name,
                ty,
                expr,
                cost,
                mem_tier,
                span,
                ..
            } => {
                let norm_ty = self.normalize_type_with_defs(ty);
                let expr_ty = self.check_expr(expr);
                self.check_assignable_expr(&norm_ty, expr, &expr_ty, *span);
                match cost {
                    Some(c) if *c > 0 => {
                        self.total_cost = self.total_cost.saturating_add(*c);
                        self.cost_entries.push(CostEntry {
                            label: name.clone(),
                            line: span.line,
                            cost: *c,
                        });
                        let min_rec = self.estimate_min_cost(expr);
                        if min_rec >= 10 && *c < min_rec / 2 {
                            self.diagnostics.push(Diagnostic::warning(
                                format!(
                                    "Переменная '{}' выполняет тяжёлую операцию (рекомендуется ~cost({}) или выше), но указано ~cost({})",
                                    name, min_rec, c
                                ),
                                *span,
                            ));
                        }
                    }
                    _ => {
                        self.diagnostics.push(Diagnostic::error_with_details(
                            "E005",
                            ErrorKind::MissingCostAnnotation,
                            format!(
                                "В объявлении переменной '{}' отсутствует обязательная оценка стоимости '~cost(N)'",
                                name
                            ),
                            "Добавьте '~cost(1)' после выражения инициализации.",
                            *span,
                        ));
                    }
                }
                self.check_memory_tier(name, &norm_ty, *mem_tier, *span);
                self.declare_var(name.clone(), norm_ty, *mutability);
            }
            Stmt::DestructureDecl {
                mutability,
                names,
                ty,
                expr,
                span,
                ..
            } => {
                let expr_ty = self.check_expr(expr);
                let norm_opt = ty.as_ref().map(|t| self.normalize_type_with_defs(t));
                if let Some(ref exp_ty) = norm_opt {
                    self.check_assignable(exp_ty, &expr_ty, *span);
                }
                let eff_ty = norm_opt.unwrap_or(expr_ty);
                match eff_ty {
                    MlgType::Tuple(elems) => {
                        if elems.len() != names.len() {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Кортеж содержит {} элемент(а/ов), а в деструктуризации указано {}",
                                    elems.len(),
                                    names.len()
                                ),
                                *span,
                            ));
                        }
                        for (idx, n) in names.iter().enumerate() {
                            if n != "_" {
                                let t = elems.get(idx).cloned().unwrap_or(MlgType::Any);
                                self.declare_var(n.clone(), t, *mutability);
                            }
                        }
                    }
                    MlgType::Array(inner) => {
                        for n in names {
                            if n != "_" {
                                self.declare_var(n.clone(), (*inner).clone(), *mutability);
                            }
                        }
                    }
                    _ => {
                        for n in names {
                            if n != "_" {
                                self.declare_var(n.clone(), MlgType::Any, *mutability);
                            }
                        }
                    }
                }
            }
            Stmt::TypeAliasDecl(ta) => {
                self.type_aliases.insert(ta.name.clone(), ta.clone());
            }
            Stmt::ConstDecl(c) => {
                self.check_const(c);
            }
            Stmt::EnumDecl(e) => {
                self.check_enum(e);
            }
            Stmt::StructDecl(s) => {
                self.check_struct(s);
            }
            Stmt::Assign { target, expr, span } => {
                let rhs_ty = self.check_expr(expr);
                match target {
                    AssignTarget::Var(name) => {
                        if let Some(info) = self.lookup_var(name) {
                            if info.mutability == Mutability::Imm {
                                self.diagnostics.push(Diagnostic::error_with_details(
                                    "E007",
                                    ErrorKind::MutabilityError,
                                    format!(
                                        "Нельзя изменять неизменяемую переменную/параметр '{}' (объявлена с '<imm>', 'const' или 'in')",
                                        name
                                    ),
                                    "Замените '<imm>' на '<mut>' или режим параметра 'in' на 'ref'.",
                                    *span,
                                ));
                            }
                            self.check_assignable_expr(&info.ty, expr, &rhs_ty, *span);
                        } else if let Some((fty, mutab)) = self
                            .current_rune
                            .clone()
                            .and_then(|rn| self.lookup_rune_field(&rn, name))
                        {
                            if mutab == Mutability::Imm {
                                self.diagnostics.push(Diagnostic::error_with_details(
                                    "E007",
                                    ErrorKind::MutabilityError,
                                    format!("Нельзя изменять неизменяемое '<imm>' поле '{}'", name),
                                    "Замените '<imm>' на '<mut>' в объявлении поля.",
                                    *span,
                                ));
                            }
                            self.check_assignable_expr(&fty, expr, &rhs_ty, *span);
                        } else {
                            let cands = self.known_ident_candidates();
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("Присваивание необъявленной переменной '{}'", name),
                                *span,
                            );
                            if let Some(s) = suggest_similar(name, cands.iter().map(|s| s.as_str()))
                            {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                        }
                    }
                    AssignTarget::Member { object, field } => {
                        let obj_ty = self.check_expr(object);
                        if let Some((fty, mutab)) = self.check_member_access(&obj_ty, field, *span)
                        {
                            if mutab == Mutability::Imm {
                                self.diagnostics.push(Diagnostic::error(
                                    ErrorKind::MutabilityError,
                                    format!(
                                        "Нельзя изменять неизменяемое '<imm>' поле '{}'",
                                        field
                                    ),
                                    *span,
                                ));
                            }
                            self.check_assignable_expr(&fty, expr, &rhs_ty, *span);
                        }
                    }
                    AssignTarget::Index { object, index } => {
                        let _ = self.check_expr(object);
                        let idx_ty = self.check_expr(index);
                        if !idx_ty.is_integer()
                            && idx_ty != MlgType::Any
                            && idx_ty != MlgType::String
                        {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Индекс элемента должен быть целым или ключом, получено '{}'",
                                    idx_ty.display_name()
                                ),
                                *span,
                            ));
                        }
                    }
                }
            }
            Stmt::ExprStmt { expr, .. } => {
                self.check_expr(expr);
            }
            Stmt::Branch {
                condition,
                then_body,
                otherwise_body,
                span,
            } => {
                let cond_ty = self.check_expr(condition);
                if cond_ty != MlgType::Bool && cond_ty != MlgType::Any {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!(
                            "Условие ветвления должно иметь тип 'bool', получено '{}'",
                            cond_ty.display_name()
                        ),
                        *span,
                    ));
                }
                self.with_scope(|tc| {
                    for s in then_body {
                        tc.check_stmt(s);
                    }
                });
                if let Some(else_stmts) = otherwise_body {
                    self.with_scope(|tc| {
                        for s in else_stmts {
                            tc.check_stmt(s);
                        }
                    });
                }
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
            } => {
                let scr_ty = self.check_expr(scrutinee);
                for arm in arms {
                    self.with_scope(|tc| {
                        tc.bind_match_pattern(&arm.pattern, &scr_ty, arm.span);
                        if let Some(ref g) = arm.guard {
                            let gt = tc.check_expr(g);
                            if gt != MlgType::Bool && gt != MlgType::Any {
                                tc.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Охранное условие 'if' в ветке match должно иметь тип 'bool', получено '{}'",
                                        gt.display_name()
                                    ),
                                    arm.span,
                                ));
                            }
                        }
                        for st in &arm.body {
                            tc.check_stmt(st);
                        }
                    });
                }
                self.check_match_exhaustiveness(&scr_ty, arms, *span);
            }
            Stmt::Loopforge {
                label,
                kind,
                body,
                span,
            } => {
                self.loop_labels.push(label.clone());
                self.with_scope(|tc| {
                    match kind {
                        LoopKind::Counted {
                            var_name,
                            var_type,
                            init_expr,
                            init_cost,
                            condition,
                            step_target,
                            step_expr,
                        } => {
                            let init_ty = tc.check_expr(init_expr);
                            tc.check_assignable_expr(var_type, init_expr, &init_ty, *span);
                            tc.total_cost = tc.total_cost.saturating_add(*init_cost);
                            tc.cost_entries.push(CostEntry {
                                label: format!("loopforge:{}", var_name),
                                line: span.line,
                                cost: *init_cost,
                            });
                            tc.declare_var(var_name.clone(), var_type.clone(), Mutability::Mut);
                            let cond_ty = tc.check_expr(condition);
                            if cond_ty != MlgType::Bool && cond_ty != MlgType::Any {
                                tc.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    "Условие счётного цикла должно иметь тип 'bool'",
                                    *span,
                                ));
                            }
                            if tc.lookup_var(step_target).is_none() {
                                tc.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Неизвестная переменная цикла '{}' в выражении шага",
                                        step_target
                                    ),
                                    *span,
                                ));
                            }
                            let _ = tc.check_expr(step_expr);
                        }
                        LoopKind::Conditioned { condition } => {
                            let cond_ty = tc.check_expr(condition);
                            if cond_ty != MlgType::Bool && cond_ty != MlgType::Any {
                                tc.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    "Условие цикла должно иметь тип 'bool'",
                                    *span,
                                ));
                            }
                        }
                        LoopKind::Each {
                            var_name,
                            extra_vars,
                            iterable,
                        } => {
                            let iter_ty = tc.check_expr(iterable);
                            if !extra_vars.is_empty() {
                                match iter_ty {
                                    MlgType::Map(k, v) | MlgType::SortedMap(k, v) => {
                                        tc.declare_var(var_name.clone(), *k, Mutability::Imm);
                                        if let Some(v_name) = extra_vars.first() {
                                            tc.declare_var(v_name.clone(), *v, Mutability::Imm);
                                        }
                                    }
                                    MlgType::Array(inner) => {
                                        if let MlgType::Tuple(elems) = *inner {
                                            tc.declare_var(
                                                var_name.clone(),
                                                elems.first().cloned().unwrap_or(MlgType::Any),
                                                Mutability::Imm,
                                            );
                                            for (idx, ev) in extra_vars.iter().enumerate() {
                                                let t = elems
                                                    .get(idx + 1)
                                                    .cloned()
                                                    .unwrap_or(MlgType::Any);
                                                tc.declare_var(ev.clone(), t, Mutability::Imm);
                                            }
                                        } else {
                                            tc.declare_var(
                                                var_name.clone(),
                                                MlgType::Int,
                                                Mutability::Imm,
                                            );
                                            for ev in extra_vars {
                                                tc.declare_var(
                                                    ev.clone(),
                                                    (*inner).clone(),
                                                    Mutability::Imm,
                                                );
                                            }
                                        }
                                    }
                                    _ => {
                                        tc.declare_var(
                                            var_name.clone(),
                                            MlgType::Any,
                                            Mutability::Imm,
                                        );
                                        for ev in extra_vars {
                                            tc.declare_var(
                                                ev.clone(),
                                                MlgType::Any,
                                                Mutability::Imm,
                                            );
                                        }
                                    }
                                }
                            } else {
                                let item_ty = match iter_ty {
                                    MlgType::Array(inner)
                                    | MlgType::Set(inner)
                                    | MlgType::Stack(inner)
                                    | MlgType::Queue(inner)
                                    | MlgType::Deque(inner)
                                    | MlgType::Heap(inner)
                                    | MlgType::LinkedList(inner) => *inner,
                                    MlgType::SortedMap(k, _) | MlgType::Map(k, _) => *k,
                                    MlgType::Bitset => MlgType::Int,
                                    MlgType::Bytes => MlgType::Byte,
                                    MlgType::String => MlgType::Char,
                                    _ => MlgType::Any,
                                };
                                tc.declare_var(var_name.clone(), item_ty, Mutability::Imm);
                            }
                        }
                        LoopKind::Infinite => {
                            if !Self::contains_break(body) {
                                tc.diagnostics.push(Diagnostic::warning(
                                    "Бесконечный цикл не содержит 'break_forge;' или 'break;' - при превышении лимита шагов сработает BudgetExceededError",
                                    *span,
                                ));
                            }
                        }
                    }
                    for s in body {
                        tc.check_stmt(s);
                    }
                });
                self.loop_labels.pop();
            }
            Stmt::ArenaForge { body, .. } => {
                self.arena_depth += 1;
                self.with_scope(|tc| {
                    for s in body {
                        tc.check_stmt(s);
                    }
                });
                self.arena_depth = self.arena_depth.saturating_sub(1);
            }
            Stmt::ForgeTry {
                try_body,
                faults,
                finally_body,
                has_seal_err,
                span,
            } => {
                if !*has_seal_err {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E014",
                        ErrorKind::MissingSealErr,
                        "Каскад 'forge_try' обязан завершаться терминатором '::seal_err;'",
                        "Добавьте '::seal_err;' после всех веток ::fault и ::finally_forge.",
                        *span,
                    ));
                }
                self.with_scope(|tc| {
                    for s in try_body {
                        tc.check_stmt(s);
                    }
                });

                for f in faults {
                    self.with_scope(|tc| {
                        tc.declare_var(
                            f.var_name.clone(),
                            MlgType::Rune(f.error_type.clone()),
                            Mutability::Imm,
                        );
                        for s in &f.body {
                            tc.check_stmt(s);
                        }
                    });
                }

                if let Some(fin) = finally_body {
                    self.with_scope(|tc| {
                        for s in fin {
                            tc.check_stmt(s);
                        }
                    });
                }
            }
            Stmt::Defer { body, .. } => {
                self.with_scope(|tc| {
                    for s in body {
                        tc.check_stmt(s);
                    }
                });
            }
            Stmt::Unsafe { body, .. } => {
                self.unsafe_depth += 1;
                self.with_scope(|tc| {
                    for s in body {
                        tc.check_stmt(s);
                    }
                });
                self.unsafe_depth = self.unsafe_depth.saturating_sub(1);
            }
            Stmt::SealReturn { expr, span } => {
                let actual = match expr {
                    Some(e) => self.check_expr(e),
                    None => MlgType::Void,
                };
                if let Some(ref expected) = self.current_return_type.clone() {
                    if *expected != MlgType::Void || actual != MlgType::Void {
                        if let Some(e) = expr {
                            self.check_assignable_expr(expected, e, &actual, *span);
                        } else {
                            self.check_assignable(expected, &actual, *span);
                        }
                    }
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "'seal_return' (или 'return') можно использовать только внутри функции 'seal' или лямбды",
                        *span,
                    ));
                }
            }
            Stmt::BreakForge { label, span } => {
                if let Some(lbl) = label {
                    if !self
                        .loop_labels
                        .iter()
                        .any(|l| l.as_deref() == Some(lbl.as_str()))
                    {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Метка цикла '{}' не найдена для 'break_forge'", lbl),
                            *span,
                        ));
                    }
                } else if self.loop_labels.is_empty() {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "'break_forge;' (или 'break;') использован вне цикла",
                        *span,
                    ));
                }
            }
            Stmt::ContinueForge { label, span } => {
                if let Some(lbl) = label {
                    if !self
                        .loop_labels
                        .iter()
                        .any(|l| l.as_deref() == Some(lbl.as_str()))
                    {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Метка цикла '{}' не найдена для 'continue_forge'", lbl),
                            *span,
                        ));
                    }
                } else if self.loop_labels.is_empty() {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "'continue_forge;' (или 'continue;') использован вне цикла",
                        *span,
                    ));
                }
            }
            Stmt::RaiseFault { message, span, .. } => {
                let m_ty = self.check_expr(message);
                if m_ty != MlgType::String && m_ty != MlgType::Any {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Сообщение в 'raise_fault' должно иметь тип 'string'",
                        *span,
                    ));
                }
            }
            Stmt::Prove {
                condition, span, ..
            } => {
                let ct = self.check_expr(condition);
                if ct != MlgType::Bool && ct != MlgType::Any {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Условие в 'prove(...)' должно вычисляться в 'bool'",
                        *span,
                    ));
                }
            }
        }
    }

    fn contains_break(stmts: &[Stmt]) -> bool {
        for s in stmts {
            match s {
                Stmt::BreakForge { .. } => return true,
                Stmt::Branch {
                    then_body,
                    otherwise_body,
                    ..
                } => {
                    if Self::contains_break(then_body)
                        || otherwise_body
                            .as_ref()
                            .map(|b| Self::contains_break(b))
                            .unwrap_or(false)
                    {
                        return true;
                    }
                }
                Stmt::Match { arms, .. } => {
                    if arms.iter().any(|arm| Self::contains_break(&arm.body)) {
                        return true;
                    }
                }
                Stmt::ArenaForge { body, .. }
                | Stmt::Defer { body, .. }
                | Stmt::Unsafe { body, .. } => {
                    if Self::contains_break(body) {
                        return true;
                    }
                }
                Stmt::ForgeTry {
                    try_body, faults, ..
                } if Self::contains_break(try_body)
                    || faults.iter().any(|f| Self::contains_break(&f.body)) =>
                {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn estimate_min_cost(&self, expr: &Expr) -> u64 {
        match expr {
            Expr::MethodCall { object, method, .. } => {
                if let Expr::Ident(name, _) = object.as_ref() {
                    if name == "SystemCore" || name == "Ffi" {
                        return 50;
                    }
                    if name == "Algebra"
                        && matches!(
                            method.as_str(),
                            "solve_linear"
                                | "mat_det"
                                | "mat_inv"
                                | "mat_eigenvalues"
                                | "mat_eigenvectors"
                                | "mat_mul"
                        )
                    {
                        return 12;
                    }
                    if name == "Calculus"
                        && matches!(
                            method.as_str(),
                            "integrate" | "solve_ode" | "solve_ode_final"
                        )
                    {
                        return 15;
                    }
                }
                if matches!(
                    method.as_str(),
                    "determinant" | "inverse" | "eigenvalues" | "eigenvectors"
                ) {
                    return 12;
                }
                2
            }
            Expr::Call { callee, .. } => {
                if let Some(s) = self.seals.get(callee) {
                    if s.is_danger {
                        return 50;
                    }
                }
                2
            }
            _ => 1,
        }
    }

    fn is_system_path_literal(expr: &Expr) -> Option<String> {
        if let Expr::String(s, _) = expr {
            let lower = s.replace('\\', "/").to_lowercase();
            if lower.starts_with("/etc")
                || lower.starts_with("/usr")
                || lower.starts_with("/sys")
                || lower.starts_with("/proc")
                || lower.starts_with("c:/windows")
                || lower.starts_with("c:/program files")
            {
                return Some(s.clone());
            }
        }
        None
    }

    fn check_expr(&mut self, expr: &Expr) -> MlgType {
        match expr {
            Expr::Int(_, _) => MlgType::Int,
            Expr::Float(_, _) => MlgType::Double,
            Expr::Bool(_, _) => MlgType::Bool,
            Expr::Char(_, _) => MlgType::Char,
            Expr::String(_, _) => MlgType::String,
            Expr::InterpString { parts, .. } => {
                for part in parts {
                    if let InterpPart::Expr {
                        expr,
                        format_spec,
                        span,
                    } = part
                    {
                        let _ = self.check_expr(expr);
                        if let Some(spec) = format_spec {
                            if !is_valid_interp_spec(spec) {
                                self.diagnostics.push(Diagnostic::error_with_details(
                                    "E038",
                                    ErrorKind::FormatError,
                                    format!(
                                        "Недопустимый спецификатор формата ':{}' в интерполяции строки",
                                        spec
                                    ),
                                    "Допустимы :05, :.2, :x, :X, :b, :o, :e, :E, :<10, :>10, :^10.",
                                    *span,
                                ));
                            }
                        }
                    }
                }
                MlgType::String
            }
            Expr::TupleLit(items, _) => {
                let mut elem_tys = Vec::with_capacity(items.len());
                for it in items {
                    elem_tys.push(self.check_expr(it));
                }
                MlgType::Tuple(elem_tys)
            }
            Expr::StructLit {
                type_name,
                fields,
                span,
            } => {
                if let Some(st) = self.structs.get(type_name).cloned() {
                    let mut provided = HashSet::new();
                    for (fname, fexpr) in fields {
                        provided.insert(fname.clone());
                        let val_ty = self.check_expr(fexpr);
                        if let Some(fdef) = st.fields.iter().find(|f| f.name == *fname) {
                            let exp_ty = self.normalize_type_with_defs(&fdef.ty);
                            self.check_assignable_expr(&exp_ty, fexpr, &val_ty, *span);
                        } else {
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("У структуры '{}' нет поля '{}'", type_name, fname),
                                *span,
                            );
                            if let Some(s) =
                                suggest_similar(fname, st.fields.iter().map(|f| f.name.as_str()))
                            {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                        }
                    }
                    for fdef in &st.fields {
                        if fdef.default_expr.is_none() && !provided.contains(&fdef.name) {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "При создании структуры '{}' не указано обязательное поле '{}'",
                                    type_name, fdef.name
                                ),
                                *span,
                            ));
                        }
                    }
                    MlgType::Struct(type_name.clone())
                } else {
                    for (_, fexpr) in fields {
                        let _ = self.check_expr(fexpr);
                    }
                    if self.runes.contains_key(type_name) {
                        MlgType::Rune(type_name.clone())
                    } else {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Неизвестная структура '{}' в литерале", type_name),
                            *span,
                        ));
                        MlgType::Any
                    }
                }
            }
            Expr::SelfRef(span) => {
                if let Some(ref r) = self.current_rune {
                    MlgType::Rune(r.clone())
                } else {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Ключевое слово 'self' использовано вне метода 'rune'",
                        *span,
                    ));
                    MlgType::Any
                }
            }
            Expr::NamedArg { value, .. } => self.check_expr(value),
            Expr::RangeExpr {
                start, end, span, ..
            } => {
                let st = self.check_expr(start);
                let et = self.check_expr(end);
                if (!st.is_integer() && st != MlgType::Any)
                    || (!et.is_integer() && et != MlgType::Any)
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Границы диапазона '..' или '..=' должны быть целыми числами",
                        *span,
                    ));
                }
                MlgType::Array(Box::new(if st == MlgType::Any { et } else { st }))
            }
            Expr::Lambda {
                params,
                return_type,
                body,
                expr_body,
                ..
            } => {
                let param_tys: Vec<MlgType> = params
                    .iter()
                    .map(|p| self.normalize_type_with_defs(&p.ty))
                    .collect();
                let mut deduced_ret = return_type
                    .as_ref()
                    .map(|t| self.normalize_type_with_defs(t));
                let prev_ret = self.current_return_type.clone();
                self.current_return_type = deduced_ret.clone().or(Some(MlgType::Any));
                self.with_scope(|tc| {
                    for p in params {
                        let pty = tc.normalize_type_with_defs(&p.ty);
                        tc.declare_var(p.name.clone(), pty, Mutability::Imm);
                    }
                    if let Some(eb) = expr_body {
                        let rt = tc.check_expr(eb);
                        if let Some(ref expected) = return_type {
                            let norm = tc.normalize_type_with_defs(expected);
                            tc.check_assignable(&norm, &rt, eb.span());
                        } else {
                            deduced_ret = Some(rt);
                        }
                    } else {
                        for st in body {
                            tc.check_stmt(st);
                        }
                    }
                });
                self.current_return_type = prev_ret;
                if let Some(ret) = deduced_ret {
                    MlgType::FnType {
                        params: param_tys,
                        ret: Box::new(ret),
                        purity: None,
                        clearance: None,
                    }
                } else {
                    MlgType::Closure
                }
            }
            Expr::Ident(name, span) => {
                if BUILTIN_MODULES.contains(&name.as_str()) {
                    return MlgType::Rune(name.clone());
                }
                if name == "None" {
                    return MlgType::Option(Box::new(MlgType::Any));
                }
                if let Some((ename, vname)) = name.split_once("::") {
                    if let Some(edef) = self.enums.get(ename) {
                        if let Some(vdef) = edef.variants.iter().find(|v| v.name == vname) {
                            if !vdef.fields.is_empty() {
                                self.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Вариант перечисления '{}::{}' требует {} аргумент(ов)",
                                        ename,
                                        vname,
                                        vdef.fields.len()
                                    ),
                                    *span,
                                ));
                            }
                            return MlgType::Enum(ename.to_string());
                        }
                    }
                }
                if self.seals.contains_key(name) {
                    return MlgType::FuncRef;
                }
                if let Some(info) = self.lookup_var(name) {
                    return info.ty;
                }
                if self.runes.contains_key(name) {
                    return MlgType::Rune(name.clone());
                }
                if self.structs.contains_key(name) {
                    return MlgType::Struct(name.clone());
                }
                if self.enums.contains_key(name) {
                    return MlgType::Enum(name.clone());
                }
                if let Some(ref rname) = self.current_rune {
                    if let Some((fty, _)) = self.lookup_rune_field(rname, name) {
                        return fty;
                    }
                }
                let cands = self.known_ident_candidates();
                let mut err = Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Необъявленный идентификатор '{}'", name),
                    *span,
                );
                if let Some(s) = suggest_similar(name, cands.iter().map(|s| s.as_str())) {
                    err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                }
                self.diagnostics.push(err);
                MlgType::Any
            }
            Expr::ArrayLit(items, _) => {
                if let Some(first) = items.first() {
                    let t0 = self.check_expr(first);
                    for item in items.iter().skip(1) {
                        let _ = self.check_expr(item);
                    }
                    MlgType::Array(Box::new(t0))
                } else {
                    MlgType::Array(Box::new(MlgType::Any))
                }
            }
            Expr::MapLit(entries, _) => {
                let mut val_ty = MlgType::Any;
                for (i, (k, v)) in entries.iter().enumerate() {
                    let _ = self.check_expr(k);
                    let vt = self.check_expr(v);
                    if i == 0 {
                        val_ty = vt;
                    }
                }
                MlgType::Map(Box::new(MlgType::String), Box::new(val_ty))
            }
            Expr::Cast {
                target_type, expr, ..
            } => {
                let _ = self.check_expr(expr);
                self.normalize_type_with_defs(target_type)
            }
            Expr::TryProp { expr, span } => {
                let inner_ty = self.check_expr(expr);
                match inner_ty {
                    MlgType::Result(ok_t, _) => *ok_t,
                    MlgType::Option(val_t) => *val_t,
                    MlgType::Any => MlgType::Any,
                    other => {
                        self.diagnostics.push(Diagnostic::error_with_details(
                            "E026",
                            ErrorKind::TypeError,
                            format!(
                                "Оператор распространения ошибок '?' применим только к result<T, E> или option<T>, получено '{}'",
                                other.display_name()
                            ),
                            "Удалите '?' или измените возвращаемый тип выражения на result<T, E> / option<T>.",
                            *span,
                        ));
                        MlgType::Any
                    }
                }
            }
            Expr::Pipeline {
                value,
                target_fn,
                extra_args,
                span,
            } => {
                let _ = self.check_expr(value);
                for a in extra_args {
                    let _ = self.check_expr(a);
                }
                if let Some(seal) = self.seals.get(target_fn).cloned() {
                    let min_req = seal
                        .params
                        .iter()
                        .filter(|p| p.default_expr.is_none() && !p.is_variadic)
                        .count();
                    let passed = 1 + extra_args.len();
                    let has_var = seal.params.last().map(|p| p.is_variadic).unwrap_or(false);
                    if passed < min_req || (!has_var && passed > seal.params.len()) {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Целевая функция конвейера '{}' ожидает от {} до {} аргумент(ов), передано {}",
                                target_fn,
                                min_req,
                                seal.params.len(),
                                passed
                            ),
                            *span,
                        ));
                    }
                    if seal.purity > self.current_purity {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::PurityViolationError,
                            format!(
                                "Нельзя вызывать '[purity: {}]' функцию '{}' из контекста '[purity: {}]'",
                                seal.purity.as_str(),
                                target_fn,
                                self.current_purity.as_str()
                            ),
                            *span,
                        ));
                    }
                    self.normalize_type_with_defs(&seal.return_type)
                } else if self.lookup_var(target_fn).is_some() {
                    MlgType::Any
                } else {
                    let mut err = Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Неизвестная функция в конвейере '{}'", target_fn),
                        *span,
                    );
                    if let Some(s) =
                        suggest_similar(target_fn, self.seals.keys().map(|k| k.as_str()))
                    {
                        err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                    }
                    self.diagnostics.push(err);
                    MlgType::Any
                }
            }
            Expr::Unary { op, expr, span } => {
                let t = self.check_expr(expr);
                match op {
                    UnaryOp::Neg => {
                        if t.is_numeric()
                            || t == MlgType::Complex
                            || t == MlgType::Vector2
                            || t == MlgType::Vector3
                            || t == MlgType::Any
                        {
                            t
                        } else {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Нельзя применить унарный '-' к типу '{}'",
                                    t.display_name()
                                ),
                                *span,
                            ));
                            MlgType::Any
                        }
                    }
                    UnaryOp::Not => {
                        if t != MlgType::Bool && t != MlgType::Any {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Логическое отрицание '!' требует 'bool', получено '{}'",
                                    t.display_name()
                                ),
                                *span,
                            ));
                        }
                        MlgType::Bool
                    }
                    UnaryOp::BitNot => {
                        if !t.is_integer() && t != MlgType::Any {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Побитовое отрицание '~' требует целочисленный тип, получено '{}'",
                                    t.display_name()
                                ),
                                *span,
                            ));
                            MlgType::Int
                        } else {
                            t
                        }
                    }
                }
            }
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => {
                let lt = self.check_expr(left);
                let rt = self.check_expr(right);
                match op {
                    BinOp::Add => {
                        if lt == MlgType::String && rt == MlgType::String {
                            MlgType::String
                        } else if lt == MlgType::String || rt == MlgType::String {
                            self.diagnostics.push(Diagnostic::error_with_details(
                                "E012",
                                ErrorKind::CastRequiredError,
                                format!(
                                    "Неявное приведение к строке запрещено между '{}' и '{}'",
                                    lt.display_name(),
                                    rt.display_name()
                                ),
                                "Используйте явное приведение: cast<string>(выражение).",
                                *span,
                            ));
                            MlgType::String
                        } else if lt == MlgType::Complex && rt == MlgType::Complex {
                            MlgType::Complex
                        } else if lt == MlgType::Matrix && rt == MlgType::Matrix {
                            MlgType::Matrix
                        } else if lt == MlgType::Vector2 && rt == MlgType::Vector2 {
                            MlgType::Vector2
                        } else if lt == MlgType::Vector3 && rt == MlgType::Vector3 {
                            MlgType::Vector3
                        } else if lt == MlgType::Any
                            || rt == MlgType::Any
                            || matches!(lt, MlgType::Generic(_))
                            || matches!(rt, MlgType::Generic(_))
                        {
                            if matches!(lt, MlgType::Generic(_)) {
                                lt
                            } else if matches!(rt, MlgType::Generic(_)) {
                                rt
                            } else {
                                MlgType::Any
                            }
                        } else if lt.is_numeric() && rt.is_numeric() {
                            self.resolve_numeric_binop(&lt, &rt, left, right, "+", *span)
                        } else if self.has_trait_impl(&lt.display_name(), "Add") {
                            lt
                        } else {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Операция '+' неприменима к '{}' и '{}'",
                                    lt.display_name(),
                                    rt.display_name()
                                ),
                                *span,
                            ));
                            MlgType::Any
                        }
                    }
                    BinOp::Sub | BinOp::Mul | BinOp::Div => {
                        let op_trait = match op {
                            BinOp::Sub => "Sub",
                            BinOp::Mul => "Mul",
                            BinOp::Div => "Div",
                            _ => "",
                        };
                        if lt == MlgType::Complex && rt == MlgType::Complex {
                            MlgType::Complex
                        } else if (*op == BinOp::Mul || *op == BinOp::Sub)
                            && lt == MlgType::Matrix
                            && rt == MlgType::Matrix
                        {
                            MlgType::Matrix
                        } else if (lt == MlgType::Vector2 && rt == MlgType::Vector2)
                            || (lt == MlgType::Vector3 && rt == MlgType::Vector3)
                        {
                            lt
                        } else if lt == MlgType::Any
                            || rt == MlgType::Any
                            || matches!(lt, MlgType::Generic(_))
                            || matches!(rt, MlgType::Generic(_))
                        {
                            MlgType::Any
                        } else if lt.is_numeric() && rt.is_numeric() {
                            self.resolve_numeric_binop(&lt, &rt, left, right, op.symbol(), *span)
                        } else if !op_trait.is_empty() && self.has_trait_impl(&lt.display_name(), op_trait) {
                            lt
                        } else {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Операция '{}' неприменима к '{}' и '{}'",
                                    op.symbol(),
                                    lt.display_name(),
                                    rt.display_name()
                                ),
                                *span,
                            ));
                            MlgType::Any
                        }
                    }
                    BinOp::Mod
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr => {
                        if *op == BinOp::Mod && self.has_trait_impl(&lt.display_name(), "Mod") {
                            return lt;
                        }
                        if (!lt.is_integer() && lt != MlgType::Any && !matches!(lt, MlgType::BigInt))
                            || (!rt.is_integer() && rt != MlgType::Any && !matches!(rt, MlgType::BigInt))
                        {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Оператор '{}' требует целочисленные операнды",
                                    op.symbol()
                                ),
                                *span,
                            ));
                        }
                        if lt == MlgType::Byte && rt == MlgType::Byte {
                            MlgType::Byte
                        } else if lt.is_integer() || lt == MlgType::BigInt {
                            lt
                        } else {
                            MlgType::Int
                        }
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let both_ints_with_lit = (lt.is_integer()
                            && matches!(right.as_ref(), Expr::Int(_, _)))
                            || (rt.is_integer() && matches!(left.as_ref(), Expr::Int(_, _)));
                        if lt != rt
                            && lt != MlgType::Any
                            && rt != MlgType::Any
                            && !matches!(lt, MlgType::Generic(_))
                            && !matches!(rt, MlgType::Generic(_))
                            && !both_ints_with_lit
                        {
                            self.diagnostics.push(Diagnostic::error_with_details(
                                "E012",
                                ErrorKind::CastRequiredError,
                                format!(
                                    "Нельзя сравнивать '{}' и '{}' без явного 'cast<{}>(...)'",
                                    lt.display_name(),
                                    rt.display_name(),
                                    lt.display_name()
                                ),
                                format!(
                                    "Приведите второй операнд: cast<{}>(...).",
                                    lt.display_name()
                                ),
                                *span,
                            ));
                        }
                        MlgType::Bool
                    }
                    BinOp::And | BinOp::Or => {
                        if (lt != MlgType::Bool && lt != MlgType::Any)
                            || (rt != MlgType::Bool && rt != MlgType::Any)
                        {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                format!(
                                    "Логический оператор '{}' требует операнды типа 'bool'",
                                    op.symbol()
                                ),
                                *span,
                            ));
                        }
                        MlgType::Bool
                    }
                }
            }
            Expr::Construct {
                type_name,
                args,
                span,
            } => {
                let mut arg_types = Vec::with_capacity(args.len());
                for a in args {
                    arg_types.push(self.check_expr(a));
                }
                self.check_construct(type_name, args, &arg_types, *span)
            }
            Expr::Call { callee, args, span } => {
                if callee == "sizeof" {
                    if args.len() != 1 {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            "sizeof(...) ожидает ровно 1 аргумент (тип или выражение)",
                            *span,
                        ));
                    } else if let Some(Expr::Ident(tname, _)) = args.first() {
                        let known_type = matches!(
                            tname.as_str(),
                            "int"
                                | "i8"
                                | "i16"
                                | "i32"
                                | "i64"
                                | "u8"
                                | "u16"
                                | "u32"
                                | "u64"
                                | "float"
                                | "double"
                                | "bool"
                                | "char"
                                | "byte"
                                | "ptr"
                                | "string"
                                | "vector2"
                                | "vector3"
                                | "complex"
                        ) || self.structs.contains_key(tname)
                            || self.enums.contains_key(tname)
                            || self.runes.contains_key(tname);
                        if !known_type && self.lookup_var(tname).is_none() {
                            let _ = self.check_expr(&args[0]);
                        }
                    } else if let Some(a0) = args.first() {
                        let _ = self.check_expr(a0);
                    }
                    return MlgType::Int;
                }

                let mut arg_types = Vec::with_capacity(args.len());
                for a in args {
                    arg_types.push(self.check_expr(a));
                }

                if let Some((ename, vname)) = callee.split_once("::") {
                    if let Some(edef) = self.enums.get(ename).cloned() {
                        if let Some(vdef) = edef.variants.iter().find(|v| v.name == vname) {
                            if vdef.fields.len() != args.len() {
                                self.diagnostics.push(Diagnostic::error(
                                    ErrorKind::TypeError,
                                    format!(
                                        "Вариант '{}::{}' ожидает {} аргумент(ов), передано {}",
                                        ename,
                                        vname,
                                        vdef.fields.len(),
                                        args.len()
                                    ),
                                    *span,
                                ));
                            } else {
                                for (i, (_, fty)) in vdef.fields.iter().enumerate() {
                                    let norm = self.normalize_type_with_defs(fty);
                                    self.check_assignable_expr(
                                        &norm,
                                        &args[i],
                                        &arg_types[i],
                                        *span,
                                    );
                                }
                            }
                            return MlgType::Enum(ename.to_string());
                        } else {
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("В перечислении '{}' нет варианта '{}'", ename, vname),
                                *span,
                            );
                            if let Some(s) = suggest_similar(
                                vname,
                                edef.variants.iter().map(|v| v.name.as_str()),
                            ) {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                            return MlgType::Enum(ename.to_string());
                        }
                    }
                }

                if self.runes.contains_key(callee) || self.structs.contains_key(callee) {
                    return self.check_construct(callee, args, &arg_types, *span);
                }

                match callee.as_str() {
                    "vector2" => MlgType::Vector2,
                    "vector3" => MlgType::Vector3,
                    "matrix" => MlgType::Matrix,
                    "complex" => MlgType::Complex,
                    "ptr" => MlgType::Ptr,
                    "byte" => MlgType::Byte,
                    "Some" => MlgType::Option(Box::new(
                        arg_types.into_iter().next().unwrap_or(MlgType::Any),
                    )),
                    "None" => MlgType::Option(Box::new(MlgType::Any)),
                    "Ok" => MlgType::Result(
                        Box::new(arg_types.into_iter().next().unwrap_or(MlgType::Void)),
                        Box::new(MlgType::Any),
                    ),
                    "Err" => MlgType::Result(
                        Box::new(MlgType::Any),
                        Box::new(arg_types.into_iter().next().unwrap_or(MlgType::Any)),
                    ),
                    "int" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64"
                    | "float" | "double" | "string" | "bool" | "char" => {
                        self.diagnostics.push(Diagnostic::error_with_details(
                            "E012",
                            ErrorKind::CastRequiredError,
                            format!(
                                "Функциональное приведение '{}(...)' запрещено - используйте 'cast<{}>(...)'",
                                callee, callee
                            ),
                            format!("Замените {}(x) на cast<{}>(x).", callee, callee),
                            *span,
                        ));
                        MlgType::Int
                    }
                    "len" => MlgType::Int,
                    _ => {
                        if let Some(seal) = self.seals.get(callee).cloned() {
                            return self.check_seal_call(callee, &seal, args, &arg_types, *span);
                        }
                        if let Some(info) = self.lookup_var(callee) {
                            if matches!(
                                info.ty,
                                MlgType::Closure | MlgType::FuncRef | MlgType::Any
                            ) {
                                return MlgType::Any;
                            }
                        }
                        if let Some(rname) = self.current_rune.clone() {
                            if self.has_rune_method(&rname, callee) {
                                return self.check_method_call(
                                    &MlgType::Rune(rname),
                                    callee,
                                    args,
                                    &arg_types,
                                    *span,
                                );
                            }
                        }
                        let cands = self.known_ident_candidates();
                        let mut err = Diagnostic::error(
                            ErrorKind::TypeError,
                            format!("Неизвестная функция или класс rune '{}'", callee),
                            *span,
                        );
                        if let Some(s) = suggest_similar(callee, cands.iter().map(|s| s.as_str())) {
                            err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                        }
                        self.diagnostics.push(err);
                        MlgType::Any
                    }
                }
            }
            Expr::MethodCall {
                object,
                method,
                args,
                span,
            } => {
                let mut arg_types = Vec::with_capacity(args.len());
                for a in args {
                    arg_types.push(self.check_expr(a));
                }
                if let Expr::Ident(mod_name, _) = object.as_ref() {
                    if let Some(ret) =
                        self.check_builtin_module_call(mod_name, method, args, *span)
                    {
                        return ret;
                    }
                    if self.runes.contains_key(mod_name.as_str())
                        && self.lookup_var(mod_name).is_none()
                    {
                        return self.check_method_call(
                            &MlgType::Rune(mod_name.clone()),
                            method,
                            args,
                            &arg_types,
                            *span,
                        );
                    }
                }

                let obj_ty = self.check_expr(object);
                self.check_method_call(&obj_ty, method, args, &arg_types, *span)
            }
            Expr::MemberAccess {
                object,
                field,
                span,
            } => {
                let obj_ty = self.check_expr(object);
                self.check_member_access(&obj_ty, field, *span)
                    .map(|(t, _)| t)
                    .unwrap_or(MlgType::Any)
            }
            Expr::Index {
                object,
                index,
                span,
            } => {
                let obj_ty = self.check_expr(object);
                let idx_ty = self.check_expr(index);
                match obj_ty {
                    MlgType::Array(inner) => {
                        if !idx_ty.is_integer() && idx_ty != MlgType::Any {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                "Индекс массива должен быть целым числом",
                                *span,
                            ));
                        }
                        *inner
                    }
                    MlgType::Bytes => {
                        if !idx_ty.is_integer() && idx_ty != MlgType::Any {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::TypeError,
                                "Индекс буфера bytes должен быть целым числом",
                                *span,
                            ));
                        }
                        MlgType::Byte
                    }
                    MlgType::Map(_, val_ty) | MlgType::SortedMap(_, val_ty) => *val_ty,
                    MlgType::Bitset => MlgType::Bool,
                    MlgType::String => MlgType::Char,
                    _ => MlgType::Any,
                }
            }
            Expr::Slice {
                object,
                start,
                end,
                span,
            } => {
                let obj_ty = self.check_expr(object);
                if let Some(s) = start {
                    let st = self.check_expr(s);
                    if !st.is_integer() && st != MlgType::Any {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Начало среза должно быть целым числом",
                            *span,
                        ));
                    }
                }
                if let Some(e) = end {
                    let et = self.check_expr(e);
                    if !et.is_integer() && et != MlgType::Any {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            "Конец среза должен быть целым числом",
                            *span,
                        ));
                    }
                }
                obj_ty
            }
        }
    }

    fn check_seal_call(
        &mut self,
        callee: &str,
        seal: &SealDef,
        args: &[Expr],
        arg_types: &[MlgType],
        span: Span,
    ) -> MlgType {
        let has_variadic = seal.params.last().map(|p| p.is_variadic).unwrap_or(false);
        let min_required = seal
            .params
            .iter()
            .filter(|p| p.default_expr.is_none() && !p.is_variadic)
            .count();
        let has_named = args.iter().any(|a| matches!(a, Expr::NamedArg { .. }));

        if !has_named {
            if args.len() < min_required || (!has_variadic && args.len() > seal.params.len()) {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    if min_required == seal.params.len() && !has_variadic {
                        format!(
                            "Функция '{}' ожидает {} аргумент(ов), передано {}",
                            callee,
                            seal.params.len(),
                            args.len()
                        )
                    } else {
                        format!(
                            "Функция '{}' ожидает от {} до {} аргумент(ов), передано {}",
                            callee,
                            min_required,
                            if has_variadic { 999 } else { seal.params.len() },
                            args.len()
                        )
                    },
                    span,
                ));
            }
        } else {
            // Проверяем имена именованных аргументов
            for a in args {
                if let Expr::NamedArg { name, span: nsp, .. } = a {
                    if !seal.params.iter().any(|p| p.name == *name) {
                        let mut err = Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "У функции '{}' нет параметра с именем '{}'",
                                callee, name
                            ),
                            *nsp,
                        );
                        if let Some(s) = suggest_similar(
                            name,
                            seal.params.iter().map(|p| p.name.as_str()),
                        ) {
                            err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                        }
                        self.diagnostics.push(err);
                    }
                }
            }
        }

        if seal.purity > self.current_purity {
            self.diagnostics.push(Diagnostic::error(
                ErrorKind::PurityViolationError,
                format!(
                    "Нарушение чистоты: контекст '[purity: {}]' не может вызывать '[purity: {}]' функцию '{}'",
                    self.current_purity.as_str(),
                    seal.purity.as_str(),
                    callee
                ),
                span,
            ));
        }

        if seal.is_danger {
            let req = seal.danger_clearance.unwrap_or(ClearanceLevel::Kernel);
            if self.current_clearance < req {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::ClearanceError,
                    format!(
                        "Вызов опасной функции '{}' требует допуск '{}', текущий допуск '{}'",
                        callee,
                        req.as_str(),
                        self.current_clearance.as_str()
                    ),
                    span,
                ));
            }
        }

        // Вывод и проверка ограничений обобщённых параметров <T: comparable | numeric | Trait> и where
        let mut generic_bindings: HashMap<String, MlgType> = HashMap::new();
        let mut gp_bounds: HashMap<String, Vec<String>> = HashMap::new();
        for gp in &seal.type_params {
            let mut b = gp.bounds.clone();
            if let Some(ref single) = gp.bound {
                if !b.contains(single) {
                    b.push(single.clone());
                }
            }
            gp_bounds.insert(gp.name.clone(), b);
        }
        for wb in &seal.where_bounds {
            let entry = gp_bounds.entry(wb.type_param.clone()).or_default();
            for b in &wb.bounds {
                if !entry.contains(b) {
                    entry.push(b.clone());
                }
            }
        }

        for (idx, param) in seal.params.iter().enumerate() {
            if let Some(arg_ty) = arg_types.get(idx) {
                let p_name = param.ty.display_name();
                if let Some(bounds) = gp_bounds.get(&p_name) {
                    for bound in bounds {
                        if !self.type_satisfies_bound(arg_ty, bound) {
                            let code = if matches!(bound.as_str(), "numeric" | "comparable") {
                                "E015"
                            } else {
                                "E029"
                            };
                            let kind = if code == "E029" {
                                ErrorKind::TraitError
                            } else {
                                ErrorKind::TypeError
                            };
                            self.diagnostics.push(Diagnostic::error_with_details(
                                code,
                                kind,
                                format!(
                                    "Тип '{}' не удовлетворяет ограничению '{}: {}' функции '{}'",
                                    arg_ty.display_name(),
                                    p_name,
                                    bound,
                                    callee
                                ),
                                format!("Реализуйте 'impl {} for {}' или передайте совместимый тип.", bound, arg_ty.display_name()),
                                span,
                            ));
                        }
                    }
                    generic_bindings.insert(p_name, arg_ty.clone());
                }
            }
        }

        let ret_ty = self.normalize_type_with_defs(&seal.return_type);
        Self::substitute_generic(&ret_ty, &generic_bindings)
    }

    fn substitute_generic(ty: &MlgType, map: &HashMap<String, MlgType>) -> MlgType {
        match ty {
            MlgType::Generic(g) | MlgType::Rune(g) if map.contains_key(g) => {
                map.get(g).cloned().unwrap_or_else(|| ty.clone())
            }
            MlgType::Array(inner) => {
                MlgType::Array(Box::new(Self::substitute_generic(inner, map)))
            }
            MlgType::Option(inner) => {
                MlgType::Option(Box::new(Self::substitute_generic(inner, map)))
            }
            MlgType::Result(o, e) => MlgType::Result(
                Box::new(Self::substitute_generic(o, map)),
                Box::new(Self::substitute_generic(e, map)),
            ),
            _ => ty.clone(),
        }
    }

    fn check_builtin_module_call(
        &mut self,
        mod_name: &str,
        method: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<MlgType> {
        match mod_name {
            "System" => {
                if matches!(
                    method,
                    "echo"
                        | "echoln"
                        | "write"
                        | "print"
                        | "println"
                        | "input"
                        | "input_int"
                        | "input_double"
                        | "input_bool"
                        | "read_line"
                        | "read_int"
                        | "read_double"
                        | "set_color"
                        | "reset_color"
                        | "clear"
                ) && self.current_purity < PurityLevel::Io
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Нельзя выполнять консольный ввод-вывод 'System->>{}()' внутри функции с '[purity: pure]'",
                            method
                        ),
                        span,
                    ));
                }
                Some(self.stdlib_return_type("System", method))
            }
            "SystemCore" => {
                if self.current_purity < PurityLevel::Sys {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Нельзя вызывать 'SystemCore->>{}()' без контракта '[purity: sys]'",
                            method
                        ),
                        span,
                    ));
                }
                let required = if method == "inspect_system_dir" {
                    ClearanceLevel::Root
                } else {
                    ClearanceLevel::Kernel
                };
                if self.current_clearance < required {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::ClearanceError,
                        format!(
                            "SystemCore->>{}() требует '#[clearance({})]' или выше (текущий: '{}')",
                            method,
                            required.as_str(),
                            self.current_clearance.as_str()
                        ),
                        span,
                    ));
                } else if self.current_return_type.is_some()
                    && !self.current_seal_has_explicit_clearance
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::ClearanceError,
                        format!(
                            "Функция, вызывающая SystemCore->>{}(), обязана явно указать '#[clearance({})]' или 'seal#danger[clearance: {}, ...]'",
                            method,
                            required.as_str(),
                            required.as_str()
                        ),
                        span,
                    ));
                }
                Some(self.stdlib_return_type("SystemCore", method))
            }
            "File" | "Path" => {
                if !self.bound_modules.contains("Files") && !self.bound_modules.contains("Win") {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E003",
                        ErrorKind::PrologueError,
                        format!(
                            "Модуль '{}' требует подключения 'Files@1.0' или 'Win@1.0' в vault<...>::bind;",
                            mod_name
                        ),
                        "Добавьте Files@1.0 (или Win@1.0) в директиву vault<...>::bind;.",
                        span,
                    ));
                }
                if mod_name == "File" && self.current_purity < PurityLevel::Io {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Операция 'File->>{}()' требует '[purity: io]' или '[purity: sys]'",
                            method
                        ),
                        span,
                    ));
                }
                if mod_name == "File"
                    && matches!(
                        method,
                        "patch_bytes" | "delete" | "copy" | "move" | "create_dir" | "open"
                    )
                {
                    if let Some(first_arg) = args.first() {
                        if let Some(sys_path) = Self::is_system_path_literal(first_arg) {
                            if self.current_clearance < ClearanceLevel::Kernel {
                                self.diagnostics.push(Diagnostic::error(
                                    ErrorKind::ClearanceError,
                                    format!(
                                        "Запись или изменение в системном каталоге '{}' требует '#[clearance(kernel)]'",
                                        sys_path
                                    ),
                                    span,
                                ));
                            }
                        }
                    }
                }
                Some(self.stdlib_return_type(mod_name, method))
            }
            "Win" | "Win32" | "Win64" => {
                if !self.bound_modules.contains(mod_name) {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E003",
                        ErrorKind::PrologueError,
                        format!(
                            "Использование '{}'->>'{}()' требует подключения '{}@1.0' в vault<...>::bind;",
                            mod_name, method, mod_name
                        ),
                        format!("Добавьте {}@1.0 в vault<...>::bind;.", mod_name),
                        span,
                    ));
                }
                if matches!(
                    method,
                    "exec"
                        | "exec_capture"
                        | "reg_read"
                        | "reg_write"
                        | "env_set"
                        | "set_current_dir"
                        | "sleep"
                        | "Sleep"
                        | "clipboard_get"
                        | "clipboard_set"
                ) && self.current_purity < PurityLevel::Sys
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Системный вызов '{}->>{}()' требует контракта '[purity: sys]'",
                            mod_name, method
                        ),
                        span,
                    ));
                }
                if matches!(method, "exec" | "exec_capture")
                    && self.current_clearance < ClearanceLevel::Kernel
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::ClearanceError,
                        format!(
                            "{}->>{}() требует уровня допуска '#[clearance(kernel)]' или выше",
                            mod_name, method
                        ),
                        span,
                    ));
                }
                if matches!(method, "reg_read" | "reg_write") {
                    if let Some(Expr::String(hive, _)) = args.first() {
                        if hive.eq_ignore_ascii_case("HKLM")
                            && self.current_clearance < ClearanceLevel::Root
                        {
                            self.diagnostics.push(Diagnostic::error(
                                ErrorKind::ClearanceError,
                                "Доступ к ветке реестра HKLM требует '#[clearance(root)]'",
                                span,
                            ));
                        }
                    }
                }
                Some(self.stdlib_return_type(mod_name, method))
            }
            "Time" => {
                if !self.bound_modules.contains("Time") {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E003",
                        ErrorKind::PrologueError,
                        format!(
                            "Модуль 'Time' требует подключения 'Time@1.0' в vault<...>::bind; (вызов 'Time->>{}()')",
                            method
                        ),
                        "Добавьте Time@1.0 в директиву vault<...>::bind;.",
                        span,
                    ));
                }
                let needs_win = matches!(
                    method,
                    "local_datetime" | "local_info" | "date" | "time" | "timezone" | "weekday"
                ) || (method == "format" && args.len() <= 1);
                if needs_win
                    && !self.bound_modules.contains("Win")
                    && !self.bound_modules.contains("Win32")
                    && !self.bound_modules.contains("Win64")
                {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E003",
                        ErrorKind::PrologueError,
                        format!(
                            "Для Time->>{}() нужно подключить вместе библиотеки Time@1.0 и Win@1.0",
                            method
                        ),
                        "Укажите в прологе: vault<Program@1.0, System@1.0, Time@1.0, Win@1.0>::bind;",
                        span,
                    ));
                }
                if matches!(
                    method,
                    "sleep"
                        | "now"
                        | "now_ms"
                        | "elapsed"
                        | "start_stopwatch"
                        | "elapsed_stopwatch"
                        | "stop_stopwatch"
                        | "reset_stopwatch"
                        | "local_datetime"
                        | "local_info"
                        | "date"
                        | "time"
                        | "timezone"
                        | "weekday"
                ) && self.current_purity < PurityLevel::Io
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Вызов времени/ожидания 'Time->>{}()' недоступен в '[purity: pure]'",
                            method
                        ),
                        span,
                    ));
                }
                if method == "sleep" {
                    if let Some(arg0) = args.first() {
                        let lit_secs = match arg0 {
                            Expr::Float(v, _) => Some(*v),
                            Expr::Int(v, _) => Some(*v as f64),
                            _ => None,
                        };
                        if let Some(s) = lit_secs {
                            if s > malgorath_time::LONG_SLEEP_WARN_SECS {
                                self.diagnostics.push(Diagnostic::warning(
                                    format!(
                                        "[W001] Долгий сон Time->>sleep({:.2} с) превышает {:.0} секунд.",
                                        s,
                                        malgorath_time::LONG_SLEEP_WARN_SECS
                                    ),
                                    span,
                                ));
                            }
                        }
                    }
                }
                Some(self.stdlib_return_type("Time", method))
            }
            "OS" | "Control" => {
                if mod_name == "OS" && !self.bound_modules.contains("OS") {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E003",
                        ErrorKind::PrologueError,
                        format!(
                            "Модуль 'OS' требует подключения 'OS@1.0' в vault<...>::bind; (вызов 'OS->>{}()')",
                            method
                        ),
                        "Добавьте OS@1.0 и #[clearance(root)] в заголовок файла.",
                        span,
                    ));
                }
                if self.current_purity < PurityLevel::Sys {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Нельзя вызывать '{}->>{}()' без контракта '[purity: sys]'",
                            mod_name, method
                        ),
                        span,
                    ));
                }
                if self.current_clearance < ClearanceLevel::Root {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E028",
                        ErrorKind::AccessDenied,
                        malgorath_os::ROOT_ACCESS_DENIED_MSG,
                        "Запустите программу от имени администратора (root) и укажите #[clearance(root)].",
                        span,
                    ));
                }
                Some(self.stdlib_return_type(mod_name, method))
            }
            "Mem" => {
                if self.unsafe_depth == 0
                    && !self.program.manual_memory
                    && self.current_clearance < ClearanceLevel::Root
                {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E028",
                        ErrorKind::AccessDenied,
                        "Вызовы 'Mem->>*()' требуют блока 'unsafe <{ ... }>' либо '#[clearance(root)]' / '#[memory(manual)]'",
                        "Оберните операции Mem в блок unsafe <{ ... }>.",
                        span,
                    ));
                }
                Some(self.stdlib_return_type("Mem", method))
            }
            "Ffi" => {
                if self.current_clearance < ClearanceLevel::Kernel {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E028",
                        ErrorKind::AccessDenied,
                        format!(
                            "Вызов 'Ffi->>{}()' требует допуска не ниже '#[clearance(kernel)]'",
                            method
                        ),
                        "Укажите #[clearance(kernel)] или #[clearance(root)].",
                        span,
                    ));
                }
                Some(self.stdlib_return_type("Ffi", method))
            }
            "Process" => {
                if matches!(method, "env_set" | "set_cwd" | "run_capture" | "run_timeout")
                    && self.current_clearance < ClearanceLevel::Root
                {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E028",
                        ErrorKind::AccessDenied,
                        format!(
                            "Метод 'Process->>{}()' изменяет окружение или запускает процесс и требует '#[clearance(root)]'",
                            method
                        ),
                        "Укажите #[clearance(root)] в прологе или контракте функции.",
                        span,
                    ));
                }
                if self.current_purity < PurityLevel::Io
                    && matches!(
                        method,
                        "run_capture" | "run_timeout" | "env_set" | "set_cwd" | "wait_ctrl_c"
                    )
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Вызов 'Process->>{}()' требует '[purity: io]' или '[purity: sys]'",
                            method
                        ),
                        span,
                    ));
                }
                Some(self.stdlib_return_type("Process", method))
            }
            "Net" => {
                if matches!(method, "tcp_listen" | "udp_bind")
                    && self.current_clearance < ClearanceLevel::Kernel
                {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E028",
                        ErrorKind::AccessDenied,
                        format!(
                            "Открытие прослушивающего сокета 'Net->>{}()' требует '#[clearance(kernel)]'",
                            method
                        ),
                        "Укажите #[clearance(kernel)] или #[clearance(root)].",
                        span,
                    ));
                }
                if self.current_purity < PurityLevel::Io {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!("Сетевой вызов 'Net->>{}()' требует '[purity: io]'", method),
                        span,
                    ));
                }
                Some(self.stdlib_return_type("Net", method))
            }
            "Console" | "Db" | "Log" | "Image" | "Gui" | "Thread" | "Patch" | "Audio"
            | "Arrow" | "Archive" | "Env" => {
                if self.current_purity < PurityLevel::Io
                    && !matches!(
                        (mod_name, method),
                        ("Thread", "available_parallelism" | "cpu_count")
                            | ("Diff", _)
                            | ("Patch", "create")
                            | ("Audio", "mix")
                            | ("Env", "get" | "has" | "keys")
                    )
                {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::PurityViolationError,
                        format!(
                            "Операция '{}->>{}()' требует '[purity: io]' или '[purity: sys]'",
                            mod_name, method
                        ),
                        span,
                    ));
                }
                Some(self.stdlib_return_type(mod_name, method))
            }
            "Algebra" | "Geometry" | "Calculus" | "Complex" | "Bytes" | "Map" | "Set"
            | "Stack" | "Queue" | "Deque" | "Heap" | "SortedMap" | "LinkedList" | "Bitset"
            | "Collections" | "Format" | "Disasm" | "Diff" | "Text" | "Regex" | "Crypto"
            | "BigNum" | "Hash" | "Compress" | "Data" | "Random" | "Args" | "Test" | "Iter" => {
                Some(self.stdlib_return_type(mod_name, method))
            }
            _ => None,
        }
    }

    fn resolve_numeric_binop(
        &mut self,
        lt: &MlgType,
        rt: &MlgType,
        left: &Expr,
        right: &Expr,
        sym: &str,
        span: Span,
    ) -> MlgType {
        if lt == rt {
            return lt.clone();
        }
        if lt.is_integer() && matches!(right, Expr::Int(_, _)) {
            return lt.clone();
        }
        if rt.is_integer() && matches!(left, Expr::Int(_, _)) {
            return rt.clone();
        }
        self.diagnostics.push(Diagnostic::error_with_details(
            "E012",
            ErrorKind::CastRequiredError,
            format!(
                "Строгая типизация запрещает смешивать '{}' и '{}' в операции '{}' - используйте 'cast<{}>(...)'",
                lt.display_name(),
                rt.display_name(),
                sym,
                lt.display_name()
            ),
            format!("Приведите правый операнд через cast<{}>(...).", lt.display_name()),
            span,
        ));
        lt.clone()
    }

    fn check_construct(
        &mut self,
        name: &str,
        args: &[Expr],
        arg_types: &[MlgType],
        span: Span,
    ) -> MlgType {
        if let Some(rune) = self.runes.get(name) {
            if rune.constructor_params.len() != args.len() {
                self.diagnostics.push(Diagnostic::error(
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
            MlgType::Rune(name.to_string())
        } else if let Some(st) = self.structs.get(name).cloned() {
            let has_named = args.iter().any(|a| matches!(a, Expr::NamedArg { .. }));
            if !has_named {
                let min_req = st
                    .fields
                    .iter()
                    .filter(|f| f.default_expr.is_none())
                    .count();
                if args.len() < min_req || args.len() > st.fields.len() {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!(
                            "Конструктор структуры '{}' ожидает от {} до {} аргумент(ов), передано {}",
                            name,
                            min_req,
                            st.fields.len(),
                            args.len()
                        ),
                        span,
                    ));
                } else {
                    for (i, arg_expr) in args.iter().enumerate() {
                        if let Some(f) = st.fields.get(i) {
                            let fty = self.normalize_type_with_defs(&f.ty);
                            self.check_assignable_expr(&fty, arg_expr, &arg_types[i], span);
                        }
                    }
                }
            } else {
                for a in args {
                    if let Expr::NamedArg {
                        name: fname,
                        value,
                        span: fsp,
                    } = a
                    {
                        if let Some(f) = st.fields.iter().find(|f| f.name == *fname) {
                            let fty = self.normalize_type_with_defs(&f.ty);
                            let vty = self.check_expr(value);
                            self.check_assignable_expr(&fty, value, &vty, *fsp);
                        } else {
                            let mut err = Diagnostic::error(
                                ErrorKind::TypeError,
                                format!("У структуры '{}' нет поля '{}'", name, fname),
                                *fsp,
                            );
                            if let Some(s) = suggest_similar(
                                fname,
                                st.fields.iter().map(|f| f.name.as_str()),
                            ) {
                                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                            }
                            self.diagnostics.push(err);
                        }
                    }
                }
            }
            MlgType::Struct(name.to_string())
        } else {
            let mut err = Diagnostic::error(
                ErrorKind::TypeError,
                format!("Неизвестный класс rune или структура struct '{}'", name),
                span,
            );
            let all_types = self
                .runes
                .keys()
                .chain(self.structs.keys())
                .map(|s| s.as_str());
            if let Some(s) = suggest_similar(name, all_types) {
                err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
            }
            self.diagnostics.push(err);
            MlgType::Any
        }
    }

    fn lookup_rune_field(&self, rune_name: &str, field: &str) -> Option<(MlgType, Mutability)> {
        let mut cur = Some(rune_name);
        while let Some(name) = cur {
            if let Some(r) = self.runes.get(name) {
                if let Some(f) = r.fields.iter().find(|f| f.name == field) {
                    return Some((self.normalize_type_with_defs(&f.ty), f.mutability));
                }
                cur = r.parent.as_deref();
            } else {
                break;
            }
        }
        None
    }

    fn has_rune_method(&self, rune_name: &str, method: &str) -> bool {
        let mut cur = Some(rune_name);
        while let Some(name) = cur {
            if let Some(r) = self.runes.get(name) {
                if r.methods.iter().any(|m| m.name == method) {
                    return true;
                }
                cur = r.parent.as_deref();
            } else {
                break;
            }
        }
        false
    }

    fn check_visibility(
        &mut self,
        owner_rune: &str,
        vis: Visibility,
        member_name: &str,
        span: Span,
    ) {
        match vis {
            Visibility::Open => {}
            Visibility::Locked => {
                if self.current_rune.as_deref() != Some(owner_rune) {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::VisibilityError,
                        format!(
                            "Нет доступа к закрытому ('locked') члену '{}' класса '{}' извне",
                            member_name, owner_rune
                        ),
                        span,
                    ));
                }
            }
            Visibility::Guarded => {
                let allowed = self
                    .current_rune
                    .as_deref()
                    .map(|cur| self.is_descendant(cur, owner_rune))
                    .unwrap_or(false);
                if !allowed {
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::VisibilityError,
                        format!(
                            "Нет доступа к защищённому ('guarded') члену '{}' класса '{}' вне класса и его наследников",
                            member_name, owner_rune
                        ),
                        span,
                    ));
                }
            }
        }
    }

    fn check_member_access(
        &mut self,
        obj_ty: &MlgType,
        field: &str,
        span: Span,
    ) -> Option<(MlgType, Mutability)> {
        match obj_ty {
            MlgType::Rune(rname) => {
                if let Some(st) = self.structs.get(rname).cloned() {
                    if let Some(f) = st.fields.iter().find(|f| f.name == field) {
                        return Some((self.normalize_type_with_defs(&f.ty), f.mutability));
                    }
                    let mut err = Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("У структуры struct '{}' нет поля '{}'", rname, field),
                        span,
                    );
                    if let Some(s) = suggest_similar(field, st.fields.iter().map(|f| f.name.as_str()))
                    {
                        err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                    }
                    self.diagnostics.push(err);
                    return None;
                }
                let mut found: Option<(String, Visibility, MlgType, Mutability)> = None;
                let mut all_fields = Vec::new();
                let mut cur: Option<String> = Some(rname.clone());
                while let Some(name) = cur {
                    if let Some(r) = self.runes.get(&name) {
                        for f in &r.fields {
                            all_fields.push(f.name.clone());
                        }
                        if let Some(f) = r.fields.iter().find(|f| f.name == field) {
                            found = Some((
                                name.clone(),
                                f.visibility,
                                self.normalize_type_with_defs(&f.ty),
                                f.mutability,
                            ));
                            break;
                        }
                        cur = r.parent.clone();
                    } else {
                        break;
                    }
                }
                if let Some((owner, vis, ty, mutab)) = found {
                    self.check_visibility(&owner, vis, field, span);
                    return Some((ty, mutab));
                }
                let mut err = Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("У класса rune '{}' нет поля '{}'", rname, field),
                    span,
                );
                if let Some(s) = suggest_similar(field, all_fields.iter().map(|s| s.as_str())) {
                    err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                }
                self.diagnostics.push(err);
                None
            }
            MlgType::Struct(sname) => {
                if let Some(st) = self.structs.get(sname).cloned() {
                    if let Some(f) = st.fields.iter().find(|f| f.name == field) {
                        return Some((self.normalize_type_with_defs(&f.ty), f.mutability));
                    }
                    let mut err = Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("У структуры '{}' нет поля '{}'", sname, field),
                        span,
                    );
                    if let Some(s) = suggest_similar(field, st.fields.iter().map(|f| f.name.as_str()))
                    {
                        err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                    }
                    self.diagnostics.push(err);
                    None
                } else {
                    Some((MlgType::Any, Mutability::Mut))
                }
            }
            MlgType::Tuple(elems) => {
                if let Ok(idx) = field.parse::<usize>() {
                    if let Some(elem_ty) = elems.get(idx) {
                        return Some((elem_ty.clone(), Mutability::Imm));
                    }
                    self.diagnostics.push(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!(
                            "Индекс кортежа '.{}' выходит за предел длины {}",
                            idx,
                            elems.len()
                        ),
                        span,
                    ));
                    return None;
                }
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("У кортежа ожидается числовой индекс (.0, .1, ...), получено '.{}'", field),
                    span,
                ));
                None
            }
            MlgType::TraitObj(_) | MlgType::Any => Some((MlgType::Any, Mutability::Mut)),
            other => {
                self.diagnostics.push(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("У типа '{}' нет поля '{}'", other.display_name(), field),
                    span,
                ));
                None
            }
        }
    }

    fn check_method_call(
        &mut self,
        obj_ty: &MlgType,
        method: &str,
        args: &[Expr],
        _arg_types: &[MlgType],
        span: Span,
    ) -> MlgType {
        let arg_count = args.len();
        match obj_ty {
            MlgType::Rune(rname) => {
                if rname.ends_with("Error") || rname.ends_with("Fault") || rname == "Fault" {
                    return MlgType::String;
                }
                let mut found: Option<(String, Visibility, usize, usize, PurityLevel, MlgType)> =
                    None;
                let mut all_methods = Vec::new();
                let mut cur: Option<String> = Some(rname.clone());
                while let Some(name) = cur {
                    if let Some(r) = self.runes.get(&name) {
                        for m in &r.methods {
                            all_methods.push(m.name.clone());
                        }
                        if let Some(m) = r.methods.iter().find(|m| m.name == method) {
                            let min_req = m
                                .params
                                .iter()
                                .filter(|p| p.default_expr.is_none() && !p.is_variadic)
                                .count();
                            found = Some((
                                name.clone(),
                                m.visibility,
                                min_req,
                                m.params.len(),
                                m.purity,
                                self.normalize_type_with_defs(&m.return_type),
                            ));
                            break;
                        }
                        cur = r.parent.clone();
                    } else {
                        break;
                    }
                }
                if let Some((owner, vis, min_req, max_p, purity, ret)) = found {
                    self.check_visibility(&owner, vis, method, span);
                    if purity > self.current_purity {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::PurityViolationError,
                            format!(
                                "Нельзя вызвать метод '{}' с '[purity: {}]' из контекста '[purity: {}]'",
                                method,
                                purity.as_str(),
                                self.current_purity.as_str()
                            ),
                            span,
                        ));
                    }
                    if arg_count < min_req || arg_count > max_p {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Метод '{}'->>'{}' ожидает {}..{} аргумент(ов), передано {}",
                                rname, method, min_req, max_p, arg_count
                            ),
                            span,
                        ));
                    }
                    return ret;
                }
                if let Some(ret) = self.check_impl_method_call(rname, method, arg_count, span) {
                    return ret;
                }
                let mut err = Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("У класса rune '{}' нет метода '{}'", rname, method),
                    span,
                );
                if let Some(s) = suggest_similar(method, all_methods.iter().map(|s| s.as_str())) {
                    err = err.with_hint(format!("Возможно, вы имели в виду '{}'?", s));
                }
                self.diagnostics.push(err);
                MlgType::Any
            }
            MlgType::Struct(sname) | MlgType::Enum(sname) => {
                if let Some(ret) = self.check_impl_method_call(sname, method, arg_count, span) {
                    return ret;
                }
                MlgType::Any
            }
            MlgType::TraitObj(tname) => {
                if let Some(tr) = self.traits.get(tname).cloned() {
                    if let Some(m) = tr.methods.iter().find(|m| m.name == method) {
                        return self.normalize_type_with_defs(&m.return_type);
                    }
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E029",
                        ErrorKind::TraitError,
                        format!("В интерфейсе '{}' нет метода '{}'", tname, method),
                        "Проверьте объявление trait.",
                        span,
                    ));
                }
                MlgType::Any
            }
            MlgType::Matrix => match method {
                "determinant" | "get" => MlgType::Double,
                "rows" | "cols" => MlgType::Int,
                "inverse" | "transpose" | "eigenvectors" => MlgType::Matrix,
                "eigenvalues" => MlgType::Array(Box::new(MlgType::Complex)),
                _ => MlgType::Any,
            },
            MlgType::Vector2 | MlgType::Vector3 => match method {
                "dot" | "norm" | "x" | "y" | "z" => MlgType::Double,
                "cross" => MlgType::Vector3,
                "normalize" => obj_ty.clone(),
                _ => MlgType::Any,
            },
            MlgType::Complex => match method {
                "modulus" | "argument" | "re" | "im" => MlgType::Double,
                "to_polar" => MlgType::Vector2,
                "conj" => MlgType::Complex,
                _ => MlgType::Any,
            },
            MlgType::Array(inner) => match method {
                "len" | "count" => MlgType::Int,
                "push" | "sort" | "clear" | "reverse" | "sort_by" | "for_each" => MlgType::Void,
                "pop" | "find" | "first" | "last" | "min" | "max" => MlgType::Option(inner.clone()),
                "contains" | "any" | "all" | "is_empty" => MlgType::Bool,
                "slice" | "filter" | "take" | "skip" | "chain" | "collect" | "iter" => {
                    MlgType::Array(inner.clone())
                }
                "enumerate" => MlgType::Array(Box::new(MlgType::Tuple(vec![
                    MlgType::Int,
                    (**inner).clone(),
                ]))),
                "zip" => MlgType::Array(Box::new(MlgType::Tuple(vec![
                    (**inner).clone(),
                    MlgType::Any,
                ]))),
                "map" => MlgType::Array(Box::new(MlgType::Any)),
                "reduce" | "sum" => MlgType::Any,
                "join" => MlgType::String,
                _ => MlgType::Any,
            },
            MlgType::Bytes => match method {
                "len" => MlgType::Int,
                "push" | "set" => MlgType::Void,
                "get" => MlgType::Byte,
                "slice" => MlgType::Bytes,
                "to_string" | "to_hex" => MlgType::String,
                _ => MlgType::Any,
            },
            MlgType::Map(k, v) | MlgType::SortedMap(k, v) => match method {
                "len" => MlgType::Int,
                "set" | "insert" | "clear" => MlgType::Void,
                "get" | "remove" => MlgType::Option(v.clone()),
                "has" | "contains" => MlgType::Bool,
                "keys" => MlgType::Array(k.clone()),
                "values" => MlgType::Array(v.clone()),
                "min_key" | "max_key" => MlgType::Option(k.clone()),
                _ => MlgType::Any,
            },
            MlgType::Set(inner) => match method {
                "insert" | "add" | "push" | "remove" | "contains" | "has" | "is_empty" => {
                    MlgType::Bool
                }
                "len" => MlgType::Int,
                "clear" => MlgType::Void,
                "union" | "intersect" | "diff" => MlgType::Set(inner.clone()),
                "to_array" | "iter" | "collect" => MlgType::Array(inner.clone()),
                _ => MlgType::Any,
            },
            MlgType::Stack(inner) | MlgType::Queue(inner) | MlgType::Deque(inner)
            | MlgType::Heap(inner) | MlgType::LinkedList(inner) => match method {
                "push" | "enqueue" | "push_front" | "push_back" | "clear" => MlgType::Void,
                "pop" | "dequeue" | "peek" | "pop_front" | "pop_back" | "front" | "back"
                | "peek_front" | "peek_back" => MlgType::Option(inner.clone()),
                "len" => MlgType::Int,
                "is_empty" => MlgType::Bool,
                "to_array" | "iter" | "collect" => MlgType::Array(inner.clone()),
                _ => MlgType::Any,
            },
            MlgType::Bitset => match method {
                "set" | "unset" | "clear_bit" | "clear" => MlgType::Void,
                "get" | "test" => MlgType::Bool,
                "count_ones" | "popcount" | "len" => MlgType::Int,
                "to_array" => MlgType::Array(Box::new(MlgType::Int)),
                _ => MlgType::Any,
            },
            MlgType::Option(inner) => match method {
                "is_some" | "is_none" => MlgType::Bool,
                "unwrap" | "unwrap_or" | "expect" => (**inner).clone(),
                "map" | "and_then" => MlgType::Option(Box::new(MlgType::Any)),
                "ok_or" => MlgType::Result(inner.clone(), Box::new(MlgType::Any)),
                _ => MlgType::Any,
            },
            MlgType::Result(ok_t, err_t) => match method {
                "is_ok" | "is_err" => MlgType::Bool,
                "unwrap" | "unwrap_or" | "expect" => (**ok_t).clone(),
                "err_message" => MlgType::String,
                "map" | "and_then" => MlgType::Result(Box::new(MlgType::Any), err_t.clone()),
                "map_err" => MlgType::Result(ok_t.clone(), Box::new(MlgType::Any)),
                "ok" => MlgType::Option(ok_t.clone()),
                "err" => MlgType::Option(err_t.clone()),
                _ => MlgType::Any,
            },
            MlgType::String => match method {
                "len" => MlgType::Int,
                "upper" | "lower" | "trim" | "replace" => MlgType::String,
                "contains" | "starts_with" | "ends_with" => MlgType::Bool,
                "split" => MlgType::Array(Box::new(MlgType::String)),
                "to_bytes" => MlgType::Bytes,
                _ => MlgType::Any,
            },
            MlgType::BigInt | MlgType::Ratio | MlgType::Decimal => MlgType::Any,
            t if t.is_integer() => match method {
                "wrapping_add" | "wrapping_sub" | "wrapping_mul" => t.clone(),
                "checked_add" | "checked_sub" | "checked_mul" => {
                    MlgType::Option(Box::new(t.clone()))
                }
                _ => MlgType::Any,
            },
            other => {
                let oname = other.display_name();
                if let Some(ret) = self.check_impl_method_call(&oname, method, arg_count, span) {
                    return ret;
                }
                MlgType::Any
            }
        }
    }

    fn check_impl_method_call(
        &mut self,
        type_name: &str,
        method: &str,
        arg_count: usize,
        span: Span,
    ) -> Option<MlgType> {
        for im in &self.impls {
            if im.target_type == type_name {
                if let Some(m) = im.methods.iter().find(|m| m.name == method) {
                    let min_req = m
                        .params
                        .iter()
                        .filter(|p| p.default_expr.is_none() && !p.is_variadic)
                        .count();
                    if m.purity > self.current_purity {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::PurityViolationError,
                            format!(
                                "Нельзя вызвать метод '{}' с '[purity: {}]' из контекста '[purity: {}]'",
                                method,
                                m.purity.as_str(),
                                self.current_purity.as_str()
                            ),
                            span,
                        ));
                    }
                    if arg_count < min_req || arg_count > m.params.len() {
                        self.diagnostics.push(Diagnostic::error(
                            ErrorKind::TypeError,
                            format!(
                                "Метод '{}'->>'{}' ожидает {}..{} аргумент(ов), передано {}",
                                type_name,
                                method,
                                min_req,
                                m.params.len(),
                                arg_count
                            ),
                            span,
                        ));
                    }
                    return Some(self.normalize_type_with_defs(&m.return_type));
                }
                if let Some(ref tname) = im.trait_name {
                    if let Some(tr) = self.traits.get(tname) {
                        if let Some(tm) = tr.methods.iter().find(|m| m.name == method && m.default_body.is_some()) {
                            return Some(self.normalize_type_with_defs(&tm.return_type));
                        }
                    }
                }
            }
        }
        None
    }

    fn stdlib_return_type(&self, module: &str, method: &str) -> MlgType {
        match (module, method) {
            (
                "System",
                "echo" | "echoln" | "write" | "print" | "println" | "set_color" | "reset_color"
                | "clear" | "exit",
            ) => MlgType::Void,
            ("System", "format" | "read_line" | "input") => MlgType::String,
            ("System", "input_int") => MlgType::Int,
            ("System", "input_double") => MlgType::Double,
            ("System", "input_bool") => MlgType::Bool,
            ("System", "read_int") => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("ParseError".to_string())),
            ),
            ("System", "read_double") => MlgType::Result(
                Box::new(MlgType::Double),
                Box::new(MlgType::Rune("ParseError".to_string())),
            ),
            ("System", "args") => MlgType::Array(Box::new(MlgType::String)),
            ("System", _) => MlgType::Double,

            ("Time", "sleep") => MlgType::Void,
            ("Time", "now_ms" | "start_stopwatch") => MlgType::Int,
            ("Time", "local_info") => {
                MlgType::Map(Box::new(MlgType::String), Box::new(MlgType::String))
            }
            ("Time", "local_datetime" | "date" | "time" | "timezone" | "weekday" | "format") => {
                MlgType::String
            }
            ("Time", _) => MlgType::Double,

            ("OS", "is_admin") => MlgType::Bool,
            ("OS", "uptime") => MlgType::Int,
            ("OS", "env_get") => MlgType::Option(Box::new(MlgType::String)),
            ("OS", "run") => MlgType::Result(
                Box::new(MlgType::Map(
                    Box::new(MlgType::String),
                    Box::new(MlgType::String),
                )),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("OS", "exec" | "start" | "download" | "write_file") => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("OS", "process_list" | "find_process") => MlgType::Result(
                Box::new(MlgType::Array(Box::new(MlgType::Map(
                    Box::new(MlgType::String),
                    Box::new(MlgType::String),
                )))),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("OS", "reg_read" | "service_status" | "read_file") => MlgType::Result(
                Box::new(MlgType::String),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("OS", _) => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),

            ("Algebra", "solve_linear") => MlgType::Array(Box::new(MlgType::Double)),
            ("Algebra", "solve_quadratic" | "solve_cubic" | "mat_eigenvalues" | "poly_roots") => {
                MlgType::Array(Box::new(MlgType::Complex))
            }
            (
                "Algebra",
                "mat_add" | "mat_sub" | "mat_mul" | "mat_transpose" | "mat_inv" | "mat_identity"
                | "mat_eigenvectors",
            ) => MlgType::Matrix,
            (
                "Algebra",
                "mod" | "fact" | "factorial" | "gcd" | "lcm" | "next_prime" | "comb" | "ncr"
                | "perm" | "npr" | "mat_rank" | "big_cmp",
            ) => MlgType::Int,
            ("Algebra", "is_prime") => MlgType::Bool,
            (
                "Algebra",
                "divmod" | "factorize" | "frac_simplify" | "frac_add" | "frac_sub" | "frac_mul"
                | "frac_div",
            ) => MlgType::Array(Box::new(MlgType::Int)),
            ("Algebra", "poly_add" | "poly_sub" | "poly_mul" | "poly_derivative") => {
                MlgType::Array(Box::new(MlgType::Double))
            }
            ("Algebra", "big_add" | "big_sub" | "big_mul" | "big_div" | "big_mod" | "big_pow") => {
                MlgType::String
            }
            ("Algebra", "cross" | "cross3") => MlgType::Vector3,
            ("Algebra", "normalize") => MlgType::Any,
            ("Algebra", _) => MlgType::Double,

            ("Geometry", "rotate2d" | "scale2d" | "translate2d" | "mid_point2d") => {
                MlgType::Vector2
            }
            (
                "Geometry",
                "rotate3d_x" | "rotate3d_y" | "rotate3d_z" | "scale3d" | "translate3d"
                | "mid_point3d" | "cross3d",
            ) => MlgType::Vector3,
            ("Geometry", "point_in_circle" | "point_in_polygon") => MlgType::Bool,
            ("Geometry", "convex_hull") => MlgType::Array(Box::new(MlgType::Vector2)),
            (
                "Geometry",
                "intersect_lines" | "intersect_segments" | "intersect_circles" | "intersect_planes",
            ) => MlgType::Any,
            ("Geometry", _) => MlgType::Double,

            ("Calculus", "diff" | "integrate" | "poly_eval" | "solve_ode_final") => MlgType::Double,
            ("Calculus", "poly_derivative" | "poly_add" | "poly_sub" | "poly_mul") => {
                MlgType::Array(Box::new(MlgType::Double))
            }
            ("Calculus", "poly_roots") => MlgType::Array(Box::new(MlgType::Complex)),
            ("Calculus", "poly_format") => MlgType::String,
            ("Calculus", "solve_ode") => MlgType::Array(Box::new(MlgType::Vector2)),

            ("Complex", "modulus" | "magnitude" | "argument" | "phase" | "re" | "im") => {
                MlgType::Double
            }
            ("Complex", "to_polar") => MlgType::Vector2,
            ("Complex", "fft") => MlgType::Array(Box::new(MlgType::Complex)),
            ("Complex", _) => MlgType::Complex,

            ("SystemCore", "system_dirs" | "disk_info") => {
                MlgType::Array(Box::new(MlgType::String))
            }
            (
                "SystemCore",
                "process_memory" | "process_pid" | "cpu_cores" | "ram_total_mb" | "ram_used_mb",
            ) => MlgType::Int,
            ("SystemCore", "cpu_info" | "ram_info") => MlgType::Any,
            ("SystemCore", _) => MlgType::String,

            ("Path", "sandbox_join") => MlgType::Result(
                Box::new(MlgType::String),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("Path", _) => MlgType::String,

            ("File", "open" | "open_flags") => MlgType::Result(
                Box::new(MlgType::FileHandle),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            (
                "File",
                "close" | "flush" | "sync" | "truncate" | "patch_bytes" | "delete" | "rename"
                | "move" | "hard_link" | "symlink" | "create_dir" | "mkdir" | "remove_dir_all"
                | "lock" | "unlock" | "chmod" | "set_attrs" | "mmap_write" | "mmap_close"
                | "mmap_flush",
            ) => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "read_all_text" | "temp_file" | "temp_dir") => MlgType::Result(
                Box::new(MlgType::String),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "read_line") => MlgType::Result(
                Box::new(MlgType::Option(Box::new(MlgType::String))),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "read_chunk") => MlgType::Result(
                Box::new(MlgType::Option(Box::new(MlgType::Bytes))),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "read_bytes" | "read_to_end" | "mmap_read") => MlgType::Result(
                Box::new(MlgType::Bytes),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            (
                "File",
                "write_text" | "write_bytes" | "write_fmt" | "set_buffering" | "seek" | "tell"
                | "size" | "copy",
            ) => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "find_bytes") => MlgType::Result(
                Box::new(MlgType::Option(Box::new(MlgType::Int))),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "read_header" | "metadata" | "stat") => MlgType::Result(
                Box::new(MlgType::Map(
                    Box::new(MlgType::String),
                    Box::new(MlgType::String),
                )),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "exists" | "is_eof") => MlgType::Result(
                Box::new(MlgType::Bool),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "list_dir" | "walk_dir") => MlgType::Result(
                Box::new(MlgType::Array(Box::new(MlgType::String))),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "mmap_open" | "mmap_open_rw") => MlgType::Result(
                Box::new(MlgType::Any),
                Box::new(MlgType::Rune("IoError".to_string())),
            ),
            ("File", "mmap_size") => MlgType::Int,

            ("Win" | "Win32" | "Win64", "os_info" | "hardware_specs") => {
                MlgType::Map(Box::new(MlgType::String), Box::new(MlgType::String))
            }
            ("Win" | "Win32" | "Win64", "process_list") => MlgType::Array(Box::new(MlgType::Map(
                Box::new(MlgType::String),
                Box::new(MlgType::String),
            ))),
            ("Win" | "Win32" | "Win64", "arch") => MlgType::String,
            ("Win" | "Win32" | "Win64", "is_windows") => MlgType::Bool,
            ("Win" | "Win32" | "Win64", "env_get") => MlgType::Option(Box::new(MlgType::String)),
            ("Win" | "Win32" | "Win64", "tick_ms" | "unix_ms" | "uptime") => MlgType::Int,
            ("Win" | "Win32" | "Win64", "sleep" | "Sleep") => MlgType::Void,
            ("Win" | "Win32" | "Win64", "current_dir" | "reg_read" | "clipboard_get") => {
                MlgType::Result(
                    Box::new(MlgType::String),
                    Box::new(MlgType::Rune("SystemError".to_string())),
                )
            }
            ("Win" | "Win32" | "Win64", "exec") => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("Win" | "Win32" | "Win64", "exec_capture") => MlgType::Result(
                Box::new(MlgType::Map(
                    Box::new(MlgType::String),
                    Box::new(MlgType::String),
                )),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),
            ("Win" | "Win32" | "Win64", _) => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("SystemError".to_string())),
            ),

            ("Bytes", "new" | "from_string" | "from_array") => MlgType::Bytes,
            ("Map", "new") => MlgType::Map(Box::new(MlgType::String), Box::new(MlgType::Any)),

            // Новые модули v3.2 / v3.3
            ("Set", "new") | ("Collections", "set") => MlgType::Set(Box::new(MlgType::Any)),
            ("Stack", "new") | ("Collections", "stack") => MlgType::Stack(Box::new(MlgType::Any)),
            ("Queue", "new") | ("Collections", "queue") => MlgType::Queue(Box::new(MlgType::Any)),
            ("Deque", "new") | ("Collections", "deque") => MlgType::Deque(Box::new(MlgType::Any)),
            ("Heap", "new" | "min" | "max") | ("Collections", "heap") => {
                MlgType::Heap(Box::new(MlgType::Any))
            }
            ("SortedMap", "new") | ("Collections", "sorted_map") => {
                MlgType::SortedMap(Box::new(MlgType::String), Box::new(MlgType::Any))
            }
            ("LinkedList", "new") | ("Collections", "linked_list") => {
                MlgType::LinkedList(Box::new(MlgType::Any))
            }
            ("Bitset", "new") | ("Collections", "bitset") => MlgType::Bitset,

            ("Mem", "alloc" | "realloc" | "ptr_add") => MlgType::Ptr,
            ("Mem", "free" | "write_u8" | "write_u16" | "write_u32" | "write_u64" | "write_i64" | "write_bytes" | "copy" | "fill") => MlgType::Void,
            ("Mem", "is_valid") => MlgType::Bool,
            ("Mem", "read_bytes") => MlgType::Bytes,
            ("Mem", _) => MlgType::Int,

            ("Hash", "crc32" | "fnv1a64") => MlgType::Int,
            ("Hash", "crc32_bytes") => MlgType::Bytes,
            ("Hash", _) => MlgType::String,

            ("Compress", "rle_compress" | "rle_decompress" | "deflate" | "inflate" | "gzip" | "gunzip") => MlgType::Bytes,
            ("Compress", "rle_compress_str" | "rle_decompress_str") => MlgType::String,

            ("Random", "bool" | "chance") => MlgType::Bool,
            ("Random", "double" | "float") => MlgType::Double,
            ("Random", "bytes") => MlgType::Bytes,
            ("Random", "string" | "uuid" | "uuid4") => MlgType::String,
            ("Random", "int" | "range" | "seed" | "new") => MlgType::Any,

            ("Text", "utf8_valid") => MlgType::Bool,
            ("Text", "utf8_len") => MlgType::Int,
            ("Text", "utf8_encode" | "base64_decode" | "hex_decode") => MlgType::Bytes,
            ("Text", "lines" | "words") => MlgType::Array(Box::new(MlgType::String)),
            ("Text", _) => MlgType::Any,

            ("Regex", "is_match") => MlgType::Bool,
            ("Regex", "replace_all") => MlgType::String,
            ("Regex", "find_all" | "split" | "captures") => MlgType::Array(Box::new(MlgType::String)),
            ("Regex", _) => MlgType::Any,

            ("Console", "is_tty" | "poll_key") => MlgType::Bool,
            ("Console", "clear" | "move_to" | "hide_cursor" | "show_cursor" | "set_fg" | "set_bg" | "reset" | "draw_box" | "progress") => MlgType::Void,
            ("Console", "size") => MlgType::Array(Box::new(MlgType::Int)),
            ("Console", "read_key") => MlgType::String,
            ("Console", _) => MlgType::Any,

            ("Process", "pid") => MlgType::Int,
            ("Process", "wait_ctrl_c") => MlgType::Bool,
            ("Process", "args") => MlgType::Array(Box::new(MlgType::String)),
            ("Process", "env_get") => MlgType::Option(Box::new(MlgType::String)),
            ("Process", _) => MlgType::Any,

            ("Crypto", "verify" | "hmac_verify") => MlgType::Bool,
            ("Crypto", "random_bytes" | "aes_encrypt" | "aes_decrypt" | "sign" | "encrypt_password_box") => MlgType::Bytes,
            ("Crypto", "random_hex" | "hmac_sha256" | "pbkdf2_sha256" | "gen_ed25519_keypair" | "decrypt_password_box") => MlgType::Any,

            ("BigNum", "bigint" | "from_string" | "ratio" | "decimal" | "add" | "sub" | "mul" | "div" | "mod" | "pow" | "gcd" | "fact" | "fib" | "ratio_add" | "ratio_sub" | "ratio_mul" | "ratio_div" | "decimal_add" | "decimal_sub" | "decimal_mul" | "decimal_div") => MlgType::BigInt,
            ("BigNum", "is_prime") => MlgType::Bool,

            ("Log", _) => MlgType::Any,
            ("Image", _) => MlgType::Any,
            ("Gui", _) => MlgType::Any,
            ("Db", _) => MlgType::Any,
            ("Format", _) => MlgType::Any,
            ("Disasm", _) => MlgType::Any,
            ("Diff", _) | ("Patch", _) => MlgType::Any,
            ("Data", _) => MlgType::Any,
            ("Net", _) => MlgType::Any,
            ("Thread", "available_parallelism" | "cpu_count") => MlgType::Int,
            ("Thread", _) => MlgType::Any,
            ("Ffi", "has_symbol" | "release_callback") => MlgType::Bool,
            ("Ffi", "close") => MlgType::Void,
            ("Ffi", "read_cstr") => MlgType::String,
            ("Ffi", "pack_struct") => MlgType::Bytes,
            ("Ffi", _) => MlgType::Any,

            ("Args", "flag" | "has") => MlgType::Bool,
            ("Args", "get" | "opt") => MlgType::Option(Box::new(MlgType::String)),
            ("Args", "get_or" | "subcommand" | "usage" | "program_name") => MlgType::String,
            ("Args", "get_int") => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("ParseError".to_string())),
            ),
            ("Args", "get_double") => MlgType::Result(
                Box::new(MlgType::Double),
                Box::new(MlgType::Rune("ParseError".to_string())),
            ),
            ("Args", "positional" | "raw") => MlgType::Array(Box::new(MlgType::String)),
            ("Args", "parse") => MlgType::Result(
                Box::new(MlgType::Map(
                    Box::new(MlgType::String),
                    Box::new(MlgType::String),
                )),
                Box::new(MlgType::Rune("ParseError".to_string())),
            ),
            ("Args", _) => MlgType::Any,

            ("Audio", "play" | "synth_tone" | "synth_wave" | "record") => MlgType::Result(
                Box::new(MlgType::Int),
                Box::new(MlgType::Rune("AudioError".to_string())),
            ),
            ("Audio", "is_playing" | "available") => MlgType::Bool,
            ("Audio", "duration") => MlgType::Double,
            ("Audio", "load" | "save_wav" | "mix") => MlgType::Result(
                Box::new(MlgType::Any),
                Box::new(MlgType::Rune("AudioError".to_string())),
            ),
            ("Audio", "stop" | "pause" | "resume" | "set_volume" | "beep") => MlgType::Void,
            ("Audio", _) => MlgType::Any,

            ("Archive", "list_zip" | "list_tar") => MlgType::Result(
                Box::new(MlgType::Array(Box::new(MlgType::String))),
                Box::new(MlgType::Rune("ArchiveError".to_string())),
            ),
            ("Archive", "compress" | "decompress" | "read_entry") => MlgType::Result(
                Box::new(MlgType::Bytes),
                Box::new(MlgType::Rune("ArchiveError".to_string())),
            ),
            ("Archive", "create_zip" | "extract_zip" | "create_tar" | "extract_tar" | "create_tar_gz" | "extract_tar_gz") => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("ArchiveError".to_string())),
            ),
            ("Archive", _) => MlgType::Any,

            ("Test", "assert" | "assert_eq" | "assert_ne" | "assert_near" | "assert_true" | "assert_false" | "assert_ok" | "assert_err" | "assert_contains" | "fail") => MlgType::Void,
            ("Test", "fuzz_run" | "summary") => MlgType::Map(Box::new(MlgType::String), Box::new(MlgType::Int)),
            ("Test", "approx_eq") => MlgType::Bool,
            ("Test", _) => MlgType::Any,

            ("Arrow", "x" | "y" | "heading" | "angle") => MlgType::Double,
            ("Arrow", "is_down" | "is_visible") => MlgType::Bool,
            ("Arrow", "pos") => MlgType::Vector2,
            ("Arrow", "save_svg" | "save_png" | "export_svg") => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("ArrowError".to_string())),
            ),
            ("Arrow", "new" | "window") => MlgType::Int,
            ("Arrow", _) => MlgType::Void,

            ("Control", "position" | "screen_size") => MlgType::Tuple(vec![MlgType::Int, MlgType::Int]),
            ("Control", "is_key_down") => MlgType::Bool,
            ("Control", "clipboard_get") => MlgType::Result(
                Box::new(MlgType::String),
                Box::new(MlgType::Rune("ControlError".to_string())),
            ),
            ("Control", "adb_devices" | "list_windows") => MlgType::Result(
                Box::new(MlgType::Array(Box::new(MlgType::String))),
                Box::new(MlgType::Rune("ControlError".to_string())),
            ),
            ("Control", "adb_shell") => MlgType::Result(
                Box::new(MlgType::String),
                Box::new(MlgType::Rune("ControlError".to_string())),
            ),
            ("Control", _) => MlgType::Result(
                Box::new(MlgType::Void),
                Box::new(MlgType::Rune("ControlError".to_string())),
            ),

            ("Env", "get") => MlgType::Option(Box::new(MlgType::String)),
            ("Env", "has") => MlgType::Bool,
            ("Env", "keys") => MlgType::Array(Box::new(MlgType::String)),
            ("Env", "set" | "remove") => MlgType::Void,
            ("Iter", "range") => MlgType::Array(Box::new(MlgType::Int)),
            ("Iter", _) => MlgType::Any,

            _ => MlgType::Any,
        }
    }

    fn check_assignable_expr(
        &mut self,
        expected: &MlgType,
        rhs_expr: &Expr,
        actual: &MlgType,
        span: Span,
    ) {
        if let Expr::Int(val, _) = rhs_expr {
            if expected.is_integer() {
                let in_range = match expected {
                    MlgType::I8 => (*val >= i8::MIN as i64) && (*val <= i8::MAX as i64),
                    MlgType::I16 => (*val >= i16::MIN as i64) && (*val <= i16::MAX as i64),
                    MlgType::I32 => (*val >= i32::MIN as i64) && (*val <= i32::MAX as i64),
                    MlgType::U8 | MlgType::Byte => (*val >= 0) && (*val <= u8::MAX as i64),
                    MlgType::U16 => (*val >= 0) && (*val <= u16::MAX as i64),
                    MlgType::U32 => (*val >= 0) && (*val <= u32::MAX as i64),
                    MlgType::U64 => *val >= 0,
                    MlgType::Int | MlgType::I64 => true,
                    _ => false,
                };
                if !in_range {
                    self.diagnostics.push(Diagnostic::error_with_details(
                        "E023",
                        ErrorKind::OverflowError,
                        format!(
                            "Целочисленный литерал {} выходит за допустимый диапазон типа '{}'",
                            val,
                            expected.display_name()
                        ),
                        "Используйте более широкий целочисленный тип (например, i64 или u64).",
                        span,
                    ));
                }
                return;
            }
        }
        self.check_assignable(expected, actual, span);
    }

    fn check_assignable(&mut self, expected: &MlgType, actual: &MlgType, span: Span) {
        let exp = self.normalize_type_with_defs(expected);
        let act = self.normalize_type_with_defs(actual);
        if exp == MlgType::Any
            || act == MlgType::Any
            || exp == act
            || matches!(exp, MlgType::Generic(_))
            || matches!(act, MlgType::Generic(_))
        {
            return;
        }
        let compatible = match (&exp, &act) {
            (MlgType::Array(e1), MlgType::Array(a1)) => {
                **e1 == MlgType::Any || **a1 == MlgType::Any || e1 == a1
            }
            (MlgType::Tuple(e_items), MlgType::Tuple(a_items)) => {
                e_items.len() == a_items.len()
                    && e_items
                        .iter()
                        .zip(a_items.iter())
                        .all(|(et, at)| *et == MlgType::Any || *at == MlgType::Any || et == at)
            }
            (MlgType::TraitObj(tname), actual_t) => {
                let act_name = actual_t.display_name();
                self.has_trait_impl(&act_name, tname)
            }
            (MlgType::FnType { params: ep, .. }, MlgType::FnType { params: ap, .. }) => {
                ep.len() == ap.len()
            }
            (MlgType::FnType { .. }, MlgType::Closure | MlgType::FuncRef)
            | (MlgType::Closure | MlgType::FuncRef, MlgType::FnType { .. }) => true,
            (MlgType::Map(ek, ev), MlgType::Map(ak, av))
            | (MlgType::SortedMap(ek, ev), MlgType::SortedMap(ak, av)) => {
                (**ek == MlgType::Any || **ak == MlgType::Any || ek == ak)
                    && (**ev == MlgType::Any || **av == MlgType::Any || ev == av)
            }
            (MlgType::Set(e1), MlgType::Set(a1))
            | (MlgType::Stack(e1), MlgType::Stack(a1))
            | (MlgType::Queue(e1), MlgType::Queue(a1))
            | (MlgType::Deque(e1), MlgType::Deque(a1))
            | (MlgType::Heap(e1), MlgType::Heap(a1))
            | (MlgType::LinkedList(e1), MlgType::LinkedList(a1)) => {
                **e1 == MlgType::Any || **a1 == MlgType::Any || e1 == a1
            }
            (MlgType::Option(e1), MlgType::Option(a1)) => {
                **e1 == MlgType::Any || **a1 == MlgType::Any || e1 == a1
            }
            (MlgType::Result(eo, ee), MlgType::Result(ao, ae)) => {
                let err_compat = **ee == MlgType::Any
                    || **ae == MlgType::Any
                    || ee == ae
                    || (**ae == MlgType::String
                        && matches!(
                            &**ee,
                            MlgType::Rune(r)
                                if r.ends_with("Error") || r.ends_with("Fault") || r == "Fault"
                        ));
                (**eo == MlgType::Any || **ao == MlgType::Any || eo == ao) && err_compat
            }
            (MlgType::Rune(e_name), MlgType::Rune(a_name)) => self.is_descendant(a_name, e_name),
            (MlgType::Struct(e_name), MlgType::Struct(a_name)) => e_name == a_name,
            (MlgType::Enum(e_name), MlgType::Enum(a_name)) => e_name == a_name,
            (MlgType::BigInt | MlgType::Ratio | MlgType::Decimal, MlgType::BigInt | MlgType::Ratio | MlgType::Decimal) => true,
            (MlgType::Closure, MlgType::FuncRef) | (MlgType::FuncRef, MlgType::Closure) => true,
            _ => false,
        };

        if !compatible {
            let kind = if exp.is_numeric() && act.is_numeric() {
                ErrorKind::CastRequiredError
            } else {
                ErrorKind::TypeError
            };
            self.diagnostics.push(Diagnostic::error(
                kind,
                format!(
                    "Строгое несоответствие типов: ожидалось '{}', получено '{}' (используйте 'cast<{}>(...)')",
                    exp.display_name(),
                    act.display_name(),
                    exp.display_name()
                ),
                span,
            ));
        }
    }
}

pub fn eval_static_sizeof(name: &str, structs: &HashMap<String, StructDef>) -> usize {
    if let Some(st) = structs.get(name) {
        return crate::layout::compute_struct_layout(st).total_size;
    }
    let ty = match name {
        "bool" => MlgType::Bool,
        "i8" => MlgType::I8,
        "u8" | "byte" => MlgType::Byte,
        "i16" => MlgType::I16,
        "u16" => MlgType::U16,
        "i32" => MlgType::I32,
        "u32" => MlgType::U32,
        "float" => MlgType::Float,
        "char" => MlgType::Char,
        "vector2" => MlgType::Vector2,
        "vector3" => MlgType::Vector3,
        "complex" => MlgType::Complex,
        _ => MlgType::Int,
    };
    type_size_align(&ty).0
}

fn is_valid_interp_spec(spec: &str) -> bool {
    if spec.is_empty() {
        return true;
    }
    if let Some(rest) = spec.strip_prefix('.') {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    if let Some(rest) = spec.strip_prefix('0') {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    if matches!(spec, "x" | "X" | "b" | "o" | "e" | "E") {
        return true;
    }
    if spec.starts_with('<') || spec.starts_with('>') || spec.starts_with('^') {
        let width_part = &spec[1..];
        return !width_part.is_empty() && width_part.chars().all(|c| c.is_ascii_digit());
    }
    spec.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    #[test]
    fn test_os_requires_root_clearance_error_e028() {
        let src = r#"
forge::entry["os_no_root"];
#[lang(3.0)]
vault<Program@1.0, System@1.0, OS@1.0>::bind;
#[clearance(user)]
#[budget(50)]
System->>echo(OS->>is_admin());
"#;
        let prog = Parser::new(tokenize(src).unwrap()).parse_program().unwrap();
        let rep = check_program(&prog);
        assert!(rep.has_errors());
        assert!(rep
            .diagnostics
            .iter()
            .any(|d| d.kind == ErrorKind::AccessDenied && d.code == "E028"));
    }

    #[test]
    fn test_time_local_requires_win_binding() {
        let src = r#"
forge::entry["time_no_win"];
#[lang(3.0)]
vault<Program@1.0, System@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(50)]
System->>echo(Time->>date());
"#;
        let prog = Parser::new(tokenize(src).unwrap()).parse_program().unwrap();
        let rep = check_program(&prog);
        assert!(rep.has_errors());
        assert!(rep.diagnostics.iter().any(|d| d.message.contains("Win")));
    }

    #[test]
    fn test_v33_levenshtein_hint_and_exhaustiveness() {
        let src = r#"
forge::entry["hints"];
#[lang(3.3)]
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]
open enum Mode { Fast, Slow }
open<imm> m: Mode := Mode::Fast ~cost(1) ~mem(stack);
match (m) {
    case Mode::Fast => <{ System->>echo("fast"); }>
}
open<imm> counter: int := 1 ~cost(1) ~mem(stack);
System->>echo(countre);
"#;
        let prog = Parser::new(tokenize(src).unwrap()).parse_program().unwrap();
        let rep = check_program(&prog);
        assert!(rep.has_errors());
        assert!(rep
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning && d.message.contains("Slow")));
        assert!(rep
            .diagnostics
            .iter()
            .any(|d| d.hint.as_deref().unwrap_or("").contains("counter")));
    }
}
