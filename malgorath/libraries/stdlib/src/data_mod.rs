use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use encoding_rs::Encoding;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use serde_json::Value as JsonValue;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::rc::Rc;

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn data_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "FormatError".to_string(),
        message: msg.into(),
    })))
}

pub fn serde_json_to_value(jv: &JsonValue) -> Value {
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
            let items = arr.iter().map(serde_json_to_value).collect();
            Value::Array(Rc::new(RefCell::new(items)))
        }
        JsonValue::Object(obj) => {
            let mut map = BTreeMap::new();
            for (k, v) in obj {
                map.insert(k.clone(), serde_json_to_value(v));
            }
            Value::Map(Rc::new(RefCell::new(map)))
        }
    }
}

pub fn value_to_serde_json(v: &Value) -> JsonValue {
    match v {
        Value::Void | Value::OptionVal(None) => JsonValue::Null,
        Value::OptionVal(Some(inner)) => value_to_serde_json(inner),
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
            let items = arr.borrow().iter().map(value_to_serde_json).collect();
            JsonValue::Array(items)
        }
        Value::Tuple(items) => JsonValue::Array(items.iter().map(value_to_serde_json).collect()),
        Value::Bytes(bytes) => {
            let items = bytes.borrow().iter().map(|b| JsonValue::from(*b)).collect();
            JsonValue::Array(items)
        }
        Value::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, val) in map.borrow().iter() {
                obj.insert(k.clone(), value_to_serde_json(val));
            }
            JsonValue::Object(obj)
        }
        Value::StructInstance(st) => {
            let b = st.borrow();
            let mut obj = serde_json::Map::new();
            for k in &b.field_order {
                if let Some(val) = b.fields.get(k) {
                    obj.insert(k.clone(), value_to_serde_json(val));
                }
            }
            JsonValue::Object(obj)
        }
        other => JsonValue::String(other.to_string()),
    }
}

fn toml_to_mlg(tv: &toml::Value) -> Value {
    match tv {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => Value::Int(*i),
        toml::Value::Float(f) => Value::Double(*f),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(arr) => {
            Value::Array(Rc::new(RefCell::new(arr.iter().map(toml_to_mlg).collect())))
        }
        toml::Value::Table(tbl) => {
            let mut map = BTreeMap::new();
            for (k, v) in tbl {
                map.insert(k.clone(), toml_to_mlg(v));
            }
            Value::Map(Rc::new(RefCell::new(map)))
        }
    }
}

fn mlg_to_toml(v: &Value) -> toml::Value {
    match v {
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Int(i) | Value::I64(i) => toml::Value::Integer(*i),
        Value::I32(i) => toml::Value::Integer(*i as i64),
        Value::Float(f) => toml::Value::Float(*f as f64),
        Value::Double(d) => toml::Value::Float(*d),
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(arr) => toml::Value::Array(arr.borrow().iter().map(mlg_to_toml).collect()),
        Value::Map(m) => {
            let mut tbl = toml::map::Map::new();
            for (k, val) in m.borrow().iter() {
                if !matches!(val, Value::OptionVal(None) | Value::Void) {
                    tbl.insert(k.clone(), mlg_to_toml(val));
                }
            }
            toml::Value::Table(tbl)
        }
        other => toml::Value::String(other.to_string()),
    }
}

fn yaml_to_mlg(yv: &serde_yaml::Value) -> Value {
    match yv {
        serde_yaml::Value::Null => Value::OptionVal(None),
        serde_yaml::Value::Bool(b) => Value::Bool(*b),
        serde_yaml::Value::Number(n) => {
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
        serde_yaml::Value::String(s) => Value::String(s.clone()),
        serde_yaml::Value::Sequence(seq) => {
            Value::Array(Rc::new(RefCell::new(seq.iter().map(yaml_to_mlg).collect())))
        }
        serde_yaml::Value::Mapping(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                let ks = match k {
                    serde_yaml::Value::String(s) => s.clone(),
                    other => serde_yaml::to_string(other).unwrap_or_default().trim().to_string(),
                };
                out.insert(ks, yaml_to_mlg(v));
            }
            Value::Map(Rc::new(RefCell::new(out)))
        }
        serde_yaml::Value::Tagged(t) => yaml_to_mlg(&t.value),
    }
}

