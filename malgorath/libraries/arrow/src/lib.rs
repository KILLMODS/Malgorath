use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use rand::Rng;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::rc::Rc;

/// RGBA-цвет в диапазоне 0..=255.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    pub fn to_svg_attr(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn opacity_f64(self) -> f64 {
        self.a as f64 / 255.0
    }
}

/// Сохранённое состояние курсора-стрелки для `save_state()` / `restore_state()`.
#[derive(Debug, Clone)]
pub struct ArrowState {
    pub x: f64,
    pub y: f64,
    pub heading_deg: f64,
    pub pen_down: bool,
    pub pen_size: f64,
    pub pen_color: ColorRgba,
    pub fill_color: Option<ColorRgba>,
    pub pen_style: String,
    pub opacity: f64,
    pub shape: String,
    pub cursor_size: f64,
    pub visible: bool,
    pub speed: i64,
}

/// Курсор-стрелка `Arrow`.
#[derive(Debug, Clone)]
pub struct ArrowCursor {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub heading_deg: f64,
    pub pen_down: bool,
    pub pen_size: f64,
    pub pen_color: ColorRgba,
    pub fill_color: Option<ColorRgba>,
    pub fill_gradient_to: Option<ColorRgba>,
    pub pen_style: String,
    pub opacity: f64,
    pub shape: String,
    pub cursor_size: f64,
    pub visible: bool,
    pub speed: i64,
    pub filling_poly: Option<Vec<(f64, f64)>>,
    pub state_stack: Vec<ArrowState>,
}

impl ArrowCursor {
    pub fn new(id: u64, x: f64, y: f64) -> Self {
        Self {
            id,
            x,
            y,
            heading_deg: 0.0,
            pen_down: true,
            pen_size: 2.0,
            pen_color: ColorRgba::new(20, 24, 38, 255),
            fill_color: None,
            fill_gradient_to: None,
            pen_style: "solid".to_string(),
            opacity: 1.0,
            shape: "arrow".to_string(),
            cursor_size: 1.0,
            visible: true,
            speed: 5,
            filling_poly: None,
            state_stack: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlotSeries {
    pub kind: String,
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
    pub labels: Vec<String>,
    pub label: String,
    pub color: ColorRgba,
    pub width: f64,
    pub marker: String,
    pub secondary_y: bool,
}

#[derive(Debug, Clone)]
pub struct PlotAnnotation {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Clone)]
pub struct PlotSettings {
    pub title: String,
    pub xlabel: String,
    pub ylabel: String,
    pub y2label: String,
    pub show_grid: bool,
    pub show_legend: bool,
    pub log_y: bool,
    pub series: Vec<PlotSeries>,
    pub annotations: Vec<PlotAnnotation>,
    pub palette_idx: usize,
}

impl Default for PlotSettings {
    fn default() -> Self {
        Self {
            title: String::new(),
            xlabel: "X".to_string(),
            ylabel: "Y".to_string(),
            y2label: String::new(),
            show_grid: true,
            show_legend: true,
            log_y: false,
            series: Vec::new(),
            annotations: Vec::new(),
            palette_idx: 0,
        }
    }
}

/// Внутреннее состояние холста `Arrow@1.0` (растр + векторный SVG-поток).
pub struct ArrowCanvas {
    pub width: u32,
    pub height: u32,
    pub title: String,
    pub has_window: bool,
    pub image: RgbaImage,
    pub bg_color: ColorRgba,
    pub bg_gradient_to: Option<ColorRgba>,
    pub bg_gradient_vertical: bool,
    pub svg_elements: Vec<String>,
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub world_bounds: Option<(f64, f64, f64, f64)>,
    pub auto_update: bool,
    pub symmetry_n: usize,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub max_ops_per_frame: usize,
    pub op_count: usize,
    pub frame_ops: usize,
    pub arrows: HashMap<u64, ArrowCursor>,
    pub active_arrow: u64,
    pub next_arrow_id: u64,
    pub events: VecDeque<BTreeMap<String, Value>>,
    pub callbacks: HashMap<String, String>,
    pub plot: PlotSettings,
}

/// Реестр холста и стрелок `Arrow@1.0`.
pub struct ArrowRegistry {
    pub canvas: Option<ArrowCanvas>,
}

impl Default for ArrowRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ArrowRegistry {
    pub fn new() -> Self {
        Self { canvas: None }
    }

    pub fn ensure_canvas(&mut self) -> &mut ArrowCanvas {
        self.canvas
            .get_or_insert_with(|| ArrowCanvas::new(800, 600, "Malgorath Arrow", false))
    }
}

impl ArrowCanvas {
    pub fn new(width: u32, height: u32, title: &str, has_window: bool) -> Self {
        let w = width.clamp(16, 8192);
        let h = height.clamp(16, 8192);
        let bg = ColorRgba::new(255, 255, 255, 255);
        let mut img = RgbaImage::new(w, h);
        for px in img.pixels_mut() {
            *px = Rgba([bg.r, bg.g, bg.b, bg.a]);
        }
        let mut arrows = HashMap::new();
        arrows.insert(1, ArrowCursor::new(1, 0.0, 0.0));
        Self {
            width: w,
            height: h,
            title: title.to_string(),
            has_window,
            image: img,
            bg_color: bg,
            bg_gradient_to: None,
            bg_gradient_vertical: true,
            svg_elements: Vec::new(),
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            world_bounds: None,
            auto_update: true,
            symmetry_n: 1,
            mirror_x: false,
            mirror_y: false,
            max_ops_per_frame: 2_000_000,
            op_count: 0,
            frame_ops: 0,
            arrows,
            active_arrow: 1,
            next_arrow_id: 2,
            events: VecDeque::new(),
            callbacks: HashMap::new(),
            plot: PlotSettings::default(),
        }
    }

    fn tick_op(&mut self, span: Span) -> MlgResult<()> {
        self.op_count += 1;
        self.frame_ops += 1;
        if self.frame_ops > self.max_ops_per_frame {
            return Err(Diagnostic::error(
                ErrorKind::ArrowError,
                format!(
                    "Превышен лимит операций рисования на кадр ({})",
                    self.max_ops_per_frame
                ),
                span,
            ));
        }
        Ok(())
    }

    /// Преобразует координаты мира Arrow (0,0 в центре, +Y вверх) в пиксельные координаты экрана.
    pub fn world_to_screen(&self, wx: f64, wy: f64) -> (f64, f64) {
        if let Some((xmin, ymin, xmax, ymax)) = self.world_bounds {
            let dx = (xmax - xmin).abs().max(1e-9);
            let dy = (ymax - ymin).abs().max(1e-9);
            let sx = ((wx - xmin) / dx) * (self.width as f64);
            let sy = (1.0 - (wy - ymin) / dy) * (self.height as f64);
            return (sx * self.zoom + self.pan_x, sy * self.zoom + self.pan_y);
        }
        let cx = self.width as f64 / 2.0 + self.pan_x;
        let cy = self.height as f64 / 2.0 + self.pan_y;
        (cx + wx * self.zoom, cy - wy * self.zoom)
    }

    fn put_pixel_blend(&mut self, x: i32, y: i32, color: ColorRgba, opacity: f64) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let alpha = ((color.a as f64 / 255.0) * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let dst = self.image.get_pixel_mut(x as u32, y as u32);
        let inv = 1.0 - alpha;
        dst[0] = (color.r as f64 * alpha + dst[0] as f64 * inv).round().clamp(0.0, 255.0) as u8;
        dst[1] = (color.g as f64 * alpha + dst[1] as f64 * inv).round().clamp(0.0, 255.0) as u8;
        dst[2] = (color.b as f64 * alpha + dst[2] as f64 * inv).round().clamp(0.0, 255.0) as u8;
        dst[3] = 255;
    }

    fn draw_screen_disc(&mut self, cx: f64, cy: f64, radius: f64, color: ColorRgba, opacity: f64) {
        let r = radius.max(0.5);
        let min_x = (cx - r).floor() as i32;
        let max_x = (cx + r).ceil() as i32;
        let min_y = (cy - r).floor() as i32;
        let max_y = (cy + r).ceil() as i32;
        let r2 = r * r;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let dx = px as f64 + 0.5 - cx;
                let dy = py as f64 + 0.5 - cy;
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel_blend(px, py, color, opacity);
                }
            }
        }
    }

    pub fn draw_screen_line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: ColorRgba,
        width: f64,
        opacity: f64,
        style: &str,
        emit_svg: bool,
    ) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = (dist.ceil() as usize).max(1);
        let radius = (width * 0.5).max(0.5);
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let px = x0 + dx * t;
            let py = y0 + dy * t;
            let pos = dist * t;
            let draw = match style {
                "dash" => ((pos / 8.0) as usize) % 2 == 0,
                "dot" => ((pos / 4.0) as usize) % 2 == 0,
                _ => true,
            };
            if draw {
                self.draw_screen_disc(px, py, radius, color, opacity);
            }
        }
        if emit_svg {
            let dash_attr = match style {
                "dash" => " stroke-dasharray=\"8,5\"",
                "dot" => " stroke-dasharray=\"2,4\"",
                _ => "",
            };
            self.svg_elements.push(format!(
                "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\" stroke-linecap=\"round\"{} />",
                x0,
                y0,
                x1,
                y1,
                color.to_svg_attr(),
                width.max(0.5),
                opacity * color.opacity_f64(),
                dash_attr
            ));
        }
    }

    pub fn draw_world_line(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: ColorRgba,
        width: f64,
        opacity: f64,
        style: &str,
        span: Span,
    ) -> MlgResult<()> {
        self.tick_op(span)?;
        let mut transforms: Vec<(f64, f64, f64, f64)> = Vec::new();
        let sym = self.symmetry_n.max(1);
        for k in 0..sym {
            let angle = 2.0 * std::f64::consts::PI * (k as f64) / (sym as f64);
            let (ca, sa) = (angle.cos(), angle.sin());
            let rx0 = x0 * ca - y0 * sa;
            let ry0 = x0 * sa + y0 * ca;
            let rx1 = x1 * ca - y1 * sa;
            let ry1 = x1 * sa + y1 * ca;
            transforms.push((rx0, ry0, rx1, ry1));
            if self.mirror_x {
                transforms.push((-rx0, ry0, -rx1, ry1));
            }
            if self.mirror_y {
                transforms.push((rx0, -ry0, rx1, -ry1));
            }
            if self.mirror_x && self.mirror_y {
                transforms.push((-rx0, -ry0, -rx1, -ry1));
            }
        }
        for (ax, ay, bx, by) in transforms {
            let (sx0, sy0) = self.world_to_screen(ax, ay);
            let (sx1, sy1) = self.world_to_screen(bx, by);
            self.draw_screen_line(sx0, sy0, sx1, sy1, color, width, opacity, style, true);
        }
        Ok(())
    }

    pub fn fill_screen_polygon(
        &mut self,
        pts: &[(f64, f64)],
        fill: ColorRgba,
        opacity: f64,
        emit_svg: bool,
    ) {
        if pts.len() < 3 {
            return;
        }
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &(_, y) in pts {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let iy0 = (min_y.floor() as i32).max(0);
        let iy1 = (max_y.ceil() as i32).min(self.height as i32 - 1);
        for y in iy0..=iy1 {
            let fy = y as f64 + 0.5;
            let mut xs = Vec::new();
            for i in 0..pts.len() {
                let (x1, y1) = pts[i];
                let (x2, y2) = pts[(i + 1) % pts.len()];
                if (y1 <= fy && y2 > fy) || (y2 <= fy && y1 > fy) {
                    let x = x1 + (fy - y1) * (x2 - x1) / (y2 - y1);
                    xs.push(x);
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in xs.chunks_exact(2) {
                let x_start = (pair[0].floor() as i32).max(0);
                let x_end = (pair[1].ceil() as i32).min(self.width as i32 - 1);
                for x in x_start..=x_end {
                    self.put_pixel_blend(x, y, fill, opacity);
                }
            }
        }
        if emit_svg {
            let pts_str: Vec<String> = pts
                .iter()
                .map(|(x, y)| format!("{:.2},{:.2}", x, y))
                .collect();
            self.svg_elements.push(format!(
                "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{:.3}\" />",
                pts_str.join(" "),
                fill.to_svg_attr(),
                opacity * fill.opacity_f64()
            ));
        }
    }

    pub fn draw_screen_text(
        &mut self,
        text: &str,
        sx: f64,
        sy: f64,
        color: ColorRgba,
        scale: usize,
        align: &str,
        angle_deg: f64,
        emit_svg: bool,
    ) {
        let s = scale.clamp(1, 12);
        let char_w = 6 * s;
        let total_w = text.chars().count() * char_w;
        let x_offset = match align {
            "center" => -(total_w as f64) / 2.0,
            "right" => -(total_w as f64),
            _ => 0.0,
        };
        let rad = angle_deg.to_radians();
        let (ca, sa) = (rad.cos(), rad.sin());
        for (idx, ch) in text.chars().enumerate() {
            let glyph = bitmap_glyph_5x7(ch);
            let gx_base = x_offset + (idx * char_w) as f64;
            for (row_idx, row_bits) in glyph.iter().enumerate() {
                for col_idx in 0..5 {
                    if (row_bits >> (4 - col_idx)) & 1 == 1 {
                        for dy in 0..s {
                            for dx in 0..s {
                                let lx = gx_base + (col_idx * s + dx) as f64;
                                let ly = (row_idx * s + dy) as f64 - (3.5 * s as f64);
                                let rx = sx + lx * ca - ly * sa;
                                let ry = sy + lx * sa + ly * ca;
                                self.put_pixel_blend(rx.round() as i32, ry.round() as i32, color, 1.0);
                            }
                        }
                    }
                }
            }
        }
        if emit_svg {
            let anchor = match align {
                "center" => "middle",
                "right" => "end",
                _ => "start",
            };
            let font_px = 7 * s + 5;
            let escaped = escape_xml(text);
            let transform = if angle_deg.abs() > 1e-6 {
                format!(" transform=\"rotate({:.2} {:.2} {:.2})\"", angle_deg, sx, sy)
            } else {
                String::new()
            };
            self.svg_elements.push(format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" fill=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" text-anchor=\"{}\"{}>{}</text>",
                sx,
                sy + (font_px as f64 * 0.35),
                color.to_svg_attr(),
                font_px,
                anchor,
                transform,
                escaped
            ));
        }
    }

    pub fn fill_background(&mut self) {
        let w = self.width;
        let h = self.height;
        let c1 = self.bg_color;
        if let Some(c2) = self.bg_gradient_to {
            for y in 0..h {
                for x in 0..w {
                    let t = if self.bg_gradient_vertical {
                        y as f64 / (h.max(2) - 1) as f64
                    } else {
                        x as f64 / (w.max(2) - 1) as f64
                    };
                    let r = lerp_u8(c1.r, c2.r, t);
                    let g = lerp_u8(c1.g, c2.g, t);
                    let b = lerp_u8(c1.b, c2.b, t);
                    self.image.put_pixel(x, y, Rgba([r, g, b, 255]));
                }
            }
        } else {
            for px in self.image.pixels_mut() {
                *px = Rgba([c1.r, c1.g, c1.b, c1.a]);
            }
        }
    }

    pub fn render_svg(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
            self.width, self.height, self.width, self.height
        ));
        if let Some(c2) = self.bg_gradient_to {
            let (x2, y2) = if self.bg_gradient_vertical {
                ("0%", "100%")
            } else {
                ("100%", "0%")
            };
            out.push_str(&format!(
                "  <defs><linearGradient id=\"bgGrad\" x1=\"0%\" y1=\"0%\" x2=\"{}\" y2=\"{}\"><stop offset=\"0%\" stop-color=\"{}\"/><stop offset=\"100%\" stop-color=\"{}\"/></linearGradient></defs>\n",
                x2,
                y2,
                self.bg_color.to_svg_attr(),
                c2.to_svg_attr()
            ));
            out.push_str("  <rect width=\"100%\" height=\"100%\" fill=\"url(#bgGrad)\"/>\n");
        } else {
            out.push_str(&format!(
                "  <rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
                self.bg_color.to_svg_attr()
            ));
        }
        for el in &self.svg_elements {
            out.push_str("  ");
            out.push_str(el);
            out.push('\n');
        }
        out.push_str("</svg>\n");
        out
    }

    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".svg") {
            return std::fs::write(path, self.render_svg())
                .map_err(|e| format!("Не удалось записать SVG '{}': {}", path, e));
        }
        let fmt = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            ImageFormat::Jpeg
        } else if lower.ends_with(".bmp") {
            ImageFormat::Bmp
        } else {
            ImageFormat::Png
        };
        if fmt == ImageFormat::Jpeg {
            let rgb = DynamicImage::ImageRgba8(self.image.clone()).to_rgb8();
            let mut file = File::create(path)
                .map_err(|e| format!("Не удалось создать JPEG '{}': {}", path, e))?;
            rgb.write_to(&mut file, ImageFormat::Jpeg)
                .map_err(|e| format!("Ошибка записи JPEG '{}': {}", path, e))?;
        } else {
            self.image
                .save_with_format(path, fmt)
                .map_err(|e| format!("Ошибка сохранения изображения '{}': {}", path, e))?;
        }
        Ok(())
    }
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f64 + (b as f64 - a as f64) * t).round().clamp(0.0, 255.0) as u8
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn bitmap_glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        '/' => [0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000],
        ' ' => [0; 7],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

