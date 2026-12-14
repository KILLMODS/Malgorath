use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::Value;
use std::cell::RefCell;
use std::f64::consts::PI;
use std::rc::Rc;

pub fn call(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    match method {
        "distance2d" => distance2d(args, span),
        "distance3d" => distance3d(args, span),
        "distance_point_segment" => distance_point_segment(args, span),
        "mid_point2d" => mid_point2d(args, span),
        "mid_point3d" => mid_point3d(args, span),
        "dot2d" => dot2d(args, span),
        "dot3d" => dot3d(args, span),
        "cross3d" => cross3d(args, span),
        "angle2d" => angle2d(args, span),
        "angle3d" => angle3d(args, span),
        "triangle_area" => triangle_area(args, span),
        "triangle_area3d" => triangle_area3d(args, span),
        "triangle_perimeter" => triangle_perimeter(args, span),
        "polygon_area" => polygon_area(args, span),
        "polygon_perimeter" => polygon_perimeter(args, span),
        "circle_area" => circle_area(args, span),
        "circle_perimeter" => circle_perimeter(args, span),
        "point_in_circle" => point_in_circle(args, span),
        "point_in_polygon" => point_in_polygon(args, span),
        "convex_hull" => convex_hull(args, span),
        "volume_cube" => volume_cube(args, span),
        "volume_box" => volume_box(args, span),
        "volume_sphere" => volume_sphere(args, span),
        "volume_cylinder" => volume_cylinder(args, span),
        "volume_cone" => volume_cone(args, span),
        "volume_pyramid" => volume_pyramid(args, span),
        "intersect_lines" => intersect_lines(args, span),
        "intersect_segments" => intersect_segments(args, span),
        "intersect_circles" => intersect_circles(args, span),
        "intersect_planes" => intersect_planes(args, span),
        "rotate2d" => rotate2d(args, span),
        "scale2d" => scale2d(args, span),
        "translate2d" => translate2d(args, span),
        "rotate3d_x" => rotate3d_x(args, span),
        "rotate3d_y" => rotate3d_y(args, span),
        "rotate3d_z" => rotate3d_z(args, span),
        "scale3d" => scale3d(args, span),
        "translate3d" => translate3d(args, span),
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Geometry->>{}'", method),
            span,
        )),
    }
}

fn expect_args(args: &[Value], count: usize, name: &str, span: Span) -> MlgResult<()> {
    if args.len() != count {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Geometry->>{} ожидает {} аргумент(ов), получено {}",
                name,
                count,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

fn extract_vec2_array(val: &Value, name: &str, span: Span) -> MlgResult<Vec<(f64, f64)>> {
    match val {
        Value::Array(arr) => {
            let b = arr.borrow();
            let mut out = Vec::with_capacity(b.len());
            for item in b.iter() {
                out.push(item.as_vec2(span)?);
            }
            Ok(out)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("{} ожидает array<vector2>", name),
            span,
        )),
    }
}

fn distance2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "distance2d", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    Ok(Value::Double(
        ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt(),
    ))
}

fn distance3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "distance3d", span)?;
    let (x1, y1, z1) = args[0].as_vec3(span)?;
    let (x2, y2, z2) = args[1].as_vec3(span)?;
    Ok(Value::Double(
        ((x2 - x1).powi(2) + (y2 - y1).powi(2) + (z2 - z1).powi(2)).sqrt(),
    ))
}

fn distance_point_segment(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "distance_point_segment", span)?;
    let (px, py) = args[0].as_vec2(span)?;
    let (ax, ay) = args[1].as_vec2(span)?;
    let (bx, by) = args[2].as_vec2(span)?;
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 < 1e-15 {
        return Ok(Value::Double(
            ((px - ax).powi(2) + (py - ay).powi(2)).sqrt(),
        ));
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
    let qx = ax + t * abx;
    let qy = ay + t * aby;
    Ok(Value::Double(
        ((px - qx).powi(2) + (py - qy).powi(2)).sqrt(),
    ))
}

fn mid_point2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "mid_point2d", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    Ok(Value::Vector2(0.5 * (x1 + x2), 0.5 * (y1 + y2)))
}

