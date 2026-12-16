use crate::ast::*;
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

pub const MLGB_MAGIC: &[u8; 8] = b"MLGBYTE3";
pub const MLGB_FORMAT_VERSION: u32 = 4;

fn default_compiler_version() -> String {
    "3.4.0".to_string()
}

/// Вычисляет контрольную сумму CRC32 (IEEE 802.3) без внешних зависимостей.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledBinding {
    pub module: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledUse {
    pub path: Vec<String>,
    pub alias: Option<String>,
    pub glob: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ConstVal {
    Int(i64),
    Double(f64),
    Bool(bool),
    Char(char),
    String(String),
    Void,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledParam {
    pub mode: ParamMode,
    pub name: String,
    pub ty: String,
    #[serde(default)]
    pub default_code: Vec<Instruction>,
    #[serde(default)]
    pub is_variadic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledField {
    pub visibility: Visibility,
    pub mutability: Mutability,
    #[serde(default)]
    pub is_static: bool,
    #[serde(default)]
    pub is_const: bool,
    pub name: String,
    pub ty: String,
    pub cost: Option<u64>,
    pub mem_tier: Option<MemoryTier>,
    pub default_code: Vec<Instruction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledInvariant {
    pub message: String,
    pub cond_code: Vec<Instruction>,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledRune {
    pub name: String,
    pub constructor_params: Vec<CompiledParam>,
    pub parent: Option<String>,
    pub parent_arg_codes: Vec<Vec<Instruction>>,
    pub fields: Vec<CompiledField>,
    pub invariants: Vec<CompiledInvariant>,
    pub methods: Vec<CompiledFunction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledStructField {
    pub visibility: Visibility,
    pub mutability: Mutability,
    pub name: String,
    pub ty: String,
    pub default_code: Vec<Instruction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledStruct {
    pub name: String,
    pub c_layout: bool,
    pub fields: Vec<CompiledStructField>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledEnumVariant {
    pub name: String,
    pub fields: Vec<(String, String)>,
    pub discriminant: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledEnum {
    pub name: String,
    pub variants: Vec<CompiledEnumVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledConst {
    pub name: String,
    pub ty: String,
    pub is_static: bool,
    pub expr_code: Vec<Instruction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledTrait {
    pub name: String,
    pub super_traits: Vec<String>,
    pub consts: Vec<CompiledConst>,
    pub default_methods: Vec<CompiledFunction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledImpl {
    pub trait_name: Option<String>,
    pub target_type: String,
    pub consts: Vec<CompiledConst>,
    pub method_indices: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledFunction {
    pub name: String,
    pub owner_rune: Option<String>,
    pub visibility: Visibility,
    #[serde(default)]
    pub is_static: bool,
    pub clearance: Option<ClearanceLevel>,
    pub is_danger: bool,
    pub danger_clearance: Option<ClearanceLevel>,
    pub purity: PurityLevel,
    pub max_depth: usize,
    pub params: Vec<CompiledParam>,
    pub return_type: String,
    pub code: Vec<Instruction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaultHandlerMeta {
    pub var_name: String,
    pub error_type: String,
    pub handler_ip: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instruction {
    pub op: OpCode,
    pub line: usize,
}

/// Набор инструкций стековой виртуальной машины Malgorath v3.4.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OpCode {
    LoadConst(usize),
    PushVoid,
    Pop,
    Dup,
    EnterScope,
    ExitScope,
    EnterArena(String),
    PurgeArena(String),
    PushDefer(Vec<Instruction>),
    DeclareVar {
        name: String,
        ty: String,
        visibility: Visibility,
        mutability: String,
        cost: u64,
        mem_tier: String,
    },
    DestructureVar {
        names: Vec<String>,
        visibility: Visibility,
        mutability: String,
    },
    LoadVar(String),
    StoreVar(String),
    LoadSelf,
    BuildArray(usize),
    BuildTuple(usize),
    BuildMap(usize),
    BuildRange {
        inclusive: bool,
    },
    BuildRune {
        name: String,
        argc: usize,
    },
    BuildRuneNamed {
        name: String,
        arg_names: Vec<Option<String>>,
    },
    BuildStruct {
        name: String,
        field_names: Vec<String>,
    },
    FormatInterp {
        literals: Vec<String>,
        specs: Vec<Option<String>>,
    },
    MakeLambda {
        fn_name: String,
        fn_idx: usize,
        is_move: bool,
        captures: Vec<String>,
    },
    GetField(String),
    SetField(String),
    GetIndex,
    SetIndex,
    Slice {
        has_start: bool,
        has_end: bool,
    },
    Unary(UnaryOp),
    Binary(BinOp),
    Cast(String),
    TryPropagate,
    JumpIfFalse(usize),
    JumpIfTrue(usize),
    Jump(usize),
    LoopStepCheck,
    PushTry {
        faults: Vec<FaultHandlerMeta>,
        finally_ip: Option<usize>,
        after_ip: usize,
    },
    PopTry,
    RaiseFault(String),
    Prove(String),
    Call {
        name: String,
        argc: usize,
    },
    CallNamed {
        name: String,
        arg_names: Vec<Option<String>>,
    },
    CallMethod {
        method: String,
        argc: usize,
    },
    CallMethodNamed {
        method: String,
        arg_names: Vec<Option<String>>,
    },
    CallPipeline {
        target: String,
        argc: usize,
    },
    CheckSome,
    CheckNone,
    CheckOk,
    CheckErr,
    CheckRange {
        inclusive: bool,
    },
    CheckTuple(usize),
    UnwrapTuple,
    CheckStructPat {
        name: String,
        fields: Vec<String>,
    },
    CheckEnumVariant {
        enum_name: Option<String>,
        variant: String,
        arity: usize,
    },
    UnwrapEnumFields(usize),
    UnwrapInner,
    Return,
    ReturnVoid,
    Halt,
}

/// Скомпилированный модуль байткода `MLGBYTE3` (v3.4, не содержит AST).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BytecodeModule {
    pub format_version: u32,
    #[serde(default = "default_compiler_version")]
    pub compiler_version: String,
    pub lang_version: String,
    pub entry_name: String,
    pub bindings: Vec<CompiledBinding>,
    #[serde(default)]
    pub uses: Vec<CompiledUse>,
    pub clearance: ClearanceLevel,
    pub budget: u64,
    pub total_cost: u64,
    #[serde(default)]
    pub symbol_files: HashMap<String, String>,
    pub constants: Vec<ConstVal>,
    #[serde(default)]
    pub consts: Vec<CompiledConst>,
    #[serde(default)]
    pub enums: Vec<CompiledEnum>,
    #[serde(default)]
    pub structs: Vec<CompiledStruct>,
    #[serde(default)]
    pub traits: Vec<CompiledTrait>,
    #[serde(default)]
    pub impls: Vec<CompiledImpl>,
    #[serde(default)]
    pub namespaces: Vec<String>,
    pub runes: Vec<CompiledRune>,
    pub functions: Vec<CompiledFunction>,
    pub instructions: Vec<Instruction>,
}

struct LoopTarget {
    label: Option<String>,
    break_jumps: Vec<usize>,
    continue_jumps: Vec<usize>,
    scope_depth_at_entry: usize,
}

struct Compiler {
    constants: Vec<ConstVal>,
    temp_counter: usize,
    consts: Vec<CompiledConst>,
    enums: Vec<CompiledEnum>,
    structs: Vec<CompiledStruct>,
    traits: Vec<CompiledTrait>,
    impls: Vec<CompiledImpl>,
    namespaces: Vec<String>,
    runes: Vec<CompiledRune>,
    functions: Vec<CompiledFunction>,
    top_stmts: Vec<Stmt>,
}

impl Compiler {
    fn new() -> Self {
        Self {
            constants: Vec::new(),
            temp_counter: 0,
            consts: Vec::new(),
            enums: Vec::new(),
            structs: Vec::new(),
            traits: Vec::new(),
            impls: Vec::new(),
            namespaces: Vec::new(),
            runes: Vec::new(),
            functions: Vec::new(),
            top_stmts: Vec::new(),
        }
    }

    fn add_const(&mut self, c: ConstVal) -> usize {
        if let Some(pos) = self.constants.iter().position(|x| x == &c) {
            return pos;
        }
        let idx = self.constants.len();
        self.constants.push(c);
        idx
    }

    fn fresh_temp(&mut self, prefix: &str) -> String {
        self.temp_counter = self.temp_counter.saturating_add(1);
        format!("__{}_{}", prefix, self.temp_counter)
    }

    fn emit(out: &mut Vec<Instruction>, op: OpCode, line: usize) {
        out.push(Instruction {
            op,
            line: line.max(1),
        });
    }

    fn compile_params(&mut self, params: &[Param]) -> Vec<CompiledParam> {
        params
            .iter()
            .map(|p| {
                let mut default_code = Vec::new();
                if let Some(ref def) = p.default_expr {
                    self.compile_expr(def, &mut default_code);
                }
                CompiledParam {
                    mode: p.mode,
                    name: p.name.clone(),
                    ty: p.ty.display_name(),
                    default_code,
                    is_variadic: p.is_variadic,
                }
            })
            .collect()
    }

    fn compile_const_def(&mut self, c: &ConstDef, ns_prefix: Option<&str>) -> CompiledConst {
        let mut expr_code = Vec::new();
        self.compile_expr(&c.expr, &mut expr_code);
        let full_name = match ns_prefix {
            Some(ns) => format!("{}::{}", ns, c.name),
            None => c.name.clone(),
        };
        CompiledConst {
            name: full_name,
            ty: c.ty.display_name(),
            is_static: c.is_static,
            expr_code,
        }
    }

    fn compile_enum_def(&mut self, e: &EnumDef, ns_prefix: Option<&str>) -> CompiledEnum {
        let full_name = match ns_prefix {
            Some(ns) => format!("{}::{}", ns, e.name),
            None => e.name.clone(),
        };
        CompiledEnum {
            name: full_name,
            variants: e
                .variants
                .iter()
                .map(|v| CompiledEnumVariant {
                    name: v.name.clone(),
                    fields: v
                        .fields
                        .iter()
                        .map(|(fnm, fty)| (fnm.clone(), fty.display_name()))
                        .collect(),
                    discriminant: v.discriminant,
                })
                .collect(),
        }
    }

    fn compile_struct_def(&mut self, s: &StructDef, ns_prefix: Option<&str>) -> CompiledStruct {
        let full_name = match ns_prefix {
            Some(ns) => format!("{}::{}", ns, s.name),
            None => s.name.clone(),
        };
        let mut fields = Vec::with_capacity(s.fields.len());
        for f in &s.fields {
            let mut default_code = Vec::new();
            if let Some(ref def) = f.default_expr {
                self.compile_expr(def, &mut default_code);
            }
            fields.push(CompiledStructField {
                visibility: f.visibility,
                mutability: f.mutability,
                name: f.name.clone(),
                ty: f.ty.display_name(),
                default_code,
            });
        }
        CompiledStruct {
            name: full_name,
            c_layout: s.c_layout,
            fields,
        }
    }

    fn compile_seal(
        &mut self,
        s: &SealDef,
        owner: Option<&str>,
        override_name: Option<&str>,
    ) -> CompiledFunction {
        let mut code = Vec::new();
        let mut loop_stack = Vec::new();
        let mut scope_depth = 0usize;
        self.compile_stmts(&s.body, &mut code, &mut loop_stack, &mut scope_depth);
        Self::emit(&mut code, OpCode::ReturnVoid, s.span.line);

        CompiledFunction {
            name: override_name.unwrap_or(&s.name).to_string(),
            owner_rune: owner.map(|x| x.to_string()),
            visibility: s.visibility,
            is_static: s.is_static,
            clearance: s.clearance,
            is_danger: s.is_danger,
            danger_clearance: s.danger_clearance,
            purity: s.purity,
            max_depth: s.max_depth,
            params: self.compile_params(&s.params),
            return_type: s.return_type.display_name(),
            code,
        }
    }

    fn compile_rune(&mut self, r: &RuneDef, ns_prefix: Option<&str>) -> CompiledRune {
        let mut parent_arg_codes = Vec::new();
        for pe in r.parent_arg_codes_src() {
            let mut c = Vec::new();
            self.compile_expr(pe, &mut c);
            parent_arg_codes.push(c);
        }

        let mut fields = Vec::new();
        for f in &r.fields {
            let mut default_code = Vec::new();
            if let Some(ref def) = f.default_expr {
                self.compile_expr(def, &mut default_code);
            }
            fields.push(CompiledField {
                visibility: f.visibility,
                mutability: f.mutability,
                is_static: f.is_static,
                is_const: f.is_const,
                name: f.name.clone(),
                ty: f.ty.display_name(),
                cost: f.cost,
                mem_tier: f.mem_tier,
                default_code,
            });
        }

        let mut invariants = Vec::new();
        for inv in &r.invariants {
            let mut cond_code = Vec::new();
            self.compile_expr(&inv.condition, &mut cond_code);
            invariants.push(CompiledInvariant {
                message: inv.message.clone(),
                cond_code,
                line: inv.span.line,
            });
        }

        let full_name = match ns_prefix {
            Some(ns) => format!("{}::{}", ns, r.name),
            None => r.name.clone(),
        };

        let mut methods = Vec::new();
        for m in &r.methods {
            methods.push(self.compile_seal(m, Some(&full_name), None));
        }

        CompiledRune {
            name: full_name,
            constructor_params: self.compile_params(&r.constructor_params),
            parent: r.parent.clone(),
            parent_arg_codes,
            fields,
            invariants,
            methods,
        }
    }

    fn compile_trait(&mut self, t: &TraitDef, ns_prefix: Option<&str>) -> CompiledTrait {
        let full_name = match ns_prefix {
            Some(ns) => format!("{}::{}", ns, t.name),
            None => t.name.clone(),
        };
        let mut consts = Vec::new();
        for c in &t.consts {
            let mut expr_code = Vec::new();
            if let Some(ref def) = c.default_expr {
                self.compile_expr(def, &mut expr_code);
            }
            consts.push(CompiledConst {
                name: c.name.clone(),
                ty: c.ty.display_name(),
                is_static: true,
                expr_code,
            });
        }

        let mut default_methods = Vec::new();
        for m in &t.methods {
            if let Some(ref body) = m.default_body {
                let mut code = Vec::new();
                let mut loop_stack = Vec::new();
                let mut scope_depth = 0usize;
                self.compile_stmts(body, &mut code, &mut loop_stack, &mut scope_depth);
                Self::emit(&mut code, OpCode::ReturnVoid, m.span.line);
                default_methods.push(CompiledFunction {
                    name: m.name.clone(),
                    owner_rune: Some(full_name.clone()),
                    visibility: Visibility::Open,
                    is_static: m.is_static,
                    clearance: None,
                    is_danger: false,
                    danger_clearance: None,
                    purity: m.purity,
                    max_depth: m.max_depth,
                    params: self.compile_params(&m.params),
                    return_type: m.return_type.display_name(),
                    code,
                });
            }
        }

        CompiledTrait {
            name: full_name,
            super_traits: t.super_traits.clone(),
            consts,
            default_methods,
        }
    }

    fn compile_impl(&mut self, imp: &ImplDef) {
        let mut consts = Vec::new();
        for c in &imp.consts {
            consts.push(self.compile_const_def(c, Some(&imp.target_type)));
        }

        let mut method_indices = Vec::new();
        for m in &imp.methods {
            let qualified = match &imp.trait_name {
                Some(tr) => format!("{}::{}::{}", tr, imp.target_type, m.name),
                None => format!("{}::{}", imp.target_type, m.name),
            };
            let mut compiled = self.compile_seal(m, Some(&imp.target_type), Some(&m.name));
            let fn_idx = self.functions.len();
            self.functions.push(compiled.clone());
            method_indices.push((m.name.clone(), fn_idx));

            // Регистрируем квалифицированный псевдоним для вызова Type::method / Trait::Type::method
            compiled.name = qualified;
            compiled.owner_rune = None;
            self.functions.push(compiled);
        }

        // Добавляем реализации по умолчанию из trait, если они не переопределены в impl
        if let Some(ref tr_name) = imp.trait_name {
            if let Some(tr) = self.traits.iter().find(|t| &t.name == tr_name).cloned() {
                for dm in tr.default_methods {
                    if !method_indices.iter().any(|(n, _)| n == &dm.name) {
                        let mut instantiated = dm.clone();
                        instantiated.owner_rune = Some(imp.target_type.clone());
                        let fn_idx = self.functions.len();
                        self.functions.push(instantiated.clone());
                        method_indices.push((dm.name.clone(), fn_idx));

                        instantiated.name = format!("{}::{}::{}", tr_name, imp.target_type, dm.name);
                        instantiated.owner_rune = None;
                        self.functions.push(instantiated);
                    }
                }
            }
        }

        self.impls.push(CompiledImpl {
            trait_name: imp.trait_name.clone(),
            target_type: imp.target_type.clone(),
            consts,
            method_indices,
        });
    }

    fn compile_top_item(&mut self, item: &TopLevelItem, ns_prefix: Option<&str>) {
        match item {
            TopLevelItem::Include(_) | TopLevelItem::Use(_) | TopLevelItem::TypeAlias(_) => {}
            TopLevelItem::Namespace(ns) => {
                let full_ns = match ns_prefix {
                    Some(p) => format!("{}::{}", p, ns.name),
                    None => ns.name.clone(),
                };
                if !self.namespaces.contains(&full_ns) {
                    self.namespaces.push(full_ns.clone());
                }
                for sub in &ns.items {
                    self.compile_top_item(sub, Some(&full_ns));
                }
            }
            TopLevelItem::Trait(t) => {
                let ct = self.compile_trait(t, ns_prefix);
                self.traits.push(ct);
            }
            TopLevelItem::Impl(imp) => {
                self.compile_impl(imp);
            }
            TopLevelItem::Enum(e) => {
                let ce = self.compile_enum_def(e, ns_prefix);
                self.enums.push(ce);
            }
            TopLevelItem::Struct(s) => {
                let cs = self.compile_struct_def(s, ns_prefix);
                self.structs.push(cs);
            }
            TopLevelItem::Const(c) => {
                let cc = self.compile_const_def(c, ns_prefix);
                self.consts.push(cc);
            }
            TopLevelItem::Rune(r) => {
                let cr = self.compile_rune(r, ns_prefix);
                self.runes.push(cr);
            }
            TopLevelItem::Seal(s) => {
                let full_name = ns_prefix.map(|ns| format!("{}::{}", ns, s.name));
                let cf = self.compile_seal(s, None, full_name.as_deref());
                self.functions.push(cf);
            }
            TopLevelItem::Stmt(st) => {
                self.top_stmts.push(st.clone());
            }
        }
    }

    fn compile_stmts(
        &mut self,
        stmts: &[Stmt],
        out: &mut Vec<Instruction>,
        loops: &mut Vec<LoopTarget>,
        scope_depth: &mut usize,
    ) {
        for st in stmts {
            self.compile_stmt(st, out, loops, scope_depth);
        }
    }

    fn compile_pattern_match(
        &mut self,
        scr_var: &str,
        pattern: &MatchPattern,
        out: &mut Vec<Instruction>,
        bound_vars: &mut Vec<String>,
        fail_jumps: &mut Vec<usize>,
        line: usize,
    ) {
        match pattern {
            MatchPattern::Wildcard => {}
            MatchPattern::IdentBind(var) => {
                if var != "_" {
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: var.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                    bound_vars.push(var.clone());
                }
            }
            MatchPattern::Literal(lit_expr) => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                self.compile_expr(lit_expr, out);
                Self::emit(out, OpCode::Binary(BinOp::Eq), line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
            }
            MatchPattern::Range {
                start,
                end,
                inclusive,
            } => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                self.compile_expr(start, out);
                self.compile_expr(end, out);
                Self::emit(
                    out,
                    OpCode::CheckRange {
                        inclusive: *inclusive,
                    },
                    line,
                );
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
            }
            MatchPattern::Or(pats) => {
                let mut success_jmps = Vec::new();
                for sub in pats {
                    let mut sub_fails = Vec::new();
                    self.compile_pattern_match(
                        scr_var,
                        sub,
                        out,
                        bound_vars,
                        &mut sub_fails,
                        line,
                    );
                    let sj = out.len();
                    Self::emit(out, OpCode::Jump(0), line);
                    success_jmps.push(sj);
                    let next_sub = out.len();
                    for sf in sub_fails {
                        out[sf].op = OpCode::JumpIfFalse(next_sub);
                    }
                }
                let final_fail = out.len();
                let c_false = self.add_const(ConstVal::Bool(false));
                Self::emit(out, OpCode::LoadConst(c_false), line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
                let matched = out.len();
                for sj in success_jmps {
                    out[sj].op = OpCode::Jump(matched);
                }
                let _ = final_fail;
            }
            MatchPattern::Tuple(pats) => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::CheckTuple(pats.len()), line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);

                let elem_temps: Vec<String> = (0..pats.len())
                    .map(|_| self.fresh_temp("tup_el"))
                    .collect();
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::UnwrapTuple, line);
                for temp_name in &elem_temps {
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: temp_name.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                }
                for (temp_name, sub_pat) in elem_temps.iter().zip(pats.iter()) {
                    self.compile_pattern_match(
                        temp_name,
                        sub_pat,
                        out,
                        bound_vars,
                        fail_jumps,
                        line,
                    );
                }
            }
            MatchPattern::StructPat { name, fields, .. } => {
                let field_names: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(
                    out,
                    OpCode::CheckStructPat {
                        name: name.clone(),
                        fields: field_names,
                    },
                    line,
                );
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);

                for (fname, sub_pat) in fields {
                    let ftmp = self.fresh_temp("st_fld");
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(out, OpCode::GetField(fname.clone()), line);
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: ftmp.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                    self.compile_pattern_match(&ftmp, sub_pat, out, bound_vars, fail_jumps, line);
                }
            }
            MatchPattern::NonePat => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::CheckNone, line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
            }
            MatchPattern::SomeBind(v) => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::CheckSome, line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
                if v != "_" {
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(out, OpCode::UnwrapInner, line);
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: v.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                    bound_vars.push(v.clone());
                }
            }
            MatchPattern::OkBind(v) => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::CheckOk, line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
                if v != "_" {
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(out, OpCode::UnwrapInner, line);
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: v.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                    bound_vars.push(v.clone());
                }
            }
            MatchPattern::ErrBind(v) => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(out, OpCode::CheckErr, line);
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
                if v != "_" {
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(out, OpCode::UnwrapInner, line);
                    Self::emit(
                        out,
                        OpCode::DeclareVar {
                            name: v.clone(),
                            ty: "any".to_string(),
                            visibility: Visibility::Locked,
                            mutability: "imm".to_string(),
                            cost: 1,
                            mem_tier: "stack".to_string(),
                        },
                        line,
                    );
                    bound_vars.push(v.clone());
                }
            }
            MatchPattern::EnumVariant {
                enum_name,
                variant,
                bindings,
            } => {
                Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                Self::emit(
                    out,
                    OpCode::CheckEnumVariant {
                        enum_name: enum_name.clone(),
                        variant: variant.clone(),
                        arity: bindings.len(),
                    },
                    line,
                );
                let jf = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), line);
                fail_jumps.push(jf);
                if !bindings.is_empty() {
                    Self::emit(out, OpCode::LoadVar(scr_var.to_string()), line);
                    Self::emit(out, OpCode::UnwrapEnumFields(bindings.len()), line);
                    for b in bindings {
                        if b == "_" {
                            Self::emit(out, OpCode::Pop, line);
                        } else {
                            Self::emit(
                                out,
                                OpCode::DeclareVar {
                                    name: b.clone(),
                                    ty: "any".to_string(),
                                    visibility: Visibility::Locked,
                                    mutability: "imm".to_string(),
                                    cost: 1,
                                    mem_tier: "stack".to_string(),
                                },
                                line,
                            );
                            bound_vars.push(b.clone());
                        }
                    }
                }
            }
        }
    }

    fn compile_stmt(
        &mut self,
        stmt: &Stmt,
        out: &mut Vec<Instruction>,
        loops: &mut Vec<LoopTarget>,
        scope_depth: &mut usize,
    ) {
        match stmt {
            Stmt::VarDecl {
                visibility,
                mutability,
                name,
                ty,
                expr,
                cost,
                mem_tier,
                span,
            } => {
                self.compile_expr(expr, out);
                Self::emit(
                    out,
                    OpCode::DeclareVar {
                        name: name.clone(),
                        ty: ty.display_name(),
                        visibility: *visibility,
                        mutability: mutability.as_str().to_string(),
                        cost: cost.unwrap_or(1),
                        mem_tier: mem_tier.unwrap_or(MemoryTier::Stack).as_str().to_string(),
                    },
                    span.line,
                );
            }
            Stmt::DestructureDecl {
                visibility,
                mutability,
                names,
                expr,
                span,
                ..
            } => {
                self.compile_expr(expr, out);
                Self::emit(
                    out,
                    OpCode::DestructureVar {
                        names: names.clone(),
                        visibility: *visibility,
                        mutability: mutability.as_str().to_string(),
                    },
                    span.line,
                );
            }
            Stmt::ConstDecl(c) => {
                self.compile_expr(&c.expr, out);
                Self::emit(
                    out,
                    OpCode::DeclareVar {
                        name: c.name.clone(),
                        ty: c.ty.display_name(),
                        visibility: c.visibility,
                        mutability: "imm".to_string(),
                        cost: 1,
                        mem_tier: "stack".to_string(),
                    },
                    c.span.line,
                );
            }
            Stmt::EnumDecl(e) => {
                let ce = self.compile_enum_def(e, None);
                self.enums.push(ce);
            }
            Stmt::StructDecl(s) => {
                let cs = self.compile_struct_def(s, None);
                self.structs.push(cs);
            }
            Stmt::TypeAliasDecl(_) => {}
            Stmt::Assign { target, expr, span } => match target {
                AssignTarget::Var(name) => {
                    self.compile_expr(expr, out);
                    Self::emit(out, OpCode::StoreVar(name.clone()), span.line);
                }
                AssignTarget::Member { object, field } => {
                    self.compile_expr(object, out);
                    self.compile_expr(expr, out);
                    Self::emit(out, OpCode::SetField(field.clone()), span.line);
                }
                AssignTarget::Index { object, index } => {
                    self.compile_expr(object, out);
                    self.compile_expr(index, out);
                    self.compile_expr(expr, out);
                    Self::emit(out, OpCode::SetIndex, span.line);
                }
            },
            Stmt::ExprStmt { expr, span } => {
                self.compile_expr(expr, out);
                Self::emit(out, OpCode::Pop, span.line);
            }
            Stmt::Branch {
                condition,
                then_body,
                otherwise_body,
                span,
            } => {
                self.compile_expr(condition, out);
                let jf_idx = out.len();
                Self::emit(out, OpCode::JumpIfFalse(0), span.line);
                Self::emit(out, OpCode::EnterScope, span.line);
                *scope_depth += 1;
                self.compile_stmts(then_body, out, loops, scope_depth);
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
                let jmp_end_idx = out.len();
                Self::emit(out, OpCode::Jump(0), span.line);

                let else_start = out.len();
                out[jf_idx].op = OpCode::JumpIfFalse(else_start);
                if let Some(eb) = otherwise_body {
                    Self::emit(out, OpCode::EnterScope, span.line);
                    *scope_depth += 1;
                    self.compile_stmts(eb, out, loops, scope_depth);
                    *scope_depth -= 1;
                    Self::emit(out, OpCode::ExitScope, span.line);
                }
                let after = out.len();
                out[jmp_end_idx].op = OpCode::Jump(after);
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
            } => {
                let scr_var = self.fresh_temp("match");
                self.compile_expr(scrutinee, out);
                Self::emit(out, OpCode::EnterScope, span.line);
                *scope_depth += 1;
                Self::emit(
                    out,
                    OpCode::DeclareVar {
                        name: scr_var.clone(),
                        ty: "any".to_string(),
                        visibility: Visibility::Locked,
                        mutability: "imm".to_string(),
                        cost: 1,
                        mem_tier: "stack".to_string(),
                    },
                    span.line,
                );

                let mut end_jumps = Vec::new();
                for arm in arms {
                    Self::emit(out, OpCode::EnterScope, arm.span.line);
                    *scope_depth += 1;

                    let mut fail_jumps = Vec::new();
                    let mut bound_vars = Vec::new();
                    self.compile_pattern_match(
                        &scr_var,
                        &arm.pattern,
                        out,
                        &mut bound_vars,
                        &mut fail_jumps,
                        arm.span.line,
                    );

                    if let Some(ref guard_expr) = arm.guard {
                        self.compile_expr(guard_expr, out);
                        let jf = out.len();
                        Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                        fail_jumps.push(jf);
                    }

                    self.compile_stmts(&arm.body, out, loops, scope_depth);
                    *scope_depth -= 1;
                    Self::emit(out, OpCode::ExitScope, arm.span.line);
                    let je = out.len();
                    Self::emit(out, OpCode::Jump(0), arm.span.line);
                    end_jumps.push(je);

                    let fail_target = out.len();
                    for jf in fail_jumps {
                        out[jf].op = OpCode::JumpIfFalse(fail_target);
                    }
                    Self::emit(out, OpCode::ExitScope, arm.span.line);
                }

                let after_match = out.len();
                for je in end_jumps {
                    out[je].op = OpCode::Jump(after_match);
                }
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
            }
            Stmt::Loopforge {
                label,
                kind,
                body,
                span,
            } => {
                Self::emit(out, OpCode::EnterScope, span.line);
                *scope_depth += 1;
                let entry_depth = *scope_depth;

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
                        self.compile_expr(init_expr, out);
                        Self::emit(
                            out,
                            OpCode::DeclareVar {
                                name: var_name.clone(),
                                ty: var_type.display_name(),
                                visibility: Visibility::Open,
                                mutability: "mut".to_string(),
                                cost: *init_cost,
                                mem_tier: "stack".to_string(),
                            },
                            span.line,
                        );
                        let loop_start = out.len();
                        Self::emit(out, OpCode::LoopStepCheck, span.line);
                        self.compile_expr(condition, out);
                        let jf = out.len();
                        Self::emit(out, OpCode::JumpIfFalse(0), span.line);

                        loops.push(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let step_ip = out.len();
                        let lt = loops.pop().unwrap_or(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        for cj in lt.continue_jumps {
                            out[cj].op = OpCode::Jump(step_ip);
                        }
                        self.compile_expr(step_expr, out);
                        Self::emit(out, OpCode::StoreVar(step_target.clone()), span.line);
                        Self::emit(out, OpCode::Jump(loop_start), span.line);

                        let loop_end = out.len();
                        out[jf].op = OpCode::JumpIfFalse(loop_end);
                        for bj in lt.break_jumps {
                            out[bj].op = OpCode::Jump(loop_end);
                        }
                    }
                    LoopKind::Conditioned { condition } => {
                        let loop_start = out.len();
                        Self::emit(out, OpCode::LoopStepCheck, span.line);
                        self.compile_expr(condition, out);
                        let jf = out.len();
                        Self::emit(out, OpCode::JumpIfFalse(0), span.line);

                        loops.push(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let lt = loops.pop().unwrap_or(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        for cj in lt.continue_jumps {
                            out[cj].op = OpCode::Jump(loop_start);
                        }
                        Self::emit(out, OpCode::Jump(loop_start), span.line);

                        let loop_end = out.len();
                        out[jf].op = OpCode::JumpIfFalse(loop_end);
                        for bj in lt.break_jumps {
                            out[bj].op = OpCode::Jump(loop_end);
                        }
                    }
                    LoopKind::Each {
                        var_name,
                        extra_vars,
                        iterable,
                    } => {
                        let src_var = self.fresh_temp("each_src");
                        let idx_var = self.fresh_temp("each_idx");
                        let c0 = self.add_const(ConstVal::Int(0));
                        let c1 = self.add_const(ConstVal::Int(1));

                        self.compile_expr(iterable, out);
                        Self::emit(
                            out,
                            OpCode::CallMethod {
                                method: "__to_iter_array".to_string(),
                                argc: 0,
                            },
                            span.line,
                        );
                        Self::emit(
                            out,
                            OpCode::DeclareVar {
                                name: src_var.clone(),
                                ty: "any".to_string(),
                                visibility: Visibility::Locked,
                                mutability: "imm".to_string(),
                                cost: 1,
                                mem_tier: "heap".to_string(),
                            },
                            span.line,
                        );
                        Self::emit(out, OpCode::LoadConst(c0), span.line);
                        Self::emit(
                            out,
                            OpCode::DeclareVar {
                                name: idx_var.clone(),
                                ty: "int".to_string(),
                                visibility: Visibility::Locked,
                                mutability: "mut".to_string(),
                                cost: 1,
                                mem_tier: "stack".to_string(),
                            },
                            span.line,
                        );

                        let loop_start = out.len();
                        Self::emit(out, OpCode::LoopStepCheck, span.line);
                        Self::emit(out, OpCode::LoadVar(idx_var.clone()), span.line);
                        Self::emit(out, OpCode::LoadVar(src_var.clone()), span.line);
                        Self::emit(
                            out,
                            OpCode::CallMethod {
                                method: "len".to_string(),
                                argc: 0,
                            },
                            span.line,
                        );
                        Self::emit(out, OpCode::Binary(BinOp::Lt), span.line);
                        let jf = out.len();
                        Self::emit(out, OpCode::JumpIfFalse(0), span.line);

                        Self::emit(out, OpCode::EnterScope, span.line);
                        *scope_depth += 1;
                        Self::emit(out, OpCode::LoadVar(src_var.clone()), span.line);
                        Self::emit(out, OpCode::LoadVar(idx_var.clone()), span.line);
                        Self::emit(out, OpCode::GetIndex, span.line);
                        if extra_vars.is_empty() {
                            Self::emit(
                                out,
                                OpCode::DeclareVar {
                                    name: var_name.clone(),
                                    ty: "any".to_string(),
                                    visibility: Visibility::Open,
                                    mutability: "imm".to_string(),
                                    cost: 1,
                                    mem_tier: "stack".to_string(),
                                },
                                span.line,
                            );
                        } else {
                            let mut names = vec![var_name.clone()];
                            names.extend(extra_vars.clone());
                            Self::emit(
                                out,
                                OpCode::DestructureVar {
                                    names,
                                    visibility: Visibility::Open,
                                    mutability: "imm".to_string(),
                                },
                                span.line,
                            );
                        }

                        loops.push(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        *scope_depth -= 1;
                        Self::emit(out, OpCode::ExitScope, span.line);

                        let step_ip = out.len();
                        let lt = loops.pop().unwrap_or(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        for cj in lt.continue_jumps {
                            out[cj].op = OpCode::Jump(step_ip);
                        }
                        Self::emit(out, OpCode::LoadVar(idx_var.clone()), span.line);
                        Self::emit(out, OpCode::LoadConst(c1), span.line);
                        Self::emit(out, OpCode::Binary(BinOp::Add), span.line);
                        Self::emit(out, OpCode::StoreVar(idx_var), span.line);
                        Self::emit(out, OpCode::Jump(loop_start), span.line);

                        let loop_end = out.len();
                        out[jf].op = OpCode::JumpIfFalse(loop_end);
                        for bj in lt.break_jumps {
                            out[bj].op = OpCode::Jump(loop_end);
                        }
                    }
                    LoopKind::Infinite => {
                        let loop_start = out.len();
                        Self::emit(out, OpCode::LoopStepCheck, span.line);
                        loops.push(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let lt = loops.pop().unwrap_or(LoopTarget {
                            label: label.clone(),
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        for cj in lt.continue_jumps {
                            out[cj].op = OpCode::Jump(loop_start);
                        }
                        Self::emit(out, OpCode::Jump(loop_start), span.line);
                        let loop_end = out.len();
                        for bj in lt.break_jumps {
                            out[bj].op = OpCode::Jump(loop_end);
                        }
                    }
                }

                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
            }
            Stmt::ArenaForge { name, body, span } => {
                Self::emit(out, OpCode::EnterArena(name.clone()), span.line);
                Self::emit(out, OpCode::EnterScope, span.line);
                *scope_depth += 1;
                self.compile_stmts(body, out, loops, scope_depth);
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
                Self::emit(out, OpCode::PurgeArena(name.clone()), span.line);
            }
            Stmt::ForgeTry {
                try_body,
                faults,
                finally_body,
                span,
                ..
            } => {
                let try_span = try_body.first().map(|s| s.span()).unwrap_or(*span);
                let push_try_idx = out.len();
                Self::emit(
                    out,
                    OpCode::PushTry {
                        faults: Vec::new(),
                        finally_ip: None,
                        after_ip: 0,
                    },
                    try_span.line,
                );
                Self::emit(out, OpCode::EnterScope, try_span.line);
                *scope_depth += 1;
                self.compile_stmts(try_body, out, loops, scope_depth);
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, try_span.line);
                Self::emit(out, OpCode::PopTry, try_span.line);
                let try_done_jmp = out.len();
                Self::emit(out, OpCode::Jump(0), try_span.line);

                let mut fault_metas = Vec::new();
                let mut fault_end_jmps = Vec::new();
                for f in faults {
                    let h_ip = out.len();
                    fault_metas.push(FaultHandlerMeta {
                        var_name: f.var_name.clone(),
                        error_type: f.error_type.clone(),
                        handler_ip: h_ip,
                    });
                    // В момент входа в handler VM уже положила Scope с переменной f.var_name
                    self.compile_stmts(&f.body, out, loops, scope_depth);
                    Self::emit(out, OpCode::ExitScope, f.span.line);
                    let fj = out.len();
                    Self::emit(out, OpCode::Jump(0), f.span.line);
                    fault_end_jmps.push(fj);
                }

                let fin_start = out.len();
                out[try_done_jmp].op = OpCode::Jump(fin_start);
                for fj in fault_end_jmps {
                    out[fj].op = OpCode::Jump(fin_start);
                }

                let finally_ip = if let Some(fin) = finally_body {
                    let fp = out.len();
                    Self::emit(out, OpCode::EnterScope, try_span.line);
                    *scope_depth += 1;
                    self.compile_stmts(fin, out, loops, scope_depth);
                    *scope_depth -= 1;
                    Self::emit(out, OpCode::ExitScope, try_span.line);
                    Some(fp)
                } else {
                    None
                };

                let after_ip = out.len();
                out[push_try_idx].op = OpCode::PushTry {
                    faults: fault_metas,
                    finally_ip,
                    after_ip,
                };
            }
            Stmt::Defer { body, span } => {
                let mut defer_code = Vec::new();
                let mut d_loops = Vec::new();
                let mut d_depth = 0usize;
                self.compile_stmts(body, &mut defer_code, &mut d_loops, &mut d_depth);
                Self::emit(out, OpCode::PushDefer(defer_code), span.line);
            }
            Stmt::Unsafe { body, span } => {
                Self::emit(out, OpCode::EnterScope, span.line);
                *scope_depth += 1;
                self.compile_stmts(body, out, loops, scope_depth);
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
            }
            Stmt::SealReturn { expr, span } => {
                if let Some(e) = expr {
                    self.compile_expr(e, out);
                    Self::emit(out, OpCode::Return, span.line);
                } else {
                    Self::emit(out, OpCode::ReturnVoid, span.line);
                }
            }
            Stmt::BreakForge { label, span } => {
                let target_idx = if let Some(lbl) = label {
                    loops
                        .iter()
                        .rposition(|l| l.label.as_deref() == Some(lbl.as_str()))
                } else {
                    loops.len().checked_sub(1)
                };
                if let Some(idx) = target_idx {
                    let target_depth = loops[idx].scope_depth_at_entry;
                    for _ in target_depth..*scope_depth {
                        Self::emit(out, OpCode::ExitScope, span.line);
                    }
                    let j = out.len();
                    Self::emit(out, OpCode::Jump(0), span.line);
                    loops[idx].break_jumps.push(j);
                }
            }
            Stmt::ContinueForge { label, span } => {
                let target_idx = if let Some(lbl) = label {
                    loops
                        .iter()
                        .rposition(|l| l.label.as_deref() == Some(lbl.as_str()))
                } else {
                    loops.len().checked_sub(1)
                };
                if let Some(idx) = target_idx {
                    let target_depth = loops[idx].scope_depth_at_entry;
                    for _ in target_depth..*scope_depth {
                        Self::emit(out, OpCode::ExitScope, span.line);
                    }
                    let j = out.len();
                    Self::emit(out, OpCode::Jump(0), span.line);
                    loops[idx].continue_jumps.push(j);
                }
            }
            Stmt::RaiseFault {
                error_type,
                message,
                span,
            } => {
                self.compile_expr(message, out);
                Self::emit(out, OpCode::RaiseFault(error_type.clone()), span.line);
            }
            Stmt::Prove {
                condition,
                message,
                span,
            } => {
                self.compile_expr(condition, out);
                Self::emit(out, OpCode::Prove(message.clone()), span.line);
            }
        }
    }

    fn compile_args_list(&mut self, args: &[Expr], out: &mut Vec<Instruction>) -> (bool, Vec<Option<String>>) {
        let has_named = args.iter().any(|a| matches!(a, Expr::NamedArg { .. }));
        let mut arg_names = Vec::with_capacity(args.len());
        for a in args {
            match a {
                Expr::NamedArg { name, value, .. } => {
                    arg_names.push(Some(name.clone()));
                    self.compile_expr(value, out);
                }
                other => {
                    arg_names.push(None);
                    self.compile_expr(other, out);
                }
            }
        }
        (has_named, arg_names)
    }

    fn compile_expr(&mut self, expr: &Expr, out: &mut Vec<Instruction>) {
        match expr {
            Expr::Int(v, sp) => {
                let idx = self.add_const(ConstVal::Int(*v));
                Self::emit(out, OpCode::LoadConst(idx), sp.line);
            }
            Expr::Float(v, sp) => {
                let idx = self.add_const(ConstVal::Double(*v));
                Self::emit(out, OpCode::LoadConst(idx), sp.line);
            }
            Expr::Bool(b, sp) => {
                let idx = self.add_const(ConstVal::Bool(*b));
                Self::emit(out, OpCode::LoadConst(idx), sp.line);
            }
            Expr::Char(c, sp) => {
                let idx = self.add_const(ConstVal::Char(*c));
                Self::emit(out, OpCode::LoadConst(idx), sp.line);
            }
            Expr::String(s, sp) => {
                let idx = self.add_const(ConstVal::String(s.clone()));
                Self::emit(out, OpCode::LoadConst(idx), sp.line);
            }
            Expr::InterpString { parts, span } => {
                let mut literals = Vec::new();
                let mut specs = Vec::new();
                let mut cur_lit = String::new();
                for part in parts {
                    match part {
                        InterpPart::Literal(s) => cur_lit.push_str(s),
                        InterpPart::Expr {
                            expr: sub,
                            format_spec,
                            ..
                        } => {
                            literals.push(std::mem::take(&mut cur_lit));
                            self.compile_expr(sub, out);
                            specs.push(format_spec.clone());
                        }
                    }
                }
                literals.push(cur_lit);
                Self::emit(out, OpCode::FormatInterp { literals, specs }, span.line);
            }
            Expr::Ident(n, sp) => {
                Self::emit(out, OpCode::LoadVar(n.clone()), sp.line);
            }
            Expr::SelfRef(sp) => {
                Self::emit(out, OpCode::LoadSelf, sp.line);
            }
            Expr::ArrayLit(items, sp) => {
                for it in items {
                    self.compile_expr(it, out);
                }
                Self::emit(out, OpCode::BuildArray(items.len()), sp.line);
            }
            Expr::TupleLit(items, sp) => {
                for it in items {
                    self.compile_expr(it, out);
                }
                Self::emit(out, OpCode::BuildTuple(items.len()), sp.line);
            }
            Expr::MapLit(entries, sp) => {
                for (k, v) in entries {
                    self.compile_expr(k, out);
                    self.compile_expr(v, out);
                }
                Self::emit(out, OpCode::BuildMap(entries.len()), sp.line);
            }
            Expr::StructLit {
                type_name,
                fields,
                span,
            } => {
                let mut field_names = Vec::with_capacity(fields.len());
                for (fname, fval) in fields {
                    field_names.push(fname.clone());
                    self.compile_expr(fval, out);
                }
                Self::emit(
                    out,
                    OpCode::BuildStruct {
                        name: type_name.clone(),
                        field_names,
                    },
                    span.line,
                );
            }
            Expr::NamedArg { value, .. } => {
                self.compile_expr(value, out);
            }
            Expr::RangeExpr {
                start,
                end,
                inclusive,
                span,
            } => {
                self.compile_expr(start, out);
                self.compile_expr(end, out);
                Self::emit(
                    out,
                    OpCode::BuildRange {
                        inclusive: *inclusive,
                    },
                    span.line,
                );
            }
            Expr::Lambda {
                is_move,
                params,
                return_type,
                body,
                expr_body,
                span,
            } => {
                let fn_name = self.fresh_temp("lambda");
                let mut lcode = Vec::new();
                let mut lloops = Vec::new();
                let mut ldepth = 0usize;
                if let Some(eb) = expr_body {
                    self.compile_expr(eb, &mut lcode);
                    Self::emit(&mut lcode, OpCode::Return, span.line);
                } else {
                    self.compile_stmts(body, &mut lcode, &mut lloops, &mut ldepth);
                    Self::emit(&mut lcode, OpCode::ReturnVoid, span.line);
                }

                let mut bound: BTreeSet<String> = params.iter().map(|p| p.name.clone()).collect();
                let mut used = BTreeSet::new();
                if let Some(eb) = expr_body {
                    collect_idents_expr(eb, &mut used, &mut bound);
                } else {
                    collect_idents_stmts(body, &mut used, &mut bound);
                }
                let captures: Vec<String> = used.into_iter().collect();

                let ret_name = return_type
                    .as_ref()
                    .map(|t| t.display_name())
                    .unwrap_or_else(|| "any".to_string());
                let compiled_fn = CompiledFunction {
                    name: fn_name.clone(),
                    owner_rune: None,
                    visibility: Visibility::Open,
                    is_static: false,
                    clearance: None,
                    is_danger: false,
                    danger_clearance: None,
                    purity: PurityLevel::Sys,
                    max_depth: 256,
                    params: self.compile_params(params),
                    return_type: ret_name,
                    code: lcode,
                };
                let fn_idx = self.functions.len();
                self.functions.push(compiled_fn);

                Self::emit(
                    out,
                    OpCode::MakeLambda {
                        fn_name,
                        fn_idx,
                        is_move: *is_move,
                        captures,
                    },
                    span.line,
                );
            }
            Expr::Unary { op, expr, span } => {
                self.compile_expr(expr, out);
                Self::emit(out, OpCode::Unary(*op), span.line);
            }
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => match op {
                BinOp::And => {
                    self.compile_expr(left, out);
                    Self::emit(out, OpCode::Dup, span.line);
                    let jf = out.len();
                    Self::emit(out, OpCode::JumpIfFalse(0), span.line);
                    Self::emit(out, OpCode::Pop, span.line);
                    self.compile_expr(right, out);
                    let end = out.len();
                    out[jf].op = OpCode::JumpIfFalse(end);
                }
                BinOp::Or => {
                    self.compile_expr(left, out);
                    Self::emit(out, OpCode::Dup, span.line);
                    let jt = out.len();
                    Self::emit(out, OpCode::JumpIfTrue(0), span.line);
                    Self::emit(out, OpCode::Pop, span.line);
                    self.compile_expr(right, out);
                    let end = out.len();
                    out[jt].op = OpCode::JumpIfTrue(end);
                }
                other => {
                    self.compile_expr(left, out);
                    self.compile_expr(right, out);
                    Self::emit(out, OpCode::Binary(*other), span.line);
                }
            },
            Expr::Cast {
                target_type,
                expr,
                span,
            } => {
                self.compile_expr(expr, out);
                Self::emit(out, OpCode::Cast(target_type.display_name()), span.line);
            }
            Expr::TryProp { expr, span } => {
                self.compile_expr(expr, out);
                Self::emit(out, OpCode::TryPropagate, span.line);
            }
            Expr::Pipeline {
                value,
                target_fn,
                extra_args,
                span,
            } => {
                self.compile_expr(value, out);
                for a in extra_args {
                    self.compile_expr(a, out);
                }
                Self::emit(
                    out,
                    OpCode::CallPipeline {
                        target: target_fn.clone(),
                        argc: 1 + extra_args.len(),
                    },
                    span.line,
                );
            }
            Expr::Call { callee, args, span } => {
                let (has_named, arg_names) = self.compile_args_list(args, out);
                if has_named {
                    Self::emit(
                        out,
                        OpCode::CallNamed {
                            name: callee.clone(),
                            arg_names,
                        },
                        span.line,
                    );
                } else {
                    Self::emit(
                        out,
                        OpCode::Call {
                            name: callee.clone(),
                            argc: args.len(),
                        },
                        span.line,
                    );
                }
            }
            Expr::MethodCall {
                object,
                method,
                args,
                span,
            } => {
                self.compile_expr(object, out);
                let (has_named, arg_names) = self.compile_args_list(args, out);
                if has_named {
                    Self::emit(
                        out,
                        OpCode::CallMethodNamed {
                            method: method.clone(),
                            arg_names,
                        },
                        span.line,
                    );
                } else {
                    Self::emit(
                        out,
                        OpCode::CallMethod {
                            method: method.clone(),
                            argc: args.len(),
                        },
                        span.line,
                    );
                }
            }
            Expr::MemberAccess {
                object,
                field,
                span,
            } => {
                self.compile_expr(object, out);
                Self::emit(out, OpCode::GetField(field.clone()), span.line);
            }
            Expr::Index {
                object,
                index,
                span,
            } => {
                self.compile_expr(object, out);
                self.compile_expr(index, out);
                Self::emit(out, OpCode::GetIndex, span.line);
            }
            Expr::Slice {
                object,
                start,
                end,
                span,
            } => {
                self.compile_expr(object, out);
                if let Some(s) = start {
                    self.compile_expr(s, out);
                }
                if let Some(e) = end {
                    self.compile_expr(e, out);
                }
                Self::emit(
                    out,
                    OpCode::Slice {
                        has_start: start.is_some(),
                        has_end: end.is_some(),
                    },
                    span.line,
                );
            }
            Expr::Construct {
                type_name,
                args,
                span,
            } => {
                let (has_named, arg_names) = self.compile_args_list(args, out);
                if has_named {
                    Self::emit(
                        out,
                        OpCode::BuildRuneNamed {
                            name: type_name.clone(),
                            arg_names,
                        },
                        span.line,
                    );
                } else {
                    Self::emit(
                        out,
                        OpCode::BuildRune {
                            name: type_name.clone(),
                            argc: args.len(),
                        },
                        span.line,
                    );
                }
            }
        }
    }
}

fn collect_idents_stmts(stmts: &[Stmt], used: &mut BTreeSet<String>, bound: &mut BTreeSet<String>) {
    for st in stmts {
        match st {
            Stmt::VarDecl { name, expr, .. } => {
                collect_idents_expr(expr, used, bound);
                bound.insert(name.clone());
            }
            Stmt::DestructureDecl { names, expr, .. } => {
                collect_idents_expr(expr, used, bound);
                for n in names {
                    bound.insert(n.clone());
                }
            }
            Stmt::ConstDecl(c) => {
                collect_idents_expr(&c.expr, used, bound);
                bound.insert(c.name.clone());
            }
            Stmt::Assign { target, expr, .. } => {
                match target {
                    AssignTarget::Var(v) => {
                        if !bound.contains(v) {
                            used.insert(v.clone());
                        }
                    }
                    AssignTarget::Member { object, .. } => collect_idents_expr(object, used, bound),
                    AssignTarget::Index { object, index } => {
                        collect_idents_expr(object, used, bound);
                        collect_idents_expr(index, used, bound);
                    }
                }
                collect_idents_expr(expr, used, bound);
            }
            Stmt::ExprStmt { expr, .. } | Stmt::SealReturn { expr: Some(expr), .. } => {
                collect_idents_expr(expr, used, bound);
            }
            Stmt::Branch {
                condition,
                then_body,
                otherwise_body,
                ..
            } => {
                collect_idents_expr(condition, used, bound);
                collect_idents_stmts(then_body, used, bound);
                if let Some(eb) = otherwise_body {
                    collect_idents_stmts(eb, used, bound);
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                collect_idents_expr(scrutinee, used, bound);
                for arm in arms {
                    let mut inner_bound = bound.clone();
                    collect_pat_binds(&arm.pattern, &mut inner_bound);
                    if let Some(ref g) = arm.guard {
                        collect_idents_expr(g, used, &mut inner_bound);
                    }
                    collect_idents_stmts(&arm.body, used, &mut inner_bound);
                }
            }
            Stmt::Loopforge { kind, body, .. } => {
                let mut inner_bound = bound.clone();
                match kind {
                    LoopKind::Counted {
                        var_name,
                        init_expr,
                        condition,
                        step_expr,
                        ..
                    } => {
                        collect_idents_expr(init_expr, used, bound);
                        inner_bound.insert(var_name.clone());
                        collect_idents_expr(condition, used, &mut inner_bound);
                        collect_idents_expr(step_expr, used, &mut inner_bound);
                    }
                    LoopKind::Conditioned { condition } => {
                        collect_idents_expr(condition, used, bound);
                    }
                    LoopKind::Each {
                        var_name,
                        extra_vars,
                        iterable,
                    } => {
                        collect_idents_expr(iterable, used, bound);
                        inner_bound.insert(var_name.clone());
                        for ev in extra_vars {
                            inner_bound.insert(ev.clone());
                        }
                    }
                    LoopKind::Infinite => {}
                }
                collect_idents_stmts(body, used, &mut inner_bound);
            }
            Stmt::ArenaForge { body, .. }
            | Stmt::Defer { body, .. }
            | Stmt::Unsafe { body, .. } => {
                collect_idents_stmts(body, used, bound);
            }
            Stmt::ForgeTry {
                try_body,
                faults,
                finally_body,
                ..
            } => {
                collect_idents_stmts(try_body, used, bound);
                for f in faults {
                    let mut inner = bound.clone();
                    inner.insert(f.var_name.clone());
                    collect_idents_stmts(&f.body, used, &mut inner);
                }
                if let Some(fin) = finally_body {
                    collect_idents_stmts(fin, used, bound);
                }
            }
            Stmt::RaiseFault { message, .. } => collect_idents_expr(message, used, bound),
            Stmt::Prove { condition, .. } => collect_idents_expr(condition, used, bound),
            Stmt::EnumDecl(_)
            | Stmt::StructDecl(_)
            | Stmt::TypeAliasDecl(_)
            | Stmt::SealReturn { expr: None, .. }
            | Stmt::BreakForge { .. }
            | Stmt::ContinueForge { .. } => {}
        }
    }
}

fn collect_pat_binds(pat: &MatchPattern, bound: &mut BTreeSet<String>) {
    match pat {
        MatchPattern::IdentBind(v)
        | MatchPattern::SomeBind(v)
        | MatchPattern::OkBind(v)
        | MatchPattern::ErrBind(v) => {
            bound.insert(v.clone());
        }
        MatchPattern::Or(ps) | MatchPattern::Tuple(ps) => {
            for p in ps {
                collect_pat_binds(p, bound);
            }
        }
        MatchPattern::StructPat { fields, .. } => {
            for (_, p) in fields {
                collect_pat_binds(p, bound);
            }
        }
        MatchPattern::EnumVariant { bindings, .. } => {
            for b in bindings {
                bound.insert(b.clone());
            }
        }
        MatchPattern::Wildcard | MatchPattern::Literal(_) | MatchPattern::Range { .. } | MatchPattern::NonePat => {}
    }
}

fn collect_idents_expr(expr: &Expr, used: &mut BTreeSet<String>, bound: &mut BTreeSet<String>) {
    match expr {
        Expr::Ident(n, _) => {
            if !bound.contains(n) {
                used.insert(n.clone());
            }
        }
        Expr::SelfRef(_) => {
            if !bound.contains("self") {
                used.insert("self".to_string());
            }
        }
        Expr::InterpString { parts, .. } => {
            for p in parts {
                if let InterpPart::Expr { expr: sub, .. } = p {
                    collect_idents_expr(sub, used, bound);
                }
            }
        }
        Expr::ArrayLit(items, _) | Expr::TupleLit(items, _) => {
            for it in items {
                collect_idents_expr(it, used, bound);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                collect_idents_expr(k, used, bound);
                collect_idents_expr(v, used, bound);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_idents_expr(v, used, bound);
            }
        }
        Expr::NamedArg { value, .. }
        | Expr::Unary { expr: value, .. }
        | Expr::Cast { expr: value, .. }
        | Expr::TryProp { expr: value, .. }
        | Expr::MemberAccess { object: value, .. } => collect_idents_expr(value, used, bound),
        Expr::RangeExpr { start, end, .. } => {
            collect_idents_expr(start, used, bound);
            collect_idents_expr(end, used, bound);
        }
        Expr::Lambda {
            params,
            body,
            expr_body,
            ..
        } => {
            let mut inner = bound.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            if let Some(eb) = expr_body {
                collect_idents_expr(eb, used, &mut inner);
            } else {
                collect_idents_stmts(body, used, &mut inner);
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Index {
            object: left,
            index: right,
            ..
        } => {
            collect_idents_expr(left, used, bound);
            collect_idents_expr(right, used, bound);
        }
        Expr::Pipeline {
            value,
            target_fn,
            extra_args,
            ..
        } => {
            collect_idents_expr(value, used, bound);
            if !bound.contains(target_fn) {
                used.insert(target_fn.clone());
            }
            for a in extra_args {
                collect_idents_expr(a, used, bound);
            }
        }
        Expr::Call { callee, args, .. } => {
            if !bound.contains(callee) {
                used.insert(callee.clone());
            }
            for a in args {
                collect_idents_expr(a, used, bound);
            }
        }
        Expr::MethodCall { object, args, .. } => {
            collect_idents_expr(object, used, bound);
            for a in args {
                collect_idents_expr(a, used, bound);
            }
        }
        Expr::Slice {
            object, start, end, ..
        } => {
            collect_idents_expr(object, used, bound);
            if let Some(s) = start {
                collect_idents_expr(s, used, bound);
            }
            if let Some(e) = end {
                collect_idents_expr(e, used, bound);
            }
        }
        Expr::Construct { args, .. } => {
            for a in args {
                collect_idents_expr(a, used, bound);
            }
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Char(_, _)
        | Expr::String(_, _) => {}
    }
}

trait RuneParentArgsHelper {
    fn parent_arg_codes_src(&self) -> &[Expr];
}
impl RuneParentArgsHelper for RuneDef {
    fn parent_arg_codes_src(&self) -> &[Expr] {
        &self.parent_args
    }
}

/// Компилирует AST программы Malgorath в модуль байткода `MLGBYTE3` без сохранения AST.
pub fn compile_to_bytecode(program: &Program, total_cost: u64) -> BytecodeModule {
    let mut compiler = Compiler::new();

    for item in &program.items {
        compiler.compile_top_item(item, None);
    }

    let mut instructions = Vec::new();
    let mut loop_stack = Vec::new();
    let mut scope_depth = 0usize;
    let top_stmts = std::mem::take(&mut compiler.top_stmts);
    compiler.compile_stmts(
        &top_stmts,
        &mut instructions,
        &mut loop_stack,
        &mut scope_depth,
    );
    Compiler::emit(&mut instructions, OpCode::Halt, program.entry_span.line);

    BytecodeModule {
        format_version: MLGB_FORMAT_VERSION,
        compiler_version: "3.4.0".to_string(),
        lang_version: program.lang_version.clone(),
        entry_name: program.entry_name.clone(),
        bindings: program
            .bindings
            .iter()
            .map(|b| CompiledBinding {
                module: b.module.clone(),
                version: b.version.clone(),
            })
            .collect(),
        uses: program
            .uses
            .iter()
            .map(|u| CompiledUse {
                path: u.path.clone(),
                alias: u.alias.clone(),
                glob: u.glob,
            })
            .collect(),
        clearance: program.file_clearance,
        budget: program.budget,
        total_cost,
        symbol_files: HashMap::new(),
        constants: compiler.constants,
        consts: compiler.consts,
        enums: compiler.enums,
        structs: compiler.structs,
        traits: compiler.traits,
        impls: compiler.impls,
        namespaces: compiler.namespaces,
        runes: compiler.runes,
        functions: compiler.functions,
        instructions,
    }
}

/// Сериализует `BytecodeModule` в бинарный формат `MLGBYTE3`:
/// [8 байт magic "MLGBYTE3"] [4 байта version LE] [4 байта CRC32 LE] [8 байт payload_len LE] [payload].
pub fn serialize_bytecode(module: &BytecodeModule) -> MlgResult<Vec<u8>> {
    let payload = serde_json::to_vec(module).map_err(|e| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            format!("Не удалось сериализовать байткод: {}", e),
            Span::unknown(),
        )
    })?;
    let crc = crc32_ieee(&payload);
    let header_len = 8usize + 4 + 4 + 8;
    let total_len = header_len.checked_add(payload.len()).ok_or_else(|| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Переполнение размера буфера байткода",
            Span::unknown(),
        )
    })?;
    let mut bytes = Vec::with_capacity(total_len);
    bytes.extend_from_slice(MLGB_MAGIC);
    bytes.extend_from_slice(&module.format_version.to_le_bytes());
    bytes.extend_from_slice(&crc.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

/// Безопасная десериализация `.mlgb` без `unwrap()` / `expect()`, с проверкой длины и CRC32.
pub fn deserialize_bytecode(bytes: &[u8]) -> MlgResult<BytecodeModule> {
    const HEADER_LEN: usize = 24;
    if bytes.len() < HEADER_LEN || &bytes[0..8] != MLGB_MAGIC {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            "Неверный формат файла байткода (ожидался заголовок MLGBYTE3)",
            Span::unknown(),
        ));
    }

    let ver_bytes: [u8; 4] = bytes[8..12].try_into().map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Повреждённый заголовок версии байткода",
            Span::unknown(),
        )
    })?;
    let version = u32::from_le_bytes(ver_bytes);
    if version != 3 && version != MLGB_FORMAT_VERSION {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            format!(
                "Неподдерживаемая версия байткода: {} (ожидалась 3 или {})",
                version, MLGB_FORMAT_VERSION
            ),
            Span::unknown(),
        ));
    }

    let crc_bytes: [u8; 4] = bytes[12..16].try_into().map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Повреждённая контрольная сумма байткода",
            Span::unknown(),
        )
    })?;
    let expected_crc = u32::from_le_bytes(crc_bytes);

    let len_bytes: [u8; 8] = bytes[16..24].try_into().map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Повреждённое поле длины байткода",
            Span::unknown(),
        )
    })?;
    let payload_len_u64 = u64::from_le_bytes(len_bytes);
    let payload_len = usize::try_from(payload_len_u64).map_err(|_| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Длина секции байткода превышает адресное пространство",
            Span::unknown(),
        )
    })?;

    let end = HEADER_LEN.checked_add(payload_len).ok_or_else(|| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            "Переполнение при вычислении границы секции байткода",
            Span::unknown(),
        )
    })?;
    if bytes.len() < end {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            "Файл байткода обрезан или повреждён",
            Span::unknown(),
        ));
    }

    let payload = &bytes[HEADER_LEN..end];
    let actual_crc = crc32_ieee(payload);
    if actual_crc != expected_crc {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            format!(
                "Контрольная сумма байткода CRC32 не совпадает (ожидалось 0x{:08X}, получено 0x{:08X})",
                expected_crc, actual_crc
            ),
            Span::unknown(),
        ));
    }

    serde_json::from_slice(payload).map_err(|e| {
        Diagnostic::error(
            ErrorKind::BytecodeError,
            format!("Ошибка разбора структуры байткода: {}", e),
            Span::unknown(),
        )
    })
}