/// Разбирает цвет из имени, HEX `#rrggbb`/`#rrggbbaa`, или кортежа/строки `rgb(...)`.
pub fn parse_color_value(v: &Value, span: Span) -> MlgResult<ColorRgba> {
    match v {
        Value::Tuple(t) | Value::Array(_) => {
            let nums = v.as_f64_vec(span)?;
            if nums.len() >= 3 {
                let r = nums[0].clamp(0.0, 255.0) as u8;
                let g = nums[1].clamp(0.0, 255.0) as u8;
                let b = nums[2].clamp(0.0, 255.0) as u8;
                let a = if nums.len() >= 4 {
                    if nums[3] <= 1.0 && nums[3] >= 0.0 && nums[3].fract() != 0.0 {
                        (nums[3] * 255.0).round() as u8
                    } else {
                        nums[3].clamp(0.0, 255.0) as u8
                    }
                } else {
                    255
                };
                return Ok(ColorRgba::new(r, g, b, a));
            }
            if let Value::Tuple(ref items) = v {
                let _ = items;
            }
            Err(Diagnostic::error(
                ErrorKind::ArrowError,
                "Кортеж цвета должен содержать 3 или 4 числа (R, G, B, [A])",
                span,
            ))
        }
        Value::String(s) => parse_color_str(s, span),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался цвет (string или кортеж RGB), получено '{}'", other),
            span,
        )),
    }
}

