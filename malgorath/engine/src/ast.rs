use crate::error::{ClearanceLevel, Span};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    Open,
    Locked,
    Guarded,
}

impl Visibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            Visibility::Open => "open",
            Visibility::Locked => "locked",
            Visibility::Guarded => "guarded",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mutability {
    Imm,
    Mut,
}

impl Mutability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mutability::Imm => "imm",
            Mutability::Mut => "mut",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryTier {
    Stack,
    Heap,
    Arena,
}

impl MemoryTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryTier::Stack => "stack",
            MemoryTier::Heap => "heap",
            MemoryTier::Arena => "arena",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "stack" => Some(MemoryTier::Stack),
            "heap" => Some(MemoryTier::Heap),
            "arena" => Some(MemoryTier::Arena),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PurityLevel {
    Pure = 0,
    Io = 1,
    Sys = 2,
}

impl PurityLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            PurityLevel::Pure => "pure",
            PurityLevel::Io => "io",
            PurityLevel::Sys => "sys",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pure" => Some(PurityLevel::Pure),
            "io" => Some(PurityLevel::Io),
            "sys" => Some(PurityLevel::Sys),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamMode {
    In,
    Ref,
    Own,
}

impl ParamMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ParamMode::In => "in",
            ParamMode::Ref => "ref",
            ParamMode::Own => "own",
        }
    }
}

/// Система типов языка Malgorath v3.4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MlgType {
    Int,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Float,
    Double,
    Bool,
    Char,
    String,
    Vector2,
    Vector3,
    Matrix,
    Complex,
    Ptr,
    Byte,
    Void,
    FileHandle,
    Bytes,
    Array(Box<MlgType>),
    Tuple(Vec<MlgType>),
    Map(Box<MlgType>, Box<MlgType>),
    Set(Box<MlgType>),
    Stack(Box<MlgType>),
    Queue(Box<MlgType>),
    Deque(Box<MlgType>),
    Heap(Box<MlgType>),
    SortedMap(Box<MlgType>, Box<MlgType>),
    LinkedList(Box<MlgType>),
    Bitset,
    Option(Box<MlgType>),
    Result(Box<MlgType>, Box<MlgType>),
    Rune(String),
    Struct(String),
    Enum(String),
    TraitObj(String),
    Generic(String),
    BigInt,
    Ratio,
    Decimal,
    Closure,
    FnType {
        params: Vec<MlgType>,
        ret: Box<MlgType>,
        purity: Option<PurityLevel>,
        clearance: Option<ClearanceLevel>,
    },
    FuncRef,
    Any,
}

