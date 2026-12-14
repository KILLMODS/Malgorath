use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use nalgebra::DVector;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

pub fn call(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        // Арифметика, степени, корни, логарифмы, тригонометрия, округление
        "abs" => unary_f64(args, "abs", span, |x| Ok(x.abs())),
        "sqrt" => unary_f64(args, "sqrt", span, |x| {
            if x < 0.0 {
                Err("Квадратный корень определён для неотрицательных чисел".to_string())
            } else {
                Ok(x.sqrt())
            }
        }),
        "pow" => {
            expect_args(&args, 2, "pow", span)?;
            let a = args[0].as_f64(span)?;
            let b = args[1].as_f64(span)?;
            let res = a.powf(b);
            if !res.is_finite() {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Некорректная операция возведения в степень",
                    span,
                ));
            }
            Ok(Value::Double(res))
        }
        "root" => {
            expect_args(&args, 2, "root", span)?;
            let x = args[0].as_f64(span)?;
            let n = args[1].as_f64(span)?;
            if n.abs() < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Степень корня не может быть равна нулю",
                    span,
                ));
            }
            if x < 0.0 && (n.fract().abs() > 1e-9 || (n as i64) % 2 == 0) {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Чётный или дробный корень из отрицательного числа",
                    span,
                ));
            }
            let r = if x < 0.0 {
                -(-x).powf(1.0 / n)
            } else {
                x.powf(1.0 / n)
            };
            Ok(Value::Double(r))
        }
        "ln" => unary_f64(args, "ln", span, |x| {
            if x <= 0.0 {
                Err("Логарифм определён только для x > 0".to_string())
            } else {
                Ok(x.ln())
            }
        }),
        "log" => {
            if args.len() == 1 {
                let x = args[0].as_f64(span)?;
                if x <= 0.0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MathError,
                        "Логарифм определён только для x > 0",
                        span,
                    ));
                }
                Ok(Value::Double(x.log10()))
            } else if args.len() == 2 {
                let x = args[0].as_f64(span)?;
                let base = args[1].as_f64(span)?;
                if x <= 0.0 || base <= 0.0 || (base - 1.0).abs() < 1e-15 {
                    return Err(Diagnostic::error(
                        ErrorKind::MathError,
                        "Логарифм требует x > 0, основание > 0 и основание != 1",
                        span,
                    ));
                }
                Ok(Value::Double(x.log(base)))
            } else {
                Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Algebra->>log ожидает 1 или 2 аргумента (x [, base])",
                    span,
                ))
            }
        }
        "exp" => unary_f64(args, "exp", span, |x| Ok(x.exp())),
        "sin" => unary_f64(args, "sin", span, |x| Ok(x.sin())),
        "cos" => unary_f64(args, "cos", span, |x| Ok(x.cos())),
        "tan" => unary_f64(args, "tan", span, |x| Ok(x.tan())),
        "asin" => unary_f64(args, "asin", span, |x| {
            if !(-1.0..=1.0).contains(&x) {
                Err("asin определён для [-1, 1]".to_string())
            } else {
                Ok(x.asin())
            }
        }),
        "acos" => unary_f64(args, "acos", span, |x| {
            if !(-1.0..=1.0).contains(&x) {
                Err("acos определён для [-1, 1]".to_string())
            } else {
                Ok(x.acos())
            }
        }),
        "atan" => unary_f64(args, "atan", span, |x| Ok(x.atan())),
        "atan2" => {
            expect_args(&args, 2, "atan2", span)?;
            let y = args[0].as_f64(span)?;
            let x = args[1].as_f64(span)?;
            Ok(Value::Double(y.atan2(x)))
        }
        "floor" => unary_f64(args, "floor", span, |x| Ok(x.floor())),
        "ceil" => unary_f64(args, "ceil", span, |x| Ok(x.ceil())),
        "round" => unary_f64(args, "round", span, |x| Ok(x.round())),
        "mod" => {
            expect_args(&args, 2, "mod", span)?;
            let a = args[0].as_i64(span)?;
            let b = args[1].as_i64(span)?;
            if b == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Деление на ноль в Algebra->>mod",
                    span,
                ));
            }
            Ok(Value::Int(a.rem_euclid(b)))
        }
        "divmod" => {
            expect_args(&args, 2, "divmod", span)?;
            let a = args[0].as_i64(span)?;
            let b = args[1].as_i64(span)?;
            if b == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Деление на ноль в Algebra->>divmod",
                    span,
                ));
            }
            Ok(Value::Array(Rc::new(RefCell::new(vec![
                Value::Int(a.div_euclid(b)),
                Value::Int(a.rem_euclid(b)),
            ]))))
        }

        // Теория чисел и комбинаторика
        "fact" | "factorial" => factorial(args, span),
        "gcd" => gcd_call(args, span),
        "lcm" => lcm_call(args, span),
        "is_prime" => is_prime_call(args, span),
        "next_prime" => next_prime_call(args, span),
        "factorize" => factorize_call(args, span),
        "comb" | "ncr" => comb_call(args, span),
        "perm" | "npr" => perm_call(args, span),

        // Уравнения и линейная алгебра
        "solve_linear" | "mat_solve" => solve_linear(args, span),
        "solve_quadratic" => solve_quadratic(args, span),
        "solve_cubic" => solve_cubic(args, span),
        "mat_add" => mat_add(args, span),
        "mat_sub" => mat_sub(args, span),
        "mat_mul" => mat_mul(args, span),
        "mat_transpose" => mat_transpose(args, span),
        "mat_det" => mat_det(args, span),
        "mat_inv" => mat_inv(args, span),
        "mat_rank" => mat_rank(args, span),
        "mat_trace" => mat_trace(args, span),
        "mat_identity" => mat_identity(args, span),
        "mat_eigenvalues" => mat_eigenvalues(args, span),
        "mat_eigenvectors" => mat_eigenvectors(args, span),
        "dot" | "dot2" | "dot3" => dot(args, span),
        "cross" | "cross3" => cross(args, span),
        "norm" | "norm2" | "norm3" => norm(args, span),
        "normalize" => normalize(args, span),

        // Многочлены
        "poly_eval" => poly_eval(args, span),
        "poly_add" => poly_add(args, span),
        "poly_sub" => poly_sub(args, span),
        "poly_mul" => poly_mul(args, span),
        "poly_derivative" => poly_derivative(args, span),
        "poly_roots" => poly_roots(args, span),

        // Обыкновенные дроби [num, den]
        "frac_simplify" => frac_simplify(args, span),
        "frac_add" => frac_bin(args, "frac_add", span, |an, ad, bn, bd| {
            (an * bd + bn * ad, ad * bd)
        }),
        "frac_sub" => frac_bin(args, "frac_sub", span, |an, ad, bn, bd| {
            (an * bd - bn * ad, ad * bd)
        }),
        "frac_mul" => frac_bin(args, "frac_mul", span, |an, ad, bn, bd| (an * bn, ad * bd)),
        "frac_div" => {
            expect_args(&args, 2, "frac_div", span)?;
            let (an, ad) = parse_frac(&args[0], span)?;
            let (bn, bd) = parse_frac(&args[1], span)?;
            if bn == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Деление дроби на ноль",
                    span,
                ));
            }
            let (rn, rd) = simplify_i64(an * bd, ad * bn);
            Ok(Value::Array(Rc::new(RefCell::new(vec![
                Value::Int(rn),
                Value::Int(rd),
            ]))))
        }

        // Длинная целая арифметика (десятичные строки)
        "big_add" => big_op(args, "big_add", span, big_add_impl),
        "big_sub" => big_op(args, "big_sub", span, big_sub_impl),
        "big_mul" => big_op(args, "big_mul", span, big_mul_impl),
        "big_div" => big_div_call(args, span, false),
        "big_mod" => big_div_call(args, span, true),
        "big_pow" => big_pow_call(args, span),
        "big_cmp" => {
            expect_args(&args, 2, "big_cmp", span)?;
            let a = parse_bigint(&args[0].as_string(span)?, span)?;
            let b = parse_bigint(&args[1].as_string(span)?, span)?;
            let ord = cmp_bigint(&a, &b);
            Ok(Value::Int(match ord {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            }))
        }

        // Статистика
        "sum" => stat_sum(args, span),
        "min" => stat_min(args, span),
        "max" => stat_max(args, span),
        "mean" => stat_mean(args, span),
        "median" => stat_median(args, span),
        "variance" => stat_variance(args, span),
        "stddev" => stat_stddev(args, span),

        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Algebra->>{}'", method),
            span,
        )),
    }
}

