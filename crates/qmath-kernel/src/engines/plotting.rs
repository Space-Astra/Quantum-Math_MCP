//! Pure-Rust Publication-Quality SVG + Anti-Aliased PNG Math Plotter!
//!
//! Zero C/freetype dependencies — compiles everywhere on Windows/macOS/Linux!
//! Supports: plot_2d (multi-function), parametric_2d, polar, implicit_contour, vector_field,
//! complex_domain (Wolfram ComplexPlot HSV domain coloring!), surface_3d, histogram, and bloch_sphere.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use base64::Engine as _;
use num_complex::Complex64;
use parking_lot::RwLock;
use serde_json::{Value, json};

fn plot_dir_override_cell() -> &'static RwLock<Option<PathBuf>> {
    static CELL: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

/// Live runtime override for `math_plot` output directory (zero `unsafe`).
pub fn set_plot_output_dir(dir: Option<String>) {
    let mut guard = plot_dir_override_cell().write();
    *guard = dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
}

/// Get the currently configured live `math_plot` output directory override, if any.
pub fn get_plot_output_dir() -> Option<PathBuf> {
    plot_dir_override_cell().read().clone()
}

use crate::cas::parser::parse_expr;
use crate::safety::{MathError, MathResult};

const PALETTE: [[u8; 3]; 6] = [
    [37, 99, 235],   // Royal Blue
    [220, 38, 38],   // Crimson
    [5, 150, 105],   // Emerald
    [147, 51, 234],  // Purple
    [217, 119, 6],   // Amber
    [13, 148, 136],  // Teal
];