fn mid_point3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "mid_point3d", span)?;
    let (x1, y1, z1) = args[0].as_vec3(span)?;
    let (x2, y2, z2) = args[1].as_vec3(span)?;
    Ok(Value::Vector3(
        0.5 * (x1 + x2),
        0.5 * (y1 + y2),
        0.5 * (z1 + z2),
    ))
}

fn dot2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "dot2d", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    Ok(Value::Double(x1 * x2 + y1 * y2))
}

fn dot3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "dot3d", span)?;
    let (x1, y1, z1) = args[0].as_vec3(span)?;
    let (x2, y2, z2) = args[1].as_vec3(span)?;
    Ok(Value::Double(x1 * x2 + y1 * y2 + z1 * z2))
}

fn cross3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "cross3d", span)?;
    let (ax, ay, az) = args[0].as_vec3(span)?;
    let (bx, by, bz) = args[1].as_vec3(span)?;
    Ok(Value::Vector3(
        ay * bz - az * by,
        az * bx - ax * bz,
        ax * by - ay * bx,
    ))
}

fn angle2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "angle2d", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    let n1 = (x1 * x1 + y1 * y1).sqrt();
    let n2 = (x2 * x2 + y2 * y2).sqrt();
    if n1 < 1e-15 || n2 < 1e-15 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Невозможно вычислить угол для нулевого вектора",
            span,
        ));
    }
    let cos_a = ((x1 * x2 + y1 * y2) / (n1 * n2)).clamp(-1.0, 1.0);
    Ok(Value::Double(cos_a.acos()))
}

fn angle3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "angle3d", span)?;
    let (x1, y1, z1) = args[0].as_vec3(span)?;
    let (x2, y2, z2) = args[1].as_vec3(span)?;
    let n1 = (x1 * x1 + y1 * y1 + z1 * z1).sqrt();
    let n2 = (x2 * x2 + y2 * y2 + z2 * z2).sqrt();
    if n1 < 1e-15 || n2 < 1e-15 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Невозможно вычислить угол для нулевого вектора",
            span,
        ));
    }
    let cos_a = ((x1 * x2 + y1 * y2 + z1 * z2) / (n1 * n2)).clamp(-1.0, 1.0);
    Ok(Value::Double(cos_a.acos()))
}

fn triangle_area(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "triangle_area", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    let (x3, y3) = args[2].as_vec2(span)?;
    let area = 0.5 * ((x2 - x1) * (y3 - y1) - (x3 - x1) * (y2 - y1)).abs();
    Ok(Value::Double(area))
}

fn triangle_area3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "triangle_area3d", span)?;
    let (x1, y1, z1) = args[0].as_vec3(span)?;
    let (x2, y2, z2) = args[1].as_vec3(span)?;
    let (x3, y3, z3) = args[2].as_vec3(span)?;
    let ux = x2 - x1;
    let uy = y2 - y1;
    let uz = z2 - z1;
    let vx = x3 - x1;
    let vy = y3 - y1;
    let vz = z3 - z1;
    let cx = uy * vz - uz * vy;
    let cy = uz * vx - ux * vz;
    let cz = ux * vy - uy * vx;
    Ok(Value::Double(0.5 * (cx * cx + cy * cy + cz * cz).sqrt()))
}

fn triangle_perimeter(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "triangle_perimeter", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    let (x3, y3) = args[2].as_vec2(span)?;
    let d12 = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
    let d23 = ((x3 - x2).powi(2) + (y3 - y2).powi(2)).sqrt();
    let d31 = ((x1 - x3).powi(2) + (y1 - y3).powi(2)).sqrt();
    Ok(Value::Double(d12 + d23 + d31))
}

fn polygon_area(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "polygon_area", span)?;
    let pts = extract_vec2_array(&args[0], "polygon_area", span)?;
    if pts.len() < 3 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Многоугольник должен иметь не менее 3 вершин",
            span,
        ));
    }
    let mut sum = 0.0;
    let n = pts.len();
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        sum += x1 * y2 - x2 * y1;
    }
    Ok(Value::Double(0.5 * sum.abs()))
}