fn expect_args(args: &[Value], count: usize, name: &str, span: Span) -> MlgResult<()> {
    if args.len() != count {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Algebra->>{} ожидает {} аргумент(ов), получено {}",
                name,
                count,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

fn unary_f64<F>(args: Vec<Value>, name: &str, span: Span, f: F) -> MlgResult<Value>
where
    F: FnOnce(f64) -> Result<f64, String>,
{
    expect_args(&args, 1, name, span)?;
    let x = args[0].as_f64(span)?;
    match f(x) {
        Ok(v) => Ok(Value::Double(v)),
        Err(msg) => Err(Diagnostic::error(ErrorKind::MathError, msg, span)),
    }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn factorial(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "fact", span)?;
    let n = args[0].as_i64(span)?;
    if n < 0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Факториал определён только для неотрицательных целых чисел",
            span,
        ));
    }
    if n > 20 {
        return Err(Diagnostic::error(
            ErrorKind::OverflowError,
            "Факториал > 20! не помещается в i64 (используйте числа до 20)",
            span,
        ));
    }
    let mut acc: i64 = 1;
    for k in 2..=n {
        acc *= k;
    }
    Ok(Value::Int(acc))
}

fn gcd_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "gcd", span)?;
    let a = args[0].as_i64(span)?.unsigned_abs();
    let b = args[1].as_i64(span)?.unsigned_abs();
    Ok(Value::Int(gcd_u64(a, b) as i64))
}

fn lcm_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "lcm", span)?;
    let a = args[0].as_i64(span)?.unsigned_abs();
    let b = args[1].as_i64(span)?.unsigned_abs();
    if a == 0 || b == 0 {
        return Ok(Value::Int(0));
    }
    let g = gcd_u64(a, b);
    let res = (a / g)
        .checked_mul(b)
        .and_then(|v| i64::try_from(v).ok())
        .ok_or_else(|| Diagnostic::error(ErrorKind::OverflowError, "Переполнение НОК", span))?;
    Ok(Value::Int(res))
}

fn is_prime_u64(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    if n == 2 || n == 3 {
        return true;
    }
    if n % 2 == 0 || n % 3 == 0 {
        return false;
    }
    let mut i = 5u64;
    while i.saturating_mul(i) <= n {
        if n % i == 0 || n % (i + 2) == 0 {
            return false;
        }
        i += 6;
    }
    true
}