struct Canvas {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        let mut rgba = vec![255u8; w * h * 4];
        // Clean off-white background #FAFAFC
        for px in rgba.as_chunks_mut::<4>().0 {
            px[0] = 250;
            px[1] = 251;
            px[2] = 253;
            px[3] = 255;
        }
        Self { w, h, rgba }
    }

    fn blend_pixel(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || (x as usize) >= self.w || (y as usize) >= self.h {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let idx = ((y as usize) * self.w + (x as usize)) * 4;
        for c in 0..3 {
            let bg = self.rgba[idx + c] as f32;
            let fg = rgb[c] as f32;
            self.rgba[idx + c] = (fg * a + bg * (1.0 - a)).round() as u8;
        }
        self.rgba[idx + 3] = 255;
    }

    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rgb: [u8; 3], alpha: f32) {
        for y in y0.min(y1)..=y0.max(y1) {
            for x in x0.min(x1)..=x0.max(x1) {
                self.blend_pixel(x, y, rgb, alpha);
            }
        }
    }

    fn draw_line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, rgb: [u8; 3], thickness: f64) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
        if steps > 4000 {
            return;
        }
        let r = (thickness * 0.5).max(0.5);
        let ri = r.ceil() as i32;
        for s in 0..=steps {
            let t = (s as f64) / (steps as f64);
            let px = x0 + dx * t;
            let py = y0 + dy * t;
            let ix = px.round() as i32;
            let iy = py.round() as i32;
            for oy in -ri..=ri {
                for ox in -ri..=ri {
                    let dist = (((ix + ox) as f64 - px).hypot((iy + oy) as f64 - py)) as f32;
                    let cov = ((r as f32 + 0.65) - dist).clamp(0.0, 1.0);
                    if cov > 0.02 {
                        self.blend_pixel(ix + ox, iy + oy, rgb, cov);
                    }
                }
            }
        }
    }

    fn draw_circle(&mut self, cx: f64, cy: f64, rad: f64, rgb: [u8; 3]) {
        let ri = rad.ceil() as i32 + 1;
        let icx = cx.round() as i32;
        let icy = cy.round() as i32;
        for oy in -ri..=ri {
            for ox in -ri..=ri {
                let d = (((icx + ox) as f64 - cx).hypot((icy + oy) as f64 - cy)) as f32;
                let cov = ((rad as f32 + 0.5) - d).clamp(0.0, 1.0);
                if cov > 0.02 {
                    self.blend_pixel(icx + ox, icy + oy, rgb, cov);
                }
            }
        }
    }

    /// Built-in crisp 5x7 ASCII bitmap font renderer (zero OS font dependency!).
    fn draw_text(&mut self, mut x: i32, y: i32, text: &str, rgb: [u8; 3], scale: i32) {
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.blend_pixel(
                                    x + col * scale + sx,
                                    y + (row as i32) * scale + sy,
                                    rgb,
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
            x += 6 * scale;
        }
    }

    fn encode_png(&self) -> MathResult<Vec<u8>> {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, self.w as u32, self.h as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|e| MathError::Eval(format!("PNG header error: {e}")))?;
            writer
                .write_image_data(&self.rgba)
                .map_err(|e| MathError::Eval(format!("PNG encode error: {e}")))?;
        }
        Ok(buf)
    }
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h6 as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn save_plot_files(png_bytes: &[u8], svg: Option<&str>, name_hint: &str) -> (Option<String>, Option<String>) {
    let primary_dir = get_plot_output_dir()
        .or_else(|| std::env::var_os("QMATH_PLOT_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("plots_output"));
    let dir = if fs::create_dir_all(&primary_dir).is_ok() {
        primary_dir
    } else {
        let fallback = std::env::temp_dir().join("quantummath_plots");
        let _ = fs::create_dir_all(&fallback);
        fallback
    };
    let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S_%3f");
    let safe_name: String = name_hint
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(28)
        .collect();
    let png_name = format!("{safe_name}_{ts}.png");
    let mut png_path = dir.join(&png_name);
    let saved_png = match fs::write(&png_path, png_bytes) {
        Ok(()) => Some(png_path.to_string_lossy().to_string()),
        Err(_) => {
            let fallback = std::env::temp_dir().join("quantummath_plots");
            let _ = fs::create_dir_all(&fallback);
            png_path = fallback.join(&png_name);
            fs::write(&png_path, png_bytes)
                .ok()
                .map(|_| png_path.to_string_lossy().to_string())
        }
    };
    let saved_svg = svg.and_then(|s| {
        let out_dir = png_path.parent().unwrap_or(&dir);
        let p = out_dir.join(format!("{safe_name}_{ts}.svg"));
        fs::write(&p, s).ok().map(|_| p.to_string_lossy().to_string())
    });
    (saved_png, saved_svg)
}

pub struct PlotOutput {
    pub metadata: Value,
    pub png_base64: String,
    pub png_path: Option<String>,
    pub svg_path: Option<String>,
}

/// Master dispatcher for `math_plot` tool.
pub fn dispatch_plot(op: &str, params: &Value) -> MathResult<PlotOutput> {
    let w = params["width"].as_u64().unwrap_or(820).clamp(320, 1600) as usize;
    let h = params["height"].as_u64().unwrap_or(540).clamp(240, 1200) as usize;
    let title = params["title"].as_str().unwrap_or("QuantumMath Plot");

    let (canvas, svg_opt, info) = match op.to_lowercase().as_str() {
        "plot_2d" => render_plot_2d(w, h, title, params)?,
        "parametric_2d" => render_parametric_2d(w, h, title, params)?,
        "polar" => render_polar(w, h, title, params)?,
        "complex_domain" => render_complex_domain(w, h, title, params)?,
        "implicit_contour" => render_implicit_contour(w, h, title, params)?,
        "vector_field" => render_vector_field(w, h, title, params)?,
        "surface_3d" => render_surface_3d(w, h, title, params)?,
        "histogram" => render_histogram(w, h, title, params)?,
        "bloch_sphere" => render_bloch_sphere(w, h, title, params)?,
        _ => {
            return Err(MathError::Unsupported(format!(
                "Unknown math_plot operation '{op}'. Supported: plot_2d, parametric_2d, polar, implicit_contour, vector_field, complex_domain, surface_3d, histogram, bloch_sphere."
            )));
        }
    };

    let png_bytes = canvas.encode_png()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    let (png_path, svg_path) = save_plot_files(&png_bytes, svg_opt.as_deref(), op);
    Ok(PlotOutput {
        metadata: info,
        png_base64: b64,
        png_path,
        svg_path,
    })
}

struct FrameSpec<'a> {
    pad_l: usize,
    pad_r: usize,
    pad_t: usize,
    pad_b: usize,
    xmin: f64,
    xmax: f64,
    ymin: f64,
    ymax: f64,
    title: &'a str,
}

fn draw_frame_and_grid(canvas: &mut Canvas, spec: &FrameSpec<'_>) {
    let FrameSpec {
        pad_l,
        pad_r,
        pad_t,
        pad_b,
        xmin,
        xmax,
        ymin,
        ymax,
        title,
    } = *spec;
    let pw = (canvas.w - pad_l - pad_r) as f64;
    let ph = (canvas.h - pad_t - pad_b) as f64;
    // Plot interior white box
    canvas.fill_rect(
        pad_l as i32,
        pad_t as i32,
        (canvas.w - pad_r) as i32,
        (canvas.h - pad_b) as i32,
        [255, 255, 255],
        1.0,
    );
    // Title
    canvas.draw_text(pad_l as i32, 14, title, [15, 23, 42], 2);

    // Gridlines (5 ticks each axis)
    for k in 0..=5 {
        let t = (k as f64) / 5.0;
        let gx = pad_l as f64 + t * pw;
        let gy = pad_t as f64 + (1.0 - t) * ph;
        canvas.draw_line(gx, pad_t as f64, gx, (canvas.h - pad_b) as f64, [226, 232, 240], 1.0);
        canvas.draw_line(pad_l as f64, gy, (canvas.w - pad_r) as f64, gy, [226, 232, 240], 1.0);
        let xv = xmin + t * (xmax - xmin);
        let yv = ymin + t * (ymax - ymin);
        canvas.draw_text(gx as i32 - 14, (canvas.h - pad_b + 10) as i32, &format!("{xv:.2}"), [71, 85, 105], 1);
        canvas.draw_text(8, gy as i32 - 3, &format!("{yv:.2}"), [71, 85, 105], 1);
    }

    // Zero axes if inside range
    if xmin < 0.0 && xmax > 0.0 {
        let zx = pad_l as f64 + (-xmin / (xmax - xmin)) * pw;
        canvas.draw_line(zx, pad_t as f64, zx, (canvas.h - pad_b) as f64, [100, 116, 139], 1.4);
    }
    if ymin < 0.0 && ymax > 0.0 {
        let zy = pad_t as f64 + (1.0 - (-ymin / (ymax - ymin))) * ph;
        canvas.draw_line(pad_l as f64, zy, (canvas.w - pad_r) as f64, zy, [100, 116, 139], 1.4);
    }

    // Border
    let x0 = pad_l as f64;
    let y0 = pad_t as f64;
    let x1 = (canvas.w - pad_r) as f64;
    let y1 = (canvas.h - pad_b) as f64;
    canvas.draw_line(x0, y0, x1, y0, [148, 163, 184], 1.2);
    canvas.draw_line(x1, y0, x1, y1, [148, 163, 184], 1.2);
    canvas.draw_line(x1, y1, x0, y1, [148, 163, 184], 1.2);
    canvas.draw_line(x0, y1, x0, y0, [148, 163, 184], 1.2);
}

fn render_plot_2d(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let exprs_s: Vec<String> = if let Some(arr) = params["expressions"].as_array() {
        arr.iter().filter_map(|v| v.as_str().map(String::from)).collect()
    } else if let Some(s) = params["expression"].as_str() {
        vec![s.to_string()]
    } else {
        return Err(MathError::Parse("Provide 'expression' or 'expressions' array.".into()));
    };
    let var = params["variable"].as_str().unwrap_or("x");
    let xmin = params["x_min"].as_f64().unwrap_or(-10.0);
    let xmax = params["x_max"].as_f64().unwrap_or(10.0);
    let samples = 600usize;

    let mut series = Vec::new();
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;

    for es in &exprs_s {
        let e = parse_expr(es)?;
        let mut pts = Vec::with_capacity(samples);
        for i in 0..samples {
            let x = xmin + (xmax - xmin) * (i as f64) / ((samples - 1) as f64);
            let y = e.eval_at(var, x).ok().filter(|v| v.is_finite() && v.abs() < 1e6);
            if let Some(yv) = y {
                ymin = ymin.min(yv);
                ymax = ymax.max(yv);
            }
            pts.push((x, y));
        }
        series.push((es.clone(), pts));
    }

    if let Some(y_lo) = params["y_min"].as_f64() { ymin = y_lo; }
    if let Some(y_hi) = params["y_max"].as_f64() { ymax = y_hi; }
    if !ymin.is_finite() || !ymax.is_finite() || (ymax - ymin).abs() < 1e-12 {
        ymin = -1.0;
        ymax = 1.0;
    } else {
        let pad = 0.08 * (ymax - ymin);
        ymin -= pad;
        ymax += pad;
    }

    let (pl, pr, pt, pb) = (68, 28, 48, 44);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin, ymax, title });

    let pw = (w - pl - pr) as f64;
    let ph = (h - pt - pb) as f64;
    let map_x = |x: f64| pl as f64 + ((x - xmin) / (xmax - xmin)) * pw;
    let map_y = |y: f64| pt as f64 + (1.0 - (y - ymin) / (ymax - ymin)) * ph;

    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="100%" height="100%" fill="#fafbfd"/><rect x="{pl}" y="{pt}" width="{pw}" height="{ph}" fill="#ffffff" stroke="#94a3b8"/>"##
    );

    for (idx, (label, pts)) in series.iter().enumerate() {
        let color = PALETTE[idx % PALETTE.len()];
        let hex = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
        let mut svg_path = String::new();
        let mut pen_down = false;
        let mut prev: Option<(f64, f64)> = None;
        for &(x, y_opt) in pts {
            if let Some(y) = y_opt {
                if y >= ymin && y <= ymax {
                    let sx = map_x(x);
                    let sy = map_y(y);
                    if let Some((px, py)) = prev
                        && (sy - py).abs() < ph * 0.7
                    {
                        canvas.draw_line(px, py, sx, sy, color, 2.2);
                    }
                    if !pen_down {
                        svg_path.push_str(&format!("M{sx:.1},{sy:.1} "));
                        pen_down = true;
                    } else {
                        svg_path.push_str(&format!("L{sx:.1},{sy:.1} "));
                    }
                    prev = Some((sx, sy));
                } else {
                    prev = None;
                    pen_down = false;
                }
            } else {
                prev = None;
                pen_down = false;
            }
        }
        svg.push_str(&format!(r#"<path d="{svg_path}" fill="none" stroke="{hex}" stroke-width="2"/>"#));
        // Legend item
        let ly = (pt + 14 + idx * 18) as i32;
        canvas.fill_rect((pl + 12) as i32, ly, (pl + 26) as i32, ly + 6, color, 1.0);
        canvas.draw_text((pl + 32) as i32, ly, label, [15, 23, 42], 1);
    }
    svg.push_str("</svg>");

    Ok((canvas, Some(svg), json!({ "plot_type": "plot_2d", "x_range": [xmin, xmax], "y_range": [ymin, ymax], "functions": exprs_s })))
}

fn render_parametric_2d(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let x_e = parse_expr(params["x_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'x_expr'.".into()))?)?;
    let y_e = parse_expr(params["y_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'y_expr'.".into()))?)?;
    let var = params["variable"].as_str().unwrap_or("t");
    let tmin = params["t_min"].as_f64().unwrap_or(0.0);
    let tmax = params["t_max"].as_f64().unwrap_or(2.0 * PI);
    let n = 800usize;
    let mut pts = Vec::with_capacity(n);
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..n {
        let t = tmin + (tmax - tmin) * (i as f64) / ((n - 1) as f64);
        if let (Ok(x), Ok(y)) = (x_e.eval_at(var, t), y_e.eval_at(var, t))
            && x.is_finite() && y.is_finite()
        {
            xmin = xmin.min(x); xmax = xmax.max(x);
            ymin = ymin.min(y); ymax = ymax.max(y);
            pts.push((x, y));
        }
    }
    let dx = (xmax - xmin).max(1e-6) * 0.1;
    let dy = (ymax - ymin).max(1e-6) * 0.1;
    xmin -= dx; xmax += dx; ymin -= dy; ymax += dy;
    let (pl, pr, pt, pb) = (68, 28, 48, 44);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin, ymax, title });
    let pw = (w - pl - pr) as f64;
    let ph = (h - pt - pb) as f64;
    let map_x = |x: f64| pl as f64 + ((x - xmin) / (xmax - xmin)) * pw;
    let map_y = |y: f64| pt as f64 + (1.0 - (y - ymin) / (ymax - ymin)) * ph;
    for pair in pts.windows(2) {
        canvas.draw_line(map_x(pair[0].0), map_y(pair[0].1), map_x(pair[1].0), map_y(pair[1].1), PALETTE[0], 2.2);
    }
    Ok((canvas, None, json!({ "plot_type": "parametric_2d", "t_range": [tmin, tmax] })))
}

