use image::codecs::gif::{GifEncoder, Repeat};
use image::imageops::{self, FilterType};
use image::{Delay, DynamicImage, Frame, GenericImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::Cursor;
use std::rc::Rc;

#[derive(Default)]
pub struct ImageRegistry {
    next_id: u64,
    images: HashMap<u64, DynamicImage>,
}

impl ImageRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            images: HashMap::new(),
        }
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn img_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "ImageError".to_string(),
        message: msg.into(),
    })))
}

fn extract_img_id(v: &Value, span: Span) -> MlgResult<u64> {
    match v {
        Value::ImageHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Ожидался дескриптор изображения ImageHandle, получено '{}'",
                other
            ),
            span,
        )),
    }
}

fn parse_rgba_args(args: &[Value], start: usize, span: Span) -> MlgResult<Rgba<u8>> {
    let r = args
        .get(start)
        .ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался компонент R", span))?
        .as_i64(span)?
        .clamp(0, 255) as u8;
    let g = args
        .get(start + 1)
        .ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался компонент G", span))?
        .as_i64(span)?
        .clamp(0, 255) as u8;
    let b = args
        .get(start + 2)
        .ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Ожидался компонент B", span))?
        .as_i64(span)?
        .clamp(0, 255) as u8;
    let a = if let Some(av) = args.get(start + 3) {
        av.as_i64(span)?.clamp(0, 255) as u8
    } else {
        255
    };
    Ok(Rgba([r, g, b, a]))
}