fn is_prime_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "is_prime", span)?;
    let n = args[0].as_i64(span)?;
    if n < 2 {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(is_prime_u64(n as u64)))
}

fn next_prime_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "next_prime", span)?;
    let n = args[0].as_i64(span)?;
    let mut cand = if n < 2 {
        2u64
    } else {
        (n as u64).saturating_add(1)
    };
    while !is_prime_u64(cand) {
        cand = cand.saturating_add(1);
    }
    Ok(Value::Int(cand as i64))
}

fn factorize_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "factorize", span)?;
    let n = args[0].as_i64(span)?;
    if n < 2 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Разложение на простые множители требует целое число >= 2",
            span,
        ));
    }
    let mut x = n as u64;
    let mut factors = Vec::new();
    while x % 2 == 0 {
        factors.push(Value::Int(2));
        x /= 2;
    }
    let mut d = 3u64;
    while d.saturating_mul(d) <= x {
        while x % d == 0 {
            factors.push(Value::Int(d as i64));
            x /= d;
        }
        d += 2;
    }
    if x > 1 {
        factors.push(Value::Int(x as i64));
    }
    Ok(Value::Array(Rc::new(RefCell::new(factors))))
}

fn comb_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "comb", span)?;
    let n = args[0].as_i64(span)?;
    let k = args[1].as_i64(span)?;
    if n < 0 || k < 0 || k > n {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "comb(n, k) требует 0 <= k <= n",
            span,
        ));
    }
    let k = k.min(n - k) as u128;
    let mut res: u128 = 1;
    for i in 0..k {
        res = res.checked_mul((n as u128) - i).ok_or_else(|| {
            Diagnostic::error(ErrorKind::OverflowError, "Переполнение comb", span)
        })?;
        res /= i + 1;
    }
    let out = i64::try_from(res)
        .map_err(|_| Diagnostic::error(ErrorKind::OverflowError, "Переполнение comb i64", span))?;
    Ok(Value::Int(out))
}

fn perm_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "perm", span)?;
    let n = args[0].as_i64(span)?;
    let k = args[1].as_i64(span)?;
    if n < 0 || k < 0 || k > n {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "perm(n, k) требует 0 <= k <= n",
            span,
        ));
    }
    let mut res: i64 = 1;
    for i in 0..k {
        res = res.checked_mul(n - i).ok_or_else(|| {
            Diagnostic::error(ErrorKind::OverflowError, "Переполнение perm", span)
        })?;
    }
    Ok(Value::Int(res))
}

fn solve_linear(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "solve_linear", span)?;
    let a = args[0].as_dmatrix(span)?;
    let b_vec = args[1].as_f64_vec(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Матрица коэффициентов должна быть квадратной, получено {}x{}",
                a.nrows(),
                a.ncols()
            ),
            span,
        ));
    }
    if a.nrows() != b_vec.len() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Число строк матрицы ({}) не совпадает с длиной вектора правой части ({})",
                a.nrows(),
                b_vec.len()
            ),
            span,
        ));
    }
    let b = DVector::from_vec(b_vec);
    let sol = a.lu().solve(&b).ok_or_else(|| {
        Diagnostic::error(
            ErrorKind::MathError,
            "Линейная система не имеет единственного решения (вырожденная матрица)",
            span,
        )
    })?;
    let out: Vec<Value> = sol.iter().map(|&x| Value::Double(x)).collect();
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

fn solve_quadratic(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "solve_quadratic", span)?;
    let a = args[0].as_f64(span)?;
    let b = args[1].as_f64(span)?;
    let c = args[2].as_f64(span)?;
    if a.abs() < 1e-15 {
        if b.abs() < 1e-15 {
            return Err(Diagnostic::error(
                ErrorKind::MathError,
                "Вырожденное квадратное уравнение (a = 0, b = 0)",
                span,
            ));
        }
        return Ok(Value::Array(Rc::new(RefCell::new(vec![Value::Complex(
            -c / b,
            0.0,
        )]))));
    }
    let disc = b * b - 4.0 * a * c;
    let roots = if disc >= 0.0 {
        let sq = disc.sqrt();
        vec![
            Value::Complex((-b + sq) / (2.0 * a), 0.0),
            Value::Complex((-b - sq) / (2.0 * a), 0.0),
        ]
    } else {
        let sq = (-disc).sqrt() / (2.0 * a);
        let re = -b / (2.0 * a);
        vec![Value::Complex(re, sq), Value::Complex(re, -sq)]
    };
    Ok(Value::Array(Rc::new(RefCell::new(roots))))
}