fn render_polar(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let r_e = parse_expr(params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide polar r(theta) 'expression'.".into()))?)?;
    let var = params["variable"].as_str().unwrap_or("theta");
    let tmax = params["theta_max"].as_f64().unwrap_or(2.0 * PI);
    let n = 800usize;
    let mut pts = Vec::with_capacity(n);
    let mut max_r = 0.0_f64;
    for i in 0..n {
        let th = tmax * (i as f64) / ((n - 1) as f64);
        if let Ok(r) = r_e.eval_at(var, th) && r.is_finite() {
            max_r = max_r.max(r.abs());
            pts.push((r * th.cos(), r * th.sin()));
        }
    }
    let lim = (max_r * 1.15).max(1.0);
    let (pl, pr, pt, pb) = (68, 28, 48, 44);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin: -lim, xmax: lim, ymin: -lim, ymax: lim, title });
    let pw = (w - pl - pr) as f64;
    let ph = (h - pt - pb) as f64;
    let map_x = |x: f64| pl as f64 + ((x + lim) / (2.0 * lim)) * pw;
    let map_y = |y: f64| pt as f64 + (1.0 - (y + lim) / (2.0 * lim)) * ph;
    for pair in pts.windows(2) {
        canvas.draw_line(map_x(pair[0].0), map_y(pair[0].1), map_x(pair[1].0), map_y(pair[1].1), PALETTE[3], 2.2);
    }
    Ok((canvas, None, json!({ "plot_type": "polar", "max_r": max_r })))
}

