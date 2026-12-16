use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::{value_eq, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct TestCaseRecord {
    pub group: String,
    pub name: String,
    pub status: String, // pass | fail | skip
    pub message: String,
    pub duration_ms: f64,
}

pub struct TestRegistry {
    pub current_group: String,
    pub records: Vec<TestCaseRecord>,
    pub mocks: HashMap<String, Value>,
    pub timers: HashMap<String, Instant>,
    pub temp_paths: Vec<String>,
}

impl Default for TestRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TestRegistry {
    pub fn new() -> Self {
        Self {
            current_group: "default".to_string(),
            records: Vec::new(),
            mocks: HashMap::new(),
            timers: HashMap::new(),
            temp_paths: Vec::new(),
        }
    }

    pub fn cleanup(&mut self) {
        for p in self.temp_paths.drain(..) {
            let path = std::path::Path::new(&p);
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else if path.exists() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

/// Диспетчер вызовов модуля `Test. ...`.
pub fn call_test(
    reg: &mut TestRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "group" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Test.group ожидает (name)", span));
            }
            reg.current_group = args[0].as_string(span)?;
            Ok(Value::Void)
        }
        "assert" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert ожидает (cond [, message])",
                    span,
                ));
            }
            let cond = args[0].as_bool(span)?;
            let msg = args
                .get(1)
                .map(|v| v.to_string())
                .unwrap_or_else(|| "Утверждение Test.assert не выполнено".to_string());
            if cond {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: msg,
                    status: "pass".to_string(),
                    message: String::new(),
                    duration_ms: 0.0,
                });
                Ok(Value::Bool(true))
            } else {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert".to_string(),
                    status: "fail".to_string(),
                    message: msg.clone(),
                    duration_ms: 0.0,
                });
                Err(Diagnostic::error(ErrorKind::AssertionFailed, msg, span))
            }
        }
        "assert_eq" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert_eq ожидает (actual, expected [, message])",
                    span,
                ));
            }
            if value_eq(&args[0], &args[1]) {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_eq".to_string(),
                    status: "pass".to_string(),
                    message: String::new(),
                    duration_ms: 0.0,
                });
                Ok(Value::Bool(true))
            } else {
                let extra = args.get(2).map(|v| format!(": {}", v)).unwrap_or_default();
                let msg = format!(
                    "Ожидалось равенство: получено '{}', ожидалось '{}'{}",
                    args[0], args[1], extra
                );
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_eq".to_string(),
                    status: "fail".to_string(),
                    message: msg.clone(),
                    duration_ms: 0.0,
                });
                Err(Diagnostic::error(ErrorKind::AssertionFailed, msg, span))
            }
        }
        "assert_ne" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert_ne ожидает (left, right [, message])",
                    span,
                ));
            }
            if !value_eq(&args[0], &args[1]) {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_ne".to_string(),
                    status: "pass".to_string(),
                    message: String::new(),
                    duration_ms: 0.0,
                });
                Ok(Value::Bool(true))
            } else {
                let extra = args.get(2).map(|v| format!(": {}", v)).unwrap_or_default();
                let msg = format!("Ожидалось неравенство, но оба значения равны '{}'{}", args[0], extra);
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_ne".to_string(),
                    status: "fail".to_string(),
                    message: msg.clone(),
                    duration_ms: 0.0,
                });
                Err(Diagnostic::error(ErrorKind::AssertionFailed, msg, span))
            }
        }
        "assert_near" => {
            if args.len() < 3 || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert_near ожидает (actual, expected, eps [, message])",
                    span,
                ));
            }
            let a = args[0].as_f64(span)?;
            let b = args[1].as_f64(span)?;
            let eps = args[2].as_f64(span)?.abs();
            if (a - b).abs() <= eps {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_near".to_string(),
                    status: "pass".to_string(),
                    message: String::new(),
                    duration_ms: 0.0,
                });
                Ok(Value::Bool(true))
            } else {
                let msg = format!(
                    "Значения {} и {} отличаются больше чем на eps={}",
                    a, b, eps
                );
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_near".to_string(),
                    status: "fail".to_string(),
                    message: msg.clone(),
                    duration_ms: 0.0,
                });
                Err(Diagnostic::error(ErrorKind::AssertionFailed, msg, span))
            }
        }
        "assert_contains" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert_contains ожидает (haystack, needle)",
                    span,
                ));
            }
            let ok = match &args[0] {
                Value::String(s) => s.contains(&args[1].as_string(span)?),
                Value::Array(arr) => arr.borrow().iter().any(|item| value_eq(item, &args[1])),
                Value::Map(map) => map.borrow().contains_key(&args[1].as_string(span)?),
                _ => false,
            };
            if ok {
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_contains".to_string(),
                    status: "pass".to_string(),
                    message: String::new(),
                    duration_ms: 0.0,
                });
                Ok(Value::Bool(true))
            } else {
                let msg = format!("Ожидалось наличие '{}' внутри '{}'", args[1], args[0]);
                reg.records.push(TestCaseRecord {
                    group: reg.current_group.clone(),
                    name: "assert_contains".to_string(),
                    status: "fail".to_string(),
                    message: msg.clone(),
                    duration_ms: 0.0,
                });
                Err(Diagnostic::error(ErrorKind::AssertionFailed, msg, span))
            }
        }
        "assert_err" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Test.assert_err ожидает (result_val [, message])",
                    span,
                ));
            }
            match &args[0] {
                Value::ResultVal(Err(_)) => Ok(Value::Bool(true)),
                other => Err(Diagnostic::error(
                    ErrorKind::AssertionFailed,
                    format!("Ожидалась ошибка Result.Err, получено '{}'", other),
                    span,
                )),
            }
        }
        "skip" => {
            let reason = args.first().map(|v| v.to_string()).unwrap_or_else(|| "пропущено".to_string());
            reg.records.push(TestCaseRecord {
                group: reg.current_group.clone(),
                name: "skip".to_string(),
                status: "skip".to_string(),
                message: reason,
                duration_ms: 0.0,
            });
            Ok(Value::Void)
        }
        "temp_file" | "temp_dir" => {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let name = format!("mlg_test_{}_{}", std::process::id(), nanos);
            let p = std::env::temp_dir().join(name);
            if method == "temp_dir" {
                let _ = fs::create_dir_all(&p);
            } else {
                let _ = fs::write(&p, b"");
            }
            let s = p.to_string_lossy().to_string();
            reg.temp_paths.push(s.clone());
            Ok(ok_val(Value::String(s)))
        }
        "cleanup" => {
            reg.cleanup();
            Ok(Value::Void)
        }
        "mock_set" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Test.mock_set ожидает (key, value)", span));
            }
            let k = args[0].as_string(span)?;
            reg.mocks.insert(k, args[1].clone());
            Ok(Value::Void)
        }
        "mock_get" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Test.mock_get ожидает (key)", span));
            }
            let k = args[0].as_string(span)?;
            Ok(Value::OptionVal(reg.mocks.get(&k).cloned().map(Box::new)))
        }
        "mock_clear" => {
            reg.mocks.clear();
            Ok(Value::Void)
        }
        "timer_start" => {
            let k = args.first().map(|v| v.to_string()).unwrap_or_else(|| "default".to_string());
            reg.timers.insert(k, Instant::now());
            Ok(Value::Void)
        }
        "timer_ms" => {
            let k = args.first().map(|v| v.to_string()).unwrap_or_else(|| "default".to_string());
            let ms = reg.timers.get(&k).map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
            Ok(Value::Double(ms))
        }
        "report" => {
            let passed = reg.records.iter().filter(|r| r.status == "pass").count() as i64;
            let failed = reg.records.iter().filter(|r| r.status == "fail").count() as i64;
            let skipped = reg.records.iter().filter(|r| r.status == "skip").count() as i64;
            let mut m = BTreeMap::new();
            m.insert("passed".to_string(), Value::Int(passed));
            m.insert("failed".to_string(), Value::Int(failed));
            m.insert("skipped".to_string(), Value::Int(skipped));
            m.insert("total".to_string(), Value::Int(reg.records.len() as i64));
            m.insert("summary".to_string(), Value::String(format!("Пройдено: {}, Ошибок: {}, Пропущено: {}", passed, failed, skipped)));
            Ok(Value::Map(Rc::new(RefCell::new(m))))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Test.{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_assertions_and_report() {
        let mut reg = TestRegistry::new();
        call_test(&mut reg, "assert_eq", vec![Value::Int(2 + 2), Value::Int(4)], Span::unknown()).unwrap();
        call_test(&mut reg, "assert_near", vec![Value::Double(3.1415), Value::Double(3.14), Value::Double(0.01)], Span::unknown()).unwrap();
        let rep = call_test(&mut reg, "report", vec![], Span::unknown()).unwrap();
        assert!(matches!(rep, Value::Map(_)));
    }
}