pub fn parse_color_str(raw: &str, span: Span) -> MlgResult<ColorRgba> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            return Ok(ColorRgba::new(r, g, b, 255));
        } else if hex.len() == 8 {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            let a = u8::from_str_radix(&hex[6..8], 16)
                .map_err(|_| Diagnostic::error(ErrorKind::ArrowError, format!("Некорректный HEX-цвет '{}'", raw), span))?;
            return Ok(ColorRgba::new(r, g, b, a));
        }
        return Err(Diagnostic::error(
            ErrorKind::ArrowError,
            format!("HEX-цвет '{}' должен иметь вид #RRGGBB или #RRGGBBAA", raw),
            span,
        ));
    }
    let c = match s.as_str() {
        "black" | "чёрный" => ColorRgba::new(0, 0, 0, 255),
        "white" | "белый" => ColorRgba::new(255, 255, 255, 255),
        "red" | "красный" => ColorRgba::new(220, 38, 38, 255),
        "green" | "зелёный" => ColorRgba::new(22, 163, 74, 255),
        "blue" | "синий" => ColorRgba::new(37, 99, 235, 255),
        "yellow" | "жёлтый" => ColorRgba::new(234, 179, 8, 255),
        "orange" | "оранжевый" => ColorRgba::new(249, 115, 22, 255),
        "purple" | "фиолетовый" => ColorRgba::new(147, 51, 234, 255),
        "violet" => ColorRgba::new(139, 92, 246, 255),
        "indigo" => ColorRgba::new(79, 70, 229, 255),
        "cyan" | "голубой" => ColorRgba::new(6, 182, 212, 255),
        "magenta" => ColorRgba::new(217, 70, 239, 255),
        "pink" | "розовый" => ColorRgba::new(236, 72, 153, 255),
        "teal" => ColorRgba::new(20, 184, 166, 255),
        "lime" => ColorRgba::new(132, 204, 22, 255),
        "gold" | "золотой" => ColorRgba::new(245, 158, 11, 255),
        "silver" | "серебряный" => ColorRgba::new(203, 213, 225, 255),
        "gray" | "grey" | "серый" => ColorRgba::new(100, 116, 139, 255),
        "navy" => ColorRgba::new(30, 58, 138, 255),
        "maroon" => ColorRgba::new(127, 29, 29, 255),
        "brown" | "коричневый" => ColorRgba::new(120, 53, 15, 255),
        "coral" => ColorRgba::new(251, 113, 133, 255),
        "crimson" => ColorRgba::new(190, 18, 60, 255),
        "turquoise" => ColorRgba::new(45, 212, 191, 255),
        _ => {
            return Err(Diagnostic::error(
                ErrorKind::ArrowError,
                format!("Неизвестное имя цвета '{}'", raw),
                span,
            ))
        }
    };
    Ok(c)
}

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> ColorRgba {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    ColorRgba::new(
        ((r1 + m) * 255.0).round() as u8,
        ((g1 + m) * 255.0).round() as u8,
        ((b1 + m) * 255.0).round() as u8,
        255,
    )
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> ColorRgba {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    ColorRgba::new(
        ((r1 + m) * 255.0).round() as u8,
        ((g1 + m) * 255.0).round() as u8,
        ((b1 + m) * 255.0).round() as u8,
        255,
    )
}

fn palette_colors(name: &str) -> Vec<ColorRgba> {
    match name.to_ascii_lowercase().as_str() {
        "neon" => vec![
            ColorRgba::new(0, 245, 212, 255),
            ColorRgba::new(241, 91, 181, 255),
            ColorRgba::new(254, 228, 64, 255),
            ColorRgba::new(0, 187, 249, 255),
            ColorRgba::new(155, 93, 229, 255),
        ],
        "pastel" => vec![
            ColorRgba::new(255, 179, 186, 255),
            ColorRgba::new(255, 223, 186, 255),
            ColorRgba::new(255, 255, 186, 255),
            ColorRgba::new(186, 255, 201, 255),
            ColorRgba::new(186, 225, 255, 255),
        ],
        "fire" => vec![
            ColorRgba::new(127, 29, 29, 255),
            ColorRgba::new(220, 38, 38, 255),
            ColorRgba::new(249, 115, 22, 255),
            ColorRgba::new(250, 204, 21, 255),
        ],
        "ocean" => vec![
            ColorRgba::new(15, 23, 42, 255),
            ColorRgba::new(30, 64, 175, 255),
            ColorRgba::new(2, 132, 199, 255),
            ColorRgba::new(34, 211, 238, 255),
            ColorRgba::new(153, 246, 228, 255),
        ],
        _ => vec![
            ColorRgba::new(37, 99, 235, 255),
            ColorRgba::new(220, 38, 38, 255),
            ColorRgba::new(22, 163, 74, 255),
            ColorRgba::new(245, 158, 11, 255),
            ColorRgba::new(147, 51, 234, 255),
            ColorRgba::new(6, 182, 212, 255),
        ],
    }
}

/// Разбирает необязательный `ArrowHandle` в начале списка аргументов: если первый аргумент — `ArrowHandle`,
/// возвращает `(id, &args[1..])`, иначе `(canvas.active_arrow, args)`.
fn split_arrow_arg<'a>(canvas: &ArrowCanvas, args: &'a [Value]) -> (u64, &'a [Value]) {
    if let Some(Value::ArrowHandle(id)) = args.first() {
        (*id, &args[1..])
    } else {
        (canvas.active_arrow, args)
    }
}

fn move_arrow(canvas: &mut ArrowCanvas, arrow_id: u64, dist: f64, span: Span) -> MlgResult<()> {
    let cur = canvas
        .arrows
        .get(&arrow_id)
        .ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, format!("Стрелка #{} не найдена", arrow_id), span))?
        .clone();
    let rad = cur.heading_deg.to_radians();
    let nx = cur.x + dist * rad.cos();
    let ny = cur.y + dist * rad.sin();
    if cur.pen_down {
        canvas.draw_world_line(
            cur.x,
            cur.y,
            nx,
            ny,
            cur.pen_color,
            cur.pen_size,
            cur.opacity,
            &cur.pen_style,
            span,
        )?;
    }
    if let Some(c) = canvas.arrows.get_mut(&arrow_id) {
        c.x = nx;
        c.y = ny;
        if let Some(ref mut poly) = c.filling_poly {
            poly.push((nx, ny));
        }
    }
    Ok(())
}

fn draw_tree_recursive(
    canvas: &mut ArrowCanvas,
    x: f64,
    y: f64,
    angle_deg: f64,
    len: f64,
    depth: i64,
    branch_angle: f64,
    scale: f64,
    span: Span,
) -> MlgResult<()> {
    if depth <= 0 || len < 1.0 {
        return Ok(());
    }
    let rad = angle_deg.to_radians();
    let nx = x + len * rad.cos();
    let ny = y + len * rad.sin();
    let color = if depth <= 2 {
        ColorRgba::new(34, 197, 94, 255)
    } else {
        ColorRgba::new(120, 53, 15, 255)
    };
    let width = (depth as f64 * 0.85).max(1.0);
    canvas.draw_world_line(x, y, nx, ny, color, width, 1.0, "solid", span)?;
    draw_tree_recursive(
        canvas,
        nx,
        ny,
        angle_deg + branch_angle,
        len * scale,
        depth - 1,
        branch_angle,
        scale,
        span,
    )?;
    draw_tree_recursive(
        canvas,
        nx,
        ny,
        angle_deg - branch_angle,
        len * scale,
        depth - 1,
        branch_angle,
        scale,
        span,
    )?;
    Ok(())
}

fn koch_segment(
    canvas: &mut ArrowCanvas,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    depth: i64,
    color: ColorRgba,
    width: f64,
    span: Span,
) -> MlgResult<()> {
    if depth <= 0 {
        return canvas.draw_world_line(x1, y1, x2, y2, color, width, 1.0, "solid", span);
    }
    let dx = (x2 - x1) / 3.0;
    let dy = (y2 - y1) / 3.0;
    let ax = x1 + dx;
    let ay = y1 + dy;
    let cx = x1 + 2.0 * dx;
    let cy = y1 + 2.0 * dy;
    let cos60 = 0.5;
    let sin60 = (3.0f64).sqrt() / 2.0;
    let bx = ax + (dx * cos60 - dy * sin60);
    let by = ay + (dx * sin60 + dy * cos60);
    koch_segment(canvas, x1, y1, ax, ay, depth - 1, color, width, span)?;
    koch_segment(canvas, ax, ay, bx, by, depth - 1, color, width, span)?;
    koch_segment(canvas, bx, by, cx, cy, depth - 1, color, width, span)?;
    koch_segment(canvas, cx, cy, x2, y2, depth - 1, color, width, span)?;
    Ok(())
}

fn sierpinski_rec(
    canvas: &mut ArrowCanvas,
    x: f64,
    y: f64,
    size: f64,
    depth: i64,
    color: ColorRgba,
    width: f64,
    span: Span,
) -> MlgResult<()> {
    let h = size * (3.0f64).sqrt() / 2.0;
    if depth <= 0 {
        let p0 = (x, y);
        let p1 = (x + size, y);
        let p2 = (x + size / 2.0, y + h);
        canvas.draw_world_line(p0.0, p0.1, p1.0, p1.1, color, width, 1.0, "solid", span)?;
        canvas.draw_world_line(p1.0, p1.1, p2.0, p2.1, color, width, 1.0, "solid", span)?;
        canvas.draw_world_line(p2.0, p2.1, p0.0, p0.1, color, width, 1.0, "solid", span)?;
        return Ok(());
    }
    let half = size / 2.0;
    sierpinski_rec(canvas, x, y, half, depth - 1, color, width, span)?;
    sierpinski_rec(canvas, x + half, y, half, depth - 1, color, width, span)?;
    sierpinski_rec(canvas, x + half / 2.0, y + h / 2.0, half, depth - 1, color, width, span)?;
    Ok(())
}

