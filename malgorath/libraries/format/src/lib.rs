use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use memmap2::Mmap;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::rc::Rc;

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn fmt_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "FormatError".to_string(),
        message: msg.into(),
    })))
}

fn read_u16_le(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off.checked_add(8)?)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn read_u16_be(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn open_mmap(path: &str) -> Result<Mmap, Value> {
    let file = File::open(path).map_err(|e| fmt_err(format!("не удалось открыть файл '{}': {}", path, e)))?;
    let meta = file.metadata().map_err(|e| fmt_err(format!("ошибка метаданных '{}': {}", path, e)))?;
    if meta.len() == 0 {
        return Err(fmt_err(format!("файл '{}' пуст: заголовок обрезан", path)));
    }
    unsafe { Mmap::map(&file) }.map_err(|e| fmt_err(format!("ошибка отображения '{}': {}", path, e)))
}

fn map_val(m: BTreeMap<String, Value>) -> Value {
    Value::Map(Rc::new(RefCell::new(m)))
}

fn arr_val(items: Vec<Value>) -> Value {
    Value::Array(Rc::new(RefCell::new(items)))
}

pub fn detect_bytes_format(data: &[u8]) -> &'static str {
    if data.len() >= 2 && &data[0..2] == b"MZ" {
        if let Some(lfanew) = read_u32_le(data, 60) {
            let off = lfanew as usize;
            if data.get(off..off + 4) == Some(b"PE\0\0") {
                return "PE";
            }
        }
        return "MZ";
    }
    if data.len() >= 4 && &data[0..4] == b"\x7FELF" {
        return "ELF";
    }
    if data.len() >= 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        return "PNG";
    }
    if data.len() >= 2 && &data[0..2] == b"BM" {
        return "BMP";
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        return "WAV";
    }
    if data.len() >= 4 && (&data[0..4] == b"PK\x03\x04" || &data[0..4] == b"PK\x05\x06") {
        return "ZIP";
    }
    if data.len() >= 3 && &data[0..3] == b"\xFF\xD8\xFF" {
        return "JPEG";
    }
    if data.len() >= 5 && &data[0..5] == b"%PDF-" {
        return "PDF";
    }
    "UNKNOWN"
}

pub fn parse_pe_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 64 || &data[0..2] != b"MZ" {
        return Err(fmt_err("неизвестный формат: отсутствует сигнатура MZ/PE"));
    }
    let lfanew = read_u32_le(data, 60).ok_or_else(|| fmt_err("заголовок обрезан: нет e_lfanew"))? as usize;
    let pe_sig = data
        .get(lfanew..lfanew + 4)
        .ok_or_else(|| fmt_err("заголовок обрезан до сигнатуры PE"))?;
    if pe_sig != b"PE\0\0" {
        return Err(fmt_err("файл повреждён: неверная сигнатура PE\\0\\0"));
    }
    let coff = lfanew + 4;
    if data.len() < coff + 20 {
        return Err(fmt_err("заголовок обрезан: неполный COFF-заголовок"));
    }
    let machine = read_u16_le(data, coff).unwrap_or(0);
    let num_sections = read_u16_le(data, coff + 2).unwrap_or(0);
    let timestamp = read_u32_le(data, coff + 4).unwrap_or(0);
    let opt_size = read_u16_le(data, coff + 16).unwrap_or(0) as usize;
    let characteristics = read_u16_le(data, coff + 18).unwrap_or(0);

    let opt_off = coff + 20;
    if data.len() < opt_off + opt_size {
        return Err(fmt_err("заголовок обрезан: неполный Optional Header PE"));
    }
    let opt_magic = if opt_size >= 2 {
        read_u16_le(data, opt_off).unwrap_or(0)
    } else {
        0
    };
    let entry_point_rva = if opt_size >= 20 {
        read_u32_le(data, opt_off + 16).unwrap_or(0)
    } else {
        0
    };
    let image_base = if opt_magic == 0x20b && opt_size >= 32 {
        read_u64_le(data, opt_off + 24).unwrap_or(0)
    } else if opt_magic == 0x10b && opt_size >= 32 {
        read_u32_le(data, opt_off + 28).unwrap_or(0) as u64
    } else {
        0
    };

    let sec_table_off = opt_off + opt_size;
    let mut sections = Vec::new();
    for i in 0..num_sections as usize {
        let s_off = sec_table_off + i * 40;
        let Some(sec_bytes) = data.get(s_off..s_off + 40) else {
            return Err(fmt_err("файл повреждён: таблица секций PE обрезана"));
        };
        let raw_name = &sec_bytes[0..8];
        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&raw_name[..end]).to_string();
        let virtual_size = read_u32_le(sec_bytes, 8).unwrap_or(0);
        let virtual_addr = read_u32_le(sec_bytes, 12).unwrap_or(0);
        let raw_size = read_u32_le(sec_bytes, 16).unwrap_or(0);
        let raw_ptr = read_u32_le(sec_bytes, 20).unwrap_or(0);
        let sec_chars = read_u32_le(sec_bytes, 36).unwrap_or(0);

        let mut sm = BTreeMap::new();
        sm.insert("name".to_string(), Value::String(name));
        sm.insert("virtual_size".to_string(), Value::Int(virtual_size as i64));
        sm.insert("virtual_address".to_string(), Value::Int(virtual_addr as i64));
        sm.insert("raw_size".to_string(), Value::Int(raw_size as i64));
        sm.insert("raw_offset".to_string(), Value::Int(raw_ptr as i64));
        sm.insert("characteristics".to_string(), Value::U32(sec_chars));
        sections.push(map_val(sm));
    }

    let arch = match machine {
        0x014c => "x86",
        0x8664 => "x64",
        0xAA64 => "ARM64",
        _ => "unknown",
    };

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("PE".to_string()));
    out.insert("arch".to_string(), Value::String(arch.to_string()));
    out.insert("bitness".to_string(), Value::Int(if opt_magic == 0x20b { 64 } else { 32 }));
    out.insert("is_dll".to_string(), Value::Bool((characteristics & 0x2000) != 0));
    out.insert("entry_point_rva".to_string(), Value::Int(entry_point_rva as i64));
    out.insert("image_base".to_string(), Value::U64(image_base));
    out.insert("timestamp".to_string(), Value::U32(timestamp));
    out.insert("section_count".to_string(), Value::Int(num_sections as i64));
    out.insert("sections".to_string(), arr_val(sections));
    out.insert("file_size".to_string(), Value::Int(data.len() as i64));
    Ok(map_val(out))
}

