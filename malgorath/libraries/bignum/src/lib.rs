use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use num_bigint::{BigInt, Sign};
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};
use std::str::FromStr;

fn parse_bigint(v: &Value, span: Span) -> MlgResult<BigInt> {
    match v {
        Value::BigNum { kind, raw } if kind == "bigint" => BigInt::from_str(raw.trim()).map_err(|_| {
            Diagnostic::error(ErrorKind::MathError, format!("Некорректное число bigint '{}'", raw), span)
        }),
        Value::String(s) => BigInt::from_str(s.trim()).map_err(|_| {
            Diagnostic::error(ErrorKind::MathError, format!("Некорректное целое число '{}'", s), span)
        }),
        other => Ok(BigInt::from(other.as_i64(span)?)),
    }
}

fn parse_ratio(v: &Value, span: Span) -> MlgResult<BigRational> {
    match v {
        Value::BigNum { kind, raw } if kind == "ratio" => {
            if let Some((a, b)) = raw.split_once('/') {
                let num = BigInt::from_str(a.trim()).map_err(|_| Diagnostic::error(ErrorKind::MathError, "Некорректный числитель ratio", span))?;
                let den = BigInt::from_str(b.trim()).map_err(|_| Diagnostic::error(ErrorKind::MathError, "Некорректный знаменатель ratio", span))?;
                if den.is_zero() {
                    return Err(Diagnostic::error(ErrorKind::MathError, "Знаменатель дроби не может быть нулём", span));
                }
                Ok(BigRational::new(num, den))
            } else {
                let num = BigInt::from_str(raw.trim()).map_err(|_| Diagnostic::error(ErrorKind::MathError, "Некорректное значение ratio", span))?;
                Ok(BigRational::from_integer(num))
            }
        }
        other => Ok(BigRational::from_integer(parse_bigint(other, span)?)),
    }
}

fn parse_decimal(s: &str, span: Span) -> MlgResult<(BigInt, usize)> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(Diagnostic::error(ErrorKind::MathError, "Пустая строка для decimal", span));
    }
    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };
    let combined = format!("{}{}", int_part, frac_part);
    let mut num = BigInt::from_str(if combined.is_empty() { "0" } else { &combined }).map_err(|_| {
        Diagnostic::error(ErrorKind::MathError, format!("Некорректное число decimal '{}'", s), span)
    })?;
    if neg {
        num = -num;
    }
    Ok((num, frac_part.len()))
}

fn format_decimal(mut num: BigInt, scale: usize) -> String {
    if scale == 0 {
        return num.to_string();
    }
    let neg = num.sign() == Sign::Minus;
    if neg {
        num = -num;
    }
    let mut digits = num.to_string();
    if digits.len() <= scale {
        digits = format!("{}{}", "0".repeat(scale - digits.len() + 1), digits);
    }
    let split = digits.len() - scale;
    let frac = digits[split..].trim_end_matches('0');
    let head = &digits[..split];
    let prefix = if neg && (head != "0" || !frac.is_empty()) { "-" } else { "" };
    if frac.is_empty() {
        format!("{}{}", prefix, head)
    } else {
        format!("{}{}.{}", prefix, head, frac)
    }
}