fn render_all_plots(canvas: &mut ArrowCanvas, span: Span) -> MlgResult<()> {
    if canvas.plot.series.is_empty() {
        return Ok(());
    }
    let w = canvas.width as f64;
    let h = canvas.height as f64;
    let margin_l = 65.0;
    let margin_r = 45.0;
    let margin_t = 50.0;
    let margin_b = 55.0;
    let pw = (w - margin_l - margin_r).max(40.0);
    let ph = (h - margin_t - margin_b).max(40.0);

    // Определение границ по всем сериям
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for ser in &canvas.plot.series {
        if ser.kind == "pie" || ser.kind == "bar" || ser.kind == "heatmap" {
            continue;
        }
        for (&x, &y) in ser.xs.iter().zip(ser.ys.iter()) {
            let yv = if canvas.plot.log_y && y > 0.0 { y.log10() } else { y };
            if x.is_finite() && yv.is_finite() {
                xmin = xmin.min(x);
                xmax = xmax.max(x);
                ymin = ymin.min(yv);
                ymax = ymax.max(yv);
            }
        }
    }
    if !xmin.is_finite() {
        xmin = 0.0;
        xmax = 10.0;
        ymin = 0.0;
        ymax = 10.0;
    }
    if (xmax - xmin).abs() < 1e-9 {
        xmin -= 1.0;
        xmax += 1.0;
    }
    if (ymax - ymin).abs() < 1e-9 {
        ymin -= 1.0;
        ymax += 1.0;
    }

    let axis_col = ColorRgba::new(51, 65, 85, 255);
    let grid_col = ColorRgba::new(226, 232, 240, 255);
    let text_col = ColorRgba::new(15, 23, 42, 255);

    // Сетка и деления осей
    if canvas.plot.show_grid {
        for i in 0..=5 {
            let t = i as f64 / 5.0;
            let gx = margin_l + t * pw;
            let gy = margin_t + t * ph;
            canvas.draw_screen_line(gx, margin_t, gx, margin_t + ph, grid_col, 1.0, 1.0, "solid", true);
            canvas.draw_screen_line(margin_l, gy, margin_l + pw, gy, grid_col, 1.0, 1.0, "solid", true);

            let xv = xmin + t * (xmax - xmin);
            canvas.draw_screen_text(&format!("{:.1}", xv), gx, margin_t + ph + 16.0, text_col, 1, "center", 0.0, true);
            let yv = ymax - t * (ymax - ymin);
            canvas.draw_screen_text(&format!("{:.1}", yv), margin_l - 6.0, gy, text_col, 1, "right", 0.0, true);
        }
    }

    // Оси рамки графика
    canvas.draw_screen_line(margin_l, margin_t, margin_l, margin_t + ph, axis_col, 1.5, 1.0, "solid", true);
    canvas.draw_screen_line(margin_l, margin_t + ph, margin_l + pw, margin_t + ph, axis_col, 1.5, 1.0, "solid", true);

    if !canvas.plot.title.is_empty() {
        let title = canvas.plot.title.clone();
        canvas.draw_screen_text(&title, margin_l + pw / 2.0, 22.0, text_col, 2, "center", 0.0, true);
    }
    let xl = canvas.plot.xlabel.clone();
    let yl = canvas.plot.ylabel.clone();
    canvas.draw_screen_text(&xl, margin_l + pw / 2.0, h - 14.0, text_col, 1, "center", 0.0, true);
    canvas.draw_screen_text(&yl, 16.0, margin_t + ph / 2.0, text_col, 1, "center", -90.0, true);

    let series_clone = canvas.plot.series.clone();
    for ser in &series_clone {
        canvas.tick_op(span)?;
        match ser.kind.as_str() {
            "line" | "area" | "scatter" => {
                let mut pts = Vec::new();
                for (&x, &y) in ser.xs.iter().zip(ser.ys.iter()) {
                    let yv = if canvas.plot.log_y && y > 0.0 { y.log10() } else { y };
                    let sx = margin_l + ((x - xmin) / (xmax - xmin)) * pw;
                    let sy = margin_t + (1.0 - (yv - ymin) / (ymax - ymin)) * ph;
                    pts.push((sx, sy));
                }
                if ser.kind == "area" && pts.len() >= 2 {
                    let mut poly = pts.clone();
                    if let Some(&(last_x, _)) = pts.last() {
                        poly.push((last_x, margin_t + ph));
                    }
                    if let Some(&(first_x, _)) = pts.first() {
                        poly.push((first_x, margin_t + ph));
                    }
                    canvas.fill_screen_polygon(&poly, ser.color, 0.25, true);
                }
                if ser.kind != "scatter" {
                    for pair in pts.windows(2) {
                        canvas.draw_screen_line(
                            pair[0].0,
                            pair[0].1,
                            pair[1].0,
                            pair[1].1,
                            ser.color,
                            ser.width,
                            1.0,
                            "solid",
                            true,
                        );
                    }
                }
                if ser.kind == "scatter" || ser.marker == "circle" {
                    for &(px, py) in &pts {
                        canvas.draw_screen_disc(px, py, (ser.width + 1.5).max(3.0), ser.color, 1.0);
                        canvas.svg_elements.push(format!(
                            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{:.2}\" fill=\"{}\" />",
                            px,
                            py,
                            (ser.width + 1.5).max(3.0),
                            ser.color.to_svg_attr()
                        ));
                    }
                }
            }
            "bar" => {
                let n = ser.ys.len().max(1);
                let max_val = ser.ys.iter().copied().fold(0.0f64, f64::max).max(1e-9);
                let slot_w = pw / n as f64;
                let bar_w = (slot_w * 0.68).max(4.0);
                for (i, &val) in ser.ys.iter().enumerate() {
                    let bh = (val.max(0.0) / max_val) * ph;
                    let bx = margin_l + i as f64 * slot_w + (slot_w - bar_w) / 2.0;
                    let by = margin_t + ph - bh;
                    let poly = vec![
                        (bx, by),
                        (bx + bar_w, by),
                        (bx + bar_w, margin_t + ph),
                        (bx, margin_t + ph),
                    ];
                    canvas.fill_screen_polygon(&poly, ser.color, 0.85, true);
                    if let Some(lbl) = ser.labels.get(i) {
                        canvas.draw_screen_text(lbl, bx + bar_w / 2.0, margin_t + ph + 16.0, text_col, 1, "center", 0.0, true);
                    }
                }
            }
            "pie" => {
                let total: f64 = ser.ys.iter().map(|v| v.max(0.0)).sum::<f64>().max(1e-9);
                let cx = margin_l + pw / 2.0;
                let cy = margin_t + ph / 2.0;
                let r = (pw.min(ph) * 0.38).max(20.0);
                let pal = palette_colors("default");
                let mut angle = -std::f64::consts::FRAC_PI_2;
                for (i, &val) in ser.ys.iter().enumerate() {
                    let sweep = (val.max(0.0) / total) * 2.0 * std::f64::consts::PI;
                    let col = pal[i % pal.len()];
                    let steps = ((sweep * 20.0).ceil() as usize).max(4);
                    let mut poly = vec![(cx, cy)];
                    for s in 0..=steps {
                        let a = angle + sweep * (s as f64 / steps as f64);
                        poly.push((cx + r * a.cos(), cy + r * a.sin()));
                    }
                    canvas.fill_screen_polygon(&poly, col, 0.9, true);
                    if let Some(lbl) = ser.labels.get(i) {
                        let mid = angle + sweep * 0.5;
                        canvas.draw_screen_text(
                            lbl,
                            cx + (r + 18.0) * mid.cos(),
                            cy + (r + 18.0) * mid.sin(),
                            text_col,
                            1,
                            "center",
                            0.0,
                            true,
                        );
                    }
                    angle += sweep;
                }
            }
            _ => {}
        }
    }

    // Легенда
    if canvas.plot.show_legend {
        let mut ly = margin_t + 12.0;
        let lx = margin_l + pw - 130.0;
        for ser in &series_clone {
            if !ser.label.is_empty() {
                canvas.draw_screen_line(lx, ly, lx + 20.0, ly, ser.color, 3.0, 1.0, "solid", true);
                canvas.draw_screen_text(&ser.label, lx + 26.0, ly, text_col, 1, "left", 0.0, true);
                ly += 16.0;
            }
        }
    }

    // Аннотации
    let annots = canvas.plot.annotations.clone();
    for ann in annots {
        let sx = margin_l + ((ann.x - xmin) / (xmax - xmin)) * pw;
        let sy = margin_t + (1.0 - (ann.y - ymin) / (ymax - ymin)) * ph;
        let tx = sx + ann.dx;
        let ty = sy + ann.dy;
        canvas.draw_screen_line(tx, ty, sx, sy, axis_col, 1.5, 1.0, "solid", true);
        canvas.draw_screen_text(&ann.text, tx, ty - 6.0, text_col, 1, "center", 0.0, true);
    }
    Ok(())
}