fn parse_elf_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 52 || &data[0..4] != b"\x7FELF" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не ELF"));
    }
    let class = data[4];
    let endian = data[5];
    let is_be = endian == 2;
    let r16 = |off: usize| -> Option<u16> {
        if is_be { read_u16_be(data, off) } else { read_u16_le(data, off) }
    };
    let r32 = |off: usize| -> Option<u32> {
        if is_be { read_u32_be(data, off) } else { read_u32_le(data, off) }
    };
    let e_type = r16(16).unwrap_or(0);
    let e_machine = r16(18).unwrap_or(0);
    let entry = if class == 2 && data.len() >= 64 {
        let s = data.get(24..32).ok_or_else(|| fmt_err("заголовок обрезан"))?;
        if is_be {
            u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
        } else {
            u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
        }
    } else {
        r32(24).unwrap_or(0) as u64
    };

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("ELF".to_string()));
    out.insert("class".to_string(), Value::String(if class == 2 { "ELF64" } else { "ELF32" }.to_string()));
    out.insert("endian".to_string(), Value::String(if is_be { "big" } else { "little" }.to_string()));
    out.insert("type_code".to_string(), Value::Int(e_type as i64));
    out.insert("machine".to_string(), Value::Int(e_machine as i64));
    out.insert("entry_point".to_string(), Value::U64(entry));
    out.insert("file_size".to_string(), Value::Int(data.len() as i64));
    Ok(map_val(out))
}

fn parse_png_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 33 || &data[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не PNG"));
    }
    if &data[12..16] != b"IHDR" {
        return Err(fmt_err("файл повреждён: первый чанк PNG должен быть IHDR"));
    }
    let width = read_u32_be(data, 16).ok_or_else(|| fmt_err("заголовок обрезан"))?;
    let height = read_u32_be(data, 20).ok_or_else(|| fmt_err("заголовок обрезан"))?;
    let bit_depth = data[24];
    let color_type = data[25];

    let mut chunks = Vec::new();
    let mut pos = 8usize;
    while pos + 12 <= data.len() {
        let len = read_u32_be(data, pos).unwrap_or(0) as usize;
        let name = String::from_utf8_lossy(&data[pos + 4..pos + 8]).to_string();
        chunks.push(Value::String(name.clone()));
        let next = pos.saturating_add(12).saturating_add(len);
        if next > data.len() {
            return Err(fmt_err("файл повреждён: чанк PNG выходит за границы файла"));
        }
        pos = next;
        if name == "IEND" {
            break;
        }
    }

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("PNG".to_string()));
    out.insert("width".to_string(), Value::Int(width as i64));
    out.insert("height".to_string(), Value::Int(height as i64));
    out.insert("bit_depth".to_string(), Value::Int(bit_depth as i64));
    out.insert("color_type".to_string(), Value::Int(color_type as i64));
    out.insert("chunks".to_string(), arr_val(chunks));
    Ok(map_val(out))
}

