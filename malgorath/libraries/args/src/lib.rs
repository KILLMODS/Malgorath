use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Clone, Debug)]
struct ArgOptionSpec {
    long_name: String,
    short_name: Option<String>,
    kind: String, // bool | int | double | string | path
    required: bool,
    default_val: Option<String>,
    env_var: Option<String>,
    help: String,
}

#[derive(Clone, Debug)]
struct ArgPosSpec {
    name: String,
    kind: String,
    required: bool,
    help: String,
}

#[derive(Clone, Debug)]
struct ArgsParser {
    app_name: String,
    description: String,
    options: Vec<ArgOptionSpec>,
    positionals: Vec<ArgPosSpec>,
    subcommands: HashMap<String, String>,
}

#[derive(Default)]
pub struct ArgsRegistry {
    next_id: u64,
    parsers: HashMap<u64, ArgsParser>,
}

impl ArgsRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            parsers: HashMap::new(),
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn args_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "FormatError".to_string(),
        message: msg.into(),
    })))
}

fn extract_id(v: &Value, span: Span) -> MlgResult<u64> {
    v.as_u64(span)
}

fn convert_typed(raw: &str, kind: &str, name: &str) -> Result<Value, String> {
    match kind.to_lowercase().as_str() {
        "int" => raw
            .trim()
            .parse::<i64>()
            .map(Value::Int)
            .map_err(|_| format!("Параметр '{}' ожидает целое число (int), получено '{}'", name, raw)),
        "double" | "float" => raw
            .trim()
            .parse::<f64>()
            .map(Value::Double)
            .map_err(|_| format!("Параметр '{}' ожидает число (double), получено '{}'", name, raw)),
        "bool" => match raw.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "да" => Ok(Value::Bool(true)),
            "false" | "0" | "no" | "нет" => Ok(Value::Bool(false)),
            _ => Err(format!("Параметр '{}' ожидает bool, получено '{}'", name, raw)),
        },
        _ => Ok(Value::String(raw.to_string())),
    }
}

/// Диспетчер вызовов модуля `Args. ...`.
pub fn call_args(
    reg: &mut ArgsRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "new" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.new ожидает (app_name [, description])",
                    span,
                ));
            }
            let app_name = args[0].as_string(span)?;
            let description = args.get(1).map(|v| v.to_string()).unwrap_or_default();
            let id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.parsers.insert(
                id,
                ArgsParser {
                    app_name,
                    description,
                    options: Vec::new(),
                    positionals: Vec::new(),
                    subcommands: HashMap::new(),
                },
            );
            Ok(Value::Int(id as i64))
        }
        "flag" => {
            if args.len() < 3 || args.len() > 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.flag ожидает (parser, long, short [, help])",
                    span,
                ));
            }
            let id = extract_id(&args[0], span)?;
            let long_name = args[1].as_string(span)?;
            let short = args[2].as_string(span)?;
            let help = args.get(3).map(|v| v.to_string()).unwrap_or_default();
            let Some(p) = reg.parsers.get_mut(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            p.options.push(ArgOptionSpec {
                long_name,
                short_name: if short.is_empty() { None } else { Some(short) },
                kind: "bool".to_string(),
                required: false,
                default_val: Some("false".to_string()),
                env_var: None,
                help,
            });
            Ok(Value::Void)
        }
        "option" => {
            if args.len() < 3 || args.len() > 7 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.option ожидает (parser, name, kind [, required [, default [, env_var [, help]]]])",
                    span,
                ));
            }
            let id = extract_id(&args[0], span)?;
            let long_name = args[1].as_string(span)?;
            let kind = args[2].as_string(span)?;
            let required = args.get(3).map(|v| v.as_bool(span)).transpose()?.unwrap_or(false);
            let default_val = args.get(4).and_then(|v| {
                let s = v.to_string();
                if s.is_empty() || matches!(v, Value::OptionVal(None)) {
                    None
                } else {
                    Some(s)
                }
            });
            let env_var = args.get(5).and_then(|v| {
                let s = v.to_string();
                if s.is_empty() { None } else { Some(s) }
            });
            let help = args.get(6).map(|v| v.to_string()).unwrap_or_default();
            let Some(p) = reg.parsers.get_mut(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            p.options.push(ArgOptionSpec {
                long_name,
                short_name: None,
                kind,
                required,
                default_val,
                env_var,
                help,
            });
            Ok(Value::Void)
        }
        "positional" => {
            if args.len() < 2 || args.len() > 5 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.positional ожидает (parser, name [, kind [, required [, help]]])",
                    span,
                ));
            }
            let id = extract_id(&args[0], span)?;
            let name = args[1].as_string(span)?;
            let kind = args.get(2).map(|v| v.to_string()).unwrap_or_else(|| "string".to_string());
            let required = args.get(3).map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            let help = args.get(4).map(|v| v.to_string()).unwrap_or_default();
            let Some(p) = reg.parsers.get_mut(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            p.positionals.push(ArgPosSpec {
                name,
                kind,
                required,
                help,
            });
            Ok(Value::Void)
        }
        "subcommand" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.subcommand ожидает (parser, name [, help])",
                    span,
                ));
            }
            let id = extract_id(&args[0], span)?;
            let name = args[1].as_string(span)?;
            let help = args.get(2).map(|v| v.to_string()).unwrap_or_default();
            let Some(p) = reg.parsers.get_mut(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            p.subcommands.insert(name, help);
            Ok(Value::Void)
        }
        "help" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Args.help ожидает (parser)", span));
            }
            let id = extract_id(&args[0], span)?;
            let Some(p) = reg.parsers.get(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            Ok(Value::String(render_help(p)))
        }
        "parse" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Args.parse ожидает (parser [, argv_array])",
                    span,
                ));
            }
            let id = extract_id(&args[0], span)?;
            let Some(p) = reg.parsers.get(&id).cloned() else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, "Парсер Args не найден", span));
            };
            let argv: Vec<String> = if let Some(Value::Array(arr)) = args.get(1) {
                arr.borrow().iter().map(|v| v.to_string()).collect()
            } else {
                std::env::args().skip(1).collect()
            };
            Ok(parse_with_spec(&p, &argv))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Args.{}'", method),
            span,
        )),
    }
}