fn parse_ini_str(raw: &str) -> Result<Value, String> {
    let mut root: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut current_section = "default".to_string();
    root.insert(current_section.clone(), BTreeMap::new());

    for (idx, raw_line) in raw.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            current_section = line[1..line.len() - 1].trim().to_string();
            root.entry(current_section.clone()).or_default();
        } else if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().trim_matches('"').to_string();
            root.entry(current_section.clone())
                .or_default()
                .insert(key, Value::String(val));
        } else {
            return Err(format!("Ошибка INI в строке {}: ожидалась секция [...] или ключ=значение", idx + 1));
        }
    }

    let mut out = BTreeMap::new();
    for (sec, kvs) in root {
        if sec == "default" && kvs.is_empty() {
            continue;
        }
        out.insert(sec, Value::Map(Rc::new(RefCell::new(kvs))));
    }
    Ok(Value::Map(Rc::new(RefCell::new(out))))
}

fn write_ini_val(val: &Value) -> String {
    let mut out = String::new();
    if let Value::Map(top) = val {
        for (sec, sec_val) in top.borrow().iter() {
            if let Value::Map(inner) = sec_val {
                out.push_str(&format!("[{}]\n", sec));
                for (k, v) in inner.borrow().iter() {
                    out.push_str(&format!("{} = {}\n", k, v));
                }
                out.push('\n');
            } else {
                out.push_str(&format!("{} = {}\n", sec, sec_val));
            }
        }
    }
    out
}

fn parse_csv_str(raw: &str, delim: u8, quote: u8, has_headers: bool) -> Result<Value, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .quote(quote)
        .has_headers(has_headers)
        .from_reader(raw.as_bytes());

    if has_headers {
        let headers = rdr
            .headers()
            .map_err(|e| format!("Ошибка заголовков CSV: {}", e))?
            .clone();
        let mut rows = Vec::new();
        for (idx, rec) in rdr.records().enumerate() {
            let rec = rec.map_err(|e| format!("Ошибка CSV в строке {}: {}", idx + 2, e))?;
            let mut map = BTreeMap::new();
            for (col_idx, field) in rec.iter().enumerate() {
                let h = headers
                    .get(col_idx)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("col_{}", col_idx));
                map.insert(h, Value::String(field.to_string()));
            }
            rows.push(Value::Map(Rc::new(RefCell::new(map))));
        }
        Ok(Value::Array(Rc::new(RefCell::new(rows))))
    } else {
        let mut rows = Vec::new();
        for (idx, rec) in rdr.records().enumerate() {
            let rec = rec.map_err(|e| format!("Ошибка CSV в строке {}: {}", idx + 1, e))?;
            let row: Vec<Value> = rec.iter().map(|s| Value::String(s.to_string())).collect();
            rows.push(Value::Array(Rc::new(RefCell::new(row))));
        }
        Ok(Value::Array(Rc::new(RefCell::new(rows))))
    }
}

