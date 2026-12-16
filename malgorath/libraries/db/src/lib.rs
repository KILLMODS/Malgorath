use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

struct PreparedMeta {
    db_id: u64,
    sql: String,
}

#[derive(Default)]
pub struct DbRegistry {
    next_id: u64,
    conns: HashMap<u64, Connection>,
    stmts: HashMap<u64, PreparedMeta>,
}

impl DbRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            conns: HashMap::new(),
            stmts: HashMap::new(),
        }
    }

    pub fn close_all(&mut self) {
        self.stmts.clear();
        self.conns.clear();
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn db_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "DbError".to_string(),
        message: msg.into(),
    })))
}

fn extract_db_id(v: &Value, span: Span) -> MlgResult<u64> {
    match v {
        Value::DbHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался дескриптор БД DbHandle, получено '{}'", other),
            span,
        )),
    }
}

fn to_sql_value(v: &Value) -> SqlValue {
    match v {
        Value::Void | Value::OptionVal(None) => SqlValue::Null,
        Value::OptionVal(Some(inner)) => to_sql_value(inner),
        Value::Bool(b) => SqlValue::Integer(if *b { 1 } else { 0 }),
        Value::Int(i) | Value::I64(i) => SqlValue::Integer(*i),
        Value::I8(i) => SqlValue::Integer(*i as i64),
        Value::I16(i) => SqlValue::Integer(*i as i64),
        Value::I32(i) => SqlValue::Integer(*i as i64),
        Value::U8(u) | Value::Byte(u) => SqlValue::Integer(*u as i64),
        Value::U16(u) => SqlValue::Integer(*u as i64),
        Value::U32(u) => SqlValue::Integer(*u as i64),
        Value::U64(u) => SqlValue::Integer(*u as i64),
        Value::Float(f) => SqlValue::Real(*f as f64),
        Value::Double(d) => SqlValue::Real(*d),
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Bytes(b) => SqlValue::Blob(b.borrow().clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

fn from_sql_ref(vr: ValueRef<'_>) -> Value {
    match vr {
        ValueRef::Null => Value::OptionVal(None),
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(f) => Value::Double(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).to_string()),
        ValueRef::Blob(b) => Value::Bytes(Rc::new(RefCell::new(b.to_vec()))),
    }
}

fn extract_sql_params(arg: Option<&Value>, span: Span) -> MlgResult<Vec<SqlValue>> {
    let Some(val) = arg else {
        return Ok(Vec::new());
    };
    let Value::Array(arr) = val else {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Параметры SQL-запроса должны передаваться как array",
            span,
        ));
    };
    Ok(arr.borrow().iter().map(to_sql_value).collect())
}

fn run_query(conn: &Connection, sql: &str, params: &[SqlValue]) -> Value {
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => return db_err(format!("Ошибка подготовки SQL-запроса: {}", e)),
    };
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| (*s).to_string()).collect();
    let mut rows = match stmt.query(params_from_iter(params.iter())) {
        Ok(r) => r,
        Err(e) => return db_err(format!("Ошибка выполнения запроса: {}", e)),
    };
    let mut out = Vec::new();
    loop {
        match rows.next() {
            Ok(Some(row)) => {
                let mut m = BTreeMap::new();
                for (idx, col) in col_names.iter().enumerate() {
                    if let Ok(vr) = row.get_ref(idx) {
                        m.insert(col.clone(), from_sql_ref(vr));
                    }
                }
                out.push(Value::Map(Rc::new(RefCell::new(m))));
            }
            Ok(None) => break,
            Err(e) => return db_err(format!("Ошибка чтения строки результата: {}", e)),
        }
    }
    ok_val(Value::Array(Rc::new(RefCell::new(out))))
}