fn is_probable_prime(n: &BigInt) -> bool {
    if n < &BigInt::from(2) {
        return false;
    }
    let small = [2u32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    for p in small {
        let bp = BigInt::from(p);
        if n == &bp {
            return true;
        }
        if (n % &bp).is_zero() {
            return false;
        }
    }
    let mut d = BigInt::from(41);
    while &d * &d <= *n {
        if (n % &d).is_zero() {
            return false;
        }
        d += 2;
        if d > BigInt::from(100_000) {
            break;
        }
    }
    true
}

/// Диспетчер вызовов модуля `BigNum->>...` (bigint, ratio, decimal).
pub fn call_bignum(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "bigint" | "from_string" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>bigint ожидает 1 аргумент", span));
            }
            let b = parse_bigint(&args[0], span)?;
            Ok(Value::BigNum {
                kind: "bigint".to_string(),
                raw: b.to_string(),
            })
        }
        "add" | "sub" | "mul" | "div" | "mod" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("BigNum->>{} ожидает 2 аргумента", method), span));
            }
            let a = parse_bigint(&args[0], span)?;
            let b = parse_bigint(&args[1], span)?;
            let res = match method {
                "add" => a + b,
                "sub" => a - b,
                "mul" => a * b,
                "div" => {
                    if b.is_zero() {
                        return Err(Diagnostic::error(ErrorKind::MathError, "Деление bigint на ноль", span));
                    }
                    a / b
                }
                "mod" => {
                    if b.is_zero() {
                        return Err(Diagnostic::error(ErrorKind::MathError, "Остаток bigint по модулю ноль", span));
                    }
                    a % b
                }
                _ => unreachable!(),
            };
            Ok(Value::BigNum {
                kind: "bigint".to_string(),
                raw: res.to_string(),
            })
        }
        "pow" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>pow ожидает (base, exp)", span));
            }
            let a = parse_bigint(&args[0], span)?;
            let exp = args[1].as_i64(span)?;
            if exp < 0 || exp > 100_000 {
                return Err(Diagnostic::error(ErrorKind::MathError, "Степень BigNum->>pow должна быть 0..100000", span));
            }
            Ok(Value::BigNum {
                kind: "bigint".to_string(),
                raw: a.pow(exp as u32).to_string(),
            })
        }
        "gcd" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>gcd ожидает 2 аргумента", span));
            }
            let mut a = parse_bigint(&args[0], span)?.abs();
            let mut b = parse_bigint(&args[1], span)?.abs();
            while !b.is_zero() {
                let r = &a % &b;
                a = b;
                b = r;
            }
            Ok(Value::BigNum { kind: "bigint".to_string(), raw: a.to_string() })
        }
        "fact" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>fact ожидает 1 аргумент (n)", span));
            }
            let n = args[0].as_i64(span)?;
            if n < 0 || n > 10_000 {
                return Err(Diagnostic::error(ErrorKind::MathError, "Аргумент факториала должен быть 0..10000", span));
            }
            let mut acc = BigInt::one();
            for k in 2..=(n as u64) {
                acc *= k;
            }
            Ok(Value::BigNum { kind: "bigint".to_string(), raw: acc.to_string() })
        }
        "fib" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>fib ожидает 1 аргумент (n)", span));
            }
            let n = args[0].as_i64(span)?;
            if n < 0 || n > 50_000 {
                return Err(Diagnostic::error(ErrorKind::MathError, "Индекс Фибоначчи должен быть 0..50000", span));
            }
            let (mut a, mut b) = (BigInt::zero(), BigInt::one());
            for _ in 0..n {
                let next = &a + &b;
                a = b;
                b = next;
            }
            Ok(Value::BigNum { kind: "bigint".to_string(), raw: a.to_string() })
        }
        "is_prime" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>is_prime ожидает 1 аргумент", span));
            }
            let n = parse_bigint(&args[0], span)?;
            Ok(Value::Bool(is_probable_prime(&n)))
        }
        "ratio" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>ratio ожидает (числитель, знаменатель)", span));
            }
            let num = parse_bigint(&args[0], span)?;
            let den = parse_bigint(&args[1], span)?;
            if den.is_zero() {
                return Err(Diagnostic::error(ErrorKind::MathError, "Знаменатель ratio не может быть нулём", span));
            }
            let r = BigRational::new(num, den);
            Ok(Value::BigNum {
                kind: "ratio".to_string(),
                raw: r.to_string(),
            })
        }
        "ratio_add" | "ratio_sub" | "ratio_mul" | "ratio_div" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("BigNum->>{} ожидает 2 дроби", method), span));
            }
            let a = parse_ratio(&args[0], span)?;
            let b = parse_ratio(&args[1], span)?;
            let r = match method {
                "ratio_add" => a + b,
                "ratio_sub" => a - b,
                "ratio_mul" => a * b,
                "ratio_div" => {
                    if b.is_zero() {
                        return Err(Diagnostic::error(ErrorKind::MathError, "Деление дроби на ноль", span));
                    }
                    a / b
                }
                _ => unreachable!(),
            };
            Ok(Value::BigNum {
                kind: "ratio".to_string(),
                raw: r.to_string(),
            })
        }
        "decimal" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "BigNum->>decimal ожидает строку числа", span));
            }
            let s = args[0].to_string();
            let (n, sc) = parse_decimal(&s, span)?;
            Ok(Value::BigNum {
                kind: "decimal".to_string(),
                raw: format_decimal(n, sc),
            })
        }
        "decimal_add" | "decimal_sub" | "decimal_mul" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("BigNum->>{} ожидает 2 числа decimal", method), span));
            }
            let (na, sa) = parse_decimal(&args[0].to_string(), span)?;
            let (nb, sb) = parse_decimal(&args[1].to_string(), span)?;
            let (res, out_scale) = match method {
                "decimal_add" | "decimal_sub" => {
                    let target = sa.max(sb);
                    let a_scaled = na * BigInt::from(10u32).pow((target - sa) as u32);
                    let b_scaled = nb * BigInt::from(10u32).pow((target - sb) as u32);
                    let sum = if method == "decimal_add" { a_scaled + b_scaled } else { a_scaled - b_scaled };
                    (sum, target)
                }
                "decimal_mul" => (na * nb, sa + sb),
                _ => unreachable!(),
            };
            Ok(Value::BigNum {
                kind: "decimal".to_string(),
                raw: format_decimal(res, out_scale),
            })
        }
        _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'BigNum->>{}'", method), span)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bignum_fact_and_decimal() {
        let f100 = call_bignum("fact", vec![Value::Int(50)], Span::unknown()).unwrap();
        assert!(f100.to_string().starts_with("30414093201713378043612608166064768844377641568960512000000000000"));
        let sum = call_bignum(
            "decimal_add",
            vec![Value::String("0.1".to_string()), Value::String("0.2".to_string())],
            Span::unknown(),
        )
        .unwrap();
        assert_eq!(sum.to_string(), "0.3");
    }
}
