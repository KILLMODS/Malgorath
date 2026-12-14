use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use serde_json::Value as JsonValue;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn data_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "DataError".to_string(),
        message: msg.into(),
    })))
}

fn json_to_mlg(jv: &JsonValue) -> Value {
    match jv {
        JsonValue::Null => Value::OptionVal(None),
        JsonValue::Bool(b) => Value::Bool(*b),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Int(i)
            } else if let Some(u) = n.as_u64() {
                Value::U64(u)
            } else if let Some(f) = n.as_f64() {
                Value::Double(f)
            } else {
                Value::String(n.to_string())
            }
        }
        JsonValue::String(s) => Value::String(s.clone()),
        JsonValue::Array(arr) => {
            let items = arr.iter().map(json_to_mlg).collect();
            Value::Array(Rc::new(RefCell::new(items)))
        }
        JsonValue::Object(obj) => {
            let mut map = BTreeMap::new();
            for (k, v) in obj {
                map.insert(k.clone(), json_to_mlg(v));
            }
            Value::Map(Rc::new(RefCell::new(map)))
        }
    }
}

fn mlg_to_json(v: &Value) -> JsonValue {
    match v {
        Value::Void | Value::OptionVal(None) => JsonValue::Null,
        Value::OptionVal(Some(inner)) => mlg_to_json(inner),
        Value::Bool(b) => JsonValue::Bool(*b),
        Value::Int(i) | Value::I64(i) => JsonValue::from(*i),
        Value::I8(i) => JsonValue::from(*i),
        Value::I16(i) => JsonValue::from(*i),
        Value::I32(i) => JsonValue::from(*i),
        Value::U8(u) | Value::Byte(u) => JsonValue::from(*u),
        Value::U16(u) => JsonValue::from(*u),
        Value::U32(u) => JsonValue::from(*u),
        Value::U64(u) => JsonValue::from(*u),
        Value::Float(f) => serde_json::Number::from_f64(*f as f64)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        Value::Double(d) => serde_json::Number::from_f64(*d)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        Value::Char(c) => JsonValue::String(c.to_string()),
        Value::String(s) => JsonValue::String(s.clone()),
        Value::Array(arr) => {
            let items = arr.borrow().iter().map(mlg_to_json).collect();
            JsonValue::Array(items)
        }
        Value::Bytes(bytes) => {
            let items = bytes.borrow().iter().map(|b| JsonValue::from(*b)).collect();
            JsonValue::Array(items)
        }
        Value::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, val) in map.borrow().iter() {
                obj.insert(k.clone(), mlg_to_json(val));
            }
            JsonValue::Object(obj)
        }
        Value::StructInstance(st) => {
            let b = st.borrow();
            let mut obj = serde_json::Map::new();
            for k in &b.field_order {
                if let Some(val) = b.fields.get(k) {
                    obj.insert(k.clone(), mlg_to_json(val));
                }
            }
            JsonValue::Object(obj)
        }
        other => JsonValue::String(other.to_string()),
    }
}

/// Диспетчер вызовов модуля `Data->>...` (JSON и структурированные данные).
pub fn call_data(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "json_parse" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_parse ожидает 1 аргумент (json_str)",
                    span,
                ));
            }
            let raw = args[0].as_string(span)?;
            match serde_json::from_str::<JsonValue>(&raw) {
                Ok(parsed) => Ok(ok_val(json_to_mlg(&parsed))),
                Err(e) => Ok(data_err(format!("Ошибка разбора JSON: {}", e))),
            }
        }
        "json_stringify" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_stringify ожидает 1 аргумент",
                    span,
                ));
            }
            let jv = mlg_to_json(&args[0]);
            match serde_json::to_string(&jv) {
                Ok(s) => Ok(Value::String(s)),
                Err(e) => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Ошибка сериализации JSON: {}", e),
                    span,
                )),
            }
        }
        "json_pretty" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_pretty ожидает 1 аргумент",
                    span,
                ));
            }
            let jv = mlg_to_json(&args[0]);
            match serde_json::to_string_pretty(&jv) {
                Ok(s) => Ok(Value::String(s)),
                Err(e) => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Ошибка форматирования JSON: {}", e),
                    span,
                )),
            }
        }
        "json_get" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_get ожидает 2 аргумента (object, key_path)",
                    span,
                ));
            }
            let path = args[1].as_string(span)?;
            let mut cur = mlg_to_json(&args[0]);
            for part in path.split('.').filter(|s| !s.is_empty()) {
                if let Some(obj) = cur.as_object() {
                    if let Some(next) = obj.get(part) {
                        cur = next.clone();
                        continue;
                    }
                    return Ok(Value::OptionVal(None));
                } else if let Some(arr) = cur.as_array() {
                    if let Ok(idx) = part.parse::<usize>() {
                        if let Some(next) = arr.get(idx) {
                            cur = next.clone();
                            continue;
                        }
                    }
                    return Ok(Value::OptionVal(None));
                } else {
                    return Ok(Value::OptionVal(None));
                }
            }
            Ok(Value::OptionVal(Some(Box::new(json_to_mlg(&cur)))))
        }
        "json_has" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_has ожидает 2 аргумента (object, key)",
                    span,
                ));
            }
            let key = args[1].as_string(span)?;
            let exists = match &args[0] {
                Value::Map(m) => m.borrow().contains_key(&key),
                Value::StructInstance(s) => s.borrow().fields.contains_key(&key),
                _ => false,
            };
            Ok(Value::Bool(exists))
        }
        "json_set" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>json_set ожидает 3 аргумента (map, key, value)",
                    span,
                ));
            }
            let key = args[1].as_string(span)?;
            match &args[0] {
                Value::Map(m) => {
                    m.borrow_mut().insert(key, args[2].clone());
                    Ok(args[0].clone())
                }
                Value::StructInstance(s) => {
                    let mut b = s.borrow_mut();
                    if !b.fields.contains_key(&key) {
                        b.field_order.push(key.clone());
                    }
                    b.fields.insert(key, args[2].clone());
                    Ok(args[0].clone())
                }
                other => Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!(
                        "Data->>json_set ожидает map или struct в первом аргументе, получено '{}'",
                        other
                    ),
                    span,
                )),
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Data->>{}'", method),
            span,
        )),
    }
}