fn render_complex_domain(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let expr = parse_expr(params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide complex function f(z) 'expression'.".into()))?)?;
    let var = params["variable"].as_str().unwrap_or("z");
    let xmin = params["x_min"].as_f64().unwrap_or(-3.0);
    let xmax = params["x_max"].as_f64().unwrap_or(3.0);
    let ymin = params["y_min"].as_f64().unwrap_or(-3.0);
    let ymax = params["y_max"].as_f64().unwrap_or(3.0);
    let (pl, pr, pt, pb) = (64, 24, 48, 40);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin, ymax, title });
    let pw = w - pl - pr;
    let ph = h - pt - pb;
    let mut env = HashMap::with_capacity(1);
    for py in 0..ph {
        let im = ymax - (ymax - ymin) * (py as f64) / (ph as f64);
        for px in 0..pw {
            let re = xmin + (xmax - xmin) * (px as f64) / (pw as f64);
            env.insert(var.to_string(), Complex64::new(re, im));
            if let Ok(fz) = expr.eval_complex(&env) && fz.re.is_finite() && fz.im.is_finite() {
                let hue = (fz.arg() / (2.0 * PI)).rem_euclid(1.0);
                let mag = fz.norm();
                let ring = 0.72 + 0.28 * (2.0 * PI * mag.max(1e-12).log2()).cos().abs();
                let sat = 1.0 / (1.0 + 0.25 * mag.ln().abs().min(4.0));
                let rgb = hsv_to_rgb(hue, sat.clamp(0.45, 1.0), ring.clamp(0.25, 1.0));
                canvas.blend_pixel((pl + px) as i32, (pt + py) as i32, rgb, 1.0);
            }
        }
    }
    Ok((canvas, None, json!({ "plot_type": "complex_domain", "re_range": [xmin, xmax], "im_range": [ymin, ymax] })))
}