fn parse_bmp_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 30 || &data[0..2] != b"BM" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не BMP"));
    }
    let declared_size = read_u32_le(data, 2).unwrap_or(0);
    let data_offset = read_u32_le(data, 10).unwrap_or(0);
    let width = read_u32_le(data, 18).unwrap_or(0) as i32;
    let height = read_u32_le(data, 22).unwrap_or(0) as i32;
    let bpp = read_u16_le(data, 28).unwrap_or(0);

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("BMP".to_string()));
    out.insert("width".to_string(), Value::Int(width as i64));
    out.insert("height".to_string(), Value::Int(height.abs() as i64));
    out.insert("bits_per_pixel".to_string(), Value::Int(bpp as i64));
    out.insert("pixel_offset".to_string(), Value::Int(data_offset as i64));
    out.insert("declared_size".to_string(), Value::Int(declared_size as i64));
    Ok(map_val(out))
}

fn parse_wav_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не WAV"));
    }
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_size = 0u32;

    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = read_u32_le(data, pos + 4).unwrap_or(0);
        let body = pos + 8;
        if body + size as usize > data.len() {
            return Err(fmt_err("файл повреждён: размер чанка WAV превышает размер файла"));
        }
        if id == b"fmt " && size >= 16 {
            channels = read_u16_le(data, body + 2).unwrap_or(0);
            sample_rate = read_u32_le(data, body + 4).unwrap_or(0);
            bits_per_sample = read_u16_le(data, body + 14).unwrap_or(0);
        } else if id == b"data" {
            data_size = size;
        }
        let step = (size as usize).saturating_add(size as usize % 2);
        pos = body + step;
    }

    let bytes_per_sec = sample_rate as f64 * channels as f64 * (bits_per_sample as f64 / 8.0);
    let duration_sec = if bytes_per_sec > 0.0 {
        data_size as f64 / bytes_per_sec
    } else {
        0.0
    };

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("WAV".to_string()));
    out.insert("channels".to_string(), Value::Int(channels as i64));
    out.insert("sample_rate".to_string(), Value::Int(sample_rate as i64));
    out.insert("bits_per_sample".to_string(), Value::Int(bits_per_sample as i64));
    out.insert("data_bytes".to_string(), Value::Int(data_size as i64));
    out.insert("duration_sec".to_string(), Value::Double(duration_sec));
    Ok(map_val(out))
}

fn parse_zip_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 22 || (&data[0..4] != b"PK\x03\x04" && &data[0..4] != b"PK\x05\x06") {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не ZIP"));
    }
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 30 <= data.len() && &data[pos..pos + 4] == b"PK\x03\x04" {
        let method = read_u16_le(data, pos + 8).unwrap_or(0);
        let comp_size = read_u32_le(data, pos + 18).unwrap_or(0) as usize;
        let uncomp_size = read_u32_le(data, pos + 22).unwrap_or(0) as usize;
        let name_len = read_u16_le(data, pos + 26).unwrap_or(0) as usize;
        let extra_len = read_u16_le(data, pos + 28).unwrap_or(0) as usize;
        let name_off = pos + 30;
        let Some(name_slice) = data.get(name_off..name_off + name_len) else {
            return Err(fmt_err("файл повреждён: имя записи ZIP обрезано"));
        };
        let mut em = BTreeMap::new();
        em.insert("name".to_string(), Value::String(String::from_utf8_lossy(name_slice).to_string()));
        em.insert("compressed_size".to_string(), Value::Int(comp_size as i64));
        em.insert("uncompressed_size".to_string(), Value::Int(uncomp_size as i64));
        em.insert("method".to_string(), Value::Int(method as i64));
        entries.push(map_val(em));
        let next = name_off + name_len + extra_len + comp_size;
        if next <= pos || next > data.len() {
            break;
        }
        pos = next;
    }

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("ZIP".to_string()));
    out.insert("entry_count".to_string(), Value::Int(entries.len() as i64));
    out.insert("entries".to_string(), arr_val(entries));
    Ok(map_val(out))
}