fn solve_cubic(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "solve_cubic", span)?;
    let a = args[0].as_f64(span)?;
    let b = args[1].as_f64(span)?;
    let c = args[2].as_f64(span)?;
    let d = args[3].as_f64(span)?;
    if a.abs() < 1e-15 {
        return solve_quadratic(
            vec![Value::Double(b), Value::Double(c), Value::Double(d)],
            span,
        );
    }
    let p = (3.0 * a * c - b * b) / (3.0 * a * a);
    let q = (2.0 * b * b * b - 9.0 * a * b * c + 27.0 * a * a * d) / (27.0 * a * a * a);
    let shift = -b / (3.0 * a);
    let disc = (q / 2.0).powi(2) + (p / 3.0).powi(3);

    let roots = if disc > 1e-14 {
        let sqrt_d = disc.sqrt();
        let u = (-q / 2.0 + sqrt_d).cbrt();
        let v = (-q / 2.0 - sqrt_d).cbrt();
        let t1 = u + v;
        let re = -0.5 * (u + v) + shift;
        let im = (3.0_f64.sqrt() / 2.0) * (u - v);
        vec![
            Value::Complex(t1 + shift, 0.0),
            Value::Complex(re, im),
            Value::Complex(re, -im),
        ]
    } else if disc.abs() <= 1e-14 {
        if q.abs() < 1e-14 && p.abs() < 1e-14 {
            vec![
                Value::Complex(shift, 0.0),
                Value::Complex(shift, 0.0),
                Value::Complex(shift, 0.0),
            ]
        } else {
            let u = (-q / 2.0).cbrt();
            vec![
                Value::Complex(2.0 * u + shift, 0.0),
                Value::Complex(-u + shift, 0.0),
                Value::Complex(-u + shift, 0.0),
            ]
        }
    } else {
        let r = (-p / 3.0).sqrt();
        let phi = ((-q / 2.0) / (r * r * r)).clamp(-1.0, 1.0).acos();
        let pi2 = 2.0 * std::f64::consts::PI;
        vec![
            Value::Complex(2.0 * r * (phi / 3.0).cos() + shift, 0.0),
            Value::Complex(2.0 * r * ((phi + pi2) / 3.0).cos() + shift, 0.0),
            Value::Complex(2.0 * r * ((phi + 2.0 * pi2) / 3.0).cos() + shift, 0.0),
        ]
    };
    Ok(Value::Array(Rc::new(RefCell::new(roots))))
}

fn mat_add(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "mat_add", span)?;
    let a = args[0].as_dmatrix(span)?;
    let b = args[1].as_dmatrix(span)?;
    if a.nrows() != b.nrows() || a.ncols() != b.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Несовместимые размеры матриц для сложения: {}x{} и {}x{}",
                a.nrows(),
                a.ncols(),
                b.nrows(),
                b.ncols()
            ),
            span,
        ));
    }
    Ok(Value::from_dmatrix(&(a + b)))
}

fn mat_sub(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "mat_sub", span)?;
    let a = args[0].as_dmatrix(span)?;
    let b = args[1].as_dmatrix(span)?;
    if a.nrows() != b.nrows() || a.ncols() != b.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Несовместимые размеры матриц для вычитания: {}x{} и {}x{}",
                a.nrows(),
                a.ncols(),
                b.nrows(),
                b.ncols()
            ),
            span,
        ));
    }
    Ok(Value::from_dmatrix(&(a - b)))
}

fn mat_mul(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "mat_mul", span)?;
    let a = args[0].as_dmatrix(span)?;
    let b = args[1].as_dmatrix(span)?;
    if a.ncols() != b.nrows() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Несовместимые размеры матриц для умножения: {}x{} * {}x{}",
                a.nrows(),
                a.ncols(),
                b.nrows(),
                b.ncols()
            ),
            span,
        ));
    }
    Ok(Value::from_dmatrix(&(a * b)))
}

fn mat_transpose(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_transpose", span)?;
    let a = args[0].as_dmatrix(span)?;
    Ok(Value::from_dmatrix(&a.transpose()))
}

pub fn mat_det(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_det", span)?;
    let a = args[0].as_dmatrix(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Определитель требует квадратную матрицу, получено {}x{}",
                a.nrows(),
                a.ncols()
            ),
            span,
        ));
    }
    Ok(Value::Double(a.determinant()))
}

pub fn mat_inv(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_inv", span)?;
    let a = args[0].as_dmatrix(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Обращение требует квадратную матрицу",
            span,
        ));
    }
    let inv = a.try_inverse().ok_or_else(|| {
        Diagnostic::error(
            ErrorKind::MathError,
            "Матрица вырождена и не может быть обращена",
            span,
        )
    })?;
    Ok(Value::from_dmatrix(&inv))
}

pub fn mat_rank(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_rank", span)?;
    let a = args[0].as_dmatrix(span)?;
    Ok(Value::Int(a.rank(1e-10) as i64))
}

pub fn mat_trace(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_trace", span)?;
    let a = args[0].as_dmatrix(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "След матрицы определён только для квадратной матрицы",
            span,
        ));
    }
    Ok(Value::Double(a.trace()))
}

pub fn mat_identity(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_identity", span)?;
    let n = args[0].as_i64(span)?;
    if n <= 0 || n > 512 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Размер единичной матрицы должен быть в диапазоне 1..512",
            span,
        ));
    }
    let n = n as usize;
    let m = nalgebra::DMatrix::<f64>::identity(n, n);
    Ok(Value::from_dmatrix(&m))
}

pub fn mat_eigenvalues(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_eigenvalues", span)?;
    let a = args[0].as_dmatrix(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Собственные значения требуют квадратную матрицу",
            span,
        ));
    }
    let eigs = a.complex_eigenvalues();
    let out: Vec<Value> = eigs.iter().map(|c| Value::Complex(c.re, c.im)).collect();
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

pub fn mat_eigenvectors(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "mat_eigenvectors", span)?;
    let a = args[0].as_dmatrix(span)?;
    if a.nrows() != a.ncols() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Собственные векторы требуют квадратную матрицу",
            span,
        ));
    }
    let is_sym = (&a - a.transpose()).norm() < 1e-9;
    if is_sym {
        let eig = a.symmetric_eigen();
        Ok(Value::from_dmatrix(&eig.eigenvectors))
    } else {
        let schur = a.schur();
        let (q, _t) = schur.unpack();
        Ok(Value::from_dmatrix(&q))
    }
}