fn render_help(p: &ArgsParser) -> String {
    let mut s = format!("Использование: {}", p.app_name);
    if !p.subcommands.is_empty() {
        s.push_str(" <команда>");
    }
    if !p.options.is_empty() {
        s.push_str(" [ОПЦИИ]");
    }
    for pos in &p.positionals {
        if pos.required {
            s.push_str(&format!(" <{}>", pos.name));
        } else {
            s.push_str(&format!(" [{}]", pos.name));
        }
    }
    s.push('\n');
    if !p.description.is_empty() {
        s.push_str(&format!("\n{}\n", p.description));
    }
    if !p.subcommands.is_empty() {
        s.push_str("\nКоманды:\n");
        for (name, help) in &p.subcommands {
            s.push_str(&format!("  {:<16} {}\n", name, help));
        }
    }
    if !p.positionals.is_empty() {
        s.push_str("\nАргументы:\n");
        for pos in &p.positionals {
            s.push_str(&format!("  {:<16} ({}) {}\n", pos.name, pos.kind, pos.help));
        }
    }
    s.push_str("\nОпции:\n  -h, --help       Показать справку\n");
    for opt in &p.options {
        let short_str = opt
            .short_name
            .as_deref()
            .map(|sh| format!("-{}, ", sh))
            .unwrap_or_default();
        s.push_str(&format!(
            "  {}--{:<14} ({}) {}\n",
            short_str, opt.long_name, opt.kind, opt.help
        ));
    }
    s
}