/// Декомпилятор: восстанавливает исходный код Malgorath ИСКЛЮЧИТЕЛЬНО из опкодов и таблиц байткода.
pub fn decompile_to_malgorath(module: &BytecodeModule) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "note{{\n  Декомпилировано из байткода Malgorath (MLGBYTE3 v{}, компилятор {})\n  Программа: \"{}\"\n  Стоимость: ~cost({}) / #[budget({})]\n  Инструкций: {}\n}}note\n\n",
        module.format_version,
        module.compiler_version,
        module.entry_name,
        module.total_cost,
        module.budget,
        module.instructions.len()
    ));

    out.push_str(&format!("forge::entry[\"{}\"];\n", module.entry_name));
    if !module.lang_version.is_empty() && module.lang_version != "2.0" {
        out.push_str(&format!("#[lang({})]\n", module.lang_version));
    }
    let binds: Vec<String> = module
        .bindings
        .iter()
        .map(|b| format!("{}@{}", b.module, b.version))
        .collect();
    out.push_str(&format!("vault<{}>::bind;\n", binds.join(", ")));
    out.push_str(&format!("#[clearance({})]\n", module.clearance.as_str()));
    out.push_str(&format!("#[budget({})]\n\n", module.budget));

    for c in &module.consts {
        let val_str = decompile_single_expr(&c.expr_code, &module.constants);
        let kw = if c.is_static { "static" } else { "const" };
        out.push_str(&format!("{} {}: {} := {};\n", kw, c.name, c.ty, val_str));
    }
    if !module.consts.is_empty() {
        out.push('\n');
    }

    for e in &module.enums {
        out.push_str(&format!("enum {} {{\n", e.name));
        for v in &e.variants {
            if v.fields.is_empty() {
                if let Some(d) = v.discriminant {
                    out.push_str(&format!("    {} = {},\n", v.name, d));
                } else {
                    out.push_str(&format!("    {},\n", v.name));
                }
            } else {
                let fs: Vec<String> = v
                    .fields
                    .iter()
                    .map(|(fnm, fty)| format!("{}: {}", fnm, fty))
                    .collect();
                out.push_str(&format!("    {}({}),\n", v.name, fs.join(", ")));
            }
        }
        out.push_str("};\n\n");
    }

    for s in &module.structs {
        if s.c_layout {
            out.push_str("#[repr(C)]\n");
        }
        out.push_str(&format!("struct {} {{\n", s.name));
        for f in &s.fields {
            if f.default_code.is_empty() {
                out.push_str(&format!(
                    "    {}<{}> {}: {};\n",
                    f.visibility.as_str(),
                    f.mutability.as_str(),
                    f.name,
                    f.ty
                ));
            } else {
                let def = decompile_single_expr(&f.default_code, &module.constants);
                out.push_str(&format!(
                    "    {}<{}> {}: {} := {};\n",
                    f.visibility.as_str(),
                    f.mutability.as_str(),
                    f.name,
                    f.ty,
                    def
                ));
            }
        }
        out.push_str("};\n\n");
    }

    for r in &module.runes {
        decompile_rune(r, &module.constants, &mut out);
        out.push('\n');
    }

    for f in &module.functions {
        if f.name.starts_with("__lambda_") || f.owner_rune.is_some() {
            continue;
        }
        decompile_function(f, &module.constants, 0, &mut out);
        out.push('\n');
    }

    decompile_range(
        &module.instructions,
        0,
        module.instructions.len(),
        &module.constants,
        0,
        &mut out,
    );

    out.push_str("\nnote{\n  --- Листинг инструкций байткода (верхний уровень) ---\n");
    for (idx, ins) in module.instructions.iter().enumerate() {
        out.push_str(&format!("  {:04} [стр. {}]: {:?}\n", idx, ins.line, ins.op));
    }
    out.push_str("}note\n");
    out
}

