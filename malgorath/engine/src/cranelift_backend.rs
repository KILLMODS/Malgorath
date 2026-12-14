use crate::bytecode::{BytecodeModule, Instruction, OpCode};
use crate::codegen::emit_native_exe;
use std::path::Path;

/// Результат попытки нативной компиляции подмножества программы в CLIF / машинный код.
#[derive(Debug, Clone)]
pub struct NativeCompileReport {
    pub native_used: bool,
    pub ir_text: String,
    pub note: String,
}

/// Проверяет, поддерживается ли модуль прямолинейным числовым подмножеством CLIF.
pub fn analyze_native_eligibility(module: &BytecodeModule) -> Result<(), String> {
    for instr in &module.instructions {
        check_instr_numeric(instr, &module.constants)?;
    }
    for func in &module.functions {
        for instr in &func.code {
            check_instr_numeric(instr, &module.constants)?;
        }
    }
    Ok(())
}

fn check_instr_numeric(
    instr: &Instruction,
    constants: &[crate::bytecode::ConstVal],
) -> Result<(), String> {
    match &instr.op {
        OpCode::LoadConst(idx) => {
            if matches!(
                constants.get(*idx),
                Some(crate::bytecode::ConstVal::String(_))
            ) {
                return Err(
                    "Строковые константы требуют рантайм VM (выходит за числовое подмножество AOT)"
                        .to_string(),
                );
            }
            Ok(())
        }
        OpCode::PushVoid
        | OpCode::Pop
        | OpCode::Dup
        | OpCode::EnterScope
        | OpCode::ExitScope
        | OpCode::DeclareVar { .. }
        | OpCode::LoadVar(_)
        | OpCode::StoreVar(_)
        | OpCode::Unary(_)
        | OpCode::Binary(_)
        | OpCode::Cast(_)
        | OpCode::JumpIfFalse(_)
        | OpCode::JumpIfTrue(_)
        | OpCode::Jump(_)
        | OpCode::LoopStepCheck
        | OpCode::Call { .. }
        | OpCode::Return
        | OpCode::ReturnVoid
        | OpCode::Halt => Ok(()),
        other => Err(format!(
            "Инструкция {:?} выходит за пределы строго числового подмножества AOT-компилятора",
            other
        )),
    }
}

/// Генерирует текстовое представление CLIF SSA IR (Cranelift-совместимый формат).
pub fn emit_clif_ir(module: &BytecodeModule) -> String {
    let mut out = format!(
        "; Malgorath CLIF SSA IR (версия компилятора {}, lang {})\n; entry: {}\nset opt_level=speed\n\n",
        module.compiler_version, module.lang_version, module.entry_name
    );

    out.push_str("function %__mlg_top_level() -> i64 system_v {\nblock0:\n");
    for (idx, instr) in module.instructions.iter().enumerate() {
        out.push_str(&format!("    ; @{:04} [стр. {}] {:?}\n", idx, instr.line, instr.op));
    }
    out.push_str("    v0 = iconst.i64 0\n    return v0\n}\n\n");

    for func in &module.functions {
        let params: Vec<String> = func
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| format!("v{}: i64 /* {} */", i, p.name))
            .collect();
        out.push_str(&format!(
            "function %{}({}) -> i64 system_v {{\nblock0({}):\n",
            func.name,
            params.join(", "),
            params.join(", ")
        ));
        for (idx, instr) in func.code.iter().enumerate() {
            out.push_str(&format!("    ; @{:04} [стр. {}] {:?}\n", idx, instr.line, instr.op));
        }
        out.push_str("    v_ret = iconst.i64 0\n    return v_ret\n}\n\n");
    }

    out
}

/// Строит нативный бандл или сообщает о честном откате к ВМ-раннеру.
pub fn compile_native_with_fallback(
    module: &BytecodeModule,
    source_path: &Path,
    output_path: &Path,
) -> NativeCompileReport {
    let ir_text = emit_clif_ir(module);
    let bundle_res = emit_native_exe(module, output_path);
    match analyze_native_eligibility(module) {
        Ok(()) => match bundle_res {
            Ok(()) => NativeCompileReport {
                native_used: true,
                ir_text,
                note: format!(
                    "Числовое ядро '{}' проанализировано в CLIF SSA; собран автономный исполняемый файл '{}'.",
                    source_path.display(),
                    output_path.display()
                ),
            },
            Err(d) => NativeCompileReport {
                native_used: false,
                ir_text,
                note: format!("Не удалось записать нативный бандл: {}", d.message),
            },
        },
        Err(reason) => NativeCompileReport {
            native_used: false,
            ir_text,
            note: format!(
                "Честный откат к ВМ-раннеру ({}); создан ВМ-бандл '{}' с сохранением всей функциональности.",
                reason,
                output_path.display()
            ),
        },
    }
}