pub fn dot(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "dot", span)?;
    let u = args[0].as_f64_vec(span)?;
    let v = args[1].as_f64_vec(span)?;
    if u.len() != v.len() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Длины векторов в скалярном произведении не совпадают: {} и {}",
                u.len(),
                v.len()
            ),
            span,
        ));
    }
    let sum: f64 = u.iter().zip(v.iter()).map(|(a, b)| a * b).sum();
    Ok(Value::Double(sum))
}

pub fn cross(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "cross", span)?;
    let (ax, ay, az) = args[0].as_vec3(span)?;
    let (bx, by, bz) = args[1].as_vec3(span)?;
    Ok(Value::Vector3(
        ay * bz - az * by,
        az * bx - ax * bz,
        ax * by - ay * bx,
    ))
}

pub fn norm(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "norm", span)?;
    let u = args[0].as_f64_vec(span)?;
    let n = u.iter().map(|x| x * x).sum::<f64>().sqrt();
    Ok(Value::Double(n))
}

pub fn normalize(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "normalize", span)?;
    match &args[0] {
        Value::Vector2(x, y) => {
            let n = (x * x + y * y).sqrt();
            if n < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Нельзя нормализовать нулевой вектор",
                    span,
                ));
            }
            Ok(Value::Vector2(x / n, y / n))
        }
        Value::Vector3(x, y, z) => {
            let n = (x * x + y * y + z * z).sqrt();
            if n < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Нельзя нормализовать нулевой вектор",
                    span,
                ));
            }
            Ok(Value::Vector3(x / n, y / n, z / n))
        }
        other => {
            let u = other.as_f64_vec(span)?;
            let n = u.iter().map(|x| x * x).sum::<f64>().sqrt();
            if n < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Нельзя нормализовать нулевой вектор",
                    span,
                ));
            }
            let out: Vec<Value> = u.into_iter().map(|x| Value::Double(x / n)).collect();
            Ok(Value::Array(Rc::new(RefCell::new(out))))
        }
    }
}

// Многочлены [c0, c1, c2, ...]
pub fn poly_eval(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "poly_eval", span)?;
    let coeffs = args[0].as_f64_vec(span)?;
    let x = args[1].as_f64(span)?;
    let mut acc = 0.0;
    for &c in coeffs.iter().rev() {
        acc = acc * x + c;
    }
    Ok(Value::Double(acc))
}

pub fn poly_add(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "poly_add", span)?;
    let a = args[0].as_f64_vec(span)?;
    let b = args[1].as_f64_vec(span)?;
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let va = a.get(i).copied().unwrap_or(0.0);
        let vb = b.get(i).copied().unwrap_or(0.0);
        out.push(Value::Double(va + vb));
    }
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

pub fn poly_sub(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "poly_sub", span)?;
    let a = args[0].as_f64_vec(span)?;
    let b = args[1].as_f64_vec(span)?;
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let va = a.get(i).copied().unwrap_or(0.0);
        let vb = b.get(i).copied().unwrap_or(0.0);
        out.push(Value::Double(va - vb));
    }
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

pub fn poly_mul(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "poly_mul", span)?;
    let a = args[0].as_f64_vec(span)?;
    let b = args[1].as_f64_vec(span)?;
    if a.is_empty() || b.is_empty() {
        return Ok(Value::Array(Rc::new(RefCell::new(vec![Value::Double(
            0.0,
        )]))));
    }
    let mut out = vec![0.0; a.len() + b.len() - 1];
    for (i, &ca) in a.iter().enumerate() {
        for (j, &cb) in b.iter().enumerate() {
            out[i + j] += ca * cb;
        }
    }
    Ok(Value::Array(Rc::new(RefCell::new(
        out.into_iter().map(Value::Double).collect(),
    ))))
}

pub fn poly_derivative(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "poly_derivative", span)?;
    let coeffs = args[0].as_f64_vec(span)?;
    if coeffs.len() <= 1 {
        return Ok(Value::Array(Rc::new(RefCell::new(vec![Value::Double(
            0.0,
        )]))));
    }
    let mut deriv = Vec::with_capacity(coeffs.len() - 1);
    for (power, &c) in coeffs.iter().enumerate().skip(1) {
        deriv.push(Value::Double(c * (power as f64)));
    }
    Ok(Value::Array(Rc::new(RefCell::new(deriv))))
}