fn polygon_perimeter(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "polygon_perimeter", span)?;
    let pts = extract_vec2_array(&args[0], "polygon_perimeter", span)?;
    if pts.len() < 3 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Многоугольник должен иметь не менее 3 вершин",
            span,
        ));
    }
    let mut perim = 0.0;
    let n = pts.len();
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        perim += ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
    }
    Ok(Value::Double(perim))
}

fn circle_area(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "circle_area", span)?;
    let r = args[0].as_f64(span)?;
    check_non_neg(r, "Радиус окружности", span)?;
    Ok(Value::Double(PI * r * r))
}

fn circle_perimeter(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "circle_perimeter", span)?;
    let r = args[0].as_f64(span)?;
    check_non_neg(r, "Радиус окружности", span)?;
    Ok(Value::Double(2.0 * PI * r))
}

fn point_in_circle(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "point_in_circle", span)?;
    let (px, py) = args[0].as_vec2(span)?;
    let (cx, cy) = args[1].as_vec2(span)?;
    let r = args[2].as_f64(span)?;
    check_non_neg(r, "Радиус круга", span)?;
    let d2 = (px - cx).powi(2) + (py - cy).powi(2);
    Ok(Value::Bool(d2 <= r * r + 1e-12))
}

fn point_on_segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> bool {
    let cross = (px - ax) * (by - ay) - (py - ay) * (bx - ax);
    if cross.abs() > 1e-9 {
        return false;
    }
    let min_x = ax.min(bx) - 1e-9;
    let max_x = ax.max(bx) + 1e-9;
    let min_y = ay.min(by) - 1e-9;
    let max_y = ay.max(by) + 1e-9;
    px >= min_x && px <= max_x && py >= min_y && py <= max_y
}

fn point_in_polygon(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "point_in_polygon", span)?;
    let (px, py) = args[0].as_vec2(span)?;
    let pts = extract_vec2_array(&args[1], "point_in_polygon", span)?;
    if pts.len() < 3 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Многоугольник должен иметь не менее 3 вершин",
            span,
        ));
    }
    let n = pts.len();
    for i in 0..n {
        let (ax, ay) = pts[i];
        let (bx, by) = pts[(i + 1) % n];
        if point_on_segment(px, py, ax, ay, bx, by) {
            return Ok(Value::Bool(true));
        }
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        let intersect = ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    Ok(Value::Bool(inside))
}

fn cross_2d(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn convex_hull(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "convex_hull", span)?;
    let mut pts = extract_vec2_array(&args[0], "convex_hull", span)?;
    if pts.len() <= 1 {
        let out: Vec<Value> = pts.into_iter().map(|(x, y)| Value::Vector2(x, y)).collect();
        return Ok(Value::Array(Rc::new(RefCell::new(out))));
    }
    pts.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);

    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2
            && cross_2d(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-12
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && cross_2d(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-12
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    let out: Vec<Value> = lower
        .into_iter()
        .map(|(x, y)| Value::Vector2(x, y))
        .collect();
    Ok(Value::Array(Rc::new(RefCell::new(out))))
}

fn check_non_neg(v: f64, label: &str, span: Span) -> MlgResult<()> {
    if v < 0.0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!("{} не может быть отрицательным (получено {})", label, v),
            span,
        ));
    }
    Ok(())
}

fn volume_cube(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "volume_cube", span)?;
    let s = args[0].as_f64(span)?;
    check_non_neg(s, "Сторона куба", span)?;
    Ok(Value::Double(s.powi(3)))
}

fn volume_box(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "volume_box", span)?;
    let w = args[0].as_f64(span)?;
    let h = args[1].as_f64(span)?;
    let d = args[2].as_f64(span)?;
    check_non_neg(w, "Ширина параллелепипеда", span)?;
    check_non_neg(h, "Высота параллелепипеда", span)?;
    check_non_neg(d, "Глубина параллелепипеда", span)?;
    Ok(Value::Double(w * h * d))
}

