use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use nalgebra::DMatrix;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

/// Экземпляр класса `rune` в памяти виртуальной машины.
#[derive(Debug, Clone)]
pub struct RuneObject {
    pub class_name: String,
    pub fields: HashMap<String, Value>,
}

/// Экземпляр структуры `struct` с сохранением порядка полей и флагом C-layout для FFI.
#[derive(Debug, Clone)]
pub struct StructObject {
    pub name: String,
    pub field_order: Vec<String>,
    pub fields: HashMap<String, Value>,
    pub c_layout: bool,
}

/// Универсальное представление значения во время выполнения Malgorath v3.4.
#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    Float(f32),
    Double(f64),
    Bool(bool),
    Char(char),
    String(String),
    Vector2(f64, f64),
    Vector3(f64, f64, f64),
    Matrix {
        rows: usize,
        cols: usize,
        data: Vec<f64>,
    },
    Complex(f64, f64),
    Ptr(usize),
    Byte(u8),
    Void,
    Array(Rc<RefCell<Vec<Value>>>),
    Tuple(Vec<Value>),
    Bytes(Rc<RefCell<Vec<u8>>>),
    Map(Rc<RefCell<BTreeMap<String, Value>>>),
    OptionVal(Option<Box<Value>>),
    ResultVal(Result<Box<Value>, Box<Value>>),
    FileHandle(u64),
    RuneInstance(Rc<RefCell<RuneObject>>),
    StructInstance(Rc<RefCell<StructObject>>),
    EnumVariant {
        enum_name: String,
        variant: String,
        discriminant: Option<i64>,
        fields: Vec<Value>,
    },
    TraitObj {
        trait_name: String,
        inner: Box<Value>,
    },
    Closure {
        id: u64,
        fn_name: String,
        captures: Vec<(String, Value)>,
    },
    MemPtr {
        alloc_id: u64,
        offset: usize,
        size: usize,
    },
    CollectionHandle {
        kind: String,
        id: u64,
    },
    IterHandle(u64),
    ThreadHandle(u64),
    TaskHandle(u64),
    ChannelHandle(u64),
    MutexHandle(u64),
    MmapHandle(u64),
    RegexHandle(u64),
    DbHandle(u64),
    RngHandle(u64),
    ImageHandle(u64),
    GuiHandle(u64),
    AudioHandle(u64),
    ArrowHandle(u64),
    BigNum {
        kind: String,
        raw: String,
    },
    GeoResult {
        status: String,
        points: Vec<Value>,
        direction: Option<(f64, f64, f64)>,
    },
    HardwareInfo {
        summary: String,
        props: HashMap<String, Value>,
    },
    FaultObj {
        error_type: String,
        message: String,
    },
    FuncRef(String),
    BuiltinModule(String),
}

/// Потокобезопасное представление значения для передачи между потоками (`Thread`).
#[derive(Debug, Clone)]
pub enum SendValue {
    Int(i64),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    Float(f32),
    Double(f64),
    Bool(bool),
    Char(char),
    String(String),
    Vector2(f64, f64),
    Vector3(f64, f64, f64),
    Matrix {
        rows: usize,
        cols: usize,
        data: Vec<f64>,
    },
    Complex(f64, f64),
    Ptr(usize),
    Byte(u8),
    Void,
    Array(Vec<SendValue>),
    Tuple(Vec<SendValue>),
    Bytes(Vec<u8>),
    Map(BTreeMap<String, SendValue>),
    OptionVal(Option<Box<SendValue>>),
    ResultVal(Result<Box<SendValue>, Box<SendValue>>),
    FileHandle(u64),
    EnumVariant {
        enum_name: String,
        variant: String,
        discriminant: Option<i64>,
        fields: Vec<SendValue>,
    },
    StructData {
        name: String,
        field_order: Vec<String>,
        fields: HashMap<String, SendValue>,
        c_layout: bool,
    },
    BigNum {
        kind: String,
        raw: String,
    },
    FaultObj {
        error_type: String,
        message: String,
    },
    FuncRef(String),
    ChannelHandle(u64),
    MutexHandle(u64),
}

