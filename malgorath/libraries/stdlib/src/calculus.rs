use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;

pub fn call<F>(method: &str, args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Value>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    match method {
        "diff" => diff(args, span, eval_fn),
        "integrate" => integrate(args, span, eval_fn),
        "poly_derivative" => crate::algebra::poly_derivative(args, span),
        "poly_eval" => crate::algebra::poly_eval(args, span),
        "poly_add" => crate::algebra::poly_add(args, span),
        "poly_sub" => crate::algebra::poly_sub(args, span),
        "poly_mul" => crate::algebra::poly_mul(args, span),
        "poly_roots" => crate::algebra::poly_roots(args, span),
        "poly_format" => poly_format(args, span),
        "solve_ode" => solve_ode(args, span, eval_fn),
        "solve_ode_final" => solve_ode_final(args, span, eval_fn),
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Calculus->>{}'", method),
            span,
        )),
    }
}

fn extract_fn_name(val: &Value, span: Span) -> MlgResult<String> {
    match val {
        Value::FuncRef(name) => Ok(name.clone()),
        Value::String(name) => Ok(name.clone()),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидалась ссылка на функцию seal, получено '{}'", other),
            span,
        )),
    }
}

fn diff<F>(args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Value>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    if args.len() != 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Calculus->>diff ожидает 3 аргумента (fn, x, h), получено {}",
                args.len()
            ),
            span,
        ));
    }
    let fn_name = extract_fn_name(&args[0], span)?;
    let x = args[1].as_f64(span)?;
    let h = args[2].as_f64(span)?;
    if h <= 0.0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Шаг дифференцирования h должен быть > 0",
            span,
        ));
    }
    let fm2 = eval_fn(&fn_name, vec![Value::Double(x - 2.0 * h)], span)?.as_f64(span)?;
    let fm1 = eval_fn(&fn_name, vec![Value::Double(x - h)], span)?.as_f64(span)?;
    let fp1 = eval_fn(&fn_name, vec![Value::Double(x + h)], span)?.as_f64(span)?;
    let fp2 = eval_fn(&fn_name, vec![Value::Double(x + 2.0 * h)], span)?.as_f64(span)?;
    let deriv = (fm2 - 8.0 * fm1 + 8.0 * fp1 - fp2) / (12.0 * h);
    Ok(Value::Double(deriv))
}

fn integrate<F>(args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Value>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    if args.len() != 5 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Calculus->>integrate ожидает 5 аргументов (fn, a, b, steps, method), получено {}",
                args.len()
            ),
            span,
        ));
    }
    let fn_name = extract_fn_name(&args[0], span)?;
    let a = args[1].as_f64(span)?;
    let b = args[2].as_f64(span)?;
    let steps = args[3].as_i64(span)?;
    let method = args[4].as_string(span)?;

    if steps <= 0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Число шагов интегрирования должно быть > 0",
            span,
        ));
    }
    let n = steps as usize;
    let h = (b - a) / (n as f64);

    match method.to_lowercase().as_str() {
        "trapezoidal" | "trapezoid" => {
            let fa = eval_fn(&fn_name, vec![Value::Double(a)], span)?.as_f64(span)?;
            let fb = eval_fn(&fn_name, vec![Value::Double(b)], span)?.as_f64(span)?;
            let mut sum = 0.5 * (fa + fb);
            for i in 1..n {
                let xi = a + (i as f64) * h;
                sum += eval_fn(&fn_name, vec![Value::Double(xi)], span)?.as_f64(span)?;
            }
            Ok(Value::Double(sum * h))
        }
        "simpson" => {
            if !n.is_multiple_of(2) {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!(
                        "Метод Симпсона требует чётное число интервалов, получено {}",
                        n
                    ),
                    span,
                ));
            }
            let fa = eval_fn(&fn_name, vec![Value::Double(a)], span)?.as_f64(span)?;
            let fb = eval_fn(&fn_name, vec![Value::Double(b)], span)?.as_f64(span)?;
            let mut sum = fa + fb;
            for i in 1..n {
                let xi = a + (i as f64) * h;
                let yi = eval_fn(&fn_name, vec![Value::Double(xi)], span)?.as_f64(span)?;
                let coeff = if i.is_multiple_of(2) { 2.0 } else { 4.0 };
                sum += coeff * yi;
            }
            Ok(Value::Double(sum * h / 3.0))
        }
        other => Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Неизвестный метод интегрирования '{}': ожидалось 'trapezoidal' или 'simpson'",
                other
            ),
            span,
        )),
    }
}

