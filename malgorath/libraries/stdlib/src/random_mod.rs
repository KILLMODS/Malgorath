use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Реестр генераторов псевдослучайных чисел с поддержкой seed.
pub struct RandomRegistry {
    default_rng: ChaCha8Rng,
    next_id: u64,
    generators: HashMap<u64, ChaCha8Rng>,
}

impl Default for RandomRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl RandomRegistry {
    pub fn new() -> Self {
        Self {
            default_rng: ChaCha8Rng::from_entropy(),
            next_id: 1,
            generators: HashMap::new(),
        }
    }
}

fn select_rng<'a>(
    reg: &'a mut RandomRegistry,
    arg: Option<&Value>,
    span: Span,
) -> MlgResult<&'a mut ChaCha8Rng> {
    if let Some(Value::RngHandle(id)) = arg {
        reg.generators.get_mut(id).ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Генератор Random #{} не найден", id),
                span,
            )
        })
    } else {
        Ok(&mut reg.default_rng)
    }
}

/// Диспетчер вызовов модуля `Random. ...` (`Random->>...`).
pub fn call_random(
    reg: &mut RandomRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "seed" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.seed ожидает 1 аргумент (seed: int)",
                    span,
                ));
            }
            let s = args[0].as_i64(span)? as u64;
            reg.default_rng = ChaCha8Rng::seed_from_u64(s);
            Ok(Value::Void)
        }
        "new_seeded" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.new_seeded ожидает 1 аргумент (seed: int)",
                    span,
                ));
            }
            let s = args[0].as_i64(span)? as u64;
            let id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.generators.insert(id, ChaCha8Rng::seed_from_u64(s));
            Ok(Value::RngHandle(id))
        }
        "int" => {
            let (rng_arg, min_idx) = if args.len() == 3 {
                (Some(&args[0]), 1usize)
            } else if args.len() == 2 {
                (None, 0usize)
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.int ожидает (min, max) или (rng, min, max)",
                    span,
                ));
            };
            let min = args[min_idx].as_i64(span)?;
            let max = args[min_idx + 1].as_i64(span)?;
            if min > max {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!(
                        "Random.int: min ({}) не может быть больше max ({})",
                        min, max
                    ),
                    span,
                ));
            }
            let rng = select_rng(reg, rng_arg, span)?;
            Ok(Value::Int(rng.gen_range(min..=max)))
        }
        "double" => {
            let rng_arg = if args.len() == 1 {
                Some(&args[0])
            } else if args.is_empty() {
                None
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.double ожидает 0 аргументов или (rng)",
                    span,
                ));
            };
            let rng = select_rng(reg, rng_arg, span)?;
            Ok(Value::Double(rng.gen::<f64>()))
        }
        "range" => {
            let (rng_arg, min_idx) = if args.len() == 3 {
                (Some(&args[0]), 1usize)
            } else if args.len() == 2 {
                (None, 0usize)
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.range ожидает (min: double, max: double) или (rng, min, max)",
                    span,
                ));
            };
            let min = args[min_idx].as_f64(span)?;
            let max = args[min_idx + 1].as_f64(span)?;
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!("Random.range: некорректные границы [{}, {}]", min, max),
                    span,
                ));
            }
            let rng = select_rng(reg, rng_arg, span)?;
            let val = if (max - min).abs() < f64::EPSILON {
                min
            } else {
                rng.gen_range(min..max)
            };
            Ok(Value::Double(val))
        }
        "bool" => {
            let (rng_arg, prob) = if args.len() == 2 {
                (Some(&args[0]), args[1].as_f64(span)?)
            } else if args.len() == 1 {
                if matches!(args[0], Value::RngHandle(_)) {
                    (Some(&args[0]), 0.5)
                } else {
                    (None, args[0].as_f64(span)?)
                }
            } else if args.is_empty() {
                (None, 0.5)
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.bool ожидает 0..2 аргумента",
                    span,
                ));
            };
            let clamped = prob.clamp(0.0, 1.0);
            let rng = select_rng(reg, rng_arg, span)?;
            Ok(Value::Bool(rng.gen_bool(clamped)))
        }
        "bytes" => {
            let (rng_arg, len) = if args.len() == 2 {
                (Some(&args[0]), args[1].as_i64(span)?)
            } else if args.len() == 1 {
                (None, args[0].as_i64(span)?)
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.bytes ожидает (len) или (rng, len)",
                    span,
                ));
            };
            if !(0..=16 * 1024 * 1024).contains(&len) {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!("Недопустимая длина случайного буфера: {}", len),
                    span,
                ));
            }
            let rng = select_rng(reg, rng_arg, span)?;
            let mut out = vec![0u8; len as usize];
            rng.fill(&mut out[..]);
            Ok(Value::Bytes(Rc::new(RefCell::new(out))))
        }
        "uuid" => {
            let rng_arg = if args.len() == 1 {
                Some(&args[0])
            } else if args.is_empty() {
                None
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.uuid ожидает 0 аргументов или (rng)",
                    span,
                ));
            };
            let rng = select_rng(reg, rng_arg, span)?;
            let mut b = [0u8; 16];
            rng.fill(&mut b);
            b[6] = (b[6] & 0x0F) | 0x40;
            b[8] = (b[8] & 0x3F) | 0x80;
            Ok(Value::String(format!(
                "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                b[0], b[1], b[2], b[3],
                b[4], b[5], b[6], b[7],
                b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
            )))
        }
        "string" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.string ожидает (len [, alphabet])",
                    span,
                ));
            }
            let len = args[0].as_i64(span)?;
            if !(0..=1_000_000).contains(&len) {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!("Недопустимая длина случайной строки: {}", len),
                    span,
                ));
            }
            let alphabet: Vec<char> = if args.len() == 2 {
                let s = args[1].as_string(span)?;
                let chars: Vec<char> = s.chars().collect();
                if chars.is_empty() {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        "Алфавит для Random.string не может быть пустым",
                        span,
                    ));
                }
                chars
            } else {
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
                    .chars()
                    .collect()
            };
            let rng = &mut reg.default_rng;
            let mut out = String::with_capacity(len as usize);
            for _ in 0..len {
                let idx = rng.gen_range(0..alphabet.len());
                out.push(alphabet[idx]);
            }
            Ok(Value::String(out))
        }
        "choice" => {
            let (rng_arg, arr_val) = if args.len() == 2 {
                (Some(&args[0]), &args[1])
            } else if args.len() == 1 {
                (None, &args[0])
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.choice ожидает (array) или (rng, array)",
                    span,
                ));
            };
            let Value::Array(arr) = arr_val else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.choice ожидает array<T>",
                    span,
                ));
            };
            let borrowed = arr.borrow();
            if borrowed.is_empty() {
                return Ok(Value::OptionVal(None));
            }
            let rng = select_rng(reg, rng_arg, span)?;
            let idx = rng.gen_range(0..borrowed.len());
            Ok(Value::OptionVal(Some(Box::new(borrowed[idx].clone()))))
        }
        "sample" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.sample ожидает 2 аргумента (array, count)",
                    span,
                ));
            }
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент Random.sample должен быть array<T>",
                    span,
                ));
            };
            let count = args[1].as_i64(span)?.max(0) as usize;
            let items = arr.borrow();
            let chosen: Vec<Value> = items
                .choose_multiple(&mut reg.default_rng, count.min(items.len()))
                .cloned()
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(chosen))))
        }
        "shuffle" => {
            let (rng_arg, arr_val) = if args.len() == 2 {
                (Some(&args[0]), &args[1])
            } else if args.len() == 1 {
                (None, &args[0])
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.shuffle ожидает (array) или (rng, array)",
                    span,
                ));
            };
            let Value::Array(arr) = arr_val else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Random.shuffle ожидает array<T>",
                    span,
                ));
            };
            let rng = select_rng(reg, rng_arg, span)?;
            let mut items = arr.borrow().clone();
            items.shuffle(rng);
            *arr.borrow_mut() = items.clone();
            Ok(Value::Array(Rc::new(RefCell::new(items))))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Random.{}'", method),
            span,
        )),
    }
}
