use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use std::cell::RefCell;
use std::f64::consts::PI;
use std::rc::Rc;

pub fn call(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "new" => {
            expect_args(&args, 2, "new", span)?;
            Ok(Value::Complex(args[0].as_f64(span)?, args[1].as_f64(span)?))
        }
        "from_polar" => {
            expect_args(&args, 2, "from_polar", span)?;
            let r = args[0].as_f64(span)?;
            let theta = args[1].as_f64(span)?;
            Ok(Value::Complex(r * theta.cos(), r * theta.sin()))
        }
        "add" => {
            expect_args(&args, 2, "add", span)?;
            let (ar, ai) = args[0].as_complex(span)?;
            let (br, bi) = args[1].as_complex(span)?;
            Ok(Value::Complex(ar + br, ai + bi))
        }
        "sub" => {
            expect_args(&args, 2, "sub", span)?;
            let (ar, ai) = args[0].as_complex(span)?;
            let (br, bi) = args[1].as_complex(span)?;
            Ok(Value::Complex(ar - br, ai - bi))
        }
        "mul" => {
            expect_args(&args, 2, "mul", span)?;
            let (ar, ai) = args[0].as_complex(span)?;
            let (br, bi) = args[1].as_complex(span)?;
            Ok(Value::Complex(ar * br - ai * bi, ar * bi + ai * br))
        }
        "div" => {
            expect_args(&args, 2, "div", span)?;
            let (ar, ai) = args[0].as_complex(span)?;
            let (br, bi) = args[1].as_complex(span)?;
            let denom = br * br + bi * bi;
            if denom < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Деление комплексного числа на ноль",
                    span,
                ));
            }
            Ok(Value::Complex(
                (ar * br + ai * bi) / denom,
                (ai * br - ar * bi) / denom,
            ))
        }
        "neg" => {
            expect_args(&args, 1, "neg", span)?;
            let (r, i) = args[0].as_complex(span)?;
            Ok(Value::Complex(-r, -i))
        }
        "modulus" | "magnitude" => {
            expect_args(&args, 1, method, span)?;
            let (r, i) = args[0].as_complex(span)?;
            Ok(Value::Double((r * r + i * i).sqrt()))
        }
        "argument" | "phase" => {
            expect_args(&args, 1, method, span)?;
            let (r, i) = args[0].as_complex(span)?;
            Ok(Value::Double(i.atan2(r)))
        }
        "to_polar" => {
            expect_args(&args, 1, "to_polar", span)?;
            let (r, i) = args[0].as_complex(span)?;
            Ok(Value::Vector2((r * r + i * i).sqrt(), i.atan2(r)))
        }
        "re" => {
            expect_args(&args, 1, "re", span)?;
            let (r, _) = args[0].as_complex(span)?;
            Ok(Value::Double(r))
        }
        "im" => {
            expect_args(&args, 1, "im", span)?;
            let (_, i) = args[0].as_complex(span)?;
            Ok(Value::Double(i))
        }
        "conj" => {
            expect_args(&args, 1, "conj", span)?;
            let (r, i) = args[0].as_complex(span)?;
            Ok(Value::Complex(r, -i))
        }
        "pow" => {
            expect_args(&args, 2, "pow", span)?;
            let (r, i) = args[0].as_complex(span)?;
            let n = args[1].as_f64(span)?;
            let mag = (r * r + i * i).sqrt();
            if mag < 1e-15 {
                if n <= 0.0 {
                    return Err(Diagnostic::error(
                        ErrorKind::MathError,
                        "Нельзя возвести 0 в неположительную степень",
                        span,
                    ));
                }
                return Ok(Value::Complex(0.0, 0.0));
            }
            let arg = i.atan2(r);
            let new_mag = mag.powf(n);
            let new_arg = arg * n;
            Ok(Value::Complex(
                new_mag * new_arg.cos(),
                new_mag * new_arg.sin(),
            ))
        }
        "sqrt" => {
            expect_args(&args, 1, "sqrt", span)?;
            let (r, i) = args[0].as_complex(span)?;
            let mag = (r * r + i * i).sqrt();
            if mag < 1e-15 {
                return Ok(Value::Complex(0.0, 0.0));
            }
            let re = ((mag + r) * 0.5).max(0.0).sqrt();
            let im_abs = ((mag - r) * 0.5).max(0.0).sqrt();
            let im = if i < 0.0 { -im_abs } else { im_abs };
            Ok(Value::Complex(re, im))
        }
        "exp" => {
            expect_args(&args, 1, "exp", span)?;
            let (r, i) = args[0].as_complex(span)?;
            let er = r.exp();
            Ok(Value::Complex(er * i.cos(), er * i.sin()))
        }
        "ln" => {
            expect_args(&args, 1, "ln", span)?;
            let (r, i) = args[0].as_complex(span)?;
            let mag = (r * r + i * i).sqrt();
            if mag < 1e-15 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Натуральный логарифм нуля не определён",
                    span,
                ));
            }
            Ok(Value::Complex(mag.ln(), i.atan2(r)))
        }
        "fft" => {
            expect_args(&args, 1, "fft", span)?;
            let signal = args[0].as_f64_vec(span)?;
            let n = signal.len();
            if n == 0 {
                return Ok(Value::Array(Rc::new(RefCell::new(Vec::new()))));
            }
            let mut buf: Vec<(f64, f64)> = signal.into_iter().map(|v| (v, 0.0)).collect();
            let out = if n.is_power_of_two() {
                fft_radix2(&buf)
            } else {
                // Точный ДПФ для произвольной длины сигнала
                let mut dft = Vec::with_capacity(n);
                for k in 0..n {
                    let mut sum = (0.0, 0.0);
                    for (t, &(xr, xi)) in buf.iter().enumerate() {
                        let ang = -2.0 * PI * (k as f64) * (t as f64) / (n as f64);
                        let (s, c) = ang.sin_cos();
                        sum.0 += xr * c - xi * s;
                        sum.1 += xr * s + xi * c;
                    }
                    dft.push(sum);
                }
                dft
            };
            buf.clear();
            let vals: Vec<Value> = out
                .into_iter()
                .map(|(r, im)| Value::Complex(r, im))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(vals))))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Complex->>{}'", method),
            span,
        )),
    }
}

