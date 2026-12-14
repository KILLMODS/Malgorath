use malgorath_stdlib::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Менеджер управляемой низкоуровневой памяти (`Mem->>*`) и блоков `unsafe <{ ... }>`.
///
/// Обеспечивает защиту от выхода за границы выделенного буфера, повторного освобождения
/// (double-free), обращения после освобождения (use-after-free) и отчёт об утечках при выходе.
#[derive(Debug, Default)]
pub struct MemRegistry {
    next_id: u64,
    allocations: HashMap<u64, Vec<u8>>,
    freed: HashSet<u64>,
    pub unsafe_depth: usize,
}

impl MemRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            allocations: HashMap::new(),
            freed: HashSet::new(),
            unsafe_depth: 0,
        }
    }

    pub fn leak_warnings(&self) -> Vec<String> {
        let mut warns = Vec::new();
        for (id, buf) in &self.allocations {
            warns.push(format!(
                "[W002] Утечка памяти Mem: блок #{} ({} байт) не был освобождён через Mem->>free()",
                id,
                buf.len()
            ));
        }
        warns
    }

    pub fn verify_mem_access(
        &self,
        clearance: ClearanceLevel,
        manual_memory: bool,
        span: Span,
    ) -> MlgResult<()> {
        if self.unsafe_depth == 0 && !manual_memory && clearance < ClearanceLevel::Root {
            return Err(Diagnostic::error_with_details(
                "E028",
                ErrorKind::AccessDenied,
                "Операции с указателями Mem требуют блока 'unsafe <{ ... }>' либо #[clearance(root)] / #[memory(manual)]",
                "Оберните работу с Mem в блок unsafe <{ ... }> и укажите #[clearance(root)] или #[memory(manual)].",
                span,
            ));
        }
        Ok(())
    }

    fn get_buf_checked(&self, ptr: &Value, needed: usize, span: Span) -> MlgResult<(u64, usize)> {
        let Value::MemPtr {
            alloc_id,
            offset,
            size,
        } = ptr
        else {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидался указатель ptr (MemPtr), получено '{}'", ptr),
                span,
            ));
        };
        if self.freed.contains(alloc_id) {
            return Err(Diagnostic::error_with_details(
                "E031",
                ErrorKind::MemoryError,
                format!(
                    "Обращение к освобождённой памяти (use-after-free) для блока #{}",
                    alloc_id
                ),
                "Не используйте указатель после вызова Mem->>free().",
                span,
            ));
        }
        let Some(buf) = self.allocations.get(alloc_id) else {
            return Err(Diagnostic::error(
                ErrorKind::MemoryError,
                format!("Недействительный указатель: блок памяти #{} не найден", alloc_id),
                span,
            ));
        };
        let end = offset.checked_add(needed).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::OverflowError,
                "Переполнение смещения указателя памяти",
                span,
            )
        })?;
        if end > buf.len() || end > *size {
            return Err(Diagnostic::error_with_details(
                "E032",
                ErrorKind::MemoryError,
                format!(
                    "Выход за границы выделенного буфера #{}: смещение {} + {} > размер {}",
                    alloc_id,
                    offset,
                    needed,
                    buf.len()
                ),
                "Проверьте индекс или смещение в Mem->>ptr_add / Mem->>read_* / Mem->>write_*.",
                span,
            ));
        }
        Ok((*alloc_id, *offset))
    }

    pub fn call(&mut self, method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
        match method {
            "alloc" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>alloc(size) ожидает 1 аргумент",
                        span,
                    ));
                }
                let sz = args[0].as_i64(span)?;
                if sz <= 0 || sz > 256 * 1024 * 1024 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Размер выделения Mem->>alloc должен быть в диапазоне 1..268435456 байт",
                        span,
                    ));
                }
                let id = self.next_id;
                self.next_id = self.next_id.saturating_add(1);
                let size = sz as usize;
                self.allocations.insert(id, vec![0u8; size]);
                Ok(Value::MemPtr {
                    alloc_id: id,
                    offset: 0,
                    size,
                })
            }
            "free" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>free(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let Value::MemPtr { alloc_id, .. } = &args[0] else {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>free ожидает указатель MemPtr",
                        span,
                    ));
                };
                if self.freed.contains(alloc_id) {
                    return Err(Diagnostic::error_with_details(
                        "E031",
                        ErrorKind::MemoryError,
                        format!("Повторное освобождение памяти (double-free) блока #{}", alloc_id),
                        "Удалите дублирующий вызов Mem->>free().",
                        span,
                    ));
                }
                if self.allocations.remove(alloc_id).is_none() {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        format!("Неизвестный блок памяти #{} при вызове Mem->>free", alloc_id),
                        span,
                    ));
                }
                self.freed.insert(*alloc_id);
                Ok(Value::Void)
            }
            "realloc" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>realloc(ptr, new_size) ожидает 2 аргумента",
                        span,
                    ));
                }
                let Value::MemPtr { alloc_id, .. } = &args[0] else {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>realloc ожидает указатель MemPtr",
                        span,
                    ));
                };
                if self.freed.contains(alloc_id) {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        format!("Попытка realloc освобождённого блока #{}", alloc_id),
                        span,
                    ));
                }
                let new_sz = args[1].as_i64(span)?;
                if new_sz <= 0 || new_sz > 256 * 1024 * 1024 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Некорректный новый размер для Mem->>realloc",
                        span,
                    ));
                }
                let Some(buf) = self.allocations.get_mut(alloc_id) else {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        format!("Неизвестный блок памяти #{}", alloc_id),
                        span,
                    ));
                };
                let size = new_sz as usize;
                buf.resize(size, 0);
                Ok(Value::MemPtr {
                    alloc_id: *alloc_id,
                    offset: 0,
                    size,
                })
            }
            "ptr_add" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>ptr_add(ptr, delta) ожидает 2 аргумента",
                        span,
                    ));
                }
                let Value::MemPtr {
                    alloc_id,
                    offset,
                    size,
                } = &args[0]
                else {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>ptr_add ожидает указатель MemPtr",
                        span,
                    ));
                };
                let delta = args[1].as_i64(span)?;
                let new_off = if delta >= 0 {
                    offset.checked_add(delta as usize)
                } else {
                    offset.checked_sub(delta.unsigned_abs() as usize)
                }
                .ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Смещение указателя выходит за допустимые пределы",
                        span,
                    )
                })?;
                if new_off > *size {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        format!("Смещение {} превышает размер блока {}", new_off, size),
                        span,
                    ));
                }
                Ok(Value::MemPtr {
                    alloc_id: *alloc_id,
                    offset: new_off,
                    size: *size,
                })
            }
            "size" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>size(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 0, span)?;
                let len = self.allocations.get(&id).map(|b| b.len()).unwrap_or(0);
                Ok(Value::Int(len.saturating_sub(off) as i64))
            }
            "is_valid" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>is_valid(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let valid = match &args[0] {
                    Value::MemPtr {
                        alloc_id,
                        offset,
                        size,
                    } => {
                        !self.freed.contains(alloc_id)
                            && self
                                .allocations
                                .get(alloc_id)
                                .map(|b| *offset <= b.len() && *size <= b.len())
                                .unwrap_or(false)
                    }
                    _ => false,
                };
                Ok(Value::Bool(valid))
            }
            "read_u8" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>read_u8(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 1, span)?;
                let v = self.allocations.get(&id).and_then(|b| b.get(off)).copied().unwrap_or(0);
                Ok(Value::Int(v as i64))
            }
            "read_u16" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>read_u16(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 2, span)?;
                let slice = self
                    .allocations
                    .get(&id)
                    .and_then(|b| b.get(off..off + 2))
                    .ok_or_else(|| Diagnostic::error(ErrorKind::MemoryError, "Ошибка чтения u16", span))?;
                Ok(Value::Int(u16::from_le_bytes([slice[0], slice[1]]) as i64))
            }
            "read_u32" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>read_u32(ptr) ожидает 1 аргумент",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 4, span)?;
                let slice = self
                    .allocations
                    .get(&id)
                    .and_then(|b| b.get(off..off + 4))
                    .ok_or_else(|| Diagnostic::error(ErrorKind::MemoryError, "Ошибка чтения u32", span))?;
                Ok(Value::Int(
                    u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as i64,
                ))
            }
            "read_u64" | "read_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Mem->>{}(ptr) ожидает 1 аргумент", method),
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 8, span)?;
                let slice = self
                    .allocations
                    .get(&id)
                    .and_then(|b| b.get(off..off + 8))
                    .ok_or_else(|| Diagnostic::error(ErrorKind::MemoryError, "Ошибка чтения 64-битного слова", span))?;
                let arr = [
                    slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
                ];
                let val = if method == "read_u64" {
                    u64::from_le_bytes(arr) as i64
                } else {
                    i64::from_le_bytes(arr)
                };
                Ok(Value::Int(val))
            }
            "write_u8" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>write_u8(ptr, val) ожидает 2 аргумента",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 1, span)?;
                let val = args[1].as_i64(span)?;
                if let Some(slot) = self.allocations.get_mut(&id).and_then(|b| b.get_mut(off)) {
                    *slot = (val & 0xFF) as u8;
                }
                Ok(Value::Void)
            }
            "write_u16" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>write_u16(ptr, val) ожидает 2 аргумента",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 2, span)?;
                let val = (args[1].as_i64(span)? as u16).to_le_bytes();
                if let Some(sl) = self.allocations.get_mut(&id).and_then(|b| b.get_mut(off..off + 2)) {
                    sl.copy_from_slice(&val);
                }
                Ok(Value::Void)
            }
            "write_u32" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>write_u32(ptr, val) ожидает 2 аргумента",
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 4, span)?;
                let val = (args[1].as_i64(span)? as u32).to_le_bytes();
                if let Some(sl) = self.allocations.get_mut(&id).and_then(|b| b.get_mut(off..off + 4)) {
                    sl.copy_from_slice(&val);
                }
                Ok(Value::Void)
            }
            "write_u64" | "write_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("Mem->>{}(ptr, val) ожидает 2 аргумента", method),
                        span,
                    ));
                }
                let (id, off) = self.get_buf_checked(&args[0], 8, span)?;
                let val = args[1].as_i64(span)?.to_le_bytes();
                if let Some(sl) = self.allocations.get_mut(&id).and_then(|b| b.get_mut(off..off + 8)) {
                    sl.copy_from_slice(&val);
                }
                Ok(Value::Void)
            }
            "read_bytes" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>read_bytes(ptr, count) ожидает 2 аргумента",
                        span,
                    ));
                }
                let count = args[1].as_i64(span)?;
                if count < 0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Количество байт для чтения не может быть отрицательным",
                        span,
                    ));
                }
                let count = count as usize;
                let (id, off) = self.get_buf_checked(&args[0], count, span)?;
                let out = self
                    .allocations
                    .get(&id)
                    .and_then(|b| b.get(off..off + count))
                    .unwrap_or(&[])
                    .to_vec();
                Ok(Value::Bytes(Rc::new(RefCell::new(out))))
            }
            "write_bytes" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>write_bytes(ptr, bytes) ожидает 2 аргумента",
                        span,
                    ));
                }
                let data = args[1].as_bytes_vec(span)?;
                let (id, off) = self.get_buf_checked(&args[0], data.len(), span)?;
                if let Some(sl) = self
                    .allocations
                    .get_mut(&id)
                    .and_then(|b| b.get_mut(off..off + data.len()))
                {
                    sl.copy_from_slice(&data);
                }
                Ok(Value::Void)
            }
            "copy" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>copy(dst, src, count) ожидает 3 аргумента",
                        span,
                    ));
                }
                let count = args[2].as_i64(span)?;
                if count < 0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Количество байт для Mem->>copy не может быть отрицательным",
                        span,
                    ));
                }
                let count = count as usize;
                let (dst_id, dst_off) = self.get_buf_checked(&args[0], count, span)?;
                let (src_id, src_off) = self.get_buf_checked(&args[1], count, span)?;
                let snapshot = self
                    .allocations
                    .get(&src_id)
                    .and_then(|b| b.get(src_off..src_off + count))
                    .unwrap_or(&[])
                    .to_vec();
                if let Some(dst_sl) = self
                    .allocations
                    .get_mut(&dst_id)
                    .and_then(|b| b.get_mut(dst_off..dst_off + count))
                {
                    dst_sl.copy_from_slice(&snapshot);
                }
                Ok(Value::Void)
            }
            "fill" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>fill(ptr, byte, count) ожидает 3 аргумента",
                        span,
                    ));
                }
                let byte = (args[1].as_i64(span)? & 0xFF) as u8;
                let count = args[2].as_i64(span)?;
                if count < 0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Количество байт для Mem->>fill не может быть отрицательным",
                        span,
                    ));
                }
                let count = count as usize;
                let (id, off) = self.get_buf_checked(&args[0], count, span)?;
                if let Some(sl) = self
                    .allocations
                    .get_mut(&id)
                    .and_then(|b| b.get_mut(off..off + count))
                {
                    sl.fill(byte);
                }
                Ok(Value::Void)
            }
            "compare" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Mem->>compare(a, b, count) ожидает 3 аргумента",
                        span,
                    ));
                }
                let count = args[2].as_i64(span)?;
                if count < 0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MemoryError,
                        "Количество байт для Mem->>compare не может быть отрицательным",
                        span,
                    ));
                }
                let count = count as usize;
                let (a_id, a_off) = self.get_buf_checked(&args[0], count, span)?;
                let (b_id, b_off) = self.get_buf_checked(&args[1], count, span)?;
                let sa = self
                    .allocations
                    .get(&a_id)
                    .and_then(|b| b.get(a_off..a_off + count))
                    .unwrap_or(&[]);
                let sb = self
                    .allocations
                    .get(&b_id)
                    .and_then(|b| b.get(b_off..b_off + count))
                    .unwrap_or(&[]);
                let ord = match sa.cmp(sb) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                };
                Ok(Value::Int(ord))
            }
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'Mem->>{}'", method),
                span,
            )),
        }
    }
}