fn render_implicit_contour(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let expr = parse_expr(params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide f(x,y) 'expression'.".into()))?)?;
    let xmin = params["x_min"].as_f64().unwrap_or(-4.0);
    let xmax = params["x_max"].as_f64().unwrap_or(4.0);
    let ymin = params["y_min"].as_f64().unwrap_or(-4.0);
    let ymax = params["y_max"].as_f64().unwrap_or(4.0);
    let (pl, pr, pt, pb) = (64, 24, 48, 40);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin, ymax, title });
    let pw = w - pl - pr;
    let ph = h - pt - pb;
    let mut vals = vec![0.0_f64; pw * ph];
    let mut env = HashMap::with_capacity(2);
    for py in 0..ph {
        let y = ymax - (ymax - ymin) * (py as f64) / (ph as f64);
        for px in 0..pw {
            let x = xmin + (xmax - xmin) * (px as f64) / (pw as f64);
            env.insert("x".into(), x);
            env.insert("y".into(), y);
            vals[py * pw + px] = expr.eval_f64(&env).unwrap_or(f64::NAN);
        }
    }
    // Shade sign & draw zero-contour crossings cleanly
    for py in 0..(ph - 1) {
        for px in 0..(pw - 1) {
            let v00 = vals[py * pw + px];
            let v10 = vals[py * pw + px + 1];
            let v01 = vals[(py + 1) * pw + px];
            if !v00.is_finite() { continue; }
            let bg = if v00 > 0.0 { [239, 246, 255] } else { [254, 242, 242] };
            canvas.blend_pixel((pl + px) as i32, (pt + py) as i32, bg, 0.85);
            if (v10.is_finite() && v00 * v10 <= 0.0) || (v01.is_finite() && v00 * v01 <= 0.0) {
                canvas.draw_circle((pl + px) as f64, (pt + py) as f64, 1.2, PALETTE[0]);
            }
        }
    }
    Ok((canvas, None, json!({ "plot_type": "implicit_contour", "x_range": [xmin, xmax], "y_range": [ymin, ymax] })))
}