fn write_csv_val(val: &Value, delim: u8) -> Result<String, String> {
    let Value::Array(rows) = val else {
        return Err("Data->>write_csv ожидает массив записей (array<map> или array<array>)".to_string());
    };
    let rb = rows.borrow();
    if rb.is_empty() {
        return Ok(String::new());
    }
    let mut wtr = csv::WriterBuilder::new()
        .delimiter(delim)
        .from_writer(Vec::new());

    match &rb[0] {
        Value::Map(first_map) => {
            let headers: Vec<String> = first_map.borrow().keys().cloned().collect();
            wtr.write_record(&headers)
                .map_err(|e| format!("Ошибка записи заголовков CSV: {}", e))?;
            for row in rb.iter() {
                if let Value::Map(m) = row {
                    let mb = m.borrow();
                    let vals: Vec<String> = headers
                        .iter()
                        .map(|h| mb.get(h).map(|v| v.to_string()).unwrap_or_default())
                        .collect();
                    wtr.write_record(&vals)
                        .map_err(|e| format!("Ошибка записи строки CSV: {}", e))?;
                }
            }
        }
        _ => {
            for row in rb.iter() {
                if let Value::Array(cols) = row {
                    let vals: Vec<String> = cols.borrow().iter().map(|v| v.to_string()).collect();
                    wtr.write_record(&vals)
                        .map_err(|e| format!("Ошибка записи строки CSV: {}", e))?;
                }
            }
        }
    }

    let bytes = wtr
        .into_inner()
        .map_err(|e| format!("Ошибка финализации CSV: {}", e))?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

#[derive(Default)]
struct XmlNode {
    tag: String,
    attrs: BTreeMap<String, String>,
    text: String,
    children: Vec<XmlNode>,
}

impl XmlNode {
    fn to_mlg(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("tag".to_string(), Value::String(self.tag.clone()));
        let mut attr_map = BTreeMap::new();
        for (k, v) in &self.attrs {
            attr_map.insert(k.clone(), Value::String(v.clone()));
        }
        m.insert("attrs".to_string(), Value::Map(Rc::new(RefCell::new(attr_map))));
        m.insert("text".to_string(), Value::String(self.text.clone()));
        let ch: Vec<Value> = self.children.iter().map(XmlNode::to_mlg).collect();
        m.insert("children".to_string(), Value::Array(Rc::new(RefCell::new(ch))));
        Value::Map(Rc::new(RefCell::new(m)))
    }
}

fn parse_xml_str(raw: &str) -> Result<Value, String> {
    let mut reader = Reader::from_str(raw);
    reader.config_mut().trim_text(true);
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut roots: Vec<XmlNode> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let mut attrs = BTreeMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
                    let v = String::from_utf8_lossy(&a.value).to_string();
                    attrs.insert(k, v);
                }
                stack.push(XmlNode {
                    tag,
                    attrs,
                    text: String::new(),
                    children: Vec::new(),
                });
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let mut attrs = BTreeMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
                    let v = String::from_utf8_lossy(&a.value).to_string();
                    attrs.insert(k, v);
                }
                let node = XmlNode {
                    tag,
                    attrs,
                    text: String::new(),
                    children: Vec::new(),
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    roots.push(node);
                }
            }
            Ok(Event::Text(e)) => {
                let txt = String::from_utf8_lossy(e.as_ref()).to_string();
                if let Some(cur) = stack.last_mut() {
                    if !cur.text.is_empty() {
                        cur.text.push(' ');
                    }
                    cur.text.push_str(txt.trim());
                }
            }
            Ok(Event::End(_)) => {
                if let Some(finished) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(finished);
                    } else {
                        roots.push(finished);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(format!(
                    "Ошибка разбора XML на позиции {}: {}",
                    reader.error_position(),
                    e
                ))
            }
            _ => {}
        }
        buf.clear();
    }

    if roots.len() == 1 {
        Ok(roots[0].to_mlg())
    } else {
        Ok(Value::Array(Rc::new(RefCell::new(
            roots.iter().map(XmlNode::to_mlg).collect(),
        ))))
    }
}

