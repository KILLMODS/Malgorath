use crate::ast::*;
use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MLGB_MAGIC: &[u8; 8] = b"MLGBYTE3";
pub const MLGB_FORMAT_VERSION: u32 = 3;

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledField {
    pub visibility: Visibility,
    pub mutability: Mutability,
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
pub struct CompiledFunction {
    pub name: String,
    pub owner_rune: Option<String>,
    pub visibility: Visibility,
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

/// Набор инструкций стековой виртуальной машины Malgorath v3.0.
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
    DeclareVar {
        name: String,
        ty: String,
        visibility: Visibility,
        mutability: String,
        cost: u64,
        mem_tier: String,
    },
    LoadVar(String),
    StoreVar(String),
    LoadSelf,
    BuildArray(usize),
    BuildMap(usize),
    BuildRune {
        name: String,
        argc: usize,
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
    CallMethod {
        method: String,
        argc: usize,
    },
    CallPipeline {
        target: String,
        argc: usize,
    },
    CheckSome,
    CheckNone,
    CheckOk,
    CheckErr,
    UnwrapInner,
    Return,
    ReturnVoid,
    Halt,
}

/// Скомпилированный модуль байткода `MLGBYTE3` (не содержит AST).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BytecodeModule {
    pub format_version: u32,
    pub lang_version: String,
    pub entry_name: String,
    pub bindings: Vec<CompiledBinding>,
    pub clearance: ClearanceLevel,
    pub budget: u64,
    pub total_cost: u64,
    pub constants: Vec<ConstVal>,
    pub runes: Vec<CompiledRune>,
    pub functions: Vec<CompiledFunction>,
    pub instructions: Vec<Instruction>,
}

struct LoopTarget {
    break_jumps: Vec<usize>,
    continue_jumps: Vec<usize>,
    scope_depth_at_entry: usize,
}

struct Compiler {
    constants: Vec<ConstVal>,
    temp_counter: usize,
}

impl Compiler {
    fn new() -> Self {
        Self {
            constants: Vec::new(),
            temp_counter: 0,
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

    fn compile_seal(&mut self, s: &SealDef, owner: Option<&str>) -> CompiledFunction {
        let mut code = Vec::new();
        let mut loop_stack = Vec::new();
        let mut scope_depth = 0usize;
        self.compile_stmts(&s.body, &mut code, &mut loop_stack, &mut scope_depth);
        Self::emit(&mut code, OpCode::ReturnVoid, s.span.line);

        CompiledFunction {
            name: s.name.clone(),
            owner_rune: owner.map(|x| x.to_string()),
            visibility: s.visibility,
            clearance: s.clearance,
            is_danger: s.is_danger,
            danger_clearance: s.danger_clearance,
            purity: s.purity,
            max_depth: s.max_depth,
            params: s
                .params
                .iter()
                .map(|p| CompiledParam {
                    mode: p.mode,
                    name: p.name.clone(),
                    ty: p.ty.display_name(),
                })
                .collect(),
            return_type: s.return_type.display_name(),
            code,
        }
    }

    fn compile_rune(&mut self, r: &RuneDef) -> CompiledRune {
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

        let mut methods = Vec::new();
        for m in &r.methods {
            methods.push(self.compile_seal(m, Some(&r.name)));
        }

        CompiledRune {
            name: r.name.clone(),
            constructor_params: r
                .constructor_params
                .iter()
                .map(|p| CompiledParam {
                    mode: p.mode,
                    name: p.name.clone(),
                    ty: p.ty.display_name(),
                })
                .collect(),
            parent: r.parent.clone(),
            parent_arg_codes,
            fields,
            invariants,
            methods,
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
                    let next_arm_jf = match &arm.pattern {
                        MatchPattern::Wildcard => None,
                        MatchPattern::IdentBind(var) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::EnterScope, arm.span.line);
                            *scope_depth += 1;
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
                                arm.span.line,
                            );
                            self.compile_stmts(&arm.body, out, loops, scope_depth);
                            *scope_depth -= 1;
                            Self::emit(out, OpCode::ExitScope, arm.span.line);
                            let je = out.len();
                            Self::emit(out, OpCode::Jump(0), arm.span.line);
                            end_jumps.push(je);
                            continue;
                        }
                        MatchPattern::Literal(lit_expr) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            self.compile_expr(lit_expr, out);
                            Self::emit(out, OpCode::Binary(BinOp::Eq), arm.span.line);
                            let jf = out.len();
                            Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                            Some(jf)
                        }
                        MatchPattern::NonePat => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::CheckNone, arm.span.line);
                            let jf = out.len();
                            Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                            Some(jf)
                        }
                        MatchPattern::SomeBind(_) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::CheckSome, arm.span.line);
                            let jf = out.len();
                            Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                            Some(jf)
                        }
                        MatchPattern::OkBind(_) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::CheckOk, arm.span.line);
                            let jf = out.len();
                            Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                            Some(jf)
                        }
                        MatchPattern::ErrBind(_) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::CheckErr, arm.span.line);
                            let jf = out.len();
                            Self::emit(out, OpCode::JumpIfFalse(0), arm.span.line);
                            Some(jf)
                        }
                    };

                    Self::emit(out, OpCode::EnterScope, arm.span.line);
                    *scope_depth += 1;
                    match &arm.pattern {
                        MatchPattern::SomeBind(v)
                        | MatchPattern::OkBind(v)
                        | MatchPattern::ErrBind(v) => {
                            Self::emit(out, OpCode::LoadVar(scr_var.clone()), arm.span.line);
                            Self::emit(out, OpCode::UnwrapInner, arm.span.line);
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
                                arm.span.line,
                            );
                        }
                        _ => {}
                    }
                    self.compile_stmts(&arm.body, out, loops, scope_depth);
                    *scope_depth -= 1;
                    Self::emit(out, OpCode::ExitScope, arm.span.line);

                    let je = out.len();
                    Self::emit(out, OpCode::Jump(0), arm.span.line);
                    end_jumps.push(je);

                    if let Some(jf) = next_arm_jf {
                        out[jf].op = OpCode::JumpIfFalse(out.len());
                    }
                }

                let after_match = out.len();
                for je in end_jumps {
                    out[je].op = OpCode::Jump(after_match);
                }
                *scope_depth -= 1;
                Self::emit(out, OpCode::ExitScope, span.line);
            }
            Stmt::Loopforge { kind, body, span } => {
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
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let step_ip = out.len();
                        let lt = loops.pop().unwrap_or(LoopTarget {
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
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let lt = loops.pop().unwrap_or(LoopTarget {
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
                    LoopKind::Each { var_name, iterable } => {
                        let src_var = self.fresh_temp("each_src");
                        let idx_var = self.fresh_temp("each_idx");
                        let c0 = self.add_const(ConstVal::Int(0));
                        let c1 = self.add_const(ConstVal::Int(1));

                        self.compile_expr(iterable, out);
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

                        loops.push(LoopTarget {
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        *scope_depth -= 1;
                        Self::emit(out, OpCode::ExitScope, span.line);

                        let step_ip = out.len();
                        let lt = loops.pop().unwrap_or(LoopTarget {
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
                            break_jumps: Vec::new(),
                            continue_jumps: Vec::new(),
                            scope_depth_at_entry: entry_depth,
                        });
                        self.compile_stmts(body, out, loops, scope_depth);
                        let lt = loops.pop().unwrap_or(LoopTarget {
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
                ..
            } => {
                let try_span = try_body
                    .first()
                    .map(|s| match s {
                        Stmt::VarDecl { span, .. }
                        | Stmt::Assign { span, .. }
                        | Stmt::ExprStmt { span, .. }
                        | Stmt::Branch { span, .. }
                        | Stmt::Match { span, .. }
                        | Stmt::Loopforge { span, .. }
                        | Stmt::ArenaForge { span, .. }
                        | Stmt::ForgeTry { span, .. }
                        | Stmt::SealReturn { span, .. }
                        | Stmt::BreakForge { span }
                        | Stmt::ContinueForge { span }
                        | Stmt::RaiseFault { span, .. }
                        | Stmt::Prove { span, .. } => *span,
                    })
                    .unwrap_or_else(Span::unknown);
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
            Stmt::SealReturn { expr, span } => {
                if let Some(e) = expr {
                    self.compile_expr(e, out);
                    Self::emit(out, OpCode::Return, span.line);
                } else {
                    Self::emit(out, OpCode::ReturnVoid, span.line);
                }
            }
            Stmt::BreakForge { span } => {
                let target_depth = loops
                    .last()
                    .map(|l| l.scope_depth_at_entry)
                    .unwrap_or(*scope_depth);
                for _ in target_depth..*scope_depth {
                    Self::emit(out, OpCode::ExitScope, span.line);
                }
                let j = out.len();
                Self::emit(out, OpCode::Jump(0), span.line);
                if let Some(top) = loops.last_mut() {
                    top.break_jumps.push(j);
                }
            }
            Stmt::ContinueForge { span } => {
                let target_depth = loops
                    .last()
                    .map(|l| l.scope_depth_at_entry)
                    .unwrap_or(*scope_depth);
                for _ in target_depth..*scope_depth {
                    Self::emit(out, OpCode::ExitScope, span.line);
                }
                let j = out.len();
                Self::emit(out, OpCode::Jump(0), span.line);
                if let Some(top) = loops.last_mut() {
                    top.continue_jumps.push(j);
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
            Expr::MapLit(entries, sp) => {
                for (k, v) in entries {
                    self.compile_expr(k, out);
                    self.compile_expr(v, out);
                }
                Self::emit(out, OpCode::BuildMap(entries.len()), sp.line);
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
                for a in args {
                    self.compile_expr(a, out);
                }
                Self::emit(
                    out,
                    OpCode::Call {
                        name: callee.clone(),
                        argc: args.len(),
                    },
                    span.line,
                );
            }
            Expr::MethodCall {
                object,
                method,
                args,
                span,
            } => {
                self.compile_expr(object, out);
                for a in args {
                    self.compile_expr(a, out);
                }
                Self::emit(
                    out,
                    OpCode::CallMethod {
                        method: method.clone(),
                        argc: args.len(),
                    },
                    span.line,
                );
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
                for a in args {
                    self.compile_expr(a, out);
                }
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
    let mut runes = Vec::new();
    let mut functions = Vec::new();
    let mut top_stmts = Vec::new();

    for item in &program.items {
        match item {
            TopLevelItem::Rune(r) => runes.push(compiler.compile_rune(r)),
            TopLevelItem::Seal(s) => functions.push(compiler.compile_seal(s, None)),
            TopLevelItem::Stmt(st) => top_stmts.push(st.clone()),
        }
    }

    let mut instructions = Vec::new();
    let mut loop_stack = Vec::new();
    let mut scope_depth = 0usize;
    compiler.compile_stmts(
        &top_stmts,
        &mut instructions,
        &mut loop_stack,
        &mut scope_depth,
    );
    Compiler::emit(&mut instructions, OpCode::Halt, program.entry_span.line);

    BytecodeModule {
        format_version: MLGB_FORMAT_VERSION,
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
        clearance: program.file_clearance,
        budget: program.budget,
        total_cost,
        constants: compiler.constants,
        runes,
        functions,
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
    bytes.extend_from_slice(&MLGB_FORMAT_VERSION.to_le_bytes());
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
    if version != MLGB_FORMAT_VERSION {
        return Err(Diagnostic::error(
            ErrorKind::BytecodeError,
            format!(
                "Неподдерживаемая версия байткода: {} (ожидалась {})",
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
        "note{{\n  Декомпилировано из байткода Malgorath (MLGBYTE3 v{})\n  Программа: \"{}\"\n  Стоимость: ~cost({}) / #[budget({})]\n  Инструкций: {}\n}}note\n\n",
        module.format_version,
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

    for r in &module.runes {
        decompile_rune(r, &module.constants, &mut out);
        out.push('\n');
    }

    for f in &module.functions {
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
        .map(|p| format!("{} {}: {}", p.mode.as_str(), p.name, p.ty))
        .collect();
    out.push_str(&format!(
        "{}{}seal{} {}({}): {} <{{\n",
        ind,
        vis_prefix,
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

    // Карта активных точек выхода циклов для распознавания break_forge / continue_forge
    let _loop_hints: HashMap<usize, &str> = HashMap::new();

    while ip < end {
        match &code[ip].op {
            OpCode::Halt => break,
            OpCode::EnterScope | OpCode::ExitScope => {
                ip += 1;
            }
            OpCode::EnterArena(name) => {
                // Ищем парный PurgeArena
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
            OpCode::PushTry {
                faults,
                finally_ip,
                after_ip,
            } => {
                let first_fault_ip = faults.first().map(|f| f.handler_ip).unwrap_or(*after_ip);
                // try_body заканчивается перед PopTry + Jump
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
                    // Находим условие (первый JumpIfFalse(back_ip + 1))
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
                // Короткое замыкание для && / ||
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
        OpCode::BuildRune { name, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            stack.push(format!("forge {}({})", name, args.join(", ")));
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
        OpCode::CallMethod { method, argc } => {
            let mut args = Vec::with_capacity(*argc);
            for _ in 0..*argc {
                args.push(stack.pop().unwrap_or_else(|| "0".to_string()));
            }
            args.reverse();
            let obj = stack.pop().unwrap_or_else(|| "System".to_string());
            stack.push(format!("{}->>{}({})", obj, method, args.join(", ")));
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
#[lang(3.0)]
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
#[lang(3.0)]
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