fn parse_with_spec(p: &ArgsParser, argv: &[String]) -> Value {
    let mut out = BTreeMap::new();
    let mut pos_vals: Vec<String> = Vec::new();
    let mut subcommand: Option<String> = None;
    let mut raw_opts: HashMap<String, String> = HashMap::new();

    let mut i = 0usize;
    while i < argv.len() {
        let tok = &argv[i];
        if tok == "-h" || tok == "--help" {
            out.insert("help_requested".to_string(), Value::Bool(true));
            out.insert("help_text".to_string(), Value::String(render_help(p)));
            return ok_val(Value::Map(Rc::new(RefCell::new(out))));
        }
        if let Some(long_part) = tok.strip_prefix("--") {
            let (name, inline_val) = match long_part.split_once('=') {
                Some((k, v)) => (k, Some(v.to_string())),
                None => (long_part, None),
            };
            let Some(spec) = p.options.iter().find(|o| o.long_name == name) else {
                return args_err(format!("Неизвестная опция '--{}'\n{}", name, render_help(p)));
            };
            if spec.kind == "bool" && inline_val.is_none() {
                raw_opts.insert(spec.long_name.clone(), "true".to_string());
            } else if let Some(v) = inline_val {
                raw_opts.insert(spec.long_name.clone(), v);
            } else {
                i += 1;
                if i >= argv.len() {
                    return args_err(format!("Опция '--{}' требует значение", name));
                }
                raw_opts.insert(spec.long_name.clone(), argv[i].clone());
            }
        } else if let Some(short) = tok.strip_prefix('-') {
            if short.is_empty() {
                pos_vals.push(tok.clone());
            } else if let Some(spec) = p
                .options
                .iter()
                .find(|o| o.short_name.as_deref() == Some(short))
            {
                if spec.kind == "bool" {
                    raw_opts.insert(spec.long_name.clone(), "true".to_string());
                } else {
                    i += 1;
                    if i >= argv.len() {
                        return args_err(format!("Флаг '-{}' требует значение", short));
                    }
                    raw_opts.insert(spec.long_name.clone(), argv[i].clone());
                }
            } else {
                return args_err(format!("Неизвестный флаг '-{}'", short));
            }
        } else if subcommand.is_none() && p.subcommands.contains_key(tok) {
            subcommand = Some(tok.clone());
        } else {
            pos_vals.push(tok.clone());
        }
        i += 1;
    }

    for opt in &p.options {
        let raw_opt = raw_opts
            .get(&opt.long_name)
            .cloned()
            .or_else(|| opt.env_var.as_ref().and_then(|e| std::env::var(e).ok()))
            .or_else(|| opt.default_val.clone());
        match raw_opt {
            Some(v) => match convert_typed(&v, &opt.kind, &opt.long_name) {
                Ok(val) => {
                    out.insert(opt.long_name.clone(), val);
                }
                Err(msg) => return args_err(msg),
            },
            None if opt.required => {
                return args_err(format!("Обязательная опция '--{}' не передана", opt.long_name));
            }
            None => {
                out.insert(opt.long_name.clone(), Value::OptionVal(None));
            }
        }
    }

    for (idx, pos) in p.positionals.iter().enumerate() {
        if let Some(raw) = pos_vals.get(idx) {
            match convert_typed(raw, &pos.kind, &pos.name) {
                Ok(val) => {
                    out.insert(pos.name.clone(), val);
                }
                Err(msg) => return args_err(msg),
            }
        } else if pos.required {
            return args_err(format!("Обязательный позиционный аргумент '{}' не указан", pos.name));
        } else {
            out.insert(pos.name.clone(), Value::OptionVal(None));
        }
    }

    out.insert(
        "subcommand".to_string(),
        Value::String(subcommand.unwrap_or_default()),
    );
    out.insert("help_requested".to_string(), Value::Bool(false));
    let rest: Vec<Value> = pos_vals
        .into_iter()
        .skip(p.positionals.len())
        .map(Value::String)
        .collect();
    out.insert("rest".to_string(), Value::Array(Rc::new(RefCell::new(rest))));

    ok_val(Value::Map(Rc::new(RefCell::new(out))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_args_parse_flags_and_positionals() {
        let mut reg = ArgsRegistry::new();
        let pid = call_args(
            &mut reg,
            "new",
            vec![Value::String("tool".into()), Value::String("Тест CLI".into())],
            Span::unknown(),
        )
        .unwrap();
        call_args(
            &mut reg,
            "flag",
            vec![pid.clone(), Value::String("verbose".into()), Value::String("v".into())],
            Span::unknown(),
        )
        .unwrap();
        call_args(
            &mut reg,
            "option",
            vec![
                pid.clone(),
                Value::String("port".into()),
                Value::String("int".into()),
                Value::Bool(false),
                Value::String("8080".into()),
            ],
            Span::unknown(),
        )
        .unwrap();
        let parsed = call_args(
            &mut reg,
            "parse",
            vec![
                pid,
                Value::Array(Rc::new(RefCell::new(vec![
                    Value::String("-v".into()),
                    Value::String("--port".into()),
                    Value::String("9000".into()),
                ]))),
            ],
            Span::unknown(),
        )
        .unwrap();
        assert!(matches!(parsed, Value::ResultVal(Ok(_))));
    }
}