fn write_xml_node(writer: &mut Writer<Cursor<Vec<u8>>>, val: &Value) -> Result<(), String> {
    let Value::Map(m) = val else {
        return Err("Ожидалась XML-структура map{tag, attrs, text, children}".to_string());
    };
    let b = m.borrow();
    let tag = b
        .get("tag")
        .map(|v| v.to_string())
        .unwrap_or_else(|| "node".to_string());
    let mut start = BytesStart::new(tag.as_str());
    if let Some(Value::Map(attrs)) = b.get("attrs") {
        for (k, v) in attrs.borrow().iter() {
            start.push_attribute((k.as_str(), v.to_string().as_str()));
        }
    }
    writer
        .write_event(Event::Start(start))
        .map_err(|e| format!("Ошибка записи XML: {}", e))?;
    if let Some(t) = b.get("text") {
        let s = t.to_string();
        if !s.is_empty() {
            writer
                .write_event(Event::Text(BytesText::new(&s)))
                .map_err(|e| format!("Ошибка записи текста XML: {}", e))?;
        }
    }
    if let Some(Value::Array(ch)) = b.get("children") {
        for c in ch.borrow().iter() {
            write_xml_node(writer, c)?;
        }
    }
    writer
        .write_event(Event::End(BytesEnd::new(tag.as_str())))
        .map_err(|e| format!("Ошибка закрытия тега XML: {}", e))?;
    Ok(())
}

fn query_xml_nodes(val: &Value, path_parts: &[&str], out: &mut Vec<Value>) {
    if path_parts.is_empty() {
        return;
    }
    if let Value::Map(m) = val {
        let b = m.borrow();
        let tag = b.get("tag").map(|v| v.to_string()).unwrap_or_default();
        if tag == path_parts[0] {
            if path_parts.len() == 1 {
                out.push(val.clone());
            } else if let Some(Value::Array(ch)) = b.get("children") {
                for c in ch.borrow().iter() {
                    query_xml_nodes(c, &path_parts[1..], out);
                }
            }
            return;
        }
        if let Some(Value::Array(ch)) = b.get("children") {
            for c in ch.borrow().iter() {
                query_xml_nodes(c, path_parts, out);
            }
        }
    }
}

