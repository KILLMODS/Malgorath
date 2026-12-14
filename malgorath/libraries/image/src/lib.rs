use image::{imageops::FilterType, DynamicImage, GenericImage, GenericImageView, Rgba};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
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
            format!("Ожидался дескриптор изображения ImageHandle, получено '{}'", other),
            span,
        )),
    }
}

/// Диспетчер вызовов модуля `Image->>...` (PNG / BMP).
pub fn call_image(
    reg: &mut ImageRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "open" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>open ожидает 1 аргумент (path)", span));
            }
            let path = args[0].as_string(span)?;
            match image::open(&path) {
                Ok(img) => {
                    let id = reg.next_id;
                    reg.next_id = reg.next_id.saturating_add(1);
                    reg.images.insert(id, img);
                    Ok(ok_val(Value::ImageHandle(id)))
                }
                Err(e) => Ok(img_err(format!("Не удалось открыть изображение '{}': {}", path, e))),
            }
        }
        "new" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>new ожидает 2 аргумента (width, height)", span));
            }
            let w = args[0].as_i64(span)?.clamp(1, 16384) as u32;
            let h = args[1].as_i64(span)?.clamp(1, 16384) as u32;
            let img = DynamicImage::new_rgba8(w, h);
            let id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(id, img);
            Ok(Value::ImageHandle(id))
        }
        "width" | "height" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Image->>{} ожидает 1 аргумент (img)", method), span));
            }
            let id = extract_img_id(&args[0], span)?;
            let Some(img) = reg.images.get(&id) else {
                return Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Изображение #{} не найдено", id), span));
            };
            let (w, h) = img.dimensions();
            Ok(Value::Int(if method == "width" { w as i64 } else { h as i64 }))
        }
        "get_pixel" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>get_pixel ожидает (img, x, y)", span));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?;
            let y = args[2].as_i64(span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let (w, h) = img.dimensions();
            if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                return Ok(img_err(format!("Координаты ({}, {}) вне размеров {}x{}", x, y, w, h)));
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
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>set_pixel ожидает (img, x, y, r, g, b [, a])", span));
            }
            let id = extract_img_id(&args[0], span)?;
            let x = args[1].as_i64(span)?;
            let y = args[2].as_i64(span)?;
            let r = args[3].as_i64(span)?.clamp(0, 255) as u8;
            let g = args[4].as_i64(span)?.clamp(0, 255) as u8;
            let b = args[5].as_i64(span)?.clamp(0, 255) as u8;
            let a = if args.len() == 7 { args[6].as_i64(span)?.clamp(0, 255) as u8 } else { 255 };
            let Some(img) = reg.images.get_mut(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let (w, h) = img.dimensions();
            if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                return Ok(img_err(format!("Координаты ({}, {}) вне размеров {}x{}", x, y, w, h)));
            }
            img.put_pixel(x as u32, y as u32, Rgba([r, g, b, a]));
            Ok(ok_val(Value::Void))
        }
        "rotate90" | "rotate180" | "rotate270" | "grayscale" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Image->>{} ожидает 1 аргумент (img)", method), span));
            }
            let id = extract_img_id(&args[0], span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            let transformed = match method {
                "rotate90" => img.rotate90(),
                "rotate180" => img.rotate180(),
                "rotate270" => img.rotate270(),
                "grayscale" => img.grayscale(),
                _ => unreachable!(),
            };
            let new_id = reg.next_id;
            reg.next_id = reg.next_id.saturating_add(1);
            reg.images.insert(new_id, transformed);
            Ok(ok_val(Value::ImageHandle(new_id)))
        }
        "resize" => {
            if args.len() != 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>resize ожидает (img, new_w, new_h)", span));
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
        "save" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>save ожидает (img, path)", span));
            }
            let id = extract_img_id(&args[0], span)?;
            let path = args[1].as_string(span)?;
            let Some(img) = reg.images.get(&id) else {
                return Ok(img_err(format!("Изображение #{} не найдено", id)));
            };
            match img.save(&path) {
                Ok(()) => Ok(ok_val(Value::Void)),
                Err(e) => Ok(img_err(format!("Не удалось сохранить изображение '{}': {}", path, e))),
            }
        }
        "close" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Image->>close ожидает 1 аргумент (img)", span));
            }
            let id = extract_img_id(&args[0], span)?;
            reg.images.remove(&id);
            Ok(Value::Void)
        }
        _ => Err(Diagnostic::error(ErrorKind::RuntimeError, format!("Неизвестный метод 'Image->>{}'", method), span)),
    }
}