pub fn poly_roots(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "poly_roots", span)?;
    let mut c = args[0].as_f64_vec(span)?;
    while c.last().is_some_and(|v| v.abs() < 1e-15) {
        c.pop();
    }
    if c.len() <= 1 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Многочлен нулевой степени не имеет корней для нахождения",
            span,
        ));
    }
    if c.len() == 2 {
        return Ok(Value::Array(Rc::new(RefCell::new(vec![Value::Complex(
            -c[0] / c[1],
            0.0,
        )]))));
    }
    if c.len() == 3 {
        return solve_quadratic(
            vec![
                Value::Double(c[2]),
                Value::Double(c[1]),
                Value::Double(c[0]),
            ],
            span,
        );
    }
    if c.len() == 4 {
        return solve_cubic(
            vec![
                Value::Double(c[3]),
                Value::Double(c[2]),
                Value::Double(c[1]),
                Value::Double(c[0]),
            ],
            span,
        );
    }
    // Метод Дюрана-Кернера для степени >= 4
    let deg = c.len() - 1;
    let lead = c[deg];
    let norm: Vec<f64> = c.iter().map(|v| v / lead).collect();
    let mut roots: Vec<(f64, f64)> = (0..deg)
        .map(|k| {
            let ang = 2.0 * std::f64::consts::PI * (k as f64) / (deg as f64) + 0.17;
            (0.9 * ang.cos(), 0.9 * ang.sin())
        })
        .collect();

    for _ in 0..200 {
        let prev = roots.clone();
        let mut max_step = 0.0_f64;
        for i in 0..deg {
            let zi = prev[i];
            let pval = eval_poly_complex(&norm, zi);
            let mut denom = (1.0, 0.0);
            for (j, &zj) in prev.iter().enumerate() {
                if i != j {
                    let diff = (zi.0 - zj.0, zi.1 - zj.1);
                    denom = (
                        denom.0 * diff.0 - denom.1 * diff.1,
                        denom.0 * diff.1 + denom.1 * diff.0,
                    );
                }
            }
            let d2 = denom.0 * denom.0 + denom.1 * denom.1;
            if d2 < 1e-30 {
                continue;
            }
            let delta = (
                (pval.0 * denom.0 + pval.1 * denom.1) / d2,
                (pval.1 * denom.0 - pval.0 * denom.1) / d2,
            );
            roots[i] = (zi.0 - delta.0, zi.1 - delta.1);
            let step = (delta.0 * delta.0 + delta.1 * delta.1).sqrt();
            if step > max_step {
                max_step = step;
            }
        }
        if max_step < 1e-12 {
            break;
        }
    }
    let out: Vec<Value> = roots
        .into_iter()
        .map(|(r, im)| Value::Complex(r, if im.abs() < 1e-10 { 0.0 } else { im }))
        .collect();
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

fn eval_poly_complex(coeffs: &[f64], z: (f64, f64)) -> (f64, f64) {
    let mut acc = (0.0, 0.0);
    for &c in coeffs.iter().rev() {
        acc = (acc.0 * z.0 - acc.1 * z.1 + c, acc.0 * z.1 + acc.1 * z.0);
    }
    acc
}

// Дроби [num, den]
fn parse_frac(v: &Value, span: Span) -> MlgResult<(i64, i64)> {
    match v {
        Value::Array(arr) => {
            let b = arr.borrow();
            if b.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Дробь задаётся массивом из 2 целых чисел [числитель, знаменатель]",
                    span,
                ));
            }
            let num = b[0].as_i64(span)?;
            let den = b[1].as_i64(span)?;
            if den == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Знаменатель дроби не может быть равен нулю",
                    span,
                ));
            }
            Ok(simplify_i64(num, den))
        }
        Value::Vector2(a, b) => {
            let den = *b as i64;
            if den == 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Знаменатель дроби не может быть равен нулю",
                    span,
                ));
            }
            Ok(simplify_i64(*a as i64, den))
        }
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидалась дробь [n, d], получено '{}'", other),
            span,
        )),
    }
}

fn simplify_i64(mut num: i64, mut den: i64) -> (i64, i64) {
    if den < 0 {
        num = -num;
        den = -den;
    }
    if num == 0 {
        return (0, 1);
    }
    let g = gcd_u64(num.unsigned_abs(), den.unsigned_abs()) as i64;
    (num / g, den / g)
}

fn frac_simplify(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let (num, den) = if args.len() == 1 {
        parse_frac(&args[0], span)?
    } else if args.len() == 2 {
        let n = args[0].as_i64(span)?;
        let d = args[1].as_i64(span)?;
        if d == 0 {
            return Err(Diagnostic::error(
                ErrorKind::MathError,
                "Знаменатель дроби не может быть равен нулю",
                span,
            ));
        }
        simplify_i64(n, d)
    } else {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Algebra->>frac_simplify ожидает [num, den] или (num, den)",
            span,
        ));
    };
    Ok(Value::Array(Rc::new(RefCell::new(vec![
        Value::Int(num),
        Value::Int(den),
    ]))))
}

fn frac_bin<F>(args: Vec<Value>, name: &str, span: Span, op: F) -> MlgResult<Value>
where
    F: FnOnce(i64, i64, i64, i64) -> (i64, i64),
{
    expect_args(&args, 2, name, span)?;
    let (an, ad) = parse_frac(&args[0], span)?;
    let (bn, bd) = parse_frac(&args[1], span)?;
    let (rn, rd) = op(an, ad, bn, bd);
    let (sn, sd) = simplify_i64(rn, rd);
    Ok(Value::Array(Rc::new(RefCell::new(vec![
        Value::Int(sn),
        Value::Int(sd),
    ]))))
}

// Длинные целые числа (BigInt в десятичной строке)
#[derive(Clone, Debug)]
struct BigInt {
    neg: bool,
    digits: Vec<u8>, // младший разряд первый (little-endian base 10)
}

impl BigInt {
    fn normalize(mut self) -> Self {
        while self.digits.len() > 1 && self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.len() == 1 && self.digits[0] == 0 {
            self.neg = false;
        }
        self
    }

    fn to_decimal(&self) -> String {
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        for &d in self.digits.iter().rev() {
            s.push((b'0' + d) as char);
        }
        s
    }

    fn is_zero(&self) -> bool {
        self.digits.len() == 1 && self.digits[0] == 0
    }
}