fn fft_radix2(input: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let n = input.len();
    if n <= 1 {
        return input.to_vec();
    }
    let mut even = Vec::with_capacity(n / 2);
    let mut odd = Vec::with_capacity(n / 2);
    for (i, &val) in input.iter().enumerate() {
        if i % 2 == 0 {
            even.push(val);
        } else {
            odd.push(val);
        }
    }
    let fe = fft_radix2(&even);
    let fo = fft_radix2(&odd);
    let mut out = vec![(0.0, 0.0); n];
    for k in 0..(n / 2) {
        let ang = -2.0 * PI * (k as f64) / (n as f64);
        let (s, c) = ang.sin_cos();
        let t = (c * fo[k].0 - s * fo[k].1, s * fo[k].0 + c * fo[k].1);
        out[k] = (fe[k].0 + t.0, fe[k].1 + t.1);
        out[k + n / 2] = (fe[k].0 - t.0, fe[k].1 - t.1);
    }
    out
}

fn expect_args(args: &[Value], count: usize, name: &str, span: Span) -> MlgResult<()> {
    if args.len() != count {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Complex->>{} ожидает {} аргумент(ов), получено {}",
                name,
                count,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_complex_ops_and_fft() {
        let s = Span::unknown();
        let z = Value::Complex(3.0, 4.0);
        assert!(
            (call("magnitude", vec![z.clone()], s)
                .unwrap()
                .as_f64(s)
                .unwrap()
                - 5.0)
                .abs()
                < 1e-12
        );
        let sq = call("sqrt", vec![Value::Complex(-1.0, 0.0)], s).unwrap();
        let (sr, si) = sq.as_complex(s).unwrap();
        assert!(sr.abs() < 1e-9 && (si - 1.0).abs() < 1e-9);

        let fft = call(
            "fft",
            vec![Value::Array(Rc::new(RefCell::new(vec![
                Value::Double(1.0),
                Value::Double(1.0),
                Value::Double(1.0),
                Value::Double(1.0),
            ])))],
            s,
        )
        .unwrap();
        if let Value::Array(arr) = fft {
            let b = arr.borrow();
            assert_eq!(b.len(), 4);
            let (r0, _) = b[0].as_complex(s).unwrap();
            assert!((r0 - 4.0).abs() < 1e-9);
        } else {
            panic!("expected fft array");
        }
    }
}