fn volume_sphere(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 1, "volume_sphere", span)?;
    let r = args[0].as_f64(span)?;
    check_non_neg(r, "Радиус сферы", span)?;
    Ok(Value::Double((4.0 / 3.0) * PI * r.powi(3)))
}

fn volume_cylinder(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "volume_cylinder", span)?;
    let r = args[0].as_f64(span)?;
    let h = args[1].as_f64(span)?;
    check_non_neg(r, "Радиус цилиндра", span)?;
    check_non_neg(h, "Высота цилиндра", span)?;
    Ok(Value::Double(PI * r * r * h))
}

fn volume_cone(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "volume_cone", span)?;
    let r = args[0].as_f64(span)?;
    let h = args[1].as_f64(span)?;
    check_non_neg(r, "Радиус конуса", span)?;
    check_non_neg(h, "Высота конуса", span)?;
    Ok(Value::Double((1.0 / 3.0) * PI * r * r * h))
}

fn volume_pyramid(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "volume_pyramid", span)?;
    let base_area = args[0].as_f64(span)?;
    let h = args[1].as_f64(span)?;
    check_non_neg(base_area, "Площадь основания пирамиды", span)?;
    check_non_neg(h, "Высота пирамиды", span)?;
    Ok(Value::Double((1.0 / 3.0) * base_area * h))
}

fn intersect_lines(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "intersect_lines", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    let (x3, y3) = args[2].as_vec2(span)?;
    let (x4, y4) = args[3].as_vec2(span)?;

    let a1 = y2 - y1;
    let b1 = x1 - x2;
    let c1 = a1 * x1 + b1 * y1;

    let a2 = y4 - y3;
    let b2 = x3 - x4;
    let c2 = a2 * x3 + b2 * y3;

    let det = a1 * b2 - a2 * b1;
    if det.abs() < 1e-12 {
        let same = ((x3 - x1) * a1 + (y3 - y1) * b1).abs() < 1e-9;
        return Ok(Value::GeoResult {
            status: if same {
                "coincident".to_string()
            } else {
                "parallel".to_string()
            },
            points: vec![],
            direction: None,
        });
    }
    let ix = (b2 * c1 - b1 * c2) / det;
    let iy = (a1 * c2 - a2 * c1) / det;
    Ok(Value::GeoResult {
        status: "intersect".to_string(),
        points: vec![Value::Vector2(ix, iy)],
        direction: None,
    })
}

fn intersect_segments(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "intersect_segments", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let (x2, y2) = args[1].as_vec2(span)?;
    let (x3, y3) = args[2].as_vec2(span)?;
    let (x4, y4) = args[3].as_vec2(span)?;

    let r_x = x2 - x1;
    let r_y = y2 - y1;
    let s_x = x4 - x3;
    let s_y = y4 - y3;
    let denom = r_x * s_y - r_y * s_x;
    let qmp_x = x3 - x1;
    let qmp_y = y3 - y1;

    if denom.abs() < 1e-12 {
        if (qmp_x * r_y - qmp_y * r_x).abs() < 1e-12 {
            // Коллинеарные отрезки - проверяем перекрытие
            for &(px, py) in &[(x1, y1), (x2, y2)] {
                if point_on_segment(px, py, x3, y3, x4, y4) {
                    return Ok(Value::GeoResult {
                        status: "coincident".to_string(),
                        points: vec![Value::Vector2(px, py)],
                        direction: None,
                    });
                }
            }
            for &(px, py) in &[(x3, y3), (x4, y4)] {
                if point_on_segment(px, py, x1, y1, x2, y2) {
                    return Ok(Value::GeoResult {
                        status: "coincident".to_string(),
                        points: vec![Value::Vector2(px, py)],
                        direction: None,
                    });
                }
            }
        }
        return Ok(Value::GeoResult {
            status: "none".to_string(),
            points: vec![],
            direction: None,
        });
    }

    let t = (qmp_x * s_y - qmp_y * s_x) / denom;
    let u = (qmp_x * r_y - qmp_y * r_x) / denom;
    if (-1e-12..=1.0 + 1e-12).contains(&t) && (-1e-12..=1.0 + 1e-12).contains(&u) {
        Ok(Value::GeoResult {
            status: "intersect".to_string(),
            points: vec![Value::Vector2(x1 + t * r_x, y1 + t * r_y)],
            direction: None,
        })
    } else {
        Ok(Value::GeoResult {
            status: "none".to_string(),
            points: vec![],
            direction: None,
        })
    }
}