fn poly_format(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Calculus->>poly_format ожидает 1 аргумент (coeffs)",
            span,
        ));
    }
    let coeffs = args[0].as_f64_vec(span)?;
    let mut terms = Vec::new();
    for (p, &c) in coeffs.iter().enumerate().rev() {
        if c.abs() < 1e-12 {
            continue;
        }
        let term = match p {
            0 => format!("{:.4}", c),
            1 => format!("{:.4}*x", c),
            _ => format!("{:.4}*x^{}", c, p),
        };
        terms.push(term);
    }
    if terms.is_empty() {
        Ok(Value::String("0".to_string()))
    } else {
        Ok(Value::String(terms.join(" + ")))
    }
}

fn run_ode<F>(args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Vec<(f64, f64)>>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    if args.len() != 6 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Calculus->>solve_ode ожидает 6 аргументов (fn, x0, y0, x_end, steps, method), получено {}",
                args.len()
            ),
            span,
        ));
    }
    let fn_name = extract_fn_name(&args[0], span)?;
    let mut x = args[1].as_f64(span)?;
    let mut y = args[2].as_f64(span)?;
    let x_end = args[3].as_f64(span)?;
    let steps = args[4].as_i64(span)?;
    let method = args[5].as_string(span)?;

    if steps <= 0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Число шагов ОДУ должно быть > 0",
            span,
        ));
    }

    let n = steps as usize;
    let h = (x_end - x) / (n as f64);
    let mut points = Vec::with_capacity(n + 1);
    points.push((x, y));

    match method.to_lowercase().as_str() {
        "euler" => {
            for _ in 0..n {
                let slope = eval_fn(&fn_name, vec![Value::Double(x), Value::Double(y)], span)?
                    .as_f64(span)?;
                y += h * slope;
                x += h;
                points.push((x, y));
            }
        }
        "rk4" => {
            for _ in 0..n {
                let k1 = eval_fn(&fn_name, vec![Value::Double(x), Value::Double(y)], span)?
                    .as_f64(span)?;
                let k2 = eval_fn(
                    &fn_name,
                    vec![Value::Double(x + 0.5 * h), Value::Double(y + 0.5 * h * k1)],
                    span,
                )?
                .as_f64(span)?;
                let k3 = eval_fn(
                    &fn_name,
                    vec![Value::Double(x + 0.5 * h), Value::Double(y + 0.5 * h * k2)],
                    span,
                )?
                .as_f64(span)?;
                let k4 = eval_fn(
                    &fn_name,
                    vec![Value::Double(x + h), Value::Double(y + h * k3)],
                    span,
                )?
                .as_f64(span)?;
                y += (h / 6.0) * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
                x += h;
                points.push((x, y));
            }
        }
        other => {
            return Err(Diagnostic::error(
                ErrorKind::MathError,
                format!(
                    "Неизвестный метод ОДУ '{}': ожидалось 'euler' или 'rk4'",
                    other
                ),
                span,
            ));
        }
    }

    Ok(points)
}

fn solve_ode<F>(args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Value>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    let pts = run_ode(args, span, eval_fn)?;
    let vals: Vec<Value> = pts.into_iter().map(|(x, y)| Value::Vector2(x, y)).collect();
    Ok(Value::Array(Rc::new(RefCell::new(vals))))
}

fn solve_ode_final<F>(args: Vec<Value>, span: Span, eval_fn: &mut F) -> MlgResult<Value>
where
    F: FnMut(&str, Vec<Value>, Span) -> MlgResult<Value>,
{
    let pts = run_ode(args, span, eval_fn)?;
    let last_y = pts.last().map(|p| p.1).unwrap_or(0.0);
    Ok(Value::Double(last_y))
}