fn parse_bigint(s: &str, span: Span) -> MlgResult<BigInt> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            "Пустая строка для большого целого числа",
            span,
        ));
    }
    let (neg, body) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    };
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Неверный формат большого целого '{}'", s),
            span,
        ));
    }
    let digits: Vec<u8> = body.bytes().rev().map(|b| b - b'0').collect();
    Ok(BigInt { neg, digits }.normalize())
}

fn cmp_abs(a: &[u8], b: &[u8]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for (da, db) in a.iter().rev().zip(b.iter().rev()) {
        if da != db {
            return da.cmp(db);
        }
    }
    Ordering::Equal
}

fn cmp_bigint(a: &BigInt, b: &BigInt) -> Ordering {
    match (a.neg, b.neg) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => cmp_abs(&a.digits, &b.digits),
        (true, true) => cmp_abs(&b.digits, &a.digits),
    }
}

fn add_abs(a: &[u8], b: &[u8]) -> Vec<u8> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n + 1);
    let mut carry = 0u8;
    for i in 0..n {
        let sum = a.get(i).copied().unwrap_or(0) + b.get(i).copied().unwrap_or(0) + carry;
        out.push(sum % 10);
        carry = sum / 10;
    }
    if carry > 0 {
        out.push(carry);
    }
    out
}

fn sub_abs(a: &[u8], b: &[u8]) -> Vec<u8> {
    // Предполагает a >= b
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i16;
    for (i, &da) in a.iter().enumerate() {
        let mut diff = da as i16 - b.get(i).copied().unwrap_or(0) as i16 - borrow;
        if diff < 0 {
            diff += 10;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(diff as u8);
    }
    out
}

fn big_add_impl(a: BigInt, b: BigInt) -> BigInt {
    if a.neg == b.neg {
        BigInt {
            neg: a.neg,
            digits: add_abs(&a.digits, &b.digits),
        }
        .normalize()
    } else {
        match cmp_abs(&a.digits, &b.digits) {
            Ordering::Equal => BigInt {
                neg: false,
                digits: vec![0],
            },
            Ordering::Greater => BigInt {
                neg: a.neg,
                digits: sub_abs(&a.digits, &b.digits),
            }
            .normalize(),
            Ordering::Less => BigInt {
                neg: b.neg,
                digits: sub_abs(&b.digits, &a.digits),
            }
            .normalize(),
        }
    }
}

fn big_sub_impl(a: BigInt, mut b: BigInt) -> BigInt {
    b.neg = !b.neg;
    big_add_impl(a, b)
}

fn big_mul_impl(a: BigInt, b: BigInt) -> BigInt {
    let mut res = vec![0u16; a.digits.len() + b.digits.len()];
    for (i, &da) in a.digits.iter().enumerate() {
        let mut carry = 0u16;
        for (j, &db) in b.digits.iter().enumerate() {
            let cur = res[i + j] + (da as u16) * (db as u16) + carry;
            res[i + j] = cur % 10;
            carry = cur / 10;
        }
        res[i + b.digits.len()] += carry;
    }
    BigInt {
        neg: a.neg ^ b.neg,
        digits: res.into_iter().map(|v| v as u8).collect(),
    }
    .normalize()
}

fn big_divmod_impl(a: &BigInt, b: &BigInt, span: Span) -> MlgResult<(BigInt, BigInt)> {
    if b.is_zero() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Деление большого целого на ноль",
            span,
        ));
    }
    let abs_b = BigInt {
        neg: false,
        digits: b.digits.clone(),
    };
    let mut rem = BigInt {
        neg: false,
        digits: vec![0],
    };
    let mut quot = vec![0u8; a.digits.len()];

    for (idx, &digit) in a.digits.iter().enumerate().rev() {
        if !rem.is_zero() {
            rem.digits.insert(0, digit);
        } else {
            rem.digits[0] = digit;
        }
        rem = rem.normalize();
        let mut qd = 0u8;
        while cmp_abs(&rem.digits, &abs_b.digits) != Ordering::Less {
            rem.digits = sub_abs(&rem.digits, &abs_b.digits);
            rem = rem.normalize();
            qd += 1;
        }
        quot[idx] = qd;
    }
    let q = BigInt {
        neg: a.neg ^ b.neg,
        digits: quot,
    }
    .normalize();
    let r = BigInt {
        neg: a.neg,
        digits: rem.digits,
    }
    .normalize();
    Ok((q, r))
}

fn big_op<F>(args: Vec<Value>, name: &str, span: Span, op: F) -> MlgResult<Value>
where
    F: FnOnce(BigInt, BigInt) -> BigInt,
{
    expect_args(&args, 2, name, span)?;
    let a = parse_bigint(&args[0].as_string(span)?, span)?;
    let b = parse_bigint(&args[1].as_string(span)?, span)?;
    Ok(Value::String(op(a, b).to_decimal()))
}

fn big_div_call(args: Vec<Value>, span: Span, want_mod: bool) -> MlgResult<Value> {
    expect_args(&args, 2, if want_mod { "big_mod" } else { "big_div" }, span)?;
    let a = parse_bigint(&args[0].as_string(span)?, span)?;
    let b = parse_bigint(&args[1].as_string(span)?, span)?;
    let (q, r) = big_divmod_impl(&a, &b, span)?;
    Ok(Value::String(if want_mod {
        r.to_decimal()
    } else {
        q.to_decimal()
    }))
}