fn read_text_with_encoding(path: &str, enc_name: Option<&str>) -> Result<String, String> {
    let raw = fs::read(path).map_err(|e| format!("Не удалось прочитать файл '{}': {}", path, e))?;
    if let Some(name) = enc_name {
        if let Some(enc) = Encoding::for_label(name.as_bytes()) {
            let (cow, _, _) = enc.decode(&raw);
            return Ok(cow.into_owned());
        }
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// Диспетчер вызовов модуля `Data->>...` (JSON, CSV, TOML, INI, XML, YAML и конвертация).
pub fn call_data(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "json_parse" | "parse_json" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>parse_json ожидает 1 аргумент (json_str)",
                    span,
                ));
            }
            let raw = args[0].as_string(span)?;
            match serde_json::from_str::<JsonValue>(&raw) {
                Ok(parsed) => Ok(ok_val(serde_json_to_value(&parsed))),
                Err(e) => Ok(data_err(format!("Ошибка разбора JSON: {}", e))),
            }
        }
        "json_stringify" | "write_json" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>write_json ожидает 1 аргумент",
                    span,
                ));
            }
            let jv = value_to_serde_json(&args[0]);
            match serde_json::to_string(&jv) {
                Ok(s) => Ok(Value::String(s)),
                Err(e) => Err(Diagnostic::error(
                    ErrorKind::FormatError,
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
            let jv = value_to_serde_json(&args[0]);
            match serde_json::to_string_pretty(&jv) {
                Ok(s) => Ok(Value::String(s)),
                Err(e) => Err(Diagnostic::error(
                    ErrorKind::FormatError,
                    format!("Ошибка форматирования JSON: {}", e),
                    span,
                )),
            }
        }
        "read_json" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>read_json ожидает (path)", span));
            }
            let path = args[0].as_string(span)?;
            match read_text_with_encoding(&path, None)
                .and_then(|s| serde_json::from_str::<JsonValue>(&s).map_err(|e| format!("Ошибка JSON '{}': {}", path, e)))
            {
                Ok(v) => Ok(ok_val(serde_json_to_value(&v))),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_json_file" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_json_file ожидает (path, value)", span));
            }
            let path = args[0].as_string(span)?;
            let text = serde_json::to_string_pretty(&value_to_serde_json(&args[1]))
                .map_err(|e| Diagnostic::error(ErrorKind::FormatError, e.to_string(), span))?;
            match fs::write(&path, text) {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(data_err(format!("Ошибка записи JSON '{}': {}", path, e))),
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
            let mut cur = value_to_serde_json(&args[0]);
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
            Ok(Value::OptionVal(Some(Box::new(serde_json_to_value(&cur)))))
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
        "parse_csv" => {
            if args.is_empty() || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>parse_csv ожидает (csv_str [, delimiter [, has_headers [, quote]]])",
                    span,
                ));
            }
            let raw = args[0].as_string(span)?;
            let delim = if args.len() >= 2 {
                args[1].as_string(span)?.as_bytes().first().copied().unwrap_or(b',')
            } else {
                b','
            };
            let has_headers = if args.len() >= 3 {
                args[2].as_bool(span)?
            } else {
                true
            };
            let quote = if args.len() >= 4 {
                args[3].as_string(span)?.as_bytes().first().copied().unwrap_or(b'"')
            } else {
                b'"'
            };
            match parse_csv_str(&raw, delim, quote, has_headers) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_csv" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>write_csv ожидает (rows [, delimiter])",
                    span,
                ));
            }
            let delim = if args.len() == 2 {
                args[1].as_string(span)?.as_bytes().first().copied().unwrap_or(b',')
            } else {
                b','
            };
            match write_csv_val(&args[0], delim) {
                Ok(s) => Ok(ok_val(Value::String(s))),
                Err(e) => Ok(data_err(e)),
            }
        }
        "read_csv" => {
            if args.is_empty() || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>read_csv ожидает (path [, delimiter [, encoding]])",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let delim = if args.len() >= 2 {
                args[1].as_string(span)?.as_bytes().first().copied().unwrap_or(b',')
            } else {
                b','
            };
            let enc = if args.len() == 3 {
                Some(args[2].as_string(span)?)
            } else {
                None
            };
            match read_text_with_encoding(&path, enc.as_deref())
                .and_then(|s| parse_csv_str(&s, delim, b'"', true))
            {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_csv_file" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>write_csv_file ожидает (path, rows [, delimiter])",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let delim = if args.len() == 3 {
                args[2].as_string(span)?.as_bytes().first().copied().unwrap_or(b',')
            } else {
                b','
            };
            match write_csv_val(&args[1], delim) {
                Ok(s) => match fs::write(&path, s) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(data_err(format!("Ошибка записи CSV '{}': {}", path, e))),
                },
                Err(e) => Ok(data_err(e)),
            }
        }
        "parse_toml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>parse_toml ожидает (toml_str)", span));
            }
            let raw = args[0].as_string(span)?;
            match raw.parse::<toml::Value>() {
                Ok(tv) => Ok(ok_val(toml_to_mlg(&tv))),
                Err(e) => Ok(data_err(format!("Ошибка разбора TOML: {}", e))),
            }
        }
        "write_toml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_toml ожидает (map)", span));
            }
            match toml::to_string_pretty(&mlg_to_toml(&args[0])) {
                Ok(s) => Ok(ok_val(Value::String(s))),
                Err(e) => Ok(data_err(format!("Ошибка сериализации TOML: {}", e))),
            }
        }
        "read_toml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>read_toml ожидает (path)", span));
            }
            let path = args[0].as_string(span)?;
            match read_text_with_encoding(&path, None)
                .and_then(|s| s.parse::<toml::Value>().map_err(|e| format!("Ошибка TOML '{}': {}", path, e)))
            {
                Ok(v) => Ok(ok_val(toml_to_mlg(&v))),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_toml_file" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_toml_file ожидает (path, value)", span));
            }
            let path = args[0].as_string(span)?;
            match toml::to_string_pretty(&mlg_to_toml(&args[1])) {
                Ok(s) => match fs::write(&path, s) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(data_err(format!("Ошибка записи TOML '{}': {}", path, e))),
                },
                Err(e) => Ok(data_err(format!("Ошибка сериализации TOML: {}", e))),
            }
        }
        "parse_ini" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>parse_ini ожидает (ini_str)", span));
            }
            match parse_ini_str(&args[0].as_string(span)?) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_ini" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_ini ожидает (map)", span));
            }
            Ok(Value::String(write_ini_val(&args[0])))
        }
        "read_ini" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>read_ini ожидает (path)", span));
            }
            let path = args[0].as_string(span)?;
            match read_text_with_encoding(&path, None).and_then(|s| parse_ini_str(&s)) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_ini_file" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_ini_file ожидает (path, map)", span));
            }
            let path = args[0].as_string(span)?;
            match fs::write(&path, write_ini_val(&args[1])) {
                Ok(_) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(data_err(format!("Ошибка записи INI '{}': {}", path, e))),
            }
        }
        "parse_xml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>parse_xml ожидает (xml_str)", span));
            }
            match parse_xml_str(&args[0].as_string(span)?) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_xml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_xml ожидает (xml_node_map)", span));
            }
            let mut writer = Writer::new_with_indent(Cursor::new(Vec::new()), b' ', 2);
            match write_xml_node(&mut writer, &args[0]) {
                Ok(_) => Ok(ok_val(Value::String(
                    String::from_utf8_lossy(&writer.into_inner().into_inner()).to_string(),
                ))),
                Err(e) => Ok(data_err(e)),
            }
        }
        "xml_query" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>xml_query ожидает (xml_node, path)", span));
            }
            let path = args[1].as_string(span)?;
            let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            let mut out = Vec::new();
            query_xml_nodes(&args[0], &parts, &mut out);
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
        "read_xml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>read_xml ожидает (path)", span));
            }
            let path = args[0].as_string(span)?;
            match read_text_with_encoding(&path, None).and_then(|s| parse_xml_str(&s)) {
                Ok(v) => Ok(ok_val(v)),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_xml_file" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_xml_file ожидает (path, xml_node)", span));
            }
            let path = args[0].as_string(span)?;
            let mut writer = Writer::new_with_indent(Cursor::new(Vec::new()), b' ', 2);
            match write_xml_node(&mut writer, &args[1]) {
                Ok(_) => {
                    let bytes = writer.into_inner().into_inner();
                    match fs::write(&path, bytes) {
                        Ok(_) => Ok(ok_val(Value::Void)),
                        Err(e) => Ok(data_err(format!("Ошибка записи XML '{}': {}", path, e))),
                    }
                }
                Err(e) => Ok(data_err(e)),
            }
        }
        "parse_yaml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>parse_yaml ожидает (yaml_str)", span));
            }
            let raw = args[0].as_string(span)?;
            match serde_yaml::from_str::<serde_yaml::Value>(&raw) {
                Ok(yv) => Ok(ok_val(yaml_to_mlg(&yv))),
                Err(e) => Ok(data_err(format!("Ошибка разбора YAML: {}", e))),
            }
        }
        "write_yaml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_yaml ожидает (value)", span));
            }
            let jv = value_to_serde_json(&args[0]);
            match serde_yaml::to_string(&jv) {
                Ok(s) => Ok(ok_val(Value::String(s))),
                Err(e) => Ok(data_err(format!("Ошибка сериализации YAML: {}", e))),
            }
        }
        "read_yaml" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>read_yaml ожидает (path)", span));
            }
            let path = args[0].as_string(span)?;
            match read_text_with_encoding(&path, None)
                .and_then(|s| serde_yaml::from_str::<serde_yaml::Value>(&s).map_err(|e| format!("Ошибка YAML '{}': {}", path, e)))
            {
                Ok(v) => Ok(ok_val(yaml_to_mlg(&v))),
                Err(e) => Ok(data_err(e)),
            }
        }
        "write_yaml_file" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>write_yaml_file ожидает (path, value)", span));
            }
            let path = args[0].as_string(span)?;
            let jv = value_to_serde_json(&args[1]);
            match serde_yaml::to_string(&jv) {
                Ok(s) => match fs::write(&path, s) {
                    Ok(_) => Ok(ok_val(Value::Void)),
                    Err(e) => Ok(data_err(format!("Ошибка записи YAML '{}': {}", path, e))),
                },
                Err(e) => Ok(data_err(format!("Ошибка сериализации YAML: {}", e))),
            }
        }
        "pretty" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Data->>pretty ожидает (format, value)", span));
            }
            let fmt = args[0].as_string(span)?.to_ascii_lowercase();
            match fmt.as_str() {
                "json" => serde_json::to_string_pretty(&value_to_serde_json(&args[1]))
                    .map(|s| ok_val(Value::String(s)))
                    .map_err(|e| Diagnostic::error(ErrorKind::FormatError, e.to_string(), span)),
                "toml" => Ok(match toml::to_string_pretty(&mlg_to_toml(&args[1])) {
                    Ok(s) => ok_val(Value::String(s)),
                    Err(e) => data_err(e.to_string()),
                }),
                "yaml" => Ok(match serde_yaml::to_string(&value_to_serde_json(&args[1])) {
                    Ok(s) => ok_val(Value::String(s)),
                    Err(e) => data_err(e.to_string()),
                }),
                "ini" => Ok(ok_val(Value::String(write_ini_val(&args[1])))),
                other => Ok(data_err(format!("Неизвестный формат pretty: '{}'", other))),
            }
        }
        "convert" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Data->>convert ожидает (text_or_value, from_format, to_format)",
                    span,
                ));
            }
            let from_fmt = args[1].as_string(span)?.to_ascii_lowercase();
            let to_fmt = args[2].as_string(span)?.to_ascii_lowercase();
            let parsed_res: Result<Value, String> = match (&args[0], from_fmt.as_str()) {
                (Value::String(s), "json") => serde_json::from_str::<JsonValue>(s)
                    .map(|v| serde_json_to_value(&v))
                    .map_err(|e| e.to_string()),
                (Value::String(s), "yaml") => serde_yaml::from_str::<serde_yaml::Value>(s)
                    .map(|v| yaml_to_mlg(&v))
                    .map_err(|e| e.to_string()),
                (Value::String(s), "toml") => s
                    .parse::<toml::Value>()
                    .map(|v| toml_to_mlg(&v))
                    .map_err(|e| e.to_string()),
                (Value::String(s), "ini") => parse_ini_str(s),
                (Value::String(s), "csv") => parse_csv_str(s, b',', b'"', true),
                (Value::String(s), "xml") => parse_xml_str(s),
                (v, _) => Ok(v.clone()),
            };
            let val = match parsed_res {
                Ok(v) => v,
                Err(e) => return Ok(data_err(e)),
            };
            let out_res: Result<String, String> = match to_fmt.as_str() {
                "json" => serde_json::to_string_pretty(&value_to_serde_json(&val)).map_err(|e| e.to_string()),
                "yaml" => serde_yaml::to_string(&value_to_serde_json(&val)).map_err(|e| e.to_string()),
                "toml" => toml::to_string_pretty(&mlg_to_toml(&val)).map_err(|e| e.to_string()),
                "ini" => Ok(write_ini_val(&val)),
                "csv" => write_csv_val(&val, b','),
                "xml" => {
                    let mut writer = Writer::new_with_indent(Cursor::new(Vec::new()), b' ', 2);
                    write_xml_node(&mut writer, &val)
                        .map(|_| String::from_utf8_lossy(&writer.into_inner().into_inner()).to_string())
                }
                other => Err(format!("Неизвестный целевой формат '{}'", other)),
            };
            match out_res {
                Ok(s) => Ok(ok_val(Value::String(s))),
                Err(e) => Ok(data_err(e)),
            }
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Data->>{}'", method),
            span,
        )),
    }
}
