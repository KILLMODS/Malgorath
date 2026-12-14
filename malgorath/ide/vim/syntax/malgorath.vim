if exists("b:current_syntax")
  finish
endif

syn keyword mlgPrologue forge vault inherits rune seal arena_forge
syn keyword mlgControl if else for while match branch otherwise loopforge break_forge continue_forge forge_try raise_fault seal_return invariant prove
syn keyword mlgModifier open locked guarded in ref own imm mut
syn keyword mlgType int i8 i16 i32 i64 u8 u16 u32 u64 float double bool string vector2 vector3 matrix complex ptr byte char void array bytes map option result FileHandle seal_ref
syn keyword mlgConst true false self Some None Ok Err
syn keyword mlgModule Program System Algebra Geometry Calculus Complex SystemCore File Path Win Win32 Win64 Bytes Map
syn keyword mlgError SystemError IoError MathError ClearanceError VisibilityError BudgetExceededError MutabilityError MemoryTierError PurityViolationError StackDepthFault InvariantViolationError CastRequiredError ArenaError ArchitectureError ConflictingArchitectureError OverflowError RuntimeError AnyError Fault

syn match mlgLineComment "//.*$"
syn region mlgBlockComment start="note{" end="}note"
syn region mlgString start=+"+ skip=+\\\\\|\\"+ end=+"+
syn match mlgChar "'\%(\\.|[^'\\]\)'"
syn match mlgAttr "#\[[^\]]\+\]"
syn match mlgAnn "\~\%(cost\|mem\)([^)]\+)"
syn match mlgTerminator "::\%(bind\|end\|purge\|fault\|finally_forge\|seal_err\)"
syn match mlgNumber "\<\(0[xX][0-9a-fA-F_]\+\|0[bB][01_]\+\|\d\+\%(_\d\+\)*\%(\.\d\+\)\?\)\>"
syn match mlgOperator "\(->>\||>\|:=\|=>\|<{\|}>\)"

hi def link mlgPrologue PreProc
hi def link mlgControl Conditional
hi def link mlgModifier StorageClass
hi def link mlgType Type
hi def link mlgConst Constant
hi def link mlgModule Identifier
hi def link mlgError Exception
hi def link mlgLineComment Comment
hi def link mlgBlockComment Comment
hi def link mlgString String
hi def link mlgChar Character
hi def link mlgAttr PreProc
hi def link mlgAnn Special
hi def link mlgTerminator Statement
hi def link mlgNumber Number
hi def link mlgOperator Operator

let b:current_syntax = "malgorath"