impl MlgType {
    pub fn display_name(&self) -> String {
        match self {
            MlgType::Int => "int".to_string(),
            MlgType::I8 => "i8".to_string(),
            MlgType::I16 => "i16".to_string(),
            MlgType::I32 => "i32".to_string(),
            MlgType::I64 => "i64".to_string(),
            MlgType::U8 => "u8".to_string(),
            MlgType::U16 => "u16".to_string(),
            MlgType::U32 => "u32".to_string(),
            MlgType::U64 => "u64".to_string(),
            MlgType::Float => "float".to_string(),
            MlgType::Double => "double".to_string(),
            MlgType::Bool => "bool".to_string(),
            MlgType::Char => "char".to_string(),
            MlgType::String => "string".to_string(),
            MlgType::Vector2 => "vector2".to_string(),
            MlgType::Vector3 => "vector3".to_string(),
            MlgType::Matrix => "matrix".to_string(),
            MlgType::Complex => "complex".to_string(),
            MlgType::Ptr => "ptr".to_string(),
            MlgType::Byte => "byte".to_string(),
            MlgType::Void => "void".to_string(),
            MlgType::FileHandle => "FileHandle".to_string(),
            MlgType::Bytes => "bytes".to_string(),
            MlgType::Array(inner) => format!("array<{}>", inner.display_name()),
            MlgType::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|t| t.display_name()).collect();
                format!("({})", parts.join(", "))
            }
            MlgType::Map(k, v) => format!("map<{}, {}>", k.display_name(), v.display_name()),
            MlgType::Set(inner) => format!("set<{}>", inner.display_name()),
            MlgType::Stack(inner) => format!("stack<{}>", inner.display_name()),
            MlgType::Queue(inner) => format!("queue<{}>", inner.display_name()),
            MlgType::Deque(inner) => format!("deque<{}>", inner.display_name()),
            MlgType::Heap(inner) => format!("heap<{}>", inner.display_name()),
            MlgType::SortedMap(k, v) => {
                format!("sorted_map<{}, {}>", k.display_name(), v.display_name())
            }
            MlgType::LinkedList(inner) => format!("linked_list<{}>", inner.display_name()),
            MlgType::Bitset => "bitset".to_string(),
            MlgType::Option(inner) => format!("option<{}>", inner.display_name()),
            MlgType::Result(ok, err) => {
                format!("result<{}, {}>", ok.display_name(), err.display_name())
            }
            MlgType::Rune(name) | MlgType::Struct(name) | MlgType::Enum(name) => name.clone(),
            MlgType::TraitObj(name) => format!("dyn {}", name),
            MlgType::Generic(g) => g.clone(),
            MlgType::BigInt => "bigint".to_string(),
            MlgType::Ratio => "ratio".to_string(),
            MlgType::Decimal => "decimal".to_string(),
            MlgType::Closure => "fn".to_string(),
            MlgType::FnType {
                params,
                ret,
                purity,
                clearance,
            } => {
                let p: Vec<String> = params.iter().map(|t| t.display_name()).collect();
                let mut mods = Vec::new();
                if let Some(pu) = purity {
                    mods.push(format!("purity: {}", pu.as_str()));
                }
                if let Some(cl) = clearance {
                    mods.push(format!("clearance: {}", cl.as_str()));
                }
                if mods.is_empty() {
                    format!("fn({}) -> {}", p.join(", "), ret.display_name())
                } else {
                    format!(
                        "fn[{}]({}) -> {}",
                        mods.join(", "),
                        p.join(", "),
                        ret.display_name()
                    )
                }
            }
            MlgType::FuncRef => "seal_ref".to_string(),
            MlgType::Any => "any".to_string(),
        }
    }

    pub fn is_integer(&self) -> bool {
        matches!(
            self,
            MlgType::Int
                | MlgType::I8
                | MlgType::I16
                | MlgType::I32
                | MlgType::I64
                | MlgType::U8
                | MlgType::U16
                | MlgType::U32
                | MlgType::U64
                | MlgType::Byte
        )
    }

    pub fn is_numeric(&self) -> bool {
        self.is_integer()
            || matches!(
                self,
                MlgType::Float | MlgType::Double | MlgType::BigInt | MlgType::Ratio | MlgType::Decimal
            )
    }

    pub fn is_comparable(&self) -> bool {
        match self {
            MlgType::Bool
            | MlgType::Char
            | MlgType::String
            | MlgType::Enum(_)
            | MlgType::Any => true,
            MlgType::Tuple(elems) => elems.iter().all(|e| e.is_comparable()),
            _ => self.is_numeric(),
        }
    }

    pub fn requires_heap_or_arena(&self) -> bool {
        matches!(
            self,
            MlgType::Matrix
                | MlgType::String
                | MlgType::Bytes
                | MlgType::Array(_)
                | MlgType::Map(_, _)
                | MlgType::Set(_)
                | MlgType::Stack(_)
                | MlgType::Queue(_)
                | MlgType::Deque(_)
                | MlgType::Heap(_)
                | MlgType::SortedMap(_, _)
                | MlgType::LinkedList(_)
                | MlgType::Bitset
                | MlgType::Rune(_)
                | MlgType::TraitObj(_)
                | MlgType::BigInt
                | MlgType::Ratio
                | MlgType::Decimal
        )
    }

    pub fn allows_any_tier(&self) -> bool {
        matches!(
            self,
            MlgType::Option(_)
                | MlgType::Result(_, _)
                | MlgType::Tuple(_)
                | MlgType::Any
                | MlgType::Struct(_)
                | MlgType::Enum(_)
                | MlgType::Generic(_)
                | MlgType::Closure
                | MlgType::FnType { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultBinding {
    pub module: String,
    pub version: String,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenericParam {
    pub name: String,
    pub bound: Option<String>,
    pub bounds: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhereBound {
    pub type_param: String,
    pub bounds: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncludeDirective {
    pub visibility: Visibility,
    pub is_pkg: bool,
    pub path: String,
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UseDirective {
    pub visibility: Visibility,
    pub path: Vec<String>,
    pub alias: Option<String>,
    pub glob: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeAliasDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub type_params: Vec<GenericParam>,
    pub target: MlgType,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamespaceDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub items: Vec<TopLevelItem>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraitConstDecl {
    pub name: String,
    pub ty: MlgType,
    pub default_expr: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraitMethodSig {
    pub name: String,
    pub doc: Option<String>,
    pub type_params: Vec<GenericParam>,
    pub purity: PurityLevel,
    pub max_depth: usize,
    pub params: Vec<Param>,
    pub return_type: MlgType,
    pub default_body: Option<Vec<Stmt>>,
    pub is_static: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraitDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub type_params: Vec<GenericParam>,
    pub super_traits: Vec<String>,
    pub where_bounds: Vec<WhereBound>,
    pub consts: Vec<TraitConstDecl>,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImplDef {
    pub trait_name: Option<String>,
    pub target_type: String,
    pub type_params: Vec<GenericParam>,
    pub where_bounds: Vec<WhereBound>,
    pub doc: Option<String>,
    pub consts: Vec<ConstDef>,
    pub methods: Vec<SealDef>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnumVariantDef {
    pub name: String,
    pub fields: Vec<(String, MlgType)>,
    pub discriminant: Option<i64>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnumDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub variants: Vec<EnumVariantDef>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructFieldDef {
    pub visibility: Visibility,
    pub mutability: Mutability,
    pub name: String,
    pub ty: MlgType,
    pub default_expr: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub c_layout: bool,
    pub fields: Vec<StructFieldDef>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConstDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub ty: MlgType,
    pub expr: Expr,
    pub is_static: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Program {
    pub lang_version: String,
    pub is_concise_prologue: bool,
    pub entry_name: String,
    pub entry_span: Span,
    pub bindings: Vec<VaultBinding>,
    pub file_clearance: ClearanceLevel,
    pub file_clearance_span: Span,
    pub budget: u64,
    pub budget_span: Span,
    pub manual_memory: bool,
    pub includes: Vec<IncludeDirective>,
    pub uses: Vec<UseDirective>,
    pub items: Vec<TopLevelItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TopLevelItem {
    Include(IncludeDirective),
    Use(UseDirective),
    TypeAlias(TypeAliasDef),
    Namespace(NamespaceDef),
    Trait(TraitDef),
    Impl(ImplDef),
    Enum(EnumDef),
    Struct(StructDef),
    Const(ConstDef),
    Rune(RuneDef),
    Seal(SealDef),
    Stmt(Stmt),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Param {
    pub mode: ParamMode,
    pub name: String,
    pub ty: MlgType,
    pub default_expr: Option<Expr>,
    pub is_variadic: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuneField {
    pub visibility: Visibility,
    pub mutability: Mutability,
    pub is_static: bool,
    pub is_const: bool,
    pub name: String,
    pub ty: MlgType,
    pub default_expr: Option<Expr>,
    pub cost: Option<u64>,
    pub mem_tier: Option<MemoryTier>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuneInvariant {
    pub condition: Expr,
    pub message: String,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuneDef {
    pub name: String,
    pub type_params: Vec<GenericParam>,
    pub where_bounds: Vec<WhereBound>,
    pub doc: Option<String>,
    pub constructor_params: Vec<Param>,
    pub parent: Option<String>,
    pub parent_args: Vec<Expr>,
    pub fields: Vec<RuneField>,
    pub invariants: Vec<RuneInvariant>,
    pub methods: Vec<SealDef>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealDef {
    pub name: String,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub is_test: bool,
    pub is_static: bool,
    pub type_params: Vec<GenericParam>,
    pub where_bounds: Vec<WhereBound>,
    pub clearance: Option<ClearanceLevel>,
    pub is_danger: bool,
    pub danger_clearance: Option<ClearanceLevel>,
    pub purity: PurityLevel,
    pub max_depth: usize,
    pub params: Vec<Param>,
    pub return_type: MlgType,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaultClause {
    pub var_name: String,
    pub error_type: String,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum LoopKind {
    Counted {
        var_name: String,
        var_type: MlgType,
        init_expr: Expr,
        init_cost: u64,
        condition: Expr,
        step_target: String,
        step_expr: Expr,
    },
    Conditioned {
        condition: Expr,
    },
    Each {
        var_name: String,
        extra_vars: Vec<String>,
        iterable: Expr,
    },
    Infinite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MatchPattern {
    Wildcard,
    Literal(Expr),
    Range {
        start: Expr,
        end: Expr,
        inclusive: bool,
    },
    Or(Vec<MatchPattern>),
    Tuple(Vec<MatchPattern>),
    StructPat {
        name: String,
        fields: Vec<(String, MatchPattern)>,
        span: Span,
    },
    SomeBind(String),
    NonePat,
    OkBind(String),
    ErrBind(String),
    EnumVariant {
        enum_name: Option<String>,
        variant: String,
        bindings: Vec<String>,
    },
    IdentBind(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Stmt {
    VarDecl {
        visibility: Visibility,
        mutability: Mutability,
        name: String,
        ty: MlgType,
        expr: Expr,
        cost: Option<u64>,
        mem_tier: Option<MemoryTier>,
        span: Span,
    },
    DestructureDecl {
        visibility: Visibility,
        mutability: Mutability,
        names: Vec<String>,
        ty: Option<MlgType>,
        expr: Expr,
        span: Span,
    },
    ConstDecl(ConstDef),
    EnumDecl(EnumDef),
    StructDecl(StructDef),
    TypeAliasDecl(TypeAliasDef),
    Assign {
        target: AssignTarget,
        expr: Expr,
        span: Span,
    },
    ExprStmt {
        expr: Expr,
        span: Span,
    },
    Branch {
        condition: Expr,
        then_body: Vec<Stmt>,
        otherwise_body: Option<Vec<Stmt>>,
        span: Span,
    },
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Loopforge {
        label: Option<String>,
        kind: LoopKind,
        body: Vec<Stmt>,
        span: Span,
    },
    ArenaForge {
        name: String,
        body: Vec<Stmt>,
        span: Span,
    },
    ForgeTry {
        try_body: Vec<Stmt>,
        faults: Vec<FaultClause>,
        finally_body: Option<Vec<Stmt>>,
        has_seal_err: bool,
        span: Span,
    },
    Defer {
        body: Vec<Stmt>,
        span: Span,
    },
    Unsafe {
        body: Vec<Stmt>,
        span: Span,
    },
    SealReturn {
        expr: Option<Expr>,
        span: Span,
    },
    BreakForge {
        label: Option<String>,
        span: Span,
    },
    ContinueForge {
        label: Option<String>,
        span: Span,
    },
    RaiseFault {
        error_type: String,
        message: Expr,
        span: Span,
    },
    Prove {
        condition: Expr,
        message: String,
        span: Span,
    },
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::VarDecl { span, .. }
            | Stmt::DestructureDecl { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::ExprStmt { span, .. }
            | Stmt::Branch { span, .. }
            | Stmt::Match { span, .. }
            | Stmt::Loopforge { span, .. }
            | Stmt::ArenaForge { span, .. }
            | Stmt::ForgeTry { span, .. }
            | Stmt::Defer { span, .. }
            | Stmt::Unsafe { span, .. }
            | Stmt::SealReturn { span, .. }
            | Stmt::BreakForge { span, .. }
            | Stmt::ContinueForge { span, .. }
            | Stmt::RaiseFault { span, .. }
            | Stmt::Prove { span, .. } => *span,
            Stmt::ConstDecl(c) => c.span,
            Stmt::EnumDecl(e) => e.span,
            Stmt::StructDecl(s) => s.span,
            Stmt::TypeAliasDecl(t) => t.span,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AssignTarget {
    Var(String),
    Member { object: Expr, field: String },
    Index { object: Expr, index: Expr },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn symbol(&self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum InterpPart {
    Literal(String),
    Expr {
        expr: Box<Expr>,
        format_spec: Option<String>,
        span: Span,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Expr {
    Int(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Char(char, Span),
    String(String, Span),
    InterpString {
        parts: Vec<InterpPart>,
        span: Span,
    },
    Ident(String, Span),
    SelfRef(Span),
    ArrayLit(Vec<Expr>, Span),
    TupleLit(Vec<Expr>, Span),
    MapLit(Vec<(Expr, Expr)>, Span),
    StructLit {
        type_name: String,
        fields: Vec<(String, Expr)>,
        span: Span,
    },
    NamedArg {
        name: String,
        value: Box<Expr>,
        span: Span,
    },
    RangeExpr {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
        span: Span,
    },
    Lambda {
        is_move: bool,
        params: Vec<Param>,
        return_type: Option<MlgType>,
        body: Vec<Stmt>,
        expr_body: Option<Box<Expr>>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: Span,
    },
    Binary {
        left: Box<Expr>,
        op: BinOp,
        right: Box<Expr>,
        span: Span,
    },
    Cast {
        target_type: MlgType,
        expr: Box<Expr>,
        span: Span,
    },
    Pipeline {
        value: Box<Expr>,
        target_fn: String,
        extra_args: Vec<Expr>,
        span: Span,
    },
    Call {
        callee: String,
        args: Vec<Expr>,
        span: Span,
    },
    MethodCall {
        object: Box<Expr>,
        method: String,
        args: Vec<Expr>,
        span: Span,
    },
    MemberAccess {
        object: Box<Expr>,
        field: String,
        span: Span,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Slice {
        object: Box<Expr>,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
        span: Span,
    },
    TryProp {
        expr: Box<Expr>,
        span: Span,
    },
    Construct {
        type_name: String,
        args: Vec<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Float(_, s)
            | Expr::Bool(_, s)
            | Expr::Char(_, s)
            | Expr::String(_, s)
            | Expr::Ident(_, s)
            | Expr::SelfRef(s)
            | Expr::ArrayLit(_, s)
            | Expr::TupleLit(_, s)
            | Expr::MapLit(_, s) => *s,
            Expr::InterpString { span, .. }
            | Expr::StructLit { span, .. }
            | Expr::NamedArg { span, .. }
            | Expr::RangeExpr { span, .. }
            | Expr::Lambda { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Binary { span, .. }
            | Expr::Cast { span, .. }
            | Expr::Pipeline { span, .. }
            | Expr::Call { span, .. }
            | Expr::MethodCall { span, .. }
            | Expr::MemberAccess { span, .. }
            | Expr::Index { span, .. }
            | Expr::Slice { span, .. }
            | Expr::TryProp { span, .. }
            | Expr::Construct { span, .. } => *span,
        }
    }
}