/// Диспетчер вызовов модуля `Db. ...` (SQLite).
pub fn call_db(
    reg: &mut DbRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "open" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.open ожидает 1 аргумент (path или \":memory:\")",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let res = if path == ":memory:" {
                Connection::open_in_memory()
            } else {
                Connection::open(&path)
            };
            match res {
                Ok(conn) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.conns.insert(id, conn);
                    Ok(ok_val(Value::DbHandle(id)))
                }
                Err(e) => Ok(db_err(format!("Не удалось открыть SQLite '{}': {}", path, e))),
            }
        }
        "close" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.close ожидает 1 аргумент (db)",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            reg.stmts.retain(|_, meta| meta.db_id != id);
            if reg.conns.remove(&id).is_some() {
                Ok(ok_val(Value::Void))
            } else {
                Ok(db_err(format!("Соединение с БД #{} не найдено", id)))
            }
        }
        "exec" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.exec ожидает 2 или 3 аргумента (db, sql [, params])",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let sql = args[1].as_string(span)?;
            let params = extract_sql_params(args.get(2), span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            if params.is_empty() {
                match conn.execute_batch(&sql) {
                    Ok(()) => Ok(ok_val(Value::Int(conn.changes() as i64))),
                    Err(e) => Ok(db_err(format!("Ошибка SQL: {}", e))),
                }
            } else {
                match conn.execute(&sql, params_from_iter(params.iter())) {
                    Ok(changed) => Ok(ok_val(Value::Int(changed as i64))),
                    Err(e) => Ok(db_err(format!("Ошибка параметризованного SQL: {}", e))),
                }
            }
        }
        "query" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.query ожидает 2 или 3 аргумента (db, sql [, params])",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let sql = args[1].as_string(span)?;
            let params = extract_sql_params(args.get(2), span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            Ok(run_query(conn, &sql, &params))
        }
        "query_one" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.query_one ожидает (db, sql [, params])",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let sql = args[1].as_string(span)?;
            let params = extract_sql_params(args.get(2), span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            match run_query(conn, &sql, &params) {
                Value::ResultVal(Ok(arr_box)) => {
                    if let Value::Array(arr) = *arr_box {
                        let first = arr.borrow().first().cloned().map(Box::new);
                        Ok(ok_val(Value::OptionVal(first)))
                    } else {
                        Ok(ok_val(Value::OptionVal(None)))
                    }
                }
                err => Ok(err),
            }
        }
        "prepare" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.prepare ожидает (db, sql)",
                    span,
                ));
            }
            let db_id = extract_db_id(&args[0], span)?;
            let sql = args[1].as_string(span)?;
            let Some(conn) = reg.conns.get(&db_id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", db_id)));
            };
            if let Err(e) = conn.prepare(&sql) {
                return Ok(db_err(format!("Ошибка подготовки выражения: {}", e)));
            }
            let stmt_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.stmts.insert(stmt_id, PreparedMeta { db_id, sql });
            Ok(ok_val(Value::DbHandle(stmt_id)))
        }
        "exec_prepared" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.exec_prepared ожидает (stmt [, params])",
                    span,
                ));
            }
            let sid = extract_db_id(&args[0], span)?;
            let params = extract_sql_params(args.get(1), span)?;
            let Some(meta) = reg.stmts.get(&sid) else {
                return Ok(db_err(format!("Подготовленный запрос #{} не найден", sid)));
            };
            let Some(conn) = reg.conns.get(&meta.db_id) else {
                return Ok(db_err(format!("Соединение с БД #{} закрыто", meta.db_id)));
            };
            match conn.execute(&meta.sql, params_from_iter(params.iter())) {
                Ok(n) => Ok(ok_val(Value::Int(n as i64))),
                Err(e) => Ok(db_err(format!("Ошибка exec_prepared: {}", e))),
            }
        }
        "query_prepared" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.query_prepared ожидает (stmt [, params])",
                    span,
                ));
            }
            let sid = extract_db_id(&args[0], span)?;
            let params = extract_sql_params(args.get(1), span)?;
            let Some(meta) = reg.stmts.get(&sid) else {
                return Ok(db_err(format!("Подготовленный запрос #{} не найден", sid)));
            };
            let Some(conn) = reg.conns.get(&meta.db_id) else {
                return Ok(db_err(format!("Соединение с БД #{} закрыто", meta.db_id)));
            };
            Ok(run_query(conn, &meta.sql, &params))
        }
        "close_stmt" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.close_stmt ожидает 1 аргумент (stmt)",
                    span,
                ));
            }
            let sid = extract_db_id(&args[0], span)?;
            reg.stmts.remove(&sid);
            Ok(ok_val(Value::Void))
        }
        "last_insert_id" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.last_insert_id ожидает 1 аргумент (db)",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            Ok(ok_val(Value::Int(conn.last_insert_rowid())))
        }
        "tables" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.tables ожидает 1 аргумент (db)",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            let mut stmt = match conn.prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            ) {
                Ok(s) => s,
                Err(e) => return Ok(db_err(format!("Ошибка чтения списка таблиц: {}", e))),
            };
            let mut out = Vec::new();
            if let Ok(mut rows) = stmt.query([]) {
                while let Ok(Some(row)) = rows.next() {
                    if let Ok(name) = row.get::<_, String>(0) {
                        out.push(Value::String(name));
                    }
                }
            }
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(out)))))
        }
        "migrate" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Db.migrate ожидает 2 аргумента (db, migrations: array<string>)",
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let Value::Array(arr) = &args[1] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Второй аргумент Db.migrate должен быть array<string>",
                    span,
                ));
            };
            let migrations: Vec<String> = arr.borrow().iter().map(|v| v.to_string()).collect();
            let Some(conn) = reg.conns.get_mut(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            if let Err(e) = conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS _mlg_migrations (version INTEGER PRIMARY KEY, applied_at TEXT);",
            ) {
                return Ok(db_err(format!("Ошибка таблицы миграций: {}", e)));
            }
            let current_ver: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM _mlg_migrations",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let mut applied = 0i64;
            for (idx, sql) in migrations.iter().enumerate() {
                let ver = (idx + 1) as i64;
                if ver <= current_ver {
                    continue;
                }
                let Ok(tx) = conn.transaction() else {
                    return Ok(db_err("Не удалось начать транзакцию миграции"));
                };
                if let Err(e) = tx.execute_batch(sql) {
                    let _ = tx.rollback();
                    return Ok(db_err(format!("Ошибка миграции v{}: {}", ver, e)));
                }
                if let Err(e) = tx.execute(
                    "INSERT INTO _mlg_migrations(version, applied_at) VALUES (?1, datetime('now'))",
                    [ver],
                ) {
                    let _ = tx.rollback();
                    return Ok(db_err(format!("Ошибка фиксации миграции v{}: {}", ver, e)));
                }
                if let Err(e) = tx.commit() {
                    return Ok(db_err(format!("Ошибка commit миграции v{}: {}", ver, e)));
                }
                applied += 1;
            }
            Ok(ok_val(Value::Int(applied)))
        }
        "begin" | "commit" | "rollback" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Db.{} ожидает 1 аргумент (db)", method),
                    span,
                ));
            }
            let id = extract_db_id(&args[0], span)?;
            let Some(conn) = reg.conns.get(&id) else {
                return Ok(db_err(format!("Соединение с БД #{} не найдено", id)));
            };
            let sql = match method {
                "begin" => "BEGIN TRANSACTION;",
                "commit" => "COMMIT;",
                "rollback" => "ROLLBACK;",
                _ => unreachable!(),
            };
            match conn.execute_batch(sql) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(db_err(format!("Ошибка транзакции ({}): {}", method, e))),
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Db.{}'", method),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sqlite_memory_param_query_and_migrate() {
        let mut reg = DbRegistry::new();
        let db = match call_db(
            &mut reg,
            "open",
            vec![Value::String(":memory:".to_string())],
            Span::unknown(),
        )
        .unwrap()
        {
            Value::ResultVal(Ok(v)) => *v,
            other => panic!("unexpected open: {:?}", other),
        };
        let mig = call_db(
            &mut reg,
            "migrate",
            vec![
                db.clone(),
                Value::Array(Rc::new(RefCell::new(vec![Value::String(
                    "CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT);".to_string(),
                )]))),
            ],
            Span::unknown(),
        )
        .unwrap();
        assert_eq!(mig, ok_val(Value::Int(1)));
    }
}