impl Value {
    pub fn to_send_value(&self, span: Span) -> MlgResult<SendValue> {
        match self {
            Value::Int(v) => Ok(SendValue::Int(*v)),
            Value::I8(v) => Ok(SendValue::I8(*v)),
            Value::I16(v) => Ok(SendValue::I16(*v)),
            Value::I32(v) => Ok(SendValue::I32(*v)),
            Value::I64(v) => Ok(SendValue::I64(*v)),
            Value::U8(v) => Ok(SendValue::U8(*v)),
            Value::U16(v) => Ok(SendValue::U16(*v)),
            Value::U32(v) => Ok(SendValue::U32(*v)),
            Value::U64(v) => Ok(SendValue::U64(*v)),
            Value::Float(v) => Ok(SendValue::Float(*v)),
            Value::Double(v) => Ok(SendValue::Double(*v)),
            Value::Bool(v) => Ok(SendValue::Bool(*v)),
            Value::Char(v) => Ok(SendValue::Char(*v)),
            Value::String(v) => Ok(SendValue::String(v.clone())),
            Value::Vector2(x, y) => Ok(SendValue::Vector2(*x, *y)),
            Value::Vector3(x, y, z) => Ok(SendValue::Vector3(*x, *y, *z)),
            Value::Matrix { rows, cols, data } => Ok(SendValue::Matrix {
                rows: *rows,
                cols: *cols,
                data: data.clone(),
            }),
            Value::Complex(re, im) => Ok(SendValue::Complex(*re, *im)),
            Value::Ptr(p) => Ok(SendValue::Ptr(*p)),
            Value::Byte(b) => Ok(SendValue::Byte(*b)),
            Value::Void => Ok(SendValue::Void),
            Value::Array(arr) => {
                let mut out = Vec::new();
                for item in arr.borrow().iter() {
                    out.push(item.to_send_value(span)?);
                }
                Ok(SendValue::Array(out))
            }
            Value::Tuple(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.to_send_value(span)?);
                }
                Ok(SendValue::Tuple(out))
            }
            Value::Bytes(b) => Ok(SendValue::Bytes(b.borrow().clone())),
            Value::Map(m) => {
                let mut out = BTreeMap::new();
                for (k, v) in m.borrow().iter() {
                    out.insert(k.clone(), v.to_send_value(span)?);
                }
                Ok(SendValue::Map(out))
            }
            Value::OptionVal(None) => Ok(SendValue::OptionVal(None)),
            Value::OptionVal(Some(v)) => {
                Ok(SendValue::OptionVal(Some(Box::new(v.to_send_value(span)?))))
            }
            Value::ResultVal(Ok(v)) => {
                Ok(SendValue::ResultVal(Ok(Box::new(v.to_send_value(span)?))))
            }
            Value::ResultVal(Err(e)) => {
                Ok(SendValue::ResultVal(Err(Box::new(e.to_send_value(span)?))))
            }
            Value::FileHandle(id) => Ok(SendValue::FileHandle(*id)),
            Value::EnumVariant {
                enum_name,
                variant,
                discriminant,
                fields,
            } => {
                let mut out_fields = Vec::with_capacity(fields.len());
                for f in fields {
                    out_fields.push(f.to_send_value(span)?);
                }
                Ok(SendValue::EnumVariant {
                    enum_name: enum_name.clone(),
                    variant: variant.clone(),
                    discriminant: *discriminant,
                    fields: out_fields,
                })
            }
            Value::StructInstance(s) => {
                let b = s.borrow();
                let mut out_fields = HashMap::new();
                for (k, v) in &b.fields {
                    out_fields.insert(k.clone(), v.to_send_value(span)?);
                }
                Ok(SendValue::StructData {
                    name: b.name.clone(),
                    field_order: b.field_order.clone(),
                    fields: out_fields,
                    c_layout: b.c_layout,
                })
            }
            Value::BigNum { kind, raw } => Ok(SendValue::BigNum {
                kind: kind.clone(),
                raw: raw.clone(),
            }),
            Value::FaultObj {
                error_type,
                message,
            } => Ok(SendValue::FaultObj {
                error_type: error_type.clone(),
                message: message.clone(),
            }),
            Value::FuncRef(name) => Ok(SendValue::FuncRef(name.clone())),
            Value::ChannelHandle(id) => Ok(SendValue::ChannelHandle(*id)),
            Value::MutexHandle(id) => Ok(SendValue::MutexHandle(*id)),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Значение '{}' нельзя безопасно передать в другой поток", other),
                span,
            )),
        }
    }

    pub fn from_send_value(sv: SendValue) -> Self {
        match sv {
            SendValue::Int(v) => Value::Int(v),
            SendValue::I8(v) => Value::I8(v),
            SendValue::I16(v) => Value::I16(v),
            SendValue::I32(v) => Value::I32(v),
            SendValue::I64(v) => Value::I64(v),
            SendValue::U8(v) => Value::U8(v),
            SendValue::U16(v) => Value::U16(v),
            SendValue::U32(v) => Value::U32(v),
            SendValue::U64(v) => Value::U64(v),
            SendValue::Float(v) => Value::Float(v),
            SendValue::Double(v) => Value::Double(v),
            SendValue::Bool(v) => Value::Bool(v),
            SendValue::Char(v) => Value::Char(v),
            SendValue::String(v) => Value::String(v),
            SendValue::Vector2(x, y) => Value::Vector2(x, y),
            SendValue::Vector3(x, y, z) => Value::Vector3(x, y, z),
            SendValue::Matrix { rows, cols, data } => Value::Matrix { rows, cols, data },
            SendValue::Complex(re, im) => Value::Complex(re, im),
            SendValue::Ptr(p) => Value::Ptr(p),
            SendValue::Byte(b) => Value::Byte(b),
            SendValue::Void => Value::Void,
            SendValue::Array(arr) => {
                let items = arr.into_iter().map(Value::from_send_value).collect();
                Value::Array(Rc::new(RefCell::new(items)))
            }
            SendValue::Tuple(items) => {
                Value::Tuple(items.into_iter().map(Value::from_send_value).collect())
            }
            SendValue::Bytes(b) => Value::Bytes(Rc::new(RefCell::new(b))),
            SendValue::Map(m) => {
                let mut map = BTreeMap::new();
                for (k, v) in m {
                    map.insert(k, Value::from_send_value(v));
                }
                Value::Map(Rc::new(RefCell::new(map)))
            }
            SendValue::OptionVal(None) => Value::OptionVal(None),
            SendValue::OptionVal(Some(v)) => {
                Value::OptionVal(Some(Box::new(Value::from_send_value(*v))))
            }
            SendValue::ResultVal(Ok(v)) => {
                Value::ResultVal(Ok(Box::new(Value::from_send_value(*v))))
            }
            SendValue::ResultVal(Err(e)) => {
                Value::ResultVal(Err(Box::new(Value::from_send_value(*e))))
            }
            SendValue::FileHandle(id) => Value::FileHandle(id),
            SendValue::EnumVariant {
                enum_name,
                variant,
                discriminant,
                fields,
            } => Value::EnumVariant {
                enum_name,
                variant,
                discriminant,
                fields: fields.into_iter().map(Value::from_send_value).collect(),
            },
            SendValue::StructData {
                name,
                field_order,
                fields,
                c_layout,
            } => {
                let mut map = HashMap::new();
                for (k, v) in fields {
                    map.insert(k, Value::from_send_value(v));
                }
                Value::StructInstance(Rc::new(RefCell::new(StructObject {
                    name,
                    field_order,
                    fields: map,
                    c_layout,
                })))
            }
            SendValue::BigNum { kind, raw } => Value::BigNum { kind, raw },
            SendValue::FaultObj {
                error_type,
                message,
            } => Value::FaultObj {
                error_type,
                message,
            },
            SendValue::FuncRef(name) => Value::FuncRef(name),
            SendValue::ChannelHandle(id) => Value::ChannelHandle(id),
            SendValue::MutexHandle(id) => Value::MutexHandle(id),
        }
    }

    pub fn as_f64(&self, span: Span) -> MlgResult<f64> {
        match self {
            Value::Int(v) | Value::I64(v) => Ok(*v as f64),
            Value::I8(v) => Ok(*v as f64),
            Value::I16(v) => Ok(*v as f64),
            Value::I32(v) => Ok(*v as f64),
            Value::U8(v) | Value::Byte(v) => Ok(*v as f64),
            Value::U16(v) => Ok(*v as f64),
            Value::U32(v) => Ok(*v as f64),
            Value::U64(v) => Ok(*v as f64),
            Value::Float(v) => Ok(*v as f64),
            Value::Double(v) => Ok(*v),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалось числовое значение, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_i64(&self, span: Span) -> MlgResult<i64> {
        match self {
            Value::Int(v) | Value::I64(v) => Ok(*v),
            Value::I8(v) => Ok(*v as i64),
            Value::I16(v) => Ok(*v as i64),
            Value::I32(v) => Ok(*v as i64),
            Value::U8(v) | Value::Byte(v) => Ok(*v as i64),
            Value::U16(v) => Ok(*v as i64),
            Value::U32(v) => Ok(*v as i64),
            Value::U64(v) => i64::try_from(*v).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Значение u64 ({}) превышает диапазон i64", v),
                    span,
                )
            }),
            Value::Char(c) => Ok(*c as i64),
            Value::Ptr(v) => Ok(*v as i64),
            Value::EnumVariant {
                discriminant: Some(d),
                ..
            } => Ok(*d),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалось целое значение, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_u64(&self, span: Span) -> MlgResult<u64> {
        match self {
            Value::U64(v) => Ok(*v),
            Value::U32(v) => Ok(*v as u64),
            Value::U16(v) => Ok(*v as u64),
            Value::U8(v) | Value::Byte(v) => Ok(*v as u64),
            Value::Int(v) | Value::I64(v) => u64::try_from(*v).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Отрицательное значение ({}) нельзя преобразовать в u64", v),
                    span,
                )
            }),
            Value::I32(v) => u64::try_from(*v).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Отрицательное значение ({}) нельзя преобразовать в u64", v),
                    span,
                )
            }),
            Value::I16(v) => u64::try_from(*v).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Отрицательное значение ({}) нельзя преобразовать в u64", v),
                    span,
                )
            }),
            Value::I8(v) => u64::try_from(*v).map_err(|_| {
                Diagnostic::error(
                    ErrorKind::OverflowError,
                    format!("Отрицательное значение ({}) нельзя преобразовать в u64", v),
                    span,
                )
            }),
            Value::Ptr(v) => Ok(*v as u64),
            Value::AudioHandle(id)
            | Value::ArrowHandle(id)
            | Value::GuiHandle(id)
            | Value::ImageHandle(id)
            | Value::DbHandle(id)
            | Value::RegexHandle(id)
            | Value::FileHandle(id)
            | Value::ThreadHandle(id)
            | Value::TaskHandle(id)
            | Value::ChannelHandle(id)
            | Value::MutexHandle(id)
            | Value::MmapHandle(id)
            | Value::RngHandle(id)
            | Value::IterHandle(id) => Ok(*id),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалось беззнаковое целое значение, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_bool(&self, span: Span) -> MlgResult<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалось логическое значение bool, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_string(&self, span: Span) -> MlgResult<String> {
        match self {
            Value::String(s) => Ok(s.clone()),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалась строка string, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_vec2(&self, span: Span) -> MlgResult<(f64, f64)> {
        match self {
            Value::Vector2(x, y) => Ok((*x, *y)),
            Value::Tuple(t) if t.len() == 2 => Ok((t[0].as_f64(span)?, t[1].as_f64(span)?)),
            Value::Array(arr) => {
                let b = arr.borrow();
                if b.len() == 2 {
                    return Ok((b[0].as_f64(span)?, b[1].as_f64(span)?));
                }
                Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Ожидался vector2, получено '{}'", self),
                    span,
                ))
            }
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидался vector2, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_vec3(&self, span: Span) -> MlgResult<(f64, f64, f64)> {
        match self {
            Value::Vector3(x, y, z) => Ok((*x, *y, *z)),
            Value::Tuple(t) if t.len() == 3 => {
                Ok((t[0].as_f64(span)?, t[1].as_f64(span)?, t[2].as_f64(span)?))
            }
            Value::Array(arr) => {
                let b = arr.borrow();
                if b.len() == 3 {
                    return Ok((b[0].as_f64(span)?, b[1].as_f64(span)?, b[2].as_f64(span)?));
                }
                Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Ожидался vector3, получено '{}'", self),
                    span,
                ))
            }
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидался vector3, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_complex(&self, span: Span) -> MlgResult<(f64, f64)> {
        match self {
            Value::Complex(r, i) => Ok((*r, *i)),
            Value::Int(v) | Value::I64(v) => Ok((*v as f64, 0.0)),
            Value::Float(v) => Ok((*v as f64, 0.0)),
            Value::Double(v) => Ok((*v, 0.0)),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалось комплексное число, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_dmatrix(&self, span: Span) -> MlgResult<DMatrix<f64>> {
        match self {
            Value::Matrix { rows, cols, data } => {
                let expected = rows.checked_mul(*cols).ok_or_else(|| {
                    Diagnostic::error(ErrorKind::MathError, "Переполнение размеров матрицы", span)
                })?;
                if data.len() != expected {
                    return Err(Diagnostic::error(
                        ErrorKind::MathError,
                        "Несогласованные размеры данных матрицы",
                        span,
                    ));
                }
                Ok(DMatrix::from_row_slice(*rows, *cols, data))
            }
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидалась матрица matrix, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn from_dmatrix(m: &DMatrix<f64>) -> Self {
        let rows = m.nrows();
        let cols = m.ncols();
        let mut data = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            for c in 0..cols {
                data.push(m[(r, c)]);
            }
        }
        Value::Matrix { rows, cols, data }
    }

    pub fn as_f64_vec(&self, span: Span) -> MlgResult<Vec<f64>> {
        match self {
            Value::Array(arr) => {
                let borrow = arr.borrow();
                let mut out = Vec::with_capacity(borrow.len());
                for item in borrow.iter() {
                    out.push(item.as_f64(span)?);
                }
                Ok(out)
            }
            Value::Tuple(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.as_f64(span)?);
                }
                Ok(out)
            }
            Value::Vector2(x, y) => Ok(vec![*x, *y]),
            Value::Vector3(x, y, z) => Ok(vec![*x, *y, *z]),
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидался числовой массив или вектор, получено '{}'", other),
                span,
            )),
        }
    }

    pub fn as_bytes_vec(&self, span: Span) -> MlgResult<Vec<u8>> {
        match self {
            Value::Bytes(b) => Ok(b.borrow().clone()),
            Value::Array(arr) => {
                let borrow = arr.borrow();
                let mut out = Vec::with_capacity(borrow.len());
                for item in borrow.iter() {
                    let v = item.as_i64(span)?;
                    if !(0..=255).contains(&v) {
                        return Err(Diagnostic::error(
                            ErrorKind::OverflowError,
                            format!("Байт должен быть в диапазоне 0..255, получено {}", v),
                            span,
                        ));
                    }
                    out.push(v as u8);
                }
                Ok(out)
            }
            other => Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Ожидался буфер bytes или array<byte>, получено '{}'", other),
                span,
            )),
        }
    }

    /// Преобразует значение в строковый ключ для `map<K, V>` и `set<T>`.
    pub fn as_map_key(&self) -> String {
        match self {
            Value::String(s) => s.clone(),
            Value::Char(c) => c.to_string(),
            other => other.to_string(),
        }
    }

    /// Порядковое сравнение значений (для `sort()`, `heap`, `sorted_map` и т.п.).
    pub fn cmp_order(&self, other: &Value) -> std::cmp::Ordering {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::I64(a), Value::I64(b)) => a.cmp(b),
            (Value::I32(a), Value::I32(b)) => a.cmp(b),
            (Value::I16(a), Value::I16(b)) => a.cmp(b),
            (Value::I8(a), Value::I8(b)) => a.cmp(b),
            (Value::U64(a), Value::U64(b)) => a.cmp(b),
            (Value::U32(a), Value::U32(b)) => a.cmp(b),
            (Value::U16(a), Value::U16(b)) => a.cmp(b),
            (Value::U8(a), Value::U8(b)) => a.cmp(b),
            (Value::Byte(a), Value::Byte(b)) => a.cmp(b),
            (Value::Double(a), Value::Double(b)) => {
                a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
            }
            (Value::Float(a), Value::Float(b)) => {
                a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
            }
            (Value::String(a), Value::String(b)) => a.cmp(b),
            (Value::Char(a), Value::Char(b)) => a.cmp(b),
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Tuple(a), Value::Tuple(b)) => {
                for (x, y) in a.iter().zip(b.iter()) {
                    let ord = x.cmp_order(y);
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                }
                a.len().cmp(&b.len())
            }
            _ => self.to_string().cmp(&other.to_string()),
        }
    }

    pub fn value_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Void, Value::Void) => true,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::I8(a), Value::I8(b)) => a == b,
            (Value::I16(a), Value::I16(b)) => a == b,
            (Value::I32(a), Value::I32(b)) => a == b,
            (Value::I64(a), Value::I64(b)) => a == b,
            (Value::U8(a), Value::U8(b)) => a == b,
            (Value::U16(a), Value::U16(b)) => a == b,
            (Value::U32(a), Value::U32(b)) => a == b,
            (Value::U64(a), Value::U64(b)) => a == b,
            (Value::Byte(a), Value::Byte(b)) => a == b,
            (Value::Double(a), Value::Double(b)) => (a - b).abs() < 1e-12,
            (Value::Float(a), Value::Float(b)) => (a - b).abs() < 1e-6,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Char(a), Value::Char(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => {
                let ab = a.borrow();
                let bb = b.borrow();
                ab.len() == bb.len() && ab.iter().zip(bb.iter()).all(|(x, y)| x.value_eq(y))
            }
            (Value::Tuple(a), Value::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.value_eq(y))
            }
            (Value::Bytes(a), Value::Bytes(b)) => *a.borrow() == *b.borrow(),
            (Value::Map(a), Value::Map(b)) => {
                let ab = a.borrow();
                let bb = b.borrow();
                ab.len() == bb.len()
                    && ab
                        .iter()
                        .all(|(k, v)| bb.get(k).map(|bv| v.value_eq(bv)).unwrap_or(false))
            }
            (Value::FileHandle(a), Value::FileHandle(b)) => a == b,
            (Value::AudioHandle(a), Value::AudioHandle(b)) => a == b,
            (Value::ArrowHandle(a), Value::ArrowHandle(b)) => a == b,
            (Value::GuiHandle(a), Value::GuiHandle(b)) => a == b,
            (Value::ImageHandle(a), Value::ImageHandle(b)) => a == b,
            (Value::DbHandle(a), Value::DbHandle(b)) => a == b,
            (
                Value::MemPtr {
                    alloc_id: a1,
                    offset: o1,
                    ..
                },
                Value::MemPtr {
                    alloc_id: a2,
                    offset: o2,
                    ..
                },
            ) => a1 == a2 && o1 == o2,
            (Value::BigNum { kind: k1, raw: r1 }, Value::BigNum { kind: k2, raw: r2 }) => {
                k1 == k2 && r1 == r2
            }
            (
                Value::EnumVariant {
                    enum_name: e1,
                    variant: v1,
                    fields: f1,
                    ..
                },
                Value::EnumVariant {
                    enum_name: e2,
                    variant: v2,
                    fields: f2,
                    ..
                },
            ) => {
                e1 == e2
                    && v1 == v2
                    && f1.len() == f2.len()
                    && f1.iter().zip(f2.iter()).all(|(a, b)| a.value_eq(b))
            }
            (Value::OptionVal(None), Value::OptionVal(None)) => true,
            (Value::OptionVal(Some(a)), Value::OptionVal(Some(b))) => a.value_eq(b),
            (Value::ResultVal(Ok(a)), Value::ResultVal(Ok(b))) => a.value_eq(b),
            (Value::ResultVal(Err(a)), Value::ResultVal(Err(b))) => a.value_eq(b),
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(v) | Value::I64(v) => write!(f, "{}", v),
            Value::I8(v) => write!(f, "{}", v),
            Value::I16(v) => write!(f, "{}", v),
            Value::I32(v) => write!(f, "{}", v),
            Value::U8(v) => write!(f, "{}", v),
            Value::U16(v) => write!(f, "{}", v),
            Value::U32(v) => write!(f, "{}", v),
            Value::U64(v) => write!(f, "{}", v),
            Value::Float(v) => write!(f, "{}", v),
            Value::Double(v) => {
                if (v - v.round()).abs() < 1e-12 && v.abs() < 1e15 {
                    write!(f, "{:.4}", v)
                } else {
                    write!(f, "{:.6}", v)
                }
            }
            Value::Bool(b) => write!(f, "{}", b),
            Value::Char(c) => write!(f, "{}", c),
            Value::String(s) => write!(f, "{}", s),
            Value::Vector2(x, y) => write!(f, "vector2({:.4}, {:.4})", x, y),
            Value::Vector3(x, y, z) => write!(f, "vector3({:.4}, {:.4}, {:.4})", x, y, z),
            Value::Matrix { rows, cols, data } => {
                write!(f, "matrix({}x{}) [", rows, cols)?;
                for r in 0..*rows {
                    if r > 0 {
                        write!(f, "; ")?;
                    }
                    for c in 0..*cols {
                        if c > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{:.4}", data[r * cols + c])?;
                    }
                }
                write!(f, "]")
            }
            Value::Complex(re, im) => {
                if *im >= 0.0 {
                    write!(f, "{:.4} + {:.4}i", re, im)
                } else {
                    write!(f, "{:.4} - {:.4}i", re, -im)
                }
            }
            Value::Ptr(addr) => write!(f, "0x{:X}", addr),
            Value::Byte(b) => write!(f, "0x{:02X}", b),
            Value::Void => write!(f, "void"),
            Value::Array(arr) => {
                let borrow = arr.borrow();
                write!(f, "[")?;
                for (i, item) in borrow.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", item)?;
                }
                write!(f, "]")
            }
            Value::Tuple(items) => {
                write!(f, "(")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", item)?;
                }
                if items.len() == 1 {
                    write!(f, ",")?;
                }
                write!(f, ")")
            }
            Value::Bytes(bytes) => {
                let b = bytes.borrow();
                write!(f, "bytes({} байт: [", b.len())?;
                for (i, byte) in b.iter().take(16).enumerate() {
                    if i > 0 {
                        write!(f, " ")?;
                    }
                    write!(f, "{:02X}", byte)?;
                }
                if b.len() > 16 {
                    write!(f, " ...")?;
                }
                write!(f, "])")
            }
            Value::Map(map) => {
                let b = map.borrow();
                write!(f, "{{")?;
                for (i, (k, v)) in b.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "\"{}\": {}", k, v)?;
                }
                write!(f, "}}")
            }
            Value::OptionVal(Some(v)) => write!(f, "Some({})", v),
            Value::OptionVal(None) => write!(f, "None"),
            Value::ResultVal(Ok(v)) => write!(f, "Ok({})", v),
            Value::ResultVal(Err(e)) => write!(f, "Err({})", e),
            Value::FileHandle(id) => write!(f, "<FileHandle #{}>", id),
            Value::RuneInstance(obj) => {
                let b = obj.borrow();
                write!(f, "<rune {}>", b.class_name)
            }
            Value::StructInstance(st) => {
                let b = st.borrow();
                write!(f, "{} {{ ", b.name)?;
                for (i, k) in b.field_order.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    let val_str = b
                        .fields
                        .get(k)
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "void".to_string());
                    write!(f, "{}: {}", k, val_str)?;
                }
                write!(f, " }}")
            }
            Value::EnumVariant {
                enum_name,
                variant,
                fields,
                ..
            } => {
                write!(f, "{}::{}", enum_name, variant)?;
                if !fields.is_empty() {
                    write!(f, "(")?;
                    for (i, val) in fields.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{}", val)?;
                    }
                    write!(f, ")")?;
                }
                Ok(())
            }
            Value::TraitObj { trait_name, inner } => {
                write!(f, "<dyn {} ({})>", trait_name, inner)
            }
            Value::Closure { fn_name, .. } => write!(f, "<замыкание {}>", fn_name),
            Value::MemPtr {
                alloc_id,
                offset,
                size,
            } => write!(f, "<mem#{}+{} ({} байт)>", alloc_id, offset, size),
            Value::CollectionHandle { kind, id } => write!(f, "<{} #{}>", kind, id),
            Value::IterHandle(id) => write!(f, "<итератор #{}>", id),
            Value::ThreadHandle(id) => write!(f, "<поток #{}>", id),
            Value::TaskHandle(id) => write!(f, "<задача #{}>", id),
            Value::ChannelHandle(id) => write!(f, "<канал #{}>", id),
            Value::MutexHandle(id) => write!(f, "<мьютекс #{}>", id),
            Value::MmapHandle(id) => write!(f, "<mmap #{}>", id),
            Value::RegexHandle(id) => write!(f, "<regex #{}>", id),
            Value::DbHandle(id) => write!(f, "<бд #{}>", id),
            Value::RngHandle(id) => write!(f, "<генератор #{}>", id),
            Value::ImageHandle(id) => write!(f, "<изображение #{}>", id),
            Value::GuiHandle(id) => write!(f, "<окно #{}>", id),
            Value::AudioHandle(id) => write!(f, "<аудио #{}>", id),
            Value::ArrowHandle(id) => write!(f, "<arrow #{}>", id),
            Value::BigNum { raw, .. } => write!(f, "{}", raw),
            Value::GeoResult {
                status,
                points,
                direction,
            } => {
                write!(f, "GeoResult(status={}, points={}", status, points.len())?;
                if let Some((dx, dy, dz)) = direction {
                    write!(f, ", dir=({:.4}, {:.4}, {:.4})", dx, dy, dz)?;
                }
                write!(f, ")")
            }
            Value::HardwareInfo { summary, .. } => write!(f, "{}", summary),
            Value::FaultObj {
                error_type,
                message,
            } => write!(f, "{}: {}", error_type, message),
            Value::FuncRef(name) => write!(f, "<seal {}>", name),
            Value::BuiltinModule(name) => write!(f, "<module {}>", name),
        }
    }
}