fn format_const(c: &ConstVal) -> String {
    match c {
        ConstVal::Int(n) => n.to_string(),
        ConstVal::Double(d) => {
            if d.fract() == 0.0 && d.abs() < 1e15 {
                format!("{:.1}", d)
            } else {
                format!("{}", d)
            }
        }
        ConstVal::Bool(b) => b.to_string(),
        ConstVal::Char(ch) => {
            let escaped = match ch {
                '\n' => "\\n".to_string(),
                '\r' => "\\r".to_string(),
                '\t' => "\\t".to_string(),
                '\\' => "\\\\".to_string(),
                '\'' => "\\'".to_string(),
                other => other.to_string(),
            };
            format!("'{}'", escaped)
        }
        ConstVal::String(s) => format!(
            "\"{}\"",
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        ),
        ConstVal::Void => "void".to_string(),
    }
}

fn indent(level: usize) -> String {
    "    ".repeat(level)
}

fn decompile_rune(r: &CompiledRune, constants: &[ConstVal], out: &mut String) {
    let params: Vec<String> = r
        .constructor_params
        .iter()
        .map(|p| format!("{} {}: {}", p.mode.as_str(), p.name, p.ty))
        .collect();
    out.push_str(&format!("rune {}({})", r.name, params.join(", ")));
    if let Some(ref parent) = r.parent {
        let mut pargs = Vec::new();
        for code in &r.parent_arg_codes {
            pargs.push(decompile_single_expr(code, constants));
        }
        out.push_str(&format!(" inherits {}({})", parent, pargs.join(", ")));
    }
    out.push_str(" {\n");
    for f in &r.fields {
        if !f.default_code.is_empty() {
            let expr_str = decompile_single_expr(&f.default_code, constants);
            out.push_str(&format!(
                "    {}<{}> {}: {} := {} ~cost({}) ~mem({});\n",
                f.visibility.as_str(),
                f.mutability.as_str(),
                f.name,
                f.ty,
                expr_str,
                f.cost.unwrap_or(1),
                f.mem_tier.unwrap_or(MemoryTier::Stack).as_str()
            ));
        } else {
            out.push_str(&format!(
                "    {}<{}> {}: {};\n",
                f.visibility.as_str(),
                f.mutability.as_str(),
                f.name,
                f.ty
            ));
        }
    }
    for inv in &r.invariants {
        let cond_str = decompile_single_expr(&inv.cond_code, constants);
        out.push_str(&format!(
            "    invariant({}, \"{}\");\n",
            cond_str,
            inv.message.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    for m in &r.methods {
        decompile_function(m, constants, 1, out);
    }
    out.push_str(&format!("}} ::end[{}];\n", r.name));
}

fn decompile_function(
    f: &CompiledFunction,
    constants: &[ConstVal],
    level: usize,
    out: &mut String,
) {
    let ind = indent(level);
    if let Some(clr) = f.clearance {
        if !f.is_danger {
            out.push_str(&format!("{}#[clearance({})]\n", ind, clr.as_str()));
        }
    }
    let vis_prefix = if level > 0 {
        format!("{} ", f.visibility.as_str())
    } else {
        String::new()
    };
    let static_prefix = if f.is_static { "static " } else { "" };
    let contract = if f.is_danger {
        format!(
            "#danger[clearance: {}, purity: {}, depth: {}]",
            f.danger_clearance
                .unwrap_or(ClearanceLevel::Kernel)
                .as_str(),
            f.purity.as_str(),
            f.max_depth
        )
    } else {
        format!("[purity: {}, depth: {}]", f.purity.as_str(), f.max_depth)
    };
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| {
            let vari = if p.is_variadic { "..." } else { "" };
            format!("{}{} {}: {}", vari, p.mode.as_str(), p.name, p.ty)
        })
        .collect();
    out.push_str(&format!(
        "{}{}{}seal{} {}({}): {} <{{\n",
        ind,
        vis_prefix,
        static_prefix,
        contract,
        f.name,
        params.join(", "),
        f.return_type
    ));
    let mut end = f.code.len();
    if end > 0 && matches!(f.code[end - 1].op, OpCode::ReturnVoid) {
        end -= 1;
    }
    decompile_range(&f.code, 0, end, constants, level + 1, out);
    out.push_str(&format!("{}}}> ::end[{}];\n", ind, f.name));
}

fn decompile_single_expr(code: &[Instruction], constants: &[ConstVal]) -> String {
    let mut stack = Vec::new();
    let mut dummy = String::new();
    let _ = step_expr_ops(code, 0, code.len(), constants, &mut stack, &mut dummy);
    stack.pop().unwrap_or_else(|| "0".to_string())
}

fn find_backward_loop_end(code: &[Instruction], loop_start: usize, limit: usize) -> Option<usize> {
    let mut idx = loop_start;
    while idx < limit {
        if let OpCode::Jump(target) = code[idx].op {
            if target == loop_start {
                return Some(idx);
            }
        }
        idx += 1;
    }
    None
}

fn decompile_range(
    code: &[Instruction],
    start: usize,
    end: usize,
    constants: &[ConstVal],
    level: usize,
    out: &mut String,
) {
    let mut ip = start;
    let mut expr_stack: Vec<String> = Vec::new();
    let ind = indent(level);
    let _loop_hints: HashMap<usize, &str> = HashMap::new();

    while ip < end {
        match &code[ip].op {
            OpCode::Halt => break,
            OpCode::EnterScope | OpCode::ExitScope => {
                ip += 1;
            }
            OpCode::EnterArena(name) => {
                let mut depth = 1usize;
                let mut j = ip + 1;
                while j < end && depth > 0 {
                    match &code[j].op {
                        OpCode::EnterArena(_) => depth += 1,
                        OpCode::PurgeArena(_) => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                let body_end = if depth == 0 { j - 1 } else { end };
                out.push_str(&format!("{}arena_forge {} <{{\n", ind, name));
                decompile_range(code, ip + 1, body_end, constants, level + 1, out);
                out.push_str(&format!("{}}}> ::purge[{}];\n", ind, name));
                ip = j;
            }
            OpCode::PurgeArena(_) => {
                ip += 1;
            }
            OpCode::PushDefer(d_code) => {
                out.push_str(&format!("{}defer {{\n", ind));
                decompile_range(d_code, 0, d_code.len(), constants, level + 1, out);
                out.push_str(&format!("{}}};\n", ind));
                ip += 1;
            }
            OpCode::DestructureVar {
                names,
                visibility,
                mutability,
            } => {
                let val = expr_stack.pop().unwrap_or_else(|| "()".to_string());
                out.push_str(&format!(
                    "{}{}<{}> ({}) := {};\n",
                    ind,
                    visibility.as_str(),
                    mutability,
                    names.join(", "),
                    val
                ));
                ip += 1;
            }
            OpCode::PushTry {
                faults,
                finally_ip,
                after_ip,
            } => {
                let first_fault_ip = faults.first().map(|f| f.handler_ip).unwrap_or(*after_ip);
                let mut try_end = first_fault_ip;
                if try_end >= 2 && matches!(code[try_end - 2].op, OpCode::PopTry) {
                    try_end -= 2;
                } else if try_end >= 1 && matches!(code[try_end - 1].op, OpCode::Jump(_)) {
                    try_end -= 1;
                }
                out.push_str(&format!("{}forge_try <{{\n", ind));
                decompile_range(code, ip + 1, try_end, constants, level + 1, out);
                out.push_str(&format!("{}}}>", ind));

                for (idx, f) in faults.iter().enumerate() {
                    let next_ip = if idx + 1 < faults.len() {
                        faults[idx + 1].handler_ip
                    } else {
                        finally_ip.unwrap_or(*after_ip)
                    };
                    let mut f_end = next_ip;
                    if f_end > f.handler_ip && matches!(code[f_end - 1].op, OpCode::Jump(_)) {
                        f_end -= 1;
                    }
                    if f_end > f.handler_ip && matches!(code[f_end - 1].op, OpCode::ExitScope) {
                        f_end -= 1;
                    }
                    out.push_str(&format!(" ::fault({}: {}) <{{\n", f.var_name, f.error_type));
                    decompile_range(code, f.handler_ip, f_end, constants, level + 1, out);
                    out.push_str(&format!("{}}}>", ind));
                }

                if let Some(fin_ip) = finally_ip {
                    out.push_str(" ::finally_forge <{\n");
                    decompile_range(code, *fin_ip, *after_ip, constants, level + 1, out);
                    out.push_str(&format!("{}}}>", ind));
                }
                out.push_str(" ::seal_err;\n");
                ip = *after_ip;
            }
            OpCode::PopTry => {
                ip += 1;
            }
            OpCode::LoopStepCheck => {
                if let Some(back_ip) = find_backward_loop_end(code, ip, end) {
                    let mut scan = ip + 1;
                    let mut cond_jf = None;
                    let mut cond_stack = Vec::new();
                    while scan < back_ip {
                        if let OpCode::JumpIfFalse(t) = code[scan].op {
                            if t == back_ip + 1 {
                                cond_jf = Some(scan);
                                break;
                            }
                        }
                        scan = step_single_expr(&code[scan].op, scan, constants, &mut cond_stack);
                    }
                    if let Some(jf_pos) = cond_jf {
                        let cond_str = cond_stack.pop().unwrap_or_else(|| "true".to_string());
                        out.push_str(&format!("{}loopforge#conditioned({}) <{{\n", ind, cond_str));
                        decompile_range(code, jf_pos + 1, back_ip, constants, level + 1, out);
                        out.push_str(&format!("{}}}> ::end[loopforge];\n", ind));
                    } else {
                        out.push_str(&format!("{}loopforge#infinite <{{\n", ind));
                        decompile_range(code, ip + 1, back_ip, constants, level + 1, out);
                        out.push_str(&format!("{}}}> ::end[loopforge];\n", ind));
                    }
                    ip = back_ip + 1;
                    continue;
                }
                ip += 1;
            }
            OpCode::Dup => {
                let is_short_circuit = ip + 1 < end
                    && matches!(
                        code[ip + 1].op,
                        OpCode::JumpIfFalse(_) | OpCode::JumpIfTrue(_)
                    )
                    && ip + 2 < end
                    && matches!(code[ip + 2].op, OpCode::Pop);
                if is_short_circuit {
                    let is_and = matches!(code[ip + 1].op, OpCode::JumpIfFalse(_));
                    let target = match code[ip + 1].op {
                        OpCode::JumpIfFalse(t) | OpCode::JumpIfTrue(t) => t,
                        _ => ip + 3,
                    };
                    let lhs = expr_stack.pop().unwrap_or_else(|| "true".to_string());
                    let mut rhs_stack = Vec::new();
                    let mut r_ip = ip + 3;
                    while r_ip < target && r_ip < end {
                        r_ip = step_single_expr(&code[r_ip].op, r_ip, constants, &mut rhs_stack);
                    }
                    let rhs = rhs_stack.pop().unwrap_or_else(|| "true".to_string());
                    let sym = if is_and { "&&" } else { "||" };
                    expr_stack.push(format!("({} {} {})", lhs, sym, rhs));
                    ip = target;
                    continue;
                }
                if let Some(top) = expr_stack.last().cloned() {
                    expr_stack.push(top);
                }
                ip += 1;
            }
            OpCode::JumpIfFalse(else_start) => {
                let cond_str = expr_stack.pop().unwrap_or_else(|| "true".to_string());
                if *else_start > ip && *else_start <= end {
                    let has_else_jmp = *else_start >= 1
                        && matches!(code[*else_start - 1].op, OpCode::Jump(a) if a > *else_start && a <= end);
                    if has_else_jmp {
                        let after_ip = match code[*else_start - 1].op {
                            OpCode::Jump(a) => a,
                            _ => *else_start,
                        };
                        out.push_str(&format!("{}branch ({}:\n", ind, cond_str));
                        decompile_range(code, ip + 1, *else_start - 1, constants, level + 1, out);
                        if after_ip > *else_start {
                            out.push_str(&format!("{}) otherwise (\n", ind));
                            decompile_range(code, *else_start, after_ip, constants, level + 1, out);
                        }
                        out.push_str(&format!("{}) ::end[branch];\n", ind));
                        ip = after_ip;
                        continue;
                    }
                }
                ip += 1;
            }
            OpCode::Jump(target) => {
                if *target >= end {
                    out.push_str(&format!("{}break_forge;\n", ind));
                } else if *target < ip {
                    out.push_str(&format!("{}continue_forge;\n", ind));
                }
                ip += 1;
            }
            OpCode::DeclareVar {
                name,
                ty,
                visibility,
                mutability,
                cost,
                mem_tier,
            } => {
                let val = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                out.push_str(&format!(
                    "{}{}<{}> {}: {} := {} ~cost({}) ~mem({});\n",
                    ind,
                    visibility.as_str(),
                    mutability,
                    name,
                    ty,
                    val,
                    cost,
                    mem_tier
                ));
                ip += 1;
            }
            OpCode::StoreVar(name) => {
                let val = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                out.push_str(&format!("{}{} := {};\n", ind, name, val));
                ip += 1;
            }
            OpCode::SetField(field) => {
                let val = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                let obj = expr_stack.pop().unwrap_or_else(|| "self".to_string());
                out.push_str(&format!("{}{}->>{} := {};\n", ind, obj, field, val));
                ip += 1;
            }
            OpCode::SetIndex => {
                let val = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                let idx = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                let obj = expr_stack.pop().unwrap_or_else(|| "arr".to_string());
                out.push_str(&format!("{}{}[{}] := {};\n", ind, obj, idx, val));
                ip += 1;
            }
            OpCode::Pop => {
                if let Some(expr_str) = expr_stack.pop() {
                    out.push_str(&format!("{}{};\n", ind, expr_str));
                }
                ip += 1;
            }
            OpCode::Return => {
                let val = expr_stack.pop().unwrap_or_else(|| "0".to_string());
                out.push_str(&format!("{}seal_return {};\n", ind, val));
                ip += 1;
            }
            OpCode::ReturnVoid => {
                out.push_str(&format!("{}seal_return;\n", ind));
                ip += 1;
            }
            OpCode::RaiseFault(err_type) => {
                let msg = expr_stack.pop().unwrap_or_else(|| "\"\"".to_string());
                out.push_str(&format!("{}raise_fault {}({});\n", ind, err_type, msg));
                ip += 1;
            }
            OpCode::Prove(msg) => {
                let cond = expr_stack.pop().unwrap_or_else(|| "true".to_string());
                out.push_str(&format!(
                    "{}prove({}, \"{}\");\n",
                    ind,
                    cond,
                    msg.replace('\\', "\\\\").replace('"', "\\\"")
                ));
                ip += 1;
            }
            op => {
                ip = step_single_expr(op, ip, constants, &mut expr_stack);
            }
        }
    }
}

fn step_expr_ops(
    code: &[Instruction],
    start: usize,
    end: usize,
    constants: &[ConstVal],
    stack: &mut Vec<String>,
    _out: &mut String,
) -> usize {
    let mut ip = start;
    while ip < end {
        if matches!(
            (
                &code[ip].op,
                code.get(ip + 1).map(|i| &i.op),
                code.get(ip + 2).map(|i| &i.op)
            ),
            (
                OpCode::Dup,
                Some(OpCode::JumpIfFalse(_)) | Some(OpCode::JumpIfTrue(_)),
                Some(OpCode::Pop)
            )
        ) {
            let is_and = matches!(code[ip + 1].op, OpCode::JumpIfFalse(_));
            let target = match code[ip + 1].op {
                OpCode::JumpIfFalse(t) | OpCode::JumpIfTrue(t) => t,
                _ => ip + 3,
            };
            let lhs = stack.pop().unwrap_or_else(|| "true".to_string());
            let mut rhs_stack = Vec::new();
            step_expr_ops(
                code,
                ip + 3,
                target.min(end),
                constants,
                &mut rhs_stack,
                _out,
            );
            let rhs = rhs_stack.pop().unwrap_or_else(|| "true".to_string());
            let sym = if is_and { "&&" } else { "||" };
            stack.push(format!("({} {} {})", lhs, sym, rhs));
            ip = target;
            continue;
        }
        ip = step_single_expr(&code[ip].op, ip, constants, stack);
    }
    ip
}

fn step_single_expr(
    op: &OpCode,
    ip: usize,
    constants: &[ConstVal],
    stack: &mut Vec<String>,
) -> usize {
    match op {
        OpCode::LoadConst(idx) => {
            let s = constants
                .get(*idx)
                .map(format_const)
                .unwrap_or_else(|| "0".to_string());
            stack.push(s);
        }
        OpCode::PushVoid => stack.push("void".to_string()),
        OpCode::LoadVar(n) => stack.push(n.clone()),
        OpCode::LoadSelf => stack.push("self".to_string()),
        OpCode::BuildArray(n) => {
            let mut items = Vec::with_capacity(*n);
            for _ in 0..*n {
                items.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            items.reverse();
            stack.push(format!("[{}]", items.join(", ")));
        }
        OpCode::BuildTuple(n) => {
            let mut items = Vec::with_capacity(*n);
            for _ in 0..*n {
                items.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            items.reverse();
            if items.len() == 1 {
                stack.push(format!("({},)", items[0]));
            } else {
                stack.push(format!("({})", items.join(", ")));
            }
        }
        OpCode::BuildMap(n) => {
            let mut pairs = Vec::with_capacity(*n);
            for _ in 0..*n {
                let v = stack.pop().unwrap_or_else(|| "0".to_string());
                let k = stack.pop().unwrap_or_else(|| "\"\"".to_string());
                pairs.push(format!("{}: {}", k, v));
            }
            pairs.reverse();
            stack.push(format!("#{{ {} }}", pairs.join(", ")));
        }
        OpCode::BuildRange { inclusive } => {
            let e = stack.pop().unwrap_or_else(|| "0".to_string());
            let s = stack.pop().unwrap_or_else(|| "0".to_string());
            let sym = if *inclusive { "..=" } else { ".." };
            stack.push(format!("{}{}{}", s, sym, e));
        }
        OpCode::BuildStruct { name, field_names } => {
            let mut vals = Vec::with_capacity(field_names.len());
            for _ in 0..field_names.len() {
                vals.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            vals.reverse();
            let parts: Vec<String> = field_names
                .iter()
                .zip(vals.iter())
                .map(|(fnm, v)| format!("{}: {}", fnm, v))
                .collect();
            stack.push(format!("{} {{ {} }}", name, parts.join(", ")));
        }
        OpCode::FormatInterp { literals, specs } => {
            let mut exprs = Vec::with_capacity(specs.len());
            for _ in 0..specs.len() {
                exprs.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            exprs.reverse();
            let mut out = String::from("\"");
            for (i, lit) in literals.iter().enumerate() {
                out.push_str(lit);
                if i < exprs.len() {
                    if let Some(Some(sp)) = specs.get(i) {
                        out.push_str(&format!("{{{}:{}}}", exprs[i], sp));
                    } else {
                        out.push_str(&format!("{{{}}}", exprs[i]));
                    }
                }
            }
            out.push('"');
            stack.push(out);
        }
        OpCode::MakeLambda {
            fn_name, is_move, ..
        } => {
            let mv = if *is_move { "move " } else { "" };
            stack.push(format!("{}fn /* {} */", mv, fn_name));
        }
        OpCode::BuildRune { name, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            stack.push(format!("forge {}({})", name, args.join(", ")));
        }
        OpCode::BuildRuneNamed { name, arg_names } => {
            let mut args = Vec::with_capacity(arg_names.len());
            for _ in 0..arg_names.len() {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let parts: Vec<String> = arg_names
                .iter()
                .zip(args.iter())
                .map(|(nm, v)| match nm {
                    Some(n) => format!("{}: {}", n, v),
                    None => v.clone(),
                })
                .collect();
            stack.push(format!("forge {}({})", name, parts.join(", ")));
        }
        OpCode::GetField(f) => {
            let obj = stack.pop().unwrap_or_else(|| "self".to_string());
            stack.push(format!("{}->>{}", obj, f));
        }
        OpCode::GetIndex => {
            let idx = stack.pop().unwrap_or_else(|| "0".to_string());
            let obj = stack.pop().unwrap_or_else(|| "arr".to_string());
            stack.push(format!("{}[{}]", obj, idx));
        }
        OpCode::Slice { has_start, has_end } => {
            let end_s = if *has_end {
                stack.pop().unwrap_or_default()
            } else {
                String::new()
            };
            let start_s = if *has_start {
                stack.pop().unwrap_or_default()
            } else {
                String::new()
            };
            let obj = stack.pop().unwrap_or_else(|| "arr".to_string());
            stack.push(format!("{}[{}..{}]", obj, start_s, end_s));
        }
        OpCode::Unary(uop) => {
            let e = stack.pop().unwrap_or_else(|| "0".to_string());
            let sym = match uop {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
                UnaryOp::BitNot => "~",
            };
            stack.push(format!("{}{}", sym, e));
        }
        OpCode::Binary(bop) => {
            let r = stack.pop().unwrap_or_else(|| "0".to_string());
            let l = stack.pop().unwrap_or_else(|| "0".to_string());
            stack.push(format!("({} {} {})", l, bop.symbol(), r));
        }
        OpCode::Cast(ty) => {
            let e = stack.pop().unwrap_or_else(|| "0".to_string());
            stack.push(format!("cast<{}>({})", ty, e));
        }
        OpCode::TryPropagate => {
            let e = stack.pop().unwrap_or_else(|| "res".to_string());
            stack.push(format!("{}?", e));
        }
        OpCode::Call { name, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            stack.push(format!("{}({})", name, args.join(", ")));
        }
        OpCode::CallNamed { name, arg_names } => {
            let mut args = Vec::with_capacity(arg_names.len());
            for _ in 0..arg_names.len() {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let parts: Vec<String> = arg_names
                .iter()
                .zip(args.iter())
                .map(|(nm, v)| match nm {
                    Some(n) => format!("{}: {}", n, v),
                    None => v.clone(),
                })
                .collect();
            stack.push(format!("{}({})", name, parts.join(", ")));
        }
        OpCode::CallMethod { method, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let obj = stack.pop().unwrap_or_else(|| "System".to_string());
            stack.push(format!("{}->>{}({})", obj, method, args.join(", ")));
        }
        OpCode::CallMethodNamed { method, arg_names } => {
            let mut args = Vec::with_capacity(arg_names.len());
            for _ in 0..arg_names.len() {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let obj = stack.pop().unwrap_or_else(|| "System".to_string());
            let parts: Vec<String> = arg_names
                .iter()
                .zip(args.iter())
                .map(|(nm, v)| match nm {
                    Some(n) => format!("{}: {}", n, v),
                    None => v.clone(),
                })
                .collect();
            stack.push(format!("{}->>{}({})", obj, method, parts.join(", ")));
        }
        OpCode::CallPipeline { target, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let val = if args.is_empty() {
                "0".to_string()
            } else {
                args[0].clone()
            };
            if args.len() <= 1 {
                stack.push(format!("({} |> {})", val, target));
            } else {
                stack.push(format!("({} |> {}({}))", val, target, args[1..].join(", ")));
            }
        }
        _ => {}
    }
    ip + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    #[test]
    fn test_no_implicit_main_call_bytecode() {
        let src = r#"
forge::entry["only_fn"];
#[lang(3.4)]
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(50)]
seal[purity: io, depth: 8] main(): void <{
    System->>echo("never");
}> ::end[main];
"#;
        let prog = Parser::new(tokenize(src).unwrap()).parse_program().unwrap();
        let module = compile_to_bytecode(&prog, 1);
        assert_eq!(module.instructions.len(), 1);
        assert!(matches!(module.instructions[0].op, OpCode::Halt));
    }

    #[test]
    fn test_deserialize_fuzz_never_panics() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u8 = || -> u8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed & 0xFF) as u8
        };

        for len in 0..64 {
            let mut garbage = Vec::with_capacity(len + 8);
            if len % 2 == 0 {
                garbage.extend_from_slice(MLGB_MAGIC);
            }
            for _ in 0..len {
                garbage.push(next_u8());
            }
            let _ = deserialize_bytecode(&garbage);
        }

        // Пробуем мутировать реальный байткод и проверять, что нет panic
        let valid_src = r#"
forge::entry["roundtrip"];
#[lang(3.4)]
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(20)]
System->>echo("ok");
"#;
        let prog = Parser::new(tokenize(valid_src).unwrap())
            .parse_program()
            .unwrap();
        let module = compile_to_bytecode(&prog, 1);
        let raw = serialize_bytecode(&module).unwrap();
        assert!(deserialize_bytecode(&raw).is_ok());

        for cut in 0..raw.len() {
            let _ = deserialize_bytecode(&raw[..cut]);
        }
        for pos in 0..raw.len() {
            let mut mutated = raw.clone();
            mutated[pos] ^= 0xFF;
            let _ = deserialize_bytecode(&mutated);
        }
    }
}