fn render_vector_field(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let fx = parse_expr(params["fx"].as_str().ok_or_else(|| MathError::Parse("Provide 'fx' expression.".into()))?)?;
    let fy = parse_expr(params["fy"].as_str().ok_or_else(|| MathError::Parse("Provide 'fy' expression.".into()))?)?;
    let xmin = params["x_min"].as_f64().unwrap_or(-4.0);
    let xmax = params["x_max"].as_f64().unwrap_or(4.0);
    let ymin = params["y_min"].as_f64().unwrap_or(-4.0);
    let ymax = params["y_max"].as_f64().unwrap_or(4.0);
    let (pl, pr, pt, pb) = (68, 28, 48, 44);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin, ymax, title });
    let pw = (w - pl - pr) as f64;
    let ph = (h - pt - pb) as f64;
    let grid = 16usize;
    let mut env = HashMap::with_capacity(2);
    for iy in 0..grid {
        for ix in 0..grid {
            let x = xmin + (xmax - xmin) * ((ix as f64) + 0.5) / (grid as f64);
            let y = ymin + (ymax - ymin) * ((iy as f64) + 0.5) / (grid as f64);
            env.insert("x".into(), x);
            env.insert("y".into(), y);
            if let (Ok(vx), Ok(vy)) = (fx.eval_f64(&env), fy.eval_f64(&env)) {
                let mag = vx.hypot(vy);
                if mag < 1e-12 || !mag.is_finite() { continue; }
                let sx = pl as f64 + ((x - xmin) / (xmax - xmin)) * pw;
                let sy = pt as f64 + (1.0 - (y - ymin) / (ymax - ymin)) * ph;
                let len = (pw / (grid as f64)) * 0.72;
                let ux = vx / mag;
                let uy = vy / mag;
                let ex = sx + ux * len;
                let ey = sy - uy * len;
                let col = hsv_to_rgb((0.65 - (mag.ln_1p() * 0.12)).clamp(0.0, 0.7), 0.85, 0.85);
                canvas.draw_line(sx, sy, ex, ey, col, 1.8);
                canvas.draw_circle(ex, ey, 2.2, col);
            }
        }
    }
    Ok((canvas, None, json!({ "plot_type": "vector_field" })))
}