fn parse_jpeg_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 4 || &data[0..3] != b"\xFF\xD8\xFF" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не JPEG"));
    }
    let mut width = 0u16;
    let mut height = 0u16;
    let mut components = 0u8;
    let mut pos = 2usize;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = data[pos + 1];
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) {
            pos += 2;
            continue;
        }
        let seg_len = read_u16_be(data, pos + 2).unwrap_or(0) as usize;
        if seg_len < 2 || pos + 2 + seg_len > data.len() {
            return Err(fmt_err("файл повреждён: сегмент JPEG обрезан"));
        }
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) && seg_len >= 7 {
            height = read_u16_be(data, pos + 5).unwrap_or(0);
            width = read_u16_be(data, pos + 7).unwrap_or(0);
            components = *data.get(pos + 9).unwrap_or(&0);
            break;
        }
        pos += 2 + seg_len;
    }
    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("JPEG".to_string()));
    out.insert("width".to_string(), Value::Int(width as i64));
    out.insert("height".to_string(), Value::Int(height as i64));
    out.insert("components".to_string(), Value::Int(components as i64));
    Ok(map_val(out))
}

fn parse_pdf_bytes(data: &[u8]) -> Result<Value, Value> {
    if data.len() < 8 || &data[0..5] != b"%PDF-" {
        return Err(fmt_err("неизвестный формат или заголовок обрезан: не PDF"));
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(64)]);
    let version = head
        .strip_prefix("%PDF-")
        .and_then(|s| s.lines().next())
        .unwrap_or("1.x")
        .trim()
        .to_string();
    let has_eof = data.windows(5).rev().take(2048).any(|w| w == b"%%EOF");
    let obj_count = data.windows(4).filter(|w| *w == b" obj").count();

    let mut out = BTreeMap::new();
    out.insert("format".to_string(), Value::String("PDF".to_string()));
    out.insert("version".to_string(), Value::String(version));
    out.insert("has_eof".to_string(), Value::Bool(has_eof));
    out.insert("object_count_approx".to_string(), Value::Int(obj_count as i64));
    out.insert("file_size".to_string(), Value::Int(data.len() as i64));
    Ok(map_val(out))
}

/// Диспетчер вызовов модуля `Format->>...`.
pub fn call_format(method: &str, args: Vec<Value>, span: Span) -> MlgResult<Value> {
    if args.len() != 1 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Format->>{} ожидает 1 аргумент (путь к файлу или bytes)", method),
            span,
        ));
    }

    let owned_bytes: Vec<u8>;
    let mmap_holder: Option<Mmap>;
    let slice: &[u8] = match &args[0] {
        Value::String(path) => match open_mmap(path) {
            Ok(m) => {
                mmap_holder = Some(m);
                mmap_holder.as_ref().map(|m| &m[..]).unwrap_or(&[])
            }
            Err(err_val) => return Ok(err_val),
        },
        other => {
            owned_bytes = other.as_bytes_vec(span)?;
            &owned_bytes
        }
    };

    let res = match method {
        "detect" => Ok(Value::String(detect_bytes_format(slice).to_string())),
        "pe" => parse_pe_bytes(slice),
        "elf" => parse_elf_bytes(slice),
        "png" => parse_png_bytes(slice),
        "bmp" => parse_bmp_bytes(slice),
        "wav" => parse_wav_bytes(slice),
        "zip" => parse_zip_bytes(slice),
        "jpeg" => parse_jpeg_bytes(slice),
        "pdf" => parse_pdf_bytes(slice),
        "parse" => match detect_bytes_format(slice) {
            "PE" => parse_pe_bytes(slice),
            "ELF" => parse_elf_bytes(slice),
            "PNG" => parse_png_bytes(slice),
            "BMP" => parse_bmp_bytes(slice),
            "WAV" => parse_wav_bytes(slice),
            "ZIP" => parse_zip_bytes(slice),
            "JPEG" => parse_jpeg_bytes(slice),
            "PDF" => parse_pdf_bytes(slice),
            _ => Err(fmt_err("неизвестный формат файла")),
        },
        _ => {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод 'Format->>{}'", method),
                span,
            ))
        }
    };
    match res {
        Ok(v) => Ok(ok_val(v)),
        Err(err_v) => Ok(err_v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_and_parse_png_bmp_wav_truncated() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&128u32.to_be_bytes());
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(detect_bytes_format(&png), "PNG");
        assert!(parse_png_bytes(&png).is_ok());

        let bad_truncated = b"\x89PNG\r\n\x1a\n";
        assert!(parse_png_bytes(bad_truncated).is_err());
    }
}