fn intersect_circles(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "intersect_circles", span)?;
    let (x1, y1) = args[0].as_vec2(span)?;
    let r1 = args[1].as_f64(span)?;
    let (x2, y2) = args[2].as_vec2(span)?;
    let r2 = args[3].as_f64(span)?;

    if r1 < 0.0 || r2 < 0.0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            "Радиус окружности не может быть отрицательным",
            span,
        ));
    }

    let dx = x2 - x1;
    let dy = y2 - y1;
    let d = (dx * dx + dy * dy).sqrt();

    if d < 1e-12 && (r1 - r2).abs() < 1e-12 {
        return Ok(Value::GeoResult {
            status: "coincident".to_string(),
            points: vec![],
            direction: None,
        });
    }
    if d > r1 + r2 + 1e-12 || d < (r1 - r2).abs() - 1e-12 || d < 1e-12 {
        return Ok(Value::GeoResult {
            status: "none".to_string(),
            points: vec![],
            direction: None,
        });
    }

    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h_sq = (r1 * r1 - a * a).max(0.0);
    let h = h_sq.sqrt();
    let px = x1 + a * dx / d;
    let py = y1 + a * dy / d;

    if h < 1e-10 {
        Ok(Value::GeoResult {
            status: "tangent".to_string(),
            points: vec![Value::Vector2(px, py)],
            direction: None,
        })
    } else {
        let rx = -dy * (h / d);
        let ry = dx * (h / d);
        Ok(Value::GeoResult {
            status: "intersect".to_string(),
            points: vec![
                Value::Vector2(px + rx, py + ry),
                Value::Vector2(px - rx, py - ry),
            ],
            direction: None,
        })
    }
}

fn intersect_planes(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "intersect_planes", span)?;
    let (a1, b1, c1) = args[0].as_vec3(span)?;
    let d1 = args[1].as_f64(span)?;
    let (a2, b2, c2) = args[2].as_vec3(span)?;
    let d2 = args[3].as_f64(span)?;

    let dx = b1 * c2 - c1 * b2;
    let dy = c1 * a2 - a1 * c2;
    let dz = a1 * b2 - b1 * a2;
    let dir_norm2 = dx * dx + dy * dy + dz * dz;

    if dir_norm2 < 1e-14 {
        let n1 = (a1 * a1 + b1 * b1 + c1 * c1).sqrt();
        let n2 = (a2 * a2 + b2 * b2 + c2 * c2).sqrt();
        if n1 < 1e-12 || n2 < 1e-12 {
            return Err(Diagnostic::error(
                ErrorKind::MathError,
                "Нормаль плоскости не может быть нулевым вектором",
                span,
            ));
        }
        let ratio_sign = if a1 * a2 + b1 * b2 + c1 * c2 >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let same = ((d1 / n1) - ratio_sign * (d2 / n2)).abs() < 1e-9;
        return Ok(Value::GeoResult {
            status: if same {
                "coincident".to_string()
            } else {
                "parallel".to_string()
            },
            points: vec![],
            direction: None,
        });
    }

    let n1_sq = a1 * a1 + b1 * b1 + c1 * c1;
    let n2_sq = a2 * a2 + b2 * b2 + c2 * c2;
    let dot12 = a1 * a2 + b1 * b2 + c1 * c2;
    let k1 = (d1 * n2_sq - d2 * dot12) / dir_norm2;
    let k2 = (d2 * n1_sq - d1 * dot12) / dir_norm2;
    let px = k1 * a1 + k2 * a2;
    let py = k1 * b1 + k2 * b2;
    let pz = k1 * c1 + k2 * c2;

    let dir_norm = dir_norm2.sqrt();
    Ok(Value::GeoResult {
        status: "intersect".to_string(),
        points: vec![Value::Vector3(px, py, pz)],
        direction: Some((dx / dir_norm, dy / dir_norm, dz / dir_norm)),
    })
}