fn blend_pixel(dst: Rgba<u8>, src: Rgba<u8>) -> Rgba<u8> {
    let sa = src[3] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return Rgba([0, 0, 0, 0]);
    }
    let blend = |sc: u8, dc: u8| -> u8 {
        ((sc as f32 * sa + dc as f32 * da * (1.0 - sa)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgba([
        blend(src[0], dst[0]),
        blend(src[1], dst[1]),
        blend(src[2], dst[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

fn put_pixel_blended(img: &mut DynamicImage, x: i64, y: i64, color: Rgba<u8>) {
    let (w, h) = img.dimensions();
    if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
        return;
    }
    let ux = x as u32;
    let uy = y as u32;
    if color[3] == 255 {
        img.put_pixel(ux, uy, color);
    } else {
        let bg = img.get_pixel(ux, uy);
        img.put_pixel(ux, uy, blend_pixel(bg, color));
    }
}

fn draw_line_impl(img: &mut DynamicImage, mut x0: i64, mut y0: i64, x1: i64, y1: i64, color: Rgba<u8>) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        put_pixel_blended(img, x0, y0, color);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' | 'a' | 'А' | 'а' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' | 'b' | 'В' | 'в' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' | 'c' | 'С' | 'с' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' | 'd' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' | 'e' | 'Е' | 'е' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' | 'f' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' | 'g' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' | 'h' | 'Н' | 'н' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' | 'i' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' | 'j' => [0x01, 0x01, 0x01, 0x01, 0x11, 0x11, 0x0E],
        'K' | 'k' | 'К' | 'к' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' | 'l' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' | 'm' | 'М' | 'м' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' | 'n' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' | 'o' | 'О' | 'о' | '0' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' | 'p' | 'Р' | 'р' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' | 'q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' | 'r' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' | 's' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' | 't' | 'Т' | 'т' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' | 'u' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' | 'v' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' | 'w' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' | 'x' | 'Х' | 'х' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' | 'y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' | 'z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x02, 0x04, 0x04, 0x00, 0x04],
        ' ' => [0x00; 7],
        _ => [0x1F, 0x11, 0x15, 0x15, 0x15, 0x11, 0x1F],
    }
}

fn parse_img_format(fmt: &str) -> Option<ImageFormat> {
    match fmt.trim().to_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "bmp" => Some(ImageFormat::Bmp),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "gif" => Some(ImageFormat::Gif),
        _ => None,
    }
}

/// Диспетчер вызовов модуля `Image. ...` (PNG / BMP / JPEG / GIF + операции рисования).
pub fn call_image(
    reg: &mut ImageRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "open" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.open ожидает 1 аргумент (path)",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            match image::open(&path) {
                Ok(img) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.images.insert(id, img);
                    Ok(ok_val(Value::ImageHandle(id)))
                }
                Err(e) => Ok(img_err(format!(
                    "Не удалось открыть изображение '{}': {}",
                    path, e
                ))),
            }
        }
        "new" => {
            if args.len() < 2 || args.len() > 6 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.new ожидает (width, height [, r, g, b [, a]])",
                    span,
                ));
            }
            let w = args[0].as_i64(span)?.clamp(1, 16384) as u32;
            let h = args[1].as_i64(span)?.clamp(1, 16384) as u32;
            let img = if args.len() >= 5 {
                let color = parse_rgba_args(&args, 2, span)?;
                DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, color))
            } else {
                DynamicImage::new_rgba8(w, h)
            };
            let id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(id, img);
            Ok(Value::ImageHandle(id))
        }
        "width" | "height" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Image.{} ожидает 1 аргумент (img)", method),
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let Some(img) = reg.images.get(&id) else {
                return Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Изображение #{} не найдено", id),
                    span,
                ));
            };
            let (w, h) = img.dimensions();
            Ok(Value::Int(if method == "width" { w as i64 } else { h as i64 }))
        }
        "get_pixel" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.get_pixel ожидает (img, x, y)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?;
            let y = args[2].as_i64(span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let (w, h) = img.dimensions();
            if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                return Ok(img_err(format!(
                    "Координаты ({}, {}) вне размеров {}x{}",
                    x, y, w, h
                )));
            }
            let px = img.get_pixel(x as u32, y as u32);
            let mut m = BTreeMap::new();
            m.insert("r".to_string(), Value::Int(px[0] as i64));
            m.insert("g".to_string(), Value::Int(px[1] as i64));
            m.insert("b".to_string(), Value::Int(px[2] as i64));
            m.insert("a".to_string(), Value::Int(px[3] as i64));
            Ok(ok_val(Value::Map(Rc::new(RefCell::new(m)))))
        }
        "set_pixel" => {
            if args.len() < 6 || args.len() > 7 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.set_pixel ожидает (img, x, y, r, g, b [, a])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?;
            let y = args[2].as_i64(span)?;
            let color = parse_rgba_args(&args, 3, span)?;
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let (w, h) = img.dimensions();
            if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                return Ok(img_err(format!(
                    "Координаты ({}, {}) вне размеров {}x{}",
                    x, y, w, h
                )));
            }
            img.put_pixel(x as u32, y as u32, color);
            Ok(ok_val(Value::Void))
        }
        "rotate90" | "rotate180" | "rotate270" | "grayscale" | "flip_h" | "flip_v" | "invert" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    format!("Image.{} ожидает 1 аргумент (img)", method),
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let mut transformed = match method {
                "rotate90" => img.rotate90(),
                "rotate180" => img.rotate180(),
                "rotate270" => img.rotate270(),
                "grayscale" => img.grayscale(),
                "flip_h" => img.fliph(),
                "flip_v" => img.flipv(),
                "invert" => {
                    let mut c = img.clone();
                    c.invert();
                    c
                }
                _ => unreachable!(),
            };
            let _ = &mut transformed;
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, transformed);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "rotate" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.rotate ожидает (img, degrees)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let deg = ((args[1].as_i64(span)? % 360) + 360) % 360;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let out = match deg {
                90 => img.rotate90(),
                180 => img.rotate180(),
                270 => img.rotate270(),
                0 => img.clone(),
                other => {
                    let rad = (other as f64).to_radians();
                    let (sin_a, cos_a) = rad.sin_cos();
                    let src = img.to_rgba8();
                    let (w, h) = src.dimensions();
                    let cx = w as f64 / 2.0;
                    let cy = h as f64 / 2.0;
                    let mut dst = RgbaImage::new(w, h);
                    for y in 0..h {
                        for x in 0..w {
                            let dx = x as f64 - cx;
                            let dy = y as f64 - cy;
                            let sx = (dx * cos_a + dy * sin_a + cx).round() as i64;
                            let sy = (-dx * sin_a + dy * cos_a + cy).round() as i64;
                            if sx >= 0 && sy >= 0 && (sx as u32) < w && (sy as u32) < h {
                                dst.put_pixel(x, y, *src.get_pixel(sx as u32, sy as u32));
                            }
                        }
                    }
                    DynamicImage::ImageRgba8(dst)
                }
            };
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, out);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "crop" => {
            if args.len() != 5 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.crop ожидает (img, x, y, width, height)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?.max(0) as u32;
            let y = args[2].as_i64(span)?.max(0) as u32;
            let cw = args[3].as_i64(span)?.max(1) as u32;
            let ch = args[4].as_i64(span)?.max(1) as u32;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let cropped = img.crop_imm(x, y, cw, ch);
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, cropped);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "brightness" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.brightness ожидает (img, delta: int)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let delta = args[1].as_i64(span)?.clamp(-255, 255) as i32;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let out = img.brighten(delta);
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, out);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "contrast" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.contrast ожидает (img, factor: double)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let c = args[1].as_f64(span)? as f32;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let out = img.adjust_contrast(c);
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, out);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "blur" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.blur ожидает (img, sigma: double)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let sigma = args[1].as_f64(span)?.clamp(0.1, 50.0) as f32;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let out = img.blur(sigma);
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, out);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "overlay" => {
            if args.len() != 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.overlay ожидает (base_img, top_img, x, y)",
                    span,
                ));
            }
            let base_id = extract_img_id(&args[0], span)?;
            let top_id = extract_img_id(&args[1], span)?;
            let x = args[2].as_i64(span)?;
            let y = args[3].as_i64(span)?;
            let Some(top_img) = reg.images.get(&top_id).cloned() else {
                return Ok(img_err(format!("Изображение #{} не найдено", top_id)));
            };
            let Some(base_img) = reg.images.get_mut(&base_id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", base_id)));
            };
            imageops::overlay(base_img, &top_img, x, y);
            Ok(ok_val(Value::Void))
        }
        "set_alpha" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.set_alpha ожидает (img, alpha: 0..255)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let alpha = args[1].as_i64(span)?.clamp(0, 255) as u8;
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let mut rgba = img.to_rgba8();
            for p in rgba.pixels_mut() {
                p[3] = ((p[3] as u16 * alpha as u16) / 255) as u8;
            }
            *img = DynamicImage::ImageRgba8(rgba);
            Ok(ok_val(Value::Void))
        }
        "draw_line" => {
            if args.len() < 8 || args.len() > 9 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.draw_line ожидает (img, x1, y1, x2, y2, r, g, b [, a])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let x1 = args[1].as_i64(span)?;
            let y1 = args[2].as_i64(span)?;
            let x2 = args[3].as_i64(span)?;
            let y2 = args[4].as_i64(span)?;
            let color = parse_rgba_args(&args, 5, span)?;
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            draw_line_impl(img, x1, y1, x2, y2, color);
            Ok(ok_val(Value::Void))
        }
        "draw_rect" => {
            if args.len() < 9 || args.len() > 10 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.draw_rect ожидает (img, x, y, w, h, r, g, b, filled [, a])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?;
            let y = args[2].as_i64(span)?;
            let rw = args[3].as_i64(span)?.max(0);
            let rh = args[4].as_i64(span)?.max(0);
            let r = args[5].as_i64(span)?.clamp(0, 255) as u8;
            let g = args[6].as_i64(span)?.clamp(0, 255) as u8;
            let b = args[7].as_i64(span)?.clamp(0, 255) as u8;
            let filled = args[8].as_bool(span)?;
            let a = if args.len() == 10 {
                args[9].as_i64(span)?.clamp(0, 255) as u8
            } else {
                255
            };
            let color = Rgba([r, g, b, a]);
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            if filled {
                for py in y..(y + rh) {
                    for px in x..(x + rw) {
                        put_pixel_blended(img, px, py, color);
                    }
                }
            } else {
                draw_line_impl(img, x, y, x + rw - 1, y, color);
                draw_line_impl(img, x, y + rh - 1, x + rw - 1, y + rh - 1, color);
                draw_line_impl(img, x, y, x, y + rh - 1, color);
                draw_line_impl(img, x + rw - 1, y, x + rw - 1, y + rh - 1, color);
            }
            Ok(ok_val(Value::Void))
        }
        "draw_circle" => {
            if args.len() < 8 || args.len() > 9 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.draw_circle ожидает (img, cx, cy, radius, r, g, b, filled [, a])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let cx = args[1].as_i64(span)?;
            let cy = args[2].as_i64(span)?;
            let rad = args[3].as_i64(span)?.max(0);
            let r = args[4].as_i64(span)?.clamp(0, 255) as u8;
            let g = args[5].as_i64(span)?.clamp(0, 255) as u8;
            let b = args[6].as_i64(span)?.clamp(0, 255) as u8;
            let filled = args[7].as_bool(span)?;
            let a = if args.len() == 9 {
                args[8].as_i64(span)?.clamp(0, 255) as u8
            } else {
                255
            };
            let color = Rgba([r, g, b, a]);
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            if filled {
                let r2 = rad * rad;
                for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        if dx * dx + dy * dy <= r2 {
                            put_pixel_blended(img, cx + dx, cy + dy, color);
                        }
                    }
                }
            } else {
                let mut x = rad;
                let mut y = 0i64;
                let mut err = 1 - rad;
                while x >= y {
                    for (px, py) in [
                        (cx + x, cy + y),
                        (cx + y, cy + x),
                        (cx - y, cy + x),
                        (cx - x, cy + y),
                        (cx - x, cy - y),
                        (cx - y, cy - x),
                        (cx + y, cy - x),
                        (cx + x, cy - y),
                    ] {
                        put_pixel_blended(img, px, py, color);
                    }
                    y += 1;
                    if err < 0 {
                        err += 2 * y + 1;
                    } else {
                        x -= 1;
                        err += 2 * (y - x) + 1;
                    }
                }
            }
            Ok(ok_val(Value::Void))
        }
        "flood_fill" => {
            if args.len() < 6 || args.len() > 7 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.flood_fill ожидает (img, x, y, r, g, b [, a])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let sx = args[1].as_i64(span)?;
            let sy = args[2].as_i64(span)?;
            let fill = parse_rgba_args(&args, 3, span)?;
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let (w, h) = img.dimensions();
            if sx < 0 || sy < 0 || sx as u32 >= w || sy as u32 >= h {
                return Ok(ok_val(Value::Int(0)));
            }
            let target = img.get_pixel(sx as u32, sy as u32);
            if target == fill {
                return Ok(ok_val(Value::Int(0)));
            }
            let mut q = VecDeque::new();
            q.push_back((sx as u32, sy as u32));
            let mut filled_cnt = 0i64;
            while let Some((px, py)) = q.pop_front() {
                if img.get_pixel(px, py) != target {
                    continue;
                }
                img.put_pixel(px, py, fill);
                filled_cnt += 1;
                if filled_cnt > 4_000_000 {
                    break;
                }
                if px > 0 {
                    q.push_back((px - 1, py));
                }
                if px + 1 < w {
                    q.push_back((px + 1, py));
                }
                if py > 0 {
                    q.push_back((px, py - 1));
                }
                if py + 1 < h {
                    q.push_back((px, py + 1));
                }
            }
            Ok(ok_val(Value::Int(filled_cnt)))
        }
        "draw_text" => {
            if args.len() < 7 || args.len() > 8 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.draw_text ожидает (img, text, x, y, r, g, b [, scale])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let text = args[1].as_string(span)?;
            let x0 = args[2].as_i64(span)?;
            let y0 = args[3].as_i64(span)?;
            let r = args[4].as_i64(span)?.clamp(0, 255) as u8;
            let g = args[5].as_i64(span)?.clamp(0, 255) as u8;
            let b = args[6].as_i64(span)?.clamp(0, 255) as u8;
            let scale = args.get(7).map(|v| v.as_i64(span)).transpose()?.unwrap_or(1).clamp(1, 20);
            let color = Rgba([r, g, b, 255]);
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            for (ci, ch) in text.chars().enumerate() {
                let rows = glyph_5x7(ch);
                let base_x = x0 + (ci as i64) * 6 * scale;
                for (ry, row_bits) in rows.iter().enumerate() {
                    for rx in 0..5i64 {
                        if (row_bits >> (4 - rx)) & 1 == 1 {
                            for sy in 0..scale {
                                for sx in 0..scale {
                                    put_pixel_blended(
                                        img,
                                        base_x + rx * scale + sx,
                                        y0 + (ry as i64) * scale + sy,
                                        color,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Ok(ok_val(Value::Void))
        }
        "palette" => {
            if args.is_empty() || args.len() > 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.palette ожидает (img [, max_colors])",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let max_c = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(8).clamp(1, 64) as usize;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let mut counts: HashMap<(u8, u8, u8), usize> = HashMap::new();
            for (_, _, px) in img.pixels().step_by(4) {
                let q = (px[0] & 0xF0, px[1] & 0xF0, px[2] & 0xF0);
                *counts.entry(q).or_insert(0) += 1;
            }
            let mut sorted: Vec<_> = counts.into_iter().collect();
            sorted.sort_by(|a, b| b.1.cmp(&a.1));
            let res: Vec<Value> = sorted
                .into_iter()
                .take(max_c)
                .map(|((r, g, b), _)| Value::String(format!("#{:02X}{:02X}{:02X}", r, g, b)))
                .collect();
            Ok(ok_val(Value::Array(Rc::new(RefCell::new(res)))))
        }
        "resize" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.resize ожидает (img, new_w, new_h)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let nw = args[1].as_i64(span)?.clamp(1, 16384) as u32;
            let nh = args[2].as_i64(span)?.clamp(1, 16384) as u32;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let resized = img.resize_exact(nw, nh, FilterType::Lanczos3);
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, resized);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "convert_format" | "to_bytes" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.convert_format ожидает (img, format: png|jpeg|bmp|gif)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let fmt_str = args[1].as_string(span)?;
            let Some(fmt) = parse_img_format(&fmt_str) else {
                return Ok(img_err(format!("Неизвестный формат изображения '{}'", fmt_str)));
            };
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let mut out = Cursor::new(Vec::new());
            let target = if fmt == ImageFormat::Jpeg {
                DynamicImage::ImageRgb8(img.to_rgb8())
            } else {
                img.clone()
            };
            match target.write_to(&mut out, fmt) {
                Ok(()) => Ok(ok_val(Value::Bytes(Rc::new(RefCell::new(out.into_inner()))))),
                Err(e) => Ok(img_err(format!("Ошибка кодирования {}: {}", fmt_str, e))),
            }
        }
        "write_gif_anim" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.write_gif_anim ожидает (frames: array<ImageHandle>, delay_ms, path)",
                    span,
                ));
            }
            let Value::Array(arr) = &args[0] else {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Первый аргумент Image.write_gif_anim должен быть array<ImageHandle>",
                    span,
                ));
            };
            let delay_ms = args[1].as_i64(span)?.clamp(10, 60_000) as u32;
            let path = args[2].as_string(span)?;
            let mut frames = Vec::new();
            for v in arr.borrow().iter() {
                let fid = extract_img_id(v, span)?;
                let Some(img) = reg.images.get(&fid) else {
                    return Ok(img_err(format!("Кадр #{} не найден", fid)));
                };
                frames.push(Frame::from_parts(
                    img.to_rgba8(),
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay_ms, 1),
                ));
            }
            if frames.is_empty() {
                return Ok(img_err("Список кадров для GIF-анимации пуст"));
            }
            let file = match File::create(&path) {
                Ok(f) => f,
                Err(e) => return Ok(img_err(format!("Не удалось создать '{}': {}", path, e))),
            };
            let mut encoder = GifEncoder::new(file);
            let _ = encoder.set_repeat(Repeat::Infinite);
            match encoder.encode_frames(frames) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(img_err(format!("Ошибка кодирования GIF '{}': {}", path, e))),
            }
        }
        "save" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.save ожидает (img, path)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            let path = args[1].as_string(span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let lower = path.to_lowercase();
            let res = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                DynamicImage::ImageRgb8(img.to_rgb8()).save_with_format(&path, ImageFormat::Jpeg)
            } else {
                img.save(&path)
            };
            match res {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(img_err(format!(
                    "Не удалось сохранить изображение '{}': {}",
                    path, e
                ))),
            }
        }
        "close" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Image.close ожидает 1 аргумент (img)",
                    span,
                ));
            }
            let id = extract_img_id(&args[0], span)?;
            reg.images.remove(&id);
            Ok(Value::Void)
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Image.{}'", method),
            span,
        )),
    }
}