/// Диспетчер вызовов библиотеки `Arrow@1.0`.
pub fn call_arrow(
    reg: &mut ArrowRegistry,
    func: &str,
    args: &[Value],
    span: Span,
) -> MlgResult<Value> {
    match func {
        "window" => {
            let w = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(800).max(64) as u32;
            let h = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(600).max(64) as u32;
            let title = args.get(2).map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "Malgorath Arrow".to_string());
            reg.canvas = Some(ArrowCanvas::new(w, h, &title, true));
            Ok(Value::ArrowHandle(1))
        }
        "canvas" => {
            let w = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(800).max(16) as u32;
            let h = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(600).max(16) as u32;
            reg.canvas = Some(ArrowCanvas::new(w, h, "Arrow Canvas", false));
            Ok(Value::ArrowHandle(1))
        }
        "clear" | "reset" => {
            let canvas = reg.ensure_canvas();
            canvas.svg_elements.clear();
            canvas.plot.series.clear();
            canvas.plot.annotations.clear();
            canvas.frame_ops = 0;
            canvas.fill_background();
            Ok(Value::Void)
        }
        "bg" | "background" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.bg(color) требует 1 аргумент", span));
            }
            let col = parse_color_value(&args[0], span)?;
            let canvas = reg.ensure_canvas();
            canvas.bg_color = col;
            canvas.bg_gradient_to = None;
            canvas.fill_background();
            Ok(Value::Void)
        }
        "bg_gradient" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.bg_gradient(color1, color2, [vertical]) требует 2..3 аргумента", span));
            }
            let c1 = parse_color_value(&args[0], span)?;
            let c2 = parse_color_value(&args[1], span)?;
            let vertical = args.get(2).map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            let canvas = reg.ensure_canvas();
            canvas.bg_color = c1;
            canvas.bg_gradient_to = Some(c2);
            canvas.bg_gradient_vertical = vertical;
            canvas.fill_background();
            Ok(Value::Void)
        }
        "grid" => {
            let step = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(50.0).max(5.0);
            let col = if let Some(v) = args.get(1) {
                parse_color_value(v, span)?
            } else {
                ColorRgba::new(226, 232, 240, 255)
            };
            let canvas = reg.ensure_canvas();
            let hw = canvas.width as f64 / (2.0 * canvas.zoom.max(0.01));
            let hh = canvas.height as f64 / (2.0 * canvas.zoom.max(0.01));
            let mut x = -((hw / step).floor() * step);
            while x <= hw {
                canvas.draw_world_line(x, -hh, x, hh, col, 1.0, 0.8, "solid", span)?;
                x += step;
            }
            let mut y = -((hh / step).floor() * step);
            while y <= hh {
                canvas.draw_world_line(-hw, y, hw, y, col, 1.0, 0.8, "solid", span)?;
                y += step;
            }
            Ok(Value::Void)
        }
        "axes" => {
            let col = if let Some(v) = args.first() {
                parse_color_value(v, span)?
            } else {
                ColorRgba::new(100, 116, 139, 255)
            };
            let canvas = reg.ensure_canvas();
            let hw = canvas.width as f64 / (2.0 * canvas.zoom.max(0.01));
            let hh = canvas.height as f64 / (2.0 * canvas.zoom.max(0.01));
            canvas.draw_world_line(-hw, 0.0, hw, 0.0, col, 1.5, 1.0, "solid", span)?;
            canvas.draw_world_line(0.0, -hh, 0.0, hh, col, 1.5, 1.0, "solid", span)?;
            Ok(Value::Void)
        }
        "zoom" => {
            let factor = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.zoom(factor) требует аргумент", span))?.as_f64(span)?.max(0.01);
            reg.ensure_canvas().zoom = factor;
            Ok(Value::Void)
        }
        "pan" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.pan(dx, dy) требует 2 аргумента", span));
            }
            let dx = args[0].as_f64(span)?;
            let dy = args[1].as_f64(span)?;
            let c = reg.ensure_canvas();
            c.pan_x = dx;
            c.pan_y = dy;
            Ok(Value::Void)
        }
        "set_coords" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.set_coords(xmin, ymin, xmax, ymax) требует 4 аргумента", span));
            }
            let xmin = args[0].as_f64(span)?;
            let ymin = args[1].as_f64(span)?;
            let xmax = args[2].as_f64(span)?;
            let ymax = args[3].as_f64(span)?;
            reg.ensure_canvas().world_bounds = Some((xmin, ymin, xmax, ymax));
            Ok(Value::Void)
        }
        "new" => {
            let x = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let y = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let canvas = reg.ensure_canvas();
            let id = canvas.next_arrow_id;
            canvas.next_arrow_id += 1;
            canvas.arrows.insert(id, ArrowCursor::new(id, x, y));
            Ok(Value::ArrowHandle(id))
        }
        "use_arrow" => {
            if let Some(Value::ArrowHandle(id)) = args.first() {
                reg.ensure_canvas().active_arrow = *id;
            }
            Ok(Value::Void)
        }
        "forward" | "fd" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let dist = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.forward(n) требует расстояние", span))?.as_f64(span)?;
            move_arrow(canvas, id, dist, span)?;
            Ok(Value::Void)
        }
        "back" | "bk" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let dist = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.back(n) требует расстояние", span))?.as_f64(span)?;
            move_arrow(canvas, id, -dist, span)?;
            Ok(Value::Void)
        }
        "left" | "lt" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let deg = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.left(angle) требует угол", span))?.as_f64(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.heading_deg = (c.heading_deg + deg).rem_euclid(360.0);
            }
            Ok(Value::Void)
        }
        "right" | "rt" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let deg = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.right(angle) требует угол", span))?.as_f64(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.heading_deg = (c.heading_deg - deg).rem_euclid(360.0);
            }
            Ok(Value::Void)
        }
        "set_heading" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let deg = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.set_heading(angle) требует угол", span))?.as_f64(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.heading_deg = deg.rem_euclid(360.0);
            }
            Ok(Value::Void)
        }
        "goto" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            if rest.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.goto(x, y) требует 2 координаты", span));
            }
            let nx = rest[0].as_f64(span)?;
            let ny = rest[1].as_f64(span)?;
            let cur = canvas.arrows.get(&id).cloned().ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
            if cur.pen_down {
                canvas.draw_world_line(cur.x, cur.y, nx, ny, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.x = nx;
                c.y = ny;
                if let Some(ref mut poly) = c.filling_poly {
                    poly.push((nx, ny));
                }
            }
            Ok(Value::Void)
        }
        "jump" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            if rest.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.jump(x, y) требует 2 координаты", span));
            }
            let nx = rest[0].as_f64(span)?;
            let ny = rest[1].as_f64(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.x = nx;
                c.y = ny;
            }
            Ok(Value::Void)
        }
        "home" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.x = 0.0;
                c.y = 0.0;
                c.heading_deg = 0.0;
            }
            Ok(Value::Void)
        }
        "face" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            if rest.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.face(x, y) требует 2 координаты", span));
            }
            let tx = rest[0].as_f64(span)?;
            let ty = rest[1].as_f64(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.heading_deg = (ty - c.y).atan2(tx - c.x).to_degrees().rem_euclid(360.0);
            }
            Ok(Value::Void)
        }
        "distance_to" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            if rest.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.distance_to(x, y) требует 2 координаты", span));
            }
            let tx = rest[0].as_f64(span)?;
            let ty = rest[1].as_f64(span)?;
            let cur = canvas.arrows.get(&id).ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
            Ok(Value::Double(((tx - cur.x).powi(2) + (ty - cur.y).powi(2)).sqrt()))
        }
        "pen_up" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.pen_down = false;
            }
            Ok(Value::Void)
        }
        "pen_down" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.pen_down = true;
            }
            Ok(Value::Void)
        }
        "pen_size" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let w = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.pen_size(w) требует толщину", span))?.as_f64(span)?.max(0.5);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.pen_size = w;
            }
            Ok(Value::Void)
        }
        "pen_color" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let col = if rest.len() >= 3 {
                ColorRgba::new(
                    rest[0].as_i64(span)?.clamp(0, 255) as u8,
                    rest[1].as_i64(span)?.clamp(0, 255) as u8,
                    rest[2].as_i64(span)?.clamp(0, 255) as u8,
                    255,
                )
            } else if let Some(v) = rest.first() {
                parse_color_value(v, span)?
            } else {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.pen_color требует цвет", span));
            };
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.pen_color = col;
            }
            Ok(Value::Void)
        }
        "pen_style" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let st = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.pen_style(style) требует строку", span))?.as_string(span)?;
            if !matches!(st.as_str(), "solid" | "dash" | "dot") {
                return Err(Diagnostic::error(ErrorKind::ArrowError, "Допустимые стили пера: solid, dash, dot", span));
            }
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.pen_style = st;
            }
            Ok(Value::Void)
        }
        "opacity" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let op = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.opacity(0..1) требует число", span))?.as_f64(span)?.clamp(0.0, 1.0);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.opacity = op;
            }
            Ok(Value::Void)
        }
        "shape" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let sh = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.shape(name) требует имя формы", span))?.as_string(span)?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.shape = sh;
            }
            Ok(Value::Void)
        }
        "size" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let sz = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.size(n) требует число", span))?.as_f64(span)?.max(0.1);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.cursor_size = sz;
            }
            Ok(Value::Void)
        }
        "hide" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.visible = false;
            }
            Ok(Value::Void)
        }
        "show" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.visible = true;
            }
            Ok(Value::Void)
        }
        "speed" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let sp = rest.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.speed(0..10) требует число", span))?.as_i64(span)?.clamp(0, 10);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.speed = sp;
            }
            Ok(Value::Void)
        }
        "pause" => {
            let ms = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(16).clamp(0, 10_000) as u64;
            std::thread::sleep(std::time::Duration::from_millis(ms));
            Ok(Value::Void)
        }
        "auto_update" => {
            let flag = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            reg.ensure_canvas().auto_update = flag;
            Ok(Value::Void)
        }
        "update" => {
            let canvas = reg.ensure_canvas();
            canvas.frame_ops = 0;
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "position" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            let cur = canvas.arrows.get(&id).ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
            Ok(Value::Tuple(vec![Value::Double(cur.x), Value::Double(cur.y)]))
        }
        "heading" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            let cur = canvas.arrows.get(&id).ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
            Ok(Value::Double(cur.heading_deg))
        }
        "is_down" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            let cur = canvas.arrows.get(&id).ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
            Ok(Value::Bool(cur.pen_down))
        }
        "save_state" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.state_stack.push(ArrowState {
                    x: c.x,
                    y: c.y,
                    heading_deg: c.heading_deg,
                    pen_down: c.pen_down,
                    pen_size: c.pen_size,
                    pen_color: c.pen_color,
                    fill_color: c.fill_color,
                    pen_style: c.pen_style.clone(),
                    opacity: c.opacity,
                    shape: c.shape.clone(),
                    cursor_size: c.cursor_size,
                    visible: c.visible,
                    speed: c.speed,
                });
            }
            Ok(Value::Void)
        }
        "restore_state" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            let st = canvas
                .arrows
                .get_mut(&id)
                .and_then(|c| c.state_stack.pop())
                .ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стек состояний стрелки пуст", span))?;
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.x = st.x;
                c.y = st.y;
                c.heading_deg = st.heading_deg;
                c.pen_down = st.pen_down;
                c.pen_size = st.pen_size;
                c.pen_color = st.pen_color;
                c.fill_color = st.fill_color;
                c.pen_style = st.pen_style;
                c.opacity = st.opacity;
                c.shape = st.shape;
                c.cursor_size = st.cursor_size;
                c.visible = st.visible;
                c.speed = st.speed;
            }
            Ok(Value::Void)
        }
        // Цвета
        "rgb" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.rgb(r, g, b) требует 3 аргумента", span));
            }
            let c = ColorRgba::new(
                args[0].as_i64(span)?.clamp(0, 255) as u8,
                args[1].as_i64(span)?.clamp(0, 255) as u8,
                args[2].as_i64(span)?.clamp(0, 255) as u8,
                255,
            );
            Ok(Value::String(c.to_hex()))
        }
        "rgba" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.rgba(r, g, b, a) требует 4 аргумента", span));
            }
            let a_val = args[3].as_f64(span)?;
            let a = if a_val <= 1.0 && a_val >= 0.0 && a_val.fract() != 0.0 {
                (a_val * 255.0).round() as u8
            } else {
                a_val.clamp(0.0, 255.0) as u8
            };
            let c = ColorRgba::new(
                args[0].as_i64(span)?.clamp(0, 255) as u8,
                args[1].as_i64(span)?.clamp(0, 255) as u8,
                args[2].as_i64(span)?.clamp(0, 255) as u8,
                a,
            );
            Ok(Value::String(c.to_hex()))
        }
        "hsv" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.hsv(h, s, v) требует 3 аргумента", span));
            }
            let c = hsv_to_rgb(args[0].as_f64(span)?, args[1].as_f64(span)?, args[2].as_f64(span)?);
            Ok(Value::String(c.to_hex()))
        }
        "hsl" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.hsl(h, s, l) требует 3 аргумента", span));
            }
            let c = hsl_to_rgb(args[0].as_f64(span)?, args[1].as_f64(span)?, args[2].as_f64(span)?);
            Ok(Value::String(c.to_hex()))
        }
        "blend" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.blend(c1, c2, t) требует 3 аргумента", span));
            }
            let c1 = parse_color_value(&args[0], span)?;
            let c2 = parse_color_value(&args[1], span)?;
            let t = args[2].as_f64(span)?.clamp(0.0, 1.0);
            let out = ColorRgba::new(
                lerp_u8(c1.r, c2.r, t),
                lerp_u8(c1.g, c2.g, t),
                lerp_u8(c1.b, c2.b, t),
                lerp_u8(c1.a, c2.a, t),
            );
            Ok(Value::String(out.to_hex()))
        }
        "rainbow" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.rainbow(i, n) требует 2 аргумента", span));
            }
            let i = args[0].as_f64(span)?;
            let n = args[1].as_f64(span)?.max(1.0);
            let hue = ((i / n) * 360.0).rem_euclid(360.0);
            Ok(Value::String(hsv_to_rgb(hue, 0.85, 0.95).to_hex()))
        }
        "random_color" => {
            let mut rng = rand::thread_rng();
            let c = hsv_to_rgb(rng.gen_range(0.0..360.0), 0.78, 0.92);
            Ok(Value::String(c.to_hex()))
        }
        "palette" => {
            let name = args.first().map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "default".to_string());
            let cols = palette_colors(&name)
                .into_iter()
                .map(|c| Value::String(c.to_hex()))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(cols))))
        }
        // Заливка
        "fill_color" => {
            let canvas = reg.ensure_canvas();
            let (id, rest) = split_arrow_arg(canvas, args);
            let col = if rest.is_empty() {
                None
            } else {
                Some(parse_color_value(&rest[0], span)?)
            };
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.fill_color = col;
            }
            Ok(Value::Void)
        }
        "begin_fill" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            if let Some(c) = canvas.arrows.get_mut(&id) {
                c.filling_poly = Some(vec![(c.x, c.y)]);
            }
            Ok(Value::Void)
        }
        "end_fill" => {
            let canvas = reg.ensure_canvas();
            let (id, _) = split_arrow_arg(canvas, args);
            let (pts, fill_col, opacity) = {
                let c = canvas.arrows.get_mut(&id).ok_or_else(|| Diagnostic::error(ErrorKind::ArrowError, "Стрелка не найдена", span))?;
                let pts = c.filling_poly.take().unwrap_or_default();
                let col = c.fill_color.unwrap_or(c.pen_color);
                (pts, col, c.opacity)
            };
            let screen_pts: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| canvas.world_to_screen(x, y)).collect();
            canvas.fill_screen_polygon(&screen_pts, fill_col, opacity, true);
            Ok(Value::Void)
        }
        // Фигуры
        "line" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.line(x1, y1, x2, y2) требует 4 аргумента", span));
            }
            let x1 = args[0].as_f64(span)?;
            let y1 = args[1].as_f64(span)?;
            let x2 = args[2].as_f64(span)?;
            let y2 = args[3].as_f64(span)?;
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            canvas.draw_world_line(x1, y1, x2, y2, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            Ok(Value::Void)
        }
        "rect" | "rounded_rect" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.rect(x, y, w, h) требует 4+ аргумента", span));
            }
            let x = args[0].as_f64(span)?;
            let y = args[1].as_f64(span)?;
            let w = args[2].as_f64(span)?;
            let h = args[3].as_f64(span)?;
            let r = if func == "rounded_rect" {
                args.get(4).map(|v| v.as_f64(span)).transpose()?.unwrap_or(8.0).min(w.abs() / 2.0).min(h.abs() / 2.0)
            } else {
                0.0
            };
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let world_pts = if r <= 0.1 {
                vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            } else {
                let mut pts = Vec::new();
                let corners = [
                    (x + w - r, y + h - r, 0.0, 90.0),
                    (x + r, y + h - r, 90.0, 180.0),
                    (x + r, y + r, 180.0, 270.0),
                    (x + w - r, y + r, 270.0, 360.0),
                ];
                for (cx, cy, a0, a1) in corners {
                    for s in 0..=6 {
                        let a = (a0 + (a1 - a0) * (s as f64 / 6.0)).to_radians();
                        pts.push((cx + r * a.cos(), cy + r * a.sin()));
                    }
                }
                pts
            };
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = world_pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..world_pts.len() {
                let (x0, y0) = world_pts[i];
                let (x1, y1) = world_pts[(i + 1) % world_pts.len()];
                canvas.draw_world_line(x0, y0, x1, y1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "circle" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.circle(r) или Arrow.circle(x, y, r)", span));
            }
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let (cx, cy, r) = if args.len() >= 3 {
                (args[0].as_f64(span)?, args[1].as_f64(span)?, args[2].as_f64(span)?)
            } else {
                (cur.x, cur.y, args[0].as_f64(span)?)
            };
            let steps = ((r.abs() * 0.8).ceil() as usize).clamp(24, 180);
            let mut pts = Vec::with_capacity(steps);
            for i in 0..steps {
                let a = 2.0 * std::f64::consts::PI * (i as f64 / steps as f64);
                pts.push((cx + r * a.cos(), cy + r * a.sin()));
            }
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                canvas.draw_world_line(x0, y0, x1, y1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "ellipse" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.ellipse(x, y, rx, ry) требует 4 аргумента", span));
            }
            let cx = args[0].as_f64(span)?;
            let cy = args[1].as_f64(span)?;
            let rx = args[2].as_f64(span)?;
            let ry = args[3].as_f64(span)?;
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = 72usize;
            let mut pts = Vec::with_capacity(steps);
            for i in 0..steps {
                let a = 2.0 * std::f64::consts::PI * (i as f64 / steps as f64);
                pts.push((cx + rx * a.cos(), cy + ry * a.sin()));
            }
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..pts.len() {
                canvas.draw_world_line(pts[i].0, pts[i].1, pts[(i + 1) % steps].0, pts[(i + 1) % steps].1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "arc" => {
            if args.len() < 5 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.arc(x, y, r, start_deg, sweep_deg) требует 5 аргументов", span));
            }
            let cx = args[0].as_f64(span)?;
            let cy = args[1].as_f64(span)?;
            let r = args[2].as_f64(span)?;
            let a0 = args[3].as_f64(span)?;
            let sweep = args[4].as_f64(span)?;
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = ((sweep.abs() / 4.0).ceil() as usize).clamp(8, 180);
            for i in 0..steps {
                let t0 = (a0 + sweep * (i as f64 / steps as f64)).to_radians();
                let t1 = (a0 + sweep * ((i + 1) as f64 / steps as f64)).to_radians();
                canvas.draw_world_line(cx + r * t0.cos(), cy + r * t0.sin(), cx + r * t1.cos(), cy + r * t1.sin(), cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "polygon" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.polygon(n, len) требует 2 аргумента", span));
            }
            let n = args[0].as_i64(span)?.max(3);
            let len = args[1].as_f64(span)?;
            let canvas = reg.ensure_canvas();
            let id = canvas.active_arrow;
            let turn = 360.0 / n as f64;
            for _ in 0..n {
                move_arrow(canvas, id, len, span)?;
                if let Some(c) = canvas.arrows.get_mut(&id) {
                    c.heading_deg = (c.heading_deg + turn).rem_euclid(360.0);
                }
            }
            Ok(Value::Void)
        }
        "star" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.star(rays, outer_r, [inner_r]) требует 2..3 аргумента", span));
            }
            let rays = args[0].as_i64(span)?.max(3) as usize;
            let outer = args[1].as_f64(span)?;
            let inner = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(outer * 0.42);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let total = rays * 2;
            let mut pts = Vec::with_capacity(total);
            for i in 0..total {
                let r = if i % 2 == 0 { outer } else { inner };
                let a = (std::f64::consts::FRAC_PI_2) + 2.0 * std::f64::consts::PI * (i as f64 / total as f64);
                pts.push((cur.x + r * a.cos(), cur.y + r * a.sin()));
            }
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..total {
                canvas.draw_world_line(pts[i].0, pts[i].1, pts[(i + 1) % total].0, pts[(i + 1) % total].1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "triangle" => {
            if args.len() < 6 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.triangle(x1,y1,x2,y2,x3,y3) требует 6 аргументов", span));
            }
            let pts = vec![
                (args[0].as_f64(span)?, args[1].as_f64(span)?),
                (args[2].as_f64(span)?, args[3].as_f64(span)?),
                (args[4].as_f64(span)?, args[5].as_f64(span)?),
            ];
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..3 {
                canvas.draw_world_line(pts[i].0, pts[i].1, pts[(i + 1) % 3].0, pts[(i + 1) % 3].1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "heart" => {
            let cx = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let cy = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let scale = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(6.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = 90usize;
            let mut pts = Vec::with_capacity(steps);
            for i in 0..steps {
                let t = 2.0 * std::f64::consts::PI * (i as f64 / steps as f64);
                let hx = 16.0 * t.sin().powi(3);
                let hy = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                pts.push((cx + hx * scale / 16.0, cy + hy * scale / 16.0));
            }
            if let Some(fill) = cur.fill_color {
                let spts: Vec<(f64, f64)> = pts.iter().map(|&(px, py)| canvas.world_to_screen(px, py)).collect();
                canvas.fill_screen_polygon(&spts, fill, cur.opacity, true);
            }
            for i in 0..steps {
                canvas.draw_world_line(pts[i].0, pts[i].1, pts[(i + 1) % steps].0, pts[(i + 1) % steps].1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "spiral" | "spiral_archimedes" | "spiral_golden" => {
            let turns = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(5.0);
            let spacing = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(8.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = (turns * 40.0).ceil() as usize;
            let phi = (1.0 + 5.0f64.sqrt()) / 2.0;
            let mut prev = (cur.x, cur.y);
            for i in 1..=steps {
                let t = (i as f64 / steps as f64) * turns * 2.0 * std::f64::consts::PI;
                let r = if func == "spiral_golden" {
                    spacing * phi.powf(t / std::f64::consts::FRAC_PI_2).min(600.0)
                } else {
                    spacing * t / (2.0 * std::f64::consts::PI)
                };
                let next = (cur.x + r * t.cos(), cur.y + r * t.sin());
                canvas.draw_world_line(prev.0, prev.1, next.0, next.1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
                prev = next;
            }
            Ok(Value::Void)
        }
        "flower" | "rose" => {
            let petals = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(6.0);
            let r_max = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(100.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = 240usize;
            let mut prev: Option<(f64, f64)> = None;
            for i in 0..=steps {
                let t = 2.0 * std::f64::consts::PI * (i as f64 / steps as f64);
                let r = r_max * (petals * t).cos();
                let pt = (cur.x + r * t.cos(), cur.y + r * t.sin());
                if let Some(p0) = prev {
                    canvas.draw_world_line(p0.0, p0.1, pt.0, pt.1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
                }
                prev = Some(pt);
            }
            Ok(Value::Void)
        }
        "gear" => {
            let teeth = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(12).max(4) as usize;
            let r = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(80.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let mut pts = Vec::new();
            for i in 0..(teeth * 4) {
                let a = 2.0 * std::f64::consts::PI * (i as f64 / (teeth * 4) as f64);
                let rad = if i % 4 == 1 || i % 4 == 2 { r * 1.18 } else { r };
                pts.push((cur.x + rad * a.cos(), cur.y + rad * a.sin()));
            }
            for i in 0..pts.len() {
                let p0 = pts[i];
                let p1 = pts[(i + 1) % pts.len()];
                canvas.draw_world_line(p0.0, p0.1, p1.0, p1.1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "arrow_shape" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.arrow_shape(x1,y1,x2,y2,[head]) требует 4..5 аргументов", span));
            }
            let x1 = args[0].as_f64(span)?;
            let y1 = args[1].as_f64(span)?;
            let x2 = args[2].as_f64(span)?;
            let y2 = args[3].as_f64(span)?;
            let head = args.get(4).map(|v| v.as_f64(span)).transpose()?.unwrap_or(14.0);
            let ang = (y2 - y1).atan2(x2 - x1);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            canvas.draw_world_line(x1, y1, x2, y2, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            let a1 = ang + 2.6;
            let a2 = ang - 2.6;
            canvas.draw_world_line(x2, y2, x2 + head * a1.cos(), y2 + head * a1.sin(), cur.pen_color, cur.pen_size, cur.opacity, "solid", span)?;
            canvas.draw_world_line(x2, y2, x2 + head * a2.cos(), y2 + head * a2.sin(), cur.pen_color, cur.pen_size, cur.opacity, "solid", span)?;
            Ok(Value::Void)
        }
        "polyline" => {
            let arr = args.first().ok_or_else(|| Diagnostic::error(ErrorKind::TypeError, "Arrow.polyline(points) требует массив точек", span))?;
            let mut pts = Vec::new();
            if let Value::Array(items) = arr {
                for p in items.borrow().iter() {
                    pts.push(p.as_vec2(span)?);
                }
            }
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            for pair in pts.windows(2) {
                canvas.draw_world_line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
            }
            Ok(Value::Void)
        }
        "bezier" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.bezier(p0, p1, p2, p3) требует 4 точки", span));
            }
            let p0 = args[0].as_vec2(span)?;
            let p1 = args[1].as_vec2(span)?;
            let p2 = args[2].as_vec2(span)?;
            let p3 = args[3].as_vec2(span)?;
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = 40usize;
            let mut prev = p0;
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                let u = 1.0 - t;
                let bx = u.powi(3) * p0.0 + 3.0 * u.powi(2) * t * p1.0 + 3.0 * u * t.powi(2) * p2.0 + t.powi(3) * p3.0;
                let by = u.powi(3) * p0.1 + 3.0 * u.powi(2) * t * p1.1 + 3.0 * u * t.powi(2) * p2.1 + t.powi(3) * p3.1;
                canvas.draw_world_line(prev.0, prev.1, bx, by, cur.pen_color, cur.pen_size, cur.opacity, &cur.pen_style, span)?;
                prev = (bx, by);
            }
            Ok(Value::Void)
        }
        "text" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.text(str, [x, y, size, align, angle]) требует текст", span));
            }
            let text = args[0].as_string(span)?;
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let wx = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(cur.x);
            let wy = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(cur.y);
            let scale = args.get(3).map(|v| v.as_i64(span)).transpose()?.unwrap_or(2).clamp(1, 12) as usize;
            let align = args.get(4).map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "left".to_string());
            let angle = args.get(5).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let (sx, sy) = canvas.world_to_screen(wx, wy);
            canvas.draw_screen_text(&text, sx, sy, cur.pen_color, scale, &align, angle, true);
            Ok(Value::Void)
        }
        // Графики (`plot`)
        "plot" | "scatter" | "area" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Arrow.{}(xs, ys, [label, color]) требует минимум 2 аргумента", func), span));
            }
            let xs = args[0].as_f64_vec(span)?;
            let ys = args[1].as_f64_vec(span)?;
            let label = args.get(2).map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            let canvas = reg.ensure_canvas();
            let pal = palette_colors("default");
            let col = if let Some(cv) = args.get(3) {
                parse_color_value(cv, span)?
            } else {
                pal[canvas.plot.palette_idx % pal.len()]
            };
            canvas.plot.palette_idx += 1;
            let kind = if func == "plot" { "line" } else { func };
            canvas.plot.series.push(PlotSeries {
                kind: kind.to_string(),
                xs,
                ys,
                labels: Vec::new(),
                label,
                color: col,
                width: 2.2,
                marker: if func == "scatter" { "circle".to_string() } else { "none".to_string() },
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "plot_parametric" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.plot_parametric(xs, ys, [label]) требует 2..3 аргумента", span));
            }
            let xs = args[0].as_f64_vec(span)?;
            let ys = args[1].as_f64_vec(span)?;
            let label = args.get(2).map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            let canvas = reg.ensure_canvas();
            let pal = palette_colors("default");
            let col = pal[canvas.plot.palette_idx % pal.len()];
            canvas.plot.palette_idx += 1;
            canvas.plot.series.push(PlotSeries {
                kind: "line".to_string(),
                xs,
                ys,
                labels: Vec::new(),
                label,
                color: col,
                width: 2.2,
                marker: "none".to_string(),
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "plot_polar" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.plot_polar(thetas, rs, [label]) требует 2..3 аргумента", span));
            }
            let thetas = args[0].as_f64_vec(span)?;
            let rs = args[1].as_f64_vec(span)?;
            let mut xs = Vec::with_capacity(thetas.len());
            let mut ys = Vec::with_capacity(thetas.len());
            for (&t, &r) in thetas.iter().zip(rs.iter()) {
                xs.push(r * t.cos());
                ys.push(r * t.sin());
            }
            let label = args.get(2).map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            let canvas = reg.ensure_canvas();
            let pal = palette_colors("default");
            let col = pal[canvas.plot.palette_idx % pal.len()];
            canvas.plot.palette_idx += 1;
            canvas.plot.series.push(PlotSeries {
                kind: "line".to_string(),
                xs,
                ys,
                labels: Vec::new(),
                label,
                color: col,
                width: 2.2,
                marker: "none".to_string(),
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "bar" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.bar(labels, values, [title_label, color]) требует 2+ аргумента", span));
            }
            let labels = match &args[0] {
                Value::Array(arr) => arr.borrow().iter().map(|v| v.to_string()).collect(),
                other => return Err(Diagnostic::error(ErrorKind::TypeError, format!("Ожидался массив подписей, получено '{}'", other), span)),
            };
            let ys = args[1].as_f64_vec(span)?;
            let label = args.get(2).map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            let canvas = reg.ensure_canvas();
            let pal = palette_colors("default");
            let col = if let Some(cv) = args.get(3) {
                parse_color_value(cv, span)?
            } else {
                pal[canvas.plot.palette_idx % pal.len()]
            };
            canvas.plot.palette_idx += 1;
            canvas.plot.series.push(PlotSeries {
                kind: "bar".to_string(),
                xs: (0..ys.len()).map(|i| i as f64).collect(),
                ys,
                labels,
                label,
                color: col,
                width: 1.0,
                marker: "none".to_string(),
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "hist" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.hist(values, [bins]) требует массив чисел", span));
            }
            let vals = args[0].as_f64_vec(span)?;
            let bins = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(10).clamp(2, 100) as usize;
            let vmin = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let vmax = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let span_w = (vmax - vmin).max(1e-9);
            let mut counts = vec![0.0f64; bins];
            for v in vals {
                let idx = (((v - vmin) / span_w) * (bins as f64)).floor() as usize;
                counts[idx.min(bins - 1)] += 1.0;
            }
            let labels: Vec<String> = (0..bins).map(|i| format!("{:.1}", vmin + (i as f64 / bins as f64) * span_w)).collect();
            let canvas = reg.ensure_canvas();
            let pal = palette_colors("default");
            let col = pal[canvas.plot.palette_idx % pal.len()];
            canvas.plot.palette_idx += 1;
            canvas.plot.series.push(PlotSeries {
                kind: "bar".to_string(),
                xs: (0..bins).map(|i| i as f64).collect(),
                ys: counts,
                labels,
                label: "Гистограмма".to_string(),
                color: col,
                width: 1.0,
                marker: "none".to_string(),
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "pie" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.pie(labels, values) требует 2 аргумента", span));
            }
            let labels = match &args[0] {
                Value::Array(arr) => arr.borrow().iter().map(|v| v.to_string()).collect(),
                other => return Err(Diagnostic::error(ErrorKind::TypeError, format!("Ожидался массив подписей, получено '{}'", other), span)),
            };
            let ys = args[1].as_f64_vec(span)?;
            let canvas = reg.ensure_canvas();
            canvas.plot.series.push(PlotSeries {
                kind: "pie".to_string(),
                xs: Vec::new(),
                ys,
                labels,
                label: String::new(),
                color: ColorRgba::new(37, 99, 235, 255),
                width: 1.0,
                marker: "none".to_string(),
                secondary_y: false,
            });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "heatmap" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.heatmap(matrix) требует матрицу", span));
            }
            let m = args[0].as_dmatrix(span)?;
            let rows = m.nrows().max(1);
            let cols = m.ncols().max(1);
            let min_v = m.iter().copied().fold(f64::INFINITY, f64::min);
            let max_v = m.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let denom = (max_v - min_v).max(1e-9);
            let canvas = reg.ensure_canvas();
            let cw = (canvas.width as f64 - 80.0) / cols as f64;
            let ch = (canvas.height as f64 - 80.0) / rows as f64;
            for r in 0..rows {
                for c in 0..cols {
                    let t = ((m[(r, c)] - min_v) / denom).clamp(0.0, 1.0);
                    let col = ColorRgba::new(
                        lerp_u8(30, 239, t),
                        lerp_u8(64, 68, t),
                        lerp_u8(175, 68, t),
                        255,
                    );
                    let sx = 40.0 + c as f64 * cw;
                    let sy = 40.0 + r as f64 * ch;
                    canvas.fill_screen_polygon(&[(sx, sy), (sx + cw, sy), (sx + cw, sy + ch), (sx, sy + ch)], col, 1.0, true);
                }
            }
            Ok(Value::Void)
        }
        "plot_title" => {
            let t = args.first().map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            reg.ensure_canvas().plot.title = t;
            Ok(Value::Void)
        }
        "plot_labels" => {
            let xl = args.first().map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "X".to_string());
            let yl = args.get(1).map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "Y".to_string());
            let canvas = reg.ensure_canvas();
            canvas.plot.xlabel = xl;
            canvas.plot.ylabel = yl;
            Ok(Value::Void)
        }
        "plot_log_y" => {
            let flag = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            reg.ensure_canvas().plot.log_y = flag;
            Ok(Value::Void)
        }
        "annotate" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Arrow.annotate(text, x, y, [dx, dy]) требует 3..5 аргументов", span));
            }
            let text = args[0].as_string(span)?;
            let x = args[1].as_f64(span)?;
            let y = args[2].as_f64(span)?;
            let dx = args.get(3).map(|v| v.as_f64(span)).transpose()?.unwrap_or(20.0);
            let dy = args.get(4).map(|v| v.as_f64(span)).transpose()?.unwrap_or(-25.0);
            let canvas = reg.ensure_canvas();
            canvas.plot.annotations.push(PlotAnnotation { text, x, y, dx, dy });
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        // Фракталы и узоры
        "tree" => {
            let depth = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(7).clamp(1, 14);
            let len = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(90.0);
            let angle = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(25.0);
            let scale = args.get(3).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.72);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            draw_tree_recursive(canvas, cur.x, cur.y, 90.0, len, depth, angle, scale, span)?;
            Ok(Value::Void)
        }
        "koch" => {
            let depth = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(3).clamp(0, 6);
            let len = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(260.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let h = len * (3.0f64).sqrt() / 2.0;
            let p0 = (cur.x - len / 2.0, cur.y - h / 3.0);
            let p1 = (cur.x + len / 2.0, cur.y - h / 3.0);
            let p2 = (cur.x, cur.y + 2.0 * h / 3.0);
            koch_segment(canvas, p0.0, p0.1, p1.0, p1.1, depth, cur.pen_color, cur.pen_size, span)?;
            koch_segment(canvas, p1.0, p1.1, p2.0, p2.1, depth, cur.pen_color, cur.pen_size, span)?;
            koch_segment(canvas, p2.0, p2.1, p0.0, p0.1, depth, cur.pen_color, cur.pen_size, span)?;
            Ok(Value::Void)
        }
        "sierpinski" => {
            let depth = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(4).clamp(0, 7);
            let len = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(260.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let h = len * (3.0f64).sqrt() / 2.0;
            sierpinski_rec(canvas, cur.x - len / 2.0, cur.y - h / 2.0, len, depth, cur.pen_color, cur.pen_size, span)?;
            Ok(Value::Void)
        }
        "spirograph" => {
            let r_big = args.first().map(|v| v.as_f64(span)).transpose()?.unwrap_or(120.0);
            let r_small = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(45.0).max(0.1);
            let d = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(65.0);
            let turns = args.get(3).map(|v| v.as_f64(span)).transpose()?.unwrap_or(8.0);
            let canvas = reg.ensure_canvas();
            let cur = canvas.arrows[&canvas.active_arrow].clone();
            let steps = (turns * 90.0).ceil() as usize;
            let mut prev: Option<(f64, f64)> = None;
            for i in 0..=steps {
                let t = (i as f64 / steps as f64) * turns * 2.0 * std::f64::consts::PI;
                let k = (r_big - r_small) / r_small;
                let sx = (r_big - r_small) * t.cos() + d * (k * t).cos();
                let sy = (r_big - r_small) * t.sin() - d * (k * t).sin();
                let pt = (cur.x + sx, cur.y + sy);
                if let Some(p0) = prev {
                    let col = hsv_to_rgb((i as f64 / steps as f64) * 360.0, 0.85, 0.9);
                    canvas.draw_world_line(p0.0, p0.1, pt.0, pt.1, col, cur.pen_size, cur.opacity, "solid", span)?;
                }
                prev = Some(pt);
            }
            Ok(Value::Void)
        }
        "mandala" => {
            let axes = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(12).clamp(3, 64) as usize;
            let layers = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(5).clamp(1, 20) as usize;
            let canvas = reg.ensure_canvas();
            let saved_sym = canvas.symmetry_n;
            canvas.symmetry_n = axes;
            for l in 1..=layers {
                let r = l as f64 * 28.0;
                let col = hsv_to_rgb((l as f64 / layers as f64) * 300.0, 0.8, 0.92);
                canvas.draw_world_line(r * 0.6, 0.0, r, r * 0.45, col, 2.0, 0.95, "solid", span)?;
                canvas.draw_world_line(r, r * 0.45, r * 0.6, r * 0.8, col, 2.0, 0.95, "solid", span)?;
            }
            canvas.symmetry_n = saved_sym;
            Ok(Value::Void)
        }
        "mandelbrot" | "julia" => {
            let max_iter = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(48).clamp(8, 256) as usize;
            let canvas = reg.ensure_canvas();
            let w = canvas.width;
            let h = canvas.height;
            let cre = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(-0.7);
            let cim = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.27015);
            for py in 0..h {
                for px in 0..w {
                    let nx = (px as f64 / w as f64) * 3.2 - (if func == "mandelbrot" { 2.1 } else { 1.6 });
                    let ny = (py as f64 / h as f64) * 2.4 - 1.2;
                    let (mut zr, mut zi, cr, ci) = if func == "mandelbrot" {
                        (0.0, 0.0, nx, ny)
                    } else {
                        (nx, ny, cre, cim)
                    };
                    let mut iter = 0usize;
                    while zr * zr + zi * zi <= 4.0 && iter < max_iter {
                        let tmp = zr * zr - zi * zi + cr;
                        zi = 2.0 * zr * zi + ci;
                        zr = tmp;
                        iter += 1;
                    }
                    let col = if iter == max_iter {
                        ColorRgba::new(10, 12, 24, 255)
                    } else {
                        hsv_to_rgb((iter as f64 / max_iter as f64) * 360.0, 0.85, 0.95)
                    };
                    canvas.image.put_pixel(px, py, Rgba([col.r, col.g, col.b, 255]));
                }
            }
            Ok(Value::Void)
        }
        "chessboard" => {
            let rows = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(8).clamp(2, 64) as usize;
            let cols = args.get(1).map(|v| v.as_i64(span)).transpose()?.unwrap_or(8).clamp(2, 64) as usize;
            let c1 = if let Some(v) = args.get(2) { parse_color_value(v, span)? } else { ColorRgba::new(241, 245, 249, 255) };
            let c2 = if let Some(v) = args.get(3) { parse_color_value(v, span)? } else { ColorRgba::new(30, 41, 59, 255) };
            let canvas = reg.ensure_canvas();
            let cw = canvas.width as f64 / cols as f64;
            let ch = canvas.height as f64 / rows as f64;
            for r in 0..rows {
                for c in 0..cols {
                    let col = if (r + c) % 2 == 0 { c1 } else { c2 };
                    let sx = c as f64 * cw;
                    let sy = r as f64 * ch;
                    canvas.fill_screen_polygon(&[(sx, sy), (sx + cw, sy), (sx + cw, sy + ch), (sx, sy + ch)], col, 1.0, true);
                }
            }
            Ok(Value::Void)
        }
        "symmetry" => {
            let n = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(1).clamp(1, 64) as usize;
            reg.ensure_canvas().symmetry_n = n;
            Ok(Value::Void)
        }
        "mirror_x" => {
            let flag = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            reg.ensure_canvas().mirror_x = flag;
            Ok(Value::Void)
        }
        "mirror_y" => {
            let flag = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            reg.ensure_canvas().mirror_y = flag;
            Ok(Value::Void)
        }
        "mirror_both" => {
            let flag = args.first().map(|v| v.as_bool(span)).transpose()?.unwrap_or(true);
            let c = reg.ensure_canvas();
            c.mirror_x = flag;
            c.mirror_y = flag;
            Ok(Value::Void)
        }
        // Экспорт и интерактив
        "save" | "screenshot" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, format!("Arrow.{}(path) требует путь файла", func), span));
            }
            let path = args[0].as_string(span)?;
            let canvas = reg.ensure_canvas();
            render_all_plots(canvas, span)?;
            match canvas.save_to_file(&path) {
                Ok(()) => Ok(Value::ResultVal(Ok(Box::new(Value::Bool(true))))),
                Err(e) => Ok(Value::ResultVal(Err(Box::new(Value::FaultObj {
                    error_type: "ArrowError".to_string(),
                    message: e,
                })))),
            }
        }
        "to_svg" => {
            let canvas = reg.ensure_canvas();
            render_all_plots(canvas, span)?;
            Ok(Value::String(canvas.render_svg()))
        }
        "wait_close" => {
            // Завершаем отрисовку; в интерактивной оконной сессии без дисплея возвращаем аккуратный статус.
            let canvas = reg.ensure_canvas();
            render_all_plots(canvas, span)?;
            Ok(Value::Void)
        }
        "poll_event" => {
            let canvas = reg.ensure_canvas();
            if let Some(ev) = canvas.events.pop_front() {
                Ok(Value::OptionVal(Some(Box::new(Value::Map(Rc::new(RefCell::new(ev)))))))
            } else {
                Ok(Value::OptionVal(None))
            }
        }
        "push_event" => {
            let kind = args.first().map(|v| v.as_string(span)).transpose()?.unwrap_or_else(|| "key".to_string());
            let x = args.get(1).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let y = args.get(2).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.0);
            let key = args.get(3).map(|v| v.as_string(span)).transpose()?.unwrap_or_default();
            let mut m = BTreeMap::new();
            m.insert("kind".to_string(), Value::String(kind));
            m.insert("x".to_string(), Value::Double(x));
            m.insert("y".to_string(), Value::Double(y));
            m.insert("key".to_string(), Value::String(key));
            reg.ensure_canvas().events.push_back(m);
            Ok(Value::Void)
        }
        "step_count" => {
            Ok(Value::Int(reg.ensure_canvas().op_count as i64))
        }
        "set_max_ops" => {
            let lim = args.first().map(|v| v.as_i64(span)).transpose()?.unwrap_or(2_000_000).max(100) as usize;
            reg.ensure_canvas().max_ops_per_frame = lim;
            Ok(Value::Void)
        }
        other => Err(Diagnostic::error(
            ErrorKind::ArrowError,
            format!("Неизвестная функция Arrow.{}", other),
            span,
        )),
    }
}