fn rotate2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "rotate2d", span)?;
    let (x, y) = args[0].as_vec2(span)?;
    let ang = args[1].as_f64(span)?;
    let c = ang.cos();
    let s = ang.sin();
    Ok(Value::Vector2(x * c - y * s, x * s + y * c))
}

fn scale2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "scale2d", span)?;
    let (x, y) = args[0].as_vec2(span)?;
    let sx = args[1].as_f64(span)?;
    let sy = args[2].as_f64(span)?;
    Ok(Value::Vector2(x * sx, y * sy))
}

fn translate2d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 3, "translate2d", span)?;
    let (x, y) = args[0].as_vec2(span)?;
    let dx = args[1].as_f64(span)?;
    let dy = args[2].as_f64(span)?;
    Ok(Value::Vector2(x + dx, y + dy))
}

fn rotate3d_x(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "rotate3d_x", span)?;
    let (x, y, z) = args[0].as_vec3(span)?;
    let a = args[1].as_f64(span)?;
    let (s, c) = a.sin_cos();
    Ok(Value::Vector3(x, y * c - z * s, y * s + z * c))
}

fn rotate3d_y(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "rotate3d_y", span)?;
    let (x, y, z) = args[0].as_vec3(span)?;
    let a = args[1].as_f64(span)?;
    let (s, c) = a.sin_cos();
    Ok(Value::Vector3(x * c + z * s, y, -x * s + z * c))
}

fn rotate3d_z(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 2, "rotate3d_z", span)?;
    let (x, y, z) = args[0].as_vec3(span)?;
    let a = args[1].as_f64(span)?;
    let (s, c) = a.sin_cos();
    Ok(Value::Vector3(x * c - y * s, x * s + y * c, z))
}

fn scale3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "scale3d", span)?;
    let (x, y, z) = args[0].as_vec3(span)?;
    let sx = args[1].as_f64(span)?;
    let sy = args[2].as_f64(span)?;
    let sz = args[3].as_f64(span)?;
    Ok(Value::Vector3(x * sx, y * sy, z * sz))
}

fn translate3d(args: Vec<Value>, span: Span) -> MlgResult<Value> {
    expect_args(&args, 4, "translate3d", span)?;
    let (x, y, z) = args[0].as_vec3(span)?;
    let dx = args[1].as_f64(span)?;
    let dy = args[2].as_f64(span)?;
    let dz = args[3].as_f64(span)?;
    Ok(Value::Vector3(x + dx, y + dy, z + dz))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_geometry_polygon_circle_hull_and_segments() {
        let s = Span::unknown();
        let square = Value::Array(Rc::new(RefCell::new(vec![
            Value::Vector2(0.0, 0.0),
            Value::Vector2(4.0, 0.0),
            Value::Vector2(4.0, 4.0),
            Value::Vector2(0.0, 4.0),
        ])));
        let perim = call("polygon_perimeter", vec![square.clone()], s)
            .unwrap()
            .as_f64(s)
            .unwrap();
        assert!((perim - 16.0).abs() < 1e-12);
        assert!(call(
            "point_in_polygon",
            vec![Value::Vector2(2.0, 2.0), square],
            s
        )
        .unwrap()
        .as_bool(s)
        .unwrap());
        assert!(call(
            "point_in_circle",
            vec![
                Value::Vector2(3.0, 4.0),
                Value::Vector2(0.0, 0.0),
                Value::Double(5.0)
            ],
            s
        )
        .unwrap()
        .as_bool(s)
        .unwrap());
        let inter = call(
            "intersect_segments",
            vec![
                Value::Vector2(0.0, 0.0),
                Value::Vector2(2.0, 2.0),
                Value::Vector2(0.0, 2.0),
                Value::Vector2(2.0, 0.0),
            ],
            s,
        )
        .unwrap();
        assert!(matches!(inter, Value::GeoResult { status, .. } if status == "intersect"));
    }
}