fn big_pow_call(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "big_pow", span)?;
    let mut base = parse_bigint(&args[0].as_string(span)?, span)?;
    let exp = args[1].as_i64(span)?;
    if exp < 0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Показатель степени big_pow не может быть отрицательным",
            span,
        ));
    }
    let mut res = BigInt {
        neg: false,
        digits: vec![1],
    };
    let mut e = exp as u64;
    while e > 0 {
        if e & 1 == 1 {
            res = big_mul_impl(res, base.clone());
        }
        e >>= 1;
        if e > 0 {
            base = big_mul_impl(base.clone(), base);
        }
    }
    Ok(Value::String(res.to_decimal()))
}

// Статистика
fn non_empty_vec(args: Vec<Value>, name: &str, span: Span) -> MlgResult<Vec<f64>> {
    expect_args(&args, 1, name, span)?;
    let v = args[0].as_f64_vec(span)?;
    if v.is_empty() {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!("Algebra->>{} требует непустой массив чисел", name),
            span,
        ));
    }
    Ok(v)
}

fn stat_sum(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "sum", span)?;
    let v = args[0].as_f64_vec(span)?;
    Ok(Value::Double(v.iter().sum()))
}

fn stat_min(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let v = non_empty_vec(args, "min", span)?;
    let m = v.into_iter().fold(f64::INFINITY, f64::min);
    Ok(Value::Double(m))
}

fn stat_max(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let v = non_empty_vec(args, "max", span)?;
    let m = v.into_iter().fold(f64::NEG_INFINITY, f64::max);
    Ok(Value::Double(m))
}

fn stat_mean(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let v = non_empty_vec(args, "mean", span)?;
    Ok(Value::Double(v.iter().sum::<f64>() / v.len() as f64))
}

fn stat_median(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let mut v = non_empty_vec(args, "median", span)?;
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let n = v.len();
    let med = if n % 2 == 0 {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    } else {
        v[n / 2]
    };
    Ok(Value::Double(med))
}

fn variance_val(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    v.iter().map(|&x| (x - mean) * (x - mean)).sum::<f64>() / v.len() as f64
}

fn stat_variance(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let v = non_empty_vec(args, "variance", span)?;
    Ok(Value::Double(variance_val(&v)))
}

fn stat_stddev(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    let v = non_empty_vec(args, "stddev", span)?;
    Ok(Value::Double(variance_val(&v).sqrt()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_algebra_number_theory_and_stats() {
        let s = Span::unknown();
        assert_eq!(
            call("fact", vec![Value::Int(6)], s)
                .unwrap()
                .as_i64(s)
                .unwrap(),
            720
        );
        assert_eq!(
            call("gcd", vec![Value::Int(48), Value::Int(18)], s)
                .unwrap()
                .as_i64(s)
                .unwrap(),
            6
        );
        assert_eq!(
            call("lcm", vec![Value::Int(12), Value::Int(18)], s)
                .unwrap()
                .as_i64(s)
                .unwrap(),
            36
        );
        assert!(call("is_prime", vec![Value::Int(97)], s)
            .unwrap()
            .as_bool(s)
            .unwrap());
        assert_eq!(
            call("next_prime", vec![Value::Int(14)], s)
                .unwrap()
                .as_i64(s)
                .unwrap(),
            17
        );
        assert_eq!(
            call("comb", vec![Value::Int(5), Value::Int(2)], s)
                .unwrap()
                .as_i64(s)
                .unwrap(),
            10
        );
        let arr = Value::Array(Rc::new(RefCell::new(vec![
            Value::Double(2.0),
            Value::Double(4.0),
            Value::Double(6.0),
        ])));
        let mean = call("mean", vec![arr], s).unwrap().as_f64(s).unwrap();
        assert!((mean - 4.0).abs() < 1e-12);
    }

    #[test]
    fn test_algebra_bigint_and_fractions() {
        let s = Span::unknown();
        let big = call(
            "big_mul",
            vec![
                Value::String("12345678901234567890".to_string()),
                Value::String("100000000000000000000".to_string()),
            ],
            s,
        )
        .unwrap()
        .as_string(s)
        .unwrap();
        assert_eq!(big, "1234567890123456789000000000000000000000");

        let div0 = call(
            "big_div",
            vec![
                Value::String("42".to_string()),
                Value::String("0".to_string()),
            ],
            s,
        );
        assert!(div0.is_err());

        let f_sum = call(
            "frac_add",
            vec![
                Value::Array(Rc::new(RefCell::new(vec![Value::Int(1), Value::Int(2)]))),
                Value::Array(Rc::new(RefCell::new(vec![Value::Int(1), Value::Int(3)]))),
            ],
            s,
        )
        .unwrap();
        if let Value::Array(arr) = f_sum {
            let b = arr.borrow();
            assert_eq!(b[0].as_i64(s).unwrap(), 5);
            assert_eq!(b[1].as_i64(s).unwrap(), 6);
        } else {
            panic!("expected fraction array");
        }
    }

    #[test]
    fn test_algebra_matrix_rank_and_poly_roots() {
        let s = Span::unknown();
        let m = Value::Matrix {
            rows: 2,
            cols: 2,
            data: vec![1.0, 2.0, 2.0, 4.0],
        };
        assert_eq!(call("mat_rank", vec![m], s).unwrap().as_i64(s).unwrap(), 1);

        let roots = call(
            "poly_roots",
            vec![Value::Array(Rc::new(RefCell::new(vec![
                Value::Double(-1.0),
                Value::Double(0.0),
                Value::Double(1.0),
            ])))],
            s,
        )
        .unwrap();
        if let Value::Array(arr) = roots {
            assert_eq!(arr.borrow().len(), 2);
        } else {
            panic!("expected roots array");
        }
    }
}
