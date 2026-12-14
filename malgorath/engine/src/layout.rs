use crate::ast::*;
use crate::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use serde::{Deserialize, Serialize};

/// Выравнивание `align` (степень двойки).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutField {
    pub name: String,
    pub ty: String,
    pub offset: usize,
    pub size: usize,
    pub align: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructLayout {
    pub name: String,
    pub c_layout: bool,
    pub total_size: usize,
    pub max_align: usize,
    pub fields: Vec<LayoutField>,
}

/// Вычисляет размер и выравнивание примитивных/составных типов для FFI и `#[repr(C)]`.
pub fn type_size_align(ty: &MlgType) -> (usize, usize) {
    match ty {
        MlgType::Bool | MlgType::I8 | MlgType::U8 | MlgType::Byte => (1, 1),
        MlgType::I16 | MlgType::U16 => (2, 2),
        MlgType::I32 | MlgType::U32 | MlgType::Float | MlgType::Char => (4, 4),
        MlgType::Int
        | MlgType::I64
        | MlgType::U64
        | MlgType::Double
        | MlgType::Ptr
        | MlgType::FileHandle
        | MlgType::FuncRef
        | MlgType::Closure => (8, 8),
        MlgType::Vector2 | MlgType::Complex => (16, 8),
        MlgType::Vector3 => (24, 8),
        _ => (8, 8),
    }
}

/// Рассчитывает смещения полей структуры `struct` (поддерживает `#[repr(C)]`).
pub fn compute_struct_layout(s: &StructDef) -> StructLayout {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    let mut fields = Vec::with_capacity(s.fields.len());

    for f in &s.fields {
        let (sz, al) = type_size_align(&f.ty);
        max_align = max_align.max(al);
        if al > 1 {
            let rem = offset % al;
            if rem != 0 {
                offset += al - rem;
            }
        }
        fields.push(LayoutField {
            name: f.name.clone(),
            ty: f.ty.display_name(),
            offset,
            size: sz,
            align: al,
        });
        offset += sz;
    }

    if max_align > 1 && offset % max_align != 0 {
        offset += max_align - (offset % max_align);
    }

    StructLayout {
        name: s.name.clone(),
        c_layout: s.c_layout,
        total_size: offset,
        max_align,
        fields,
    }
}

/// Проверяет, что уровень допуска достаточен для опасных низкоуровневых операций `Mem` / `Ffi`.
pub fn check_unsafe_clearance(
    op_name: &str,
    clearance: ClearanceLevel,
    span: Span,
) -> MlgResult<()> {
    if clearance < ClearanceLevel::Kernel {
        return Err(Diagnostic::error_with_details(
            "E028",
            ErrorKind::AccessDenied,
            format!(
                "Операция '{}' требует допуск не ниже '#[clearance(kernel)]'",
                op_name
            ),
            "Укажите #[clearance(kernel)] или #[clearance(root)] в заголовке файла или функции.",
            span,
        ));
    }
    Ok(())
}