fn render_surface_3d(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let expr = parse_expr(params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide z=f(x,y) 'expression'.".into()))?)?;
    let xmin = params["x_min"].as_f64().unwrap_or(-3.0);
    let xmax = params["x_max"].as_f64().unwrap_or(3.0);
    let ymin = params["y_min"].as_f64().unwrap_or(-3.0);
    let ymax = params["y_max"].as_f64().unwrap_or(3.0);
    let n = 34usize;
    let mut zgrid = vec![vec![0.0_f64; n]; n];
    let (mut zmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut env = HashMap::with_capacity(2);
    for (iy, row) in zgrid.iter_mut().enumerate().take(n) {
        let y = ymin + (ymax - ymin) * (iy as f64) / ((n - 1) as f64);
        for (ix, cell) in row.iter_mut().enumerate().take(n) {
            let x = xmin + (xmax - xmin) * (ix as f64) / ((n - 1) as f64);
            env.insert("x".into(), x);
            env.insert("y".into(), y);
            let z = expr.eval_f64(&env).unwrap_or(0.0);
            if z.is_finite() {
                zmin = zmin.min(z);
                zmax = zmax.max(z);
                *cell = z;
            }
        }
    }
    let zspan = (zmax - zmin).max(1e-6);
    let mut canvas = Canvas::new(w, h);
    canvas.draw_text(24, 14, title, [15, 23, 42], 2);

    let project = |ix: usize, iy: usize, z: f64| -> (f64, f64) {
        let u = (ix as f64) / ((n - 1) as f64) - 0.5;
        let v = (iy as f64) / ((n - 1) as f64) - 0.5;
        let zn = (z - zmin) / zspan - 0.5;
        let sx = (w as f64) * 0.5 + (u - v) * (w as f64) * 0.58;
        let sy = (h as f64) * 0.56 + (u + v) * (h as f64) * 0.28 - zn * (h as f64) * 0.42;
        (sx, sy)
    };

    for iy in 0..n {
        for ix in 0..n {
            let z = zgrid[iy][ix];
            let p0 = project(ix, iy, z);
            let col = hsv_to_rgb(0.68 - 0.65 * ((z - zmin) / zspan).clamp(0.0, 1.0), 0.85, 0.82);
            if ix + 1 < n {
                let p1 = project(ix + 1, iy, zgrid[iy][ix + 1]);
                canvas.draw_line(p0.0, p0.1, p1.0, p1.1, col, 1.5);
            }
            if iy + 1 < n {
                let p2 = project(ix, iy + 1, zgrid[iy + 1][ix]);
                canvas.draw_line(p0.0, p0.1, p2.0, p2.1, col, 1.5);
            }
        }
    }
    Ok((canvas, None, json!({ "plot_type": "surface_3d", "z_range": [zmin, zmax] })))
}

fn render_histogram(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let data: Vec<f64> = params["data"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide numeric 'data' array.".into()))?
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    if data.is_empty() {
        return Err(MathError::Dimension("Histogram data cannot be empty.".into()));
    }
    let bins = params["bins"].as_u64().unwrap_or(12).clamp(2, 100) as usize;
    let xmin = data.iter().copied().fold(f64::INFINITY, f64::min);
    let xmax = data.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (xmax - xmin).max(1e-9);
    let mut counts = vec![0usize; bins];
    for &x in &data {
        let idx = (((x - xmin) / span) * (bins as f64)).floor() as usize;
        counts[idx.min(bins - 1)] += 1;
    }
    let ymax = (*counts.iter().max().unwrap_or(&1) as f64) * 1.12;
    let (pl, pr, pt, pb) = (68, 28, 48, 44);
    let mut canvas = Canvas::new(w, h);
    draw_frame_and_grid(&mut canvas, &FrameSpec { pad_l: pl, pad_r: pr, pad_t: pt, pad_b: pb, xmin, xmax, ymin: 0.0, ymax, title });
    let pw = (w - pl - pr) as f64;
    let ph = (h - pt - pb) as f64;
    let bw = pw / (bins as f64);
    for (i, &cnt) in counts.iter().enumerate() {
        let x0 = (pl as f64 + (i as f64) * bw + 2.0) as i32;
        let x1 = (pl as f64 + ((i + 1) as f64) * bw - 2.0) as i32;
        let y1 = (h - pb) as i32;
        let y0 = (pt as f64 + (1.0 - (cnt as f64) / ymax) * ph) as i32;
        canvas.fill_rect(x0, y0, x1, y1, PALETTE[0], 0.78);
    }
    Ok((canvas, None, json!({ "plot_type": "histogram", "bins": bins, "counts": counts })))
}

fn render_bloch_sphere(w: usize, h: usize, title: &str, params: &Value) -> MathResult<(Canvas, Option<String>, Value)> {
    let bx = params["x"].as_f64().unwrap_or(0.0);
    let by = params["y"].as_f64().unwrap_or(0.0);
    let bz = params["z"].as_f64().unwrap_or(1.0);
    let mut canvas = Canvas::new(w, h);
    canvas.draw_text(24, 14, title, [15, 23, 42], 2);

    let cx = (w as f64) * 0.5;
    let cy = (h as f64) * 0.53;
    let r = (w.min(h) as f64) * 0.36;

    let proj = |x: f64, y: f64, z: f64| -> (f64, f64) {
        let sx = cx + r * (y * 0.92 - x * 0.38);
        let sy = cy - r * (z * 0.94 - x * 0.28 - y * 0.10);
        (sx, sy)
    };

    // Sphere outline & equator
    for k in 0..180 {
        let a0 = 2.0 * PI * (k as f64) / 180.0;
        let a1 = 2.0 * PI * ((k + 1) as f64) / 180.0;
        canvas.draw_line(cx + r * a0.cos(), cy + r * a0.sin(), cx + r * a1.cos(), cy + r * a1.sin(), [148, 163, 184], 1.6);
        let e0 = proj(a0.cos(), a0.sin(), 0.0);
        let e1 = proj(a1.cos(), a1.sin(), 0.0);
        canvas.draw_line(e0.0, e0.1, e1.0, e1.1, [203, 213, 225], 1.2);
    }
    // Axes X, Y, Z
    let p_xp = proj(1.15, 0.0, 0.0); let p_xm = proj(-1.15, 0.0, 0.0);
    let p_yp = proj(0.0, 1.15, 0.0); let p_ym = proj(0.0, -1.15, 0.0);
    let p_zp = proj(0.0, 0.0, 1.15); let p_zm = proj(0.0, 0.0, -1.15);
    canvas.draw_line(p_xm.0, p_xm.1, p_xp.0, p_xp.1, [100, 116, 139], 1.2);
    canvas.draw_line(p_ym.0, p_ym.1, p_yp.0, p_yp.1, [100, 116, 139], 1.2);
    canvas.draw_line(p_zm.0, p_zm.1, p_zp.0, p_zp.1, [100, 116, 139], 1.2);
    canvas.draw_text(p_zp.0 as i32 - 12, p_zp.1 as i32 - 14, "|0>", [15, 23, 42], 2);
    canvas.draw_text(p_zm.0 as i32 - 12, p_zm.1 as i32 + 6, "|1>", [15, 23, 42], 2);
    canvas.draw_text(p_xp.0 as i32 - 10, p_xp.1 as i32 + 6, "|+>", [15, 23, 42], 1);
    canvas.draw_text(p_yp.0 as i32 + 6, p_yp.1 as i32 - 4, "|+i>", [15, 23, 42], 1);

    // State vector arrow
    let tip = proj(bx, by, bz);
    canvas.draw_line(cx, cy, tip.0, tip.1, PALETTE[1], 3.2);
    canvas.draw_circle(tip.0, tip.1, 6.0, PALETTE[1]);
    canvas.draw_text(24, (h - 24) as i32, &format!("Bloch = ({bx:.3}, {by:.3}, {bz:.3})"), [51, 65, 85], 1);
    Ok((canvas, None, json!({ "plot_type": "bloch_sphere", "bloch_vector": [bx, by, bz] })))
}

/// Minimal crisp 5x7 bitmap glyphs for digits, ASCII letters, and math punctuation.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '>' => [0b10000, 0b01000, 0b00100, 0b00010, 0b00100, 0b01000, 0b10000],
        '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        '^' => [0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000],
        '*' => [0b00000, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00000],
        '/' => [0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        'A' | 'a' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' | 'b' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' | 'c' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' | 'd' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' | 'e' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' | 'f' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' | 'g' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' | 'h' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' | 'i' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' | 'j' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' | 'k' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' | 'l' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' | 'm' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' | 'n' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' | 'o' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' | 'p' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' | 'q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' | 'r' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' | 's' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' | 't' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' | 'u' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' | 'v' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' | 'w' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' | 'x' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' | 'y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' | 'z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        _ => [0; 7],
    }
}
