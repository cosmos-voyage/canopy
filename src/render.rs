use crate::layout::{
    quad_bezier, BranchRef, LeafNode, SkyLayout, SplitMix64, StarFruitNode, TreeLayout,
};
use crate::model::ItemKind;
use crate::theme::{rgba, ThemePalette};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows_numerics::{Matrix3x2, Vector2};

pub struct DragVisual<'a> {
    pub x: f32,
    pub y: f32,
    pub leaf: Option<&'a LeafNode>,
    pub target: Option<(BranchRef, &'a str, (f32, f32))>,
}

pub struct TreeRenderState<'a> {
    pub layout: &'a TreeLayout,
    pub palette: &'a ThemePalette,
    pub anim_time: f32,
    pub wall_time: f32,
    pub hovered_leaf: Option<u64>,
    pub hovered_star: Option<usize>,
    pub hovered_branch: Option<BranchRef>,
    pub leaf_scales: &'a HashMap<u64, f32>,
    pub external_drag: bool,
    pub drag_visual: Option<DragVisual<'a>>,
    pub scale: f32,
    pub logical_w: f32,
    pub logical_h: f32,
    pub toast: Option<(&'a str, f32)>,
}

pub struct SkyRenderState<'a> {
    pub sky: &'a SkyLayout,
    pub palette: &'a ThemePalette,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub hovered_star: Option<u64>,
    pub hover_back: bool,
    pub search_query: &'a str,
    pub scale: f32,
    pub logical_w: f32,
    pub logical_h: f32,
    pub wall_time: f32,
    pub toast: Option<(&'a str, f32)>,
}

struct LayeredDib {
    mem_hdc: HDC,
    hbmp: Option<HBITMAP>,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    pixel_w: i32,
    pixel_h: i32,
}

impl LayeredDib {
    fn new() -> Self {
        let mem_hdc = unsafe { CreateCompatibleDC(None) };
        Self {
            mem_hdc,
            hbmp: None,
            old_bmp: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            pixel_w: 0,
            pixel_h: 0,
        }
    }

    fn ensure_surface(&mut self, pw: i32, ph: i32) {
        let pw = pw.max(1);
        let ph = ph.max(1);
        if self.pixel_w == pw && self.pixel_h == ph && self.hbmp.is_some() {
            return;
        }
        unsafe {
            if let Some(old) = self.hbmp.take() {
                if !self.old_bmp.is_invalid() {
                    SelectObject(self.mem_hdc, self.old_bmp);
                }
                let _ = DeleteObject(old.into());
                self.bits = std::ptr::null_mut();
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = pw;
            bmi.bmiHeader.biHeight = -ph;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;

            let mut bits = std::ptr::null_mut();
            if let Ok(hb) =
                CreateDIBSection(Some(self.mem_hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                self.old_bmp = SelectObject(self.mem_hdc, hb.into());
                self.hbmp = Some(hb);
                self.bits = bits as *mut u8;
                self.pixel_w = pw;
                self.pixel_h = ph;
            }
        }
    }

    fn clear_zero(&mut self) {
        if !self.bits.is_null() && self.pixel_w > 0 && self.pixel_h > 0 {
            unsafe {
                std::ptr::write_bytes(self.bits, 0, (self.pixel_w * self.pixel_h * 4) as usize);
            }
        }
    }

    fn commit(&self, hwnd: Option<HWND>, dst_x: i32, dst_y: i32) {
        if let Some(h) = hwnd {
            unsafe {
                let pt_dst = POINT { x: dst_x, y: dst_y };
                let size = SIZE {
                    cx: self.pixel_w,
                    cy: self.pixel_h,
                };
                let pt_src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    h,
                    None,
                    Some(&pt_dst),
                    Some(&size),
                    Some(self.mem_hdc),
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }
    }

    fn save_png(&self, path: &Path) -> std::io::Result<()> {
        if self.bits.is_null() || self.pixel_w <= 0 || self.pixel_h <= 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "empty render buffer",
            ));
        }
        let w = self.pixel_w as u32;
        let h = self.pixel_h as u32;
        let raw = unsafe { std::slice::from_raw_parts(self.bits, (w * h * 4) as usize) };
        let rgba_pixels = bgra_premul_to_rgba_straight(raw);
        write_rgba_png(path, w, h, &rgba_pixels)
    }
}

impl Drop for LayeredDib {
    fn drop(&mut self) {
        unsafe {
            if let Some(hb) = self.hbmp.take() {
                if !self.old_bmp.is_invalid() {
                    SelectObject(self.mem_hdc, self.old_bmp);
                }
                let _ = DeleteObject(hb.into());
            }
            if !self.mem_hdc.is_invalid() {
                let _ = DeleteDC(self.mem_hdc);
            }
        }
    }
}

/// Zero-dependency software renderer for the compact collapsed Seed so idle mode
/// never needs Direct2D/DirectWrite loaded in memory.
pub struct SeedSurface {
    dib: LayeredDib,
}

impl SeedSurface {
    pub fn new() -> Self {
        Self {
            dib: LayeredDib::new(),
        }
    }

    pub fn render_seed(
        &mut self,
        hwnd: Option<HWND>,
        dst_x: i32,
        dst_y: i32,
        logical_size: f32,
        scale: f32,
        palette: &ThemePalette,
        t: f32,
        hovered: bool,
    ) {
        let pw = (logical_size * scale).round().max(1.0) as i32;
        let ph = pw;
        self.dib.ensure_surface(pw, ph);
        if self.dib.bits.is_null() {
            return;
        }
        let cx = logical_size * 0.5;
        let cy = logical_size * 0.5 + 8.0;
        let pulse = 1.0 + 0.05 * (t * 2.2).sin() + if hovered { 0.08 } else { 0.0 };
        let r = 16.5 * pulse;

        let stem_p0 = (cx, cy - r * 0.85);
        let stem_c = (cx + 2.0, cy - r - 9.0);
        let stem_p1 = (cx + 8.0, cy - r - 14.0);
        let mut stem_pts = [(0.0f32, 0.0f32); 9];
        for (i, sp) in stem_pts.iter_mut().enumerate() {
            *sp = quad_bezier(stem_p0, stem_c, stem_p1, i as f32 / 8.0);
        }

        let buf = unsafe { std::slice::from_raw_parts_mut(self.dib.bits, (pw * ph * 4) as usize) };
        let inv_scale = 1.0 / scale.max(0.5);

        for py in 0..ph {
            for px in 0..pw {
                let mut acc = [0.0f32; 4];
                for sy in 0..2 {
                    for sx in 0..2 {
                        let lx = (px as f32 + 0.25 + sx as f32 * 0.5) * inv_scale;
                        let ly = (py as f32 + 0.25 + sy as f32 * 0.5) * inv_scale;
                        let s = eval_seed_pixel(lx, ly, cx, cy, r, pulse, palette, &stem_pts);
                        acc[0] += s[0];
                        acc[1] += s[1];
                        acc[2] += s[2];
                        acc[3] += s[3];
                    }
                }
                let idx = ((py * pw + px) * 4) as usize;
                buf[idx] = ((acc[2] * 0.25).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;     // B
                buf[idx + 1] = ((acc[1] * 0.25).clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // G
                buf[idx + 2] = ((acc[0] * 0.25).clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // R
                buf[idx + 3] = ((acc[3] * 0.25).clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // A
            }
        }

        self.dib.commit(hwnd, dst_x, dst_y);
    }

    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        self.dib.save_png(path)
    }
}

#[inline]
fn over_premul(dst: [f32; 4], src_c: D2D1_COLOR_F, src_a: f32) -> [f32; 4] {
    let a = src_a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    [
        src_c.r * a + dst[0] * inv,
        src_c.g * a + dst[1] * inv,
        src_c.b * a + dst[2] * inv,
        a + dst[3] * inv,
    ]
}

#[inline]
fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn eval_leaf_sample(
    lx: f32,
    ly: f32,
    bx: f32,
    by: f32,
    angle: f32,
    rad: f32,
    c0: D2D1_COLOR_F,
    c1: D2D1_COLOR_F,
    alpha: f32,
    dst: [f32; 4],
) -> [f32; 4] {
    let dx = lx - bx;
    let dy = ly - by;
    let ca = angle.cos();
    let sa = angle.sin();
    let u = (dx * ca + dy * sa) / rad;
    let v = (-dx * sa + dy * ca) / rad;
    if u < -0.95 || u > 1.10 {
        return dst;
    }
    let xn = ((u - 0.075) / 1.025).clamp(-1.0, 1.0);
    let half_w = 0.64 * (1.0 - xn * xn).max(0.0).powf(0.75);
    if v.abs() <= half_w {
        let grad_t = ((u + 0.95) / 2.05).clamp(0.0, 1.0);
        let mut col = lerp_color(c0, c1, grad_t);
        if v.abs() < 0.08 && u > -0.7 && u < 0.78 {
            col = lerp_color(col, rgba(255, 255, 255, 1.0), 0.22);
        }
        return over_premul(dst, col, alpha);
    }
    dst
}

fn eval_seed_pixel(
    lx: f32,
    ly: f32,
    cx: f32,
    cy: f32,
    r: f32,
    pulse: f32,
    palette: &ThemePalette,
    stem_pts: &[(f32, f32); 9],
) -> [f32; 4] {
    let mut col = [0.0f32; 4];

    // 1. Soft aura
    let aura_r = 40.0 * pulse;
    let d_center = ((lx - cx).powi(2) + (ly - cy).powi(2)).sqrt();
    if d_center < aura_r {
        let u = 1.0 - d_center / aura_r;
        col = over_premul(col, palette.seed_glow, palette.seed_glow.a * u * u);
    }

    // 2. Sprout stem (behind or neatly joining top of seed)
    let mut min_stem_d = f32::INFINITY;
    for win in stem_pts.windows(2) {
        let ax = win[0].0;
        let ay = win[0].1;
        let bx = win[1].0;
        let by = win[1].1;
        let abx = bx - ax;
        let aby = by - ay;
        let denom = abx * abx + aby * aby;
        let proj = if denom > 0.0001 {
            (((lx - ax) * abx + (ly - ay) * aby) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = ((lx - (ax + proj * abx)).powi(2) + (ly - (ay + proj * aby)).powi(2)).sqrt();
        if d < min_stem_d {
            min_stem_d = d;
        }
    }
    if min_stem_d < 1.35 {
        let sa = ((1.35 - min_stem_d) / 0.5).clamp(0.0, 1.0);
        col = over_premul(col, palette.bud_color, sa);
    }

    // 3. Seed pod body with radial highlight & specular glint
    let rx = r;
    let ry = r * 0.92;
    let ed = (((lx - cx) / rx).powi(2) + ((ly - cy) / ry).powi(2)).sqrt();
    if ed < 1.0 {
        let hx = cx - r * 0.35;
        let hy = cy - r * 0.38;
        let gt = (((lx - hx).powi(2) + (ly - hy).powi(2)).sqrt() / (r * 1.15)).clamp(0.0, 1.0);
        let body_c = lerp_color(palette.seed_core, palette.seed_rim, gt);
        col = over_premul(col, body_c, 1.0);

        let sx = cx - r * 0.34;
        let sy = cy - r * 0.34;
        let sd = (((lx - sx) / (r * 0.19)).powi(2) + ((ly - sy) / (r * 0.15)).powi(2)).sqrt();
        if sd < 1.0 {
            let sa = 0.74 * (1.0 - sd * sd);
            col = over_premul(col, rgba(255, 255, 255, 1.0), sa);
        }
    }

    // 4. Twin leaf buds
    col = eval_leaf_sample(
        lx,
        ly,
        cx + 11.0,
        cy - r - 16.0,
        -0.55,
        8.5,
        palette.bud_color,
        palette.leaf_palettes[0].1,
        0.95,
        col,
    );
    col = eval_leaf_sample(
        lx,
        ly,
        cx - 4.0,
        cy - r - 11.0,
        -2.4,
        6.2,
        palette.bud_color,
        palette.leaf_palettes[1].1,
        0.88,
        col,
    );

    col
}

pub struct Renderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    dc_rt: ID2D1DCRenderTarget,
    rt: ID2D1RenderTarget,
    dib: LayeredDib,
    icons: HashMap<String, ID2D1Bitmap>,
    fmt_label: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_tip: IDWriteTextFormat,
    stroke_round: ID2D1StrokeStyle,
}

fn wide_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn ease_out_cubic(p: f32) -> f32 {
    let q = 1.0 - p.clamp(0.0, 1.0);
    1.0 - q * q * q
}

impl Renderer {
    pub fn new() -> windows_core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let dc_rt = d2d.CreateDCRenderTarget(&rt_props)?;
            let rt: ID2D1RenderTarget = dc_rt.cast()?;

            let font_name = wide_str("Microsoft YaHei UI");
            let locale = wide_str("zh-CN");
            let make_fmt = |size: f32, weight, align, wrap: bool| -> windows_core::Result<IDWriteTextFormat> {
                let f = dwrite.CreateTextFormat(
                    PCWSTR(font_name.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    PCWSTR(locale.as_ptr()),
                )?;
                let _ = f.SetTextAlignment(align);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                if !wrap {
                    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                }
                Ok(f)
            };

            let fmt_label = make_fmt(
                11.5,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;
            let fmt_small = make_fmt(
                10.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;
            let fmt_tip = make_fmt(
                12.5,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;

            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 4.0,
                ..Default::default()
            };
            let stroke_round = d2d.CreateStrokeStyle(&stroke_props, None)?;
            let dib = LayeredDib::new();

            Ok(Self {
                d2d,
                dwrite,
                dc_rt,
                rt,
                dib,
                icons: HashMap::new(),
                fmt_label,
                fmt_small,
                fmt_tip,
                stroke_round,
            })
        }
    }

    pub fn upload_icon(&mut self, path: &str, bgra: &[u8], w: u32, h: u32) {
        if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            if let Ok(bmp) = self.rt.CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                Some(bgra.as_ptr() as *const _),
                w * 4,
                &props,
            ) {
                self.icons.insert(path.to_string(), bmp);
            }
        }
    }

    fn begin_frame(&mut self, logical_w: f32, logical_h: f32, scale: f32) -> bool {
        let pw = (logical_w * scale).round().max(1.0) as i32;
        let ph = (logical_h * scale).round().max(1.0) as i32;
        self.dib.ensure_surface(pw, ph);
        if self.dib.bits.is_null() {
            return false;
        }
        self.dib.clear_zero();
        unsafe {
            let rect = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            if self.dc_rt.BindDC(self.dib.mem_hdc, &rect).is_err() {
                return false;
            }
            self.rt.BeginDraw();
            let xf = Matrix3x2::scale(scale, scale);
            self.rt.SetTransform(&xf);
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
        true
    }

    fn end_frame(&self, hwnd: Option<HWND>, dst_x: i32, dst_y: i32) {
        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
        self.dib.commit(hwnd, dst_x, dst_y);
    }

    fn solid(&self, c: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&c, None).ok() }
    }

    fn draw_text_centered(&self, text: &str, cx: f32, cy: f32, max_w: f32, fmt: &IDWriteTextFormat, color: D2D1_COLOR_F) {
        if let Some(br) = self.solid(color) {
            let w = wide_str(text);
            let rect = D2D_RECT_F {
                left: cx - max_w * 0.5,
                top: cy - 14.0,
                right: cx + max_w * 0.5,
                bottom: cy + 14.0,
            };
            unsafe {
                self.rt.DrawText(
                    &w[..w.len() - 1],
                    fmt,
                    &rect,
                    &br,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

    fn measure_text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        let w = wide_str(text);
        unsafe {
            if let Ok(tl) = self
                .dwrite
                .CreateTextLayout(&w[..w.len() - 1], fmt, 800.0, 40.0)
            {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if tl.GetMetrics(&mut metrics).is_ok() {
                    return metrics.width;
                }
            }
        }
        (text.chars().count() as f32 * 10.0).max(28.0)
    }

    fn draw_pill(&self, text: &str, cx: f32, cy: f32, fmt: &IDWriteTextFormat, bg: D2D1_COLOR_F, border: D2D1_COLOR_F, fg: D2D1_COLOR_F) {
        self.draw_pill_sized(text, cx, cy, fmt, 22.0, 1.0, bg, border, fg);
    }

    fn draw_pill_sized(
        &self,
        text: &str,
        cx: f32,
        cy: f32,
        fmt: &IDWriteTextFormat,
        ph: f32,
        stroke_w: f32,
        bg: D2D1_COLOR_F,
        border: D2D1_COLOR_F,
        fg: D2D1_COLOR_F,
    ) {
        let tw = self.measure_text_width(text, fmt).min(520.0);
        let pw = tw + 18.0;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - pw * 0.5,
                top: cy - ph * 0.5,
                right: cx + pw * 0.5,
                bottom: cy + ph * 0.5,
            },
            radiusX: ph * 0.5,
            radiusY: ph * 0.5,
        };
        unsafe {
            if let Some(bg_br) = self.solid(bg) {
                self.rt.FillRoundedRectangle(&rr, &bg_br);
            }
            if let Some(bd_br) = self.solid(border) {
                self.rt.DrawRoundedRectangle(&rr, &bd_br, stroke_w, None);
            }
        }
        self.draw_text_centered(text, cx, cy, pw - 6.0, fmt, fg);
    }

    pub fn render_tree(&mut self, hwnd: Option<HWND>, dst_x: i32, dst_y: i32, st: &TreeRenderState) {
        if !self.begin_frame(st.logical_w, st.logical_h, st.scale) {
            return;
        }

        unsafe {
            // While an external file is dragged over the canopy, ensure the layered window
            // has tiny non-zero alpha so transparent gaps don't fire OLE DragLeave.
            if st.external_drag {
                if let Some(bg) = self.solid(rgba(10, 14, 28, 0.06)) {
                    self.rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: st.logical_w,
                            bottom: st.logical_h,
                        },
                        &bg,
                    );
                }
            }

            // 1. Branches (tapered Bezier polygons)
            for seg in &st.layout.segments {
                let p = ((st.anim_time - seg.t0) / seg.dur).clamp(0.0, 1.0);
                if p <= 0.01 {
                    continue;
                }
                let e = ease_out_cubic(p);
                self.draw_tapered_branch(
                    seg.p0,
                    seg.c,
                    seg.p1,
                    seg.w0,
                    seg.w1,
                    e,
                    st.palette,
                );
            }

            // 2. Twigs connecting branches to leaves & star fruits
            if let Some(twig_br) = self.solid(rgba(
                (st.palette.bark_tip.r * 255.0) as u8,
                (st.palette.bark_tip.g * 255.0) as u8,
                (st.palette.bark_tip.b * 255.0) as u8,
                0.78,
            )) {
                for leaf in &st.layout.leaves {
                    let p = ((st.anim_time - (leaf.bloom_t - 0.14)) / 0.18).clamp(0.0, 1.0);
                    if p <= 0.02 {
                        continue;
                    }
                    let e = ease_out_cubic(p);
                    let ex = leaf.twig_from.0 + (leaf.x - leaf.twig_from.0) * e;
                    let ey = leaf.twig_from.1 + (leaf.y - leaf.twig_from.1) * e;
                    self.rt.DrawLine(
                        pt(leaf.twig_from.0, leaf.twig_from.1),
                        pt(ex, ey),
                        &twig_br,
                        1.7,
                        Some(&self.stroke_round),
                    );
                }
                for sf in &st.layout.star_fruits {
                    let p = ((st.anim_time - (sf.bloom_t - 0.12)) / 0.18).clamp(0.0, 1.0);
                    if p <= 0.02 {
                        continue;
                    }
                    let e = ease_out_cubic(p);
                    let ex = sf.twig_from.0 + (sf.x - sf.twig_from.0) * e;
                    let ey = sf.twig_from.1 + (sf.y - sf.twig_from.1) * e;
                    self.rt.DrawLine(
                        pt(sf.twig_from.0, sf.twig_from.1),
                        pt(ex, ey),
                        &twig_br,
                        2.1,
                        Some(&self.stroke_round),
                    );
                }
            }

            // 3. Empty branch buds
            for bud in &st.layout.buds {
                let p = ((st.anim_time - bud.bloom_t) / 0.18).clamp(0.0, 1.0);
                if p <= 0.02 {
                    continue;
                }
                let s = ease_out_cubic(p);
                let sway = (st.wall_time * 1.6 + bud.x * 0.02).sin() * 0.08;
                self.draw_leaf_shape(
                    bud.x,
                    bud.y,
                    bud.angle + sway,
                    11.0 * s,
                    st.palette.bud_color,
                    st.palette.leaf_palettes[0].1,
                    0.92 * s,
                );
            }

            // 4. Drag target magnetic halo
            if let Some(dv) = &st.drag_visual {
                if let Some((_ref, _lbl, pos)) = dv.target {
                    let pulse = 1.0 + 0.1 * (st.wall_time * 6.0).sin();
                    if let Some(ring_br) = self.solid(st.palette.star_fruit_core) {
                        self.rt.DrawEllipse(
                            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                                point: pt(pos.0, pos.1),
                                radiusX: 34.0 * pulse,
                                radiusY: 34.0 * pulse,
                            },
                            &ring_br,
                            2.2,
                            None,
                        );
                    }
                }
            }

            // 5. Branch labels (drawn above twigs, beneath hovered tooltip)
            for seg in &st.layout.segments {
                if !seg.label_always_visible {
                    continue;
                }
                if let Some(lbl) = &seg.label {
                    let p = ((st.anim_time - seg.t0) / seg.dur).clamp(0.0, 1.0);
                    if p > 0.72 {
                        let a = ((p - 0.72) / 0.28).clamp(0.0, 1.0);
                        let is_main = seg.depth <= 1;
                        let is_hov = seg.node_ref.is_some() && seg.node_ref == st.hovered_branch;

                        let mut bg = st.palette.label_bg;
                        bg.a *= a * if is_main { 0.96 } else { 0.84 };

                        let mut bd = if is_hov {
                            st.palette.star_fruit_core
                        } else if seg.is_sprout_inbox {
                            st.palette.bud_color
                        } else if seg.is_collapsed {
                            st.palette.star_fruit_glow
                        } else {
                            let mut c = st.palette.label_border;
                            if is_main {
                                c.a = c.a.max(0.54);
                            }
                            c
                        };
                        bd.a *= a;

                        let mut fg = st.palette.label_text;
                        fg.a *= a * if seg.is_collapsed { 0.90 } else { 1.0 };

                        let fmt = if is_main { &self.fmt_label } else { &self.fmt_small };
                        let ph = if is_main { 24.0 } else { 20.0 };
                        let stroke_w = if is_hov { 1.5 } else if is_main { 1.15 } else { 0.9 };
                        self.draw_pill_sized(
                            lbl,
                            seg.label_pos.0,
                            seg.label_pos.1,
                            fmt,
                            ph,
                            stroke_w,
                            bg,
                            bd,
                            fg,
                        );
                    }
                }
            }

            // 6. Leaves & Flowers (draw non-hovered first, hovered on top)
            for pass in 0..2 {
                for leaf in &st.layout.leaves {
                    let is_hov = st.hovered_leaf == Some(leaf.item_id);
                    if (pass == 0 && is_hov) || (pass == 1 && !is_hov) {
                        continue;
                    }
                    let base_p = ((st.anim_time - leaf.bloom_t) / 0.20).clamp(0.0, 1.0);
                    if base_p <= 0.01 {
                        continue;
                    }
                    let bloom_s = ease_out_cubic(base_p);
                    let spring_s = st.leaf_scales.get(&leaf.item_id).copied().unwrap_or(1.0);
                    let scale_f = bloom_s * spring_s;
                    let sway = (st.wall_time * 1.2 + leaf.item_id as f32 * 0.7).sin() * 1.6;
                    self.draw_leaf_or_flower(
                        leaf,
                        leaf.x + sway,
                        leaf.y,
                        scale_f,
                        is_hov,
                        st.palette,
                    );
                }
            }

            // 7. Star Fruits
            for (idx, sf) in st.layout.star_fruits.iter().enumerate() {
                let p = ((st.anim_time - sf.bloom_t) / 0.22).clamp(0.0, 1.0);
                if p <= 0.01 {
                    continue;
                }
                let is_hov = st.hovered_star == Some(idx);
                let s = ease_out_cubic(p) * if is_hov { 1.18 } else { 1.0 };
                self.draw_star_fruit(sf, s, st.wall_time, st.palette);
            }

            // 8. Hovered tooltip or Star Fruit / Drag hint
            if let Some(hov_id) = st.hovered_leaf {
                if let Some(leaf) = st.layout.leaves.iter().find(|l| l.item_id == hov_id) {
                    let tip_text = if leaf.missing {
                        format!("{} (路径已失效)", leaf.name)
                    } else {
                        leaf.name.clone()
                    };
                    let tw = self.measure_text_width(&tip_text, &self.fmt_tip);
                    let half = (tw + 22.0) * 0.5;
                    let tx = leaf.x.clamp(half + 8.0, (st.logical_w - half - 8.0).max(half + 8.0));
                    let ty = if leaf.y - 38.0 < 22.0 {
                        (leaf.y + leaf.radius + 18.0).min(st.logical_h - 16.0)
                    } else {
                        leaf.y - 38.0
                    };
                    self.draw_pill(
                        &tip_text,
                        tx,
                        ty,
                        &self.fmt_tip,
                        st.palette.label_bg,
                        st.palette.label_border,
                        st.palette.label_text,
                    );
                }
            } else if let Some(sidx) = st.hovered_star {
                if let Some(sf) = st.layout.star_fruits.get(sidx) {
                    let tip_text = format!("{} · 点击展开星空 ({} 项)", sf.label, sf.count);
                    let tw = self.measure_text_width(&tip_text, &self.fmt_tip);
                    let half = (tw + 22.0) * 0.5;
                    let tx = sf.x.clamp(half + 8.0, (st.logical_w - half - 8.0).max(half + 8.0));
                    let ty = if sf.y - 42.0 < 22.0 {
                        (sf.y + 44.0).min(st.logical_h - 16.0)
                    } else {
                        sf.y - 42.0
                    };
                    self.draw_pill(
                        &tip_text,
                        tx,
                        ty,
                        &self.fmt_tip,
                        st.palette.label_bg,
                        st.palette.star_fruit_core,
                        st.palette.label_text,
                    );
                }
            } else if let Some(hov_br) = st.hovered_branch {
                if let Some(seg) = st
                    .layout
                    .segments
                    .iter()
                    .find(|s| s.node_ref == Some(hov_br) && !s.label_always_visible)
                {
                    if let Some(lbl) = &seg.label {
                        let is_main = seg.depth <= 1;
                        let fmt = if is_main { &self.fmt_label } else { &self.fmt_small };
                        let ph = if is_main { 24.0 } else { 20.0 };
                        let tw = self.measure_text_width(lbl, fmt).min(520.0);
                        let half = (tw + 18.0) * 0.5;
                        let tx = seg
                            .label_pos
                            .0
                            .clamp(half + 8.0, (st.logical_w - half - 8.0).max(half + 8.0));
                        let ty = seg
                            .label_pos
                            .1
                            .clamp(ph * 0.5 + 4.0, (st.logical_h - ph * 0.5 - 4.0).max(ph * 0.5 + 4.0));
                        self.draw_pill_sized(
                            lbl,
                            tx,
                            ty,
                            fmt,
                            ph,
                            1.5,
                            st.palette.label_bg,
                            st.palette.star_fruit_core,
                            st.palette.label_text,
                        );
                    }
                }
            }

            // 9. Active drag ghost & target banner
            if let Some(dv) = &st.drag_visual {
                if let Some(leaf) = dv.leaf {
                    self.draw_leaf_or_flower(leaf, dv.x, dv.y, 1.05, true, st.palette);
                }
                if let Some((_ref, lbl, _pos)) = dv.target {
                    let msg = format!("松手放到「{}」", lbl);
                    self.draw_pill(
                        &msg,
                        dv.x.clamp(90.0, st.logical_w - 90.0),
                        if dv.y - 42.0 < 24.0 {
                            (dv.y + 42.0).min(st.logical_h - 20.0)
                        } else {
                            dv.y - 42.0
                        },
                        &self.fmt_tip,
                        st.palette.label_bg,
                        st.palette.star_fruit_core,
                        st.palette.label_text,
                    );
                }
            }

            // 10. Transient toast banner
            if let Some((msg, alpha)) = st.toast {
                if alpha > 0.02 {
                    let mut bg = st.palette.label_bg;
                    bg.a *= alpha;
                    let mut bd = st.palette.star_fruit_core;
                    bd.a *= alpha;
                    let mut fg = st.palette.label_text;
                    fg.a *= alpha;
                    self.draw_pill(
                        msg,
                        st.logical_w * 0.5,
                        28.0,
                        &self.fmt_tip,
                        bg,
                        bd,
                        fg,
                    );
                }
            }
        }

        self.end_frame(hwnd, dst_x, dst_y);
    }

    pub fn render_star_sky(&mut self, hwnd: Option<HWND>, dst_x: i32, dst_y: i32, st: &SkyRenderState) {
        if !self.begin_frame(st.logical_w, st.logical_h, st.scale) {
            return;
        }

        unsafe {
            // Backdrop
            if let Some(bg) = self.solid(st.palette.sky_bg) {
                self.rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: st.logical_w,
                        bottom: st.logical_h,
                    },
                    &bg,
                );
            }

            // Deterministic ambient dust stars
            let mut dust_rng = SplitMix64::new(0x57A8_57A8);
            for i in 0..85 {
                let dx = dust_rng.range(0.0, st.logical_w);
                let dy = dust_rng.range(0.0, st.logical_h);
                let dr = dust_rng.range(0.8, 2.0);
                let tw = 0.25 + 0.25 * (st.wall_time * 1.8 + i as f32).sin();
                if let Some(db) = self.solid(rgba(235, 240, 255, tw)) {
                    self.rt.FillEllipse(
                        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                            point: pt(dx, dy),
                            radiusX: dr,
                            radiusY: dr,
                        },
                        &db,
                    );
                }
            }

            // World -> screen transform for constellations
            let world_to_screen = |wx: f32, wy: f32| -> (f32, f32) {
                (
                    st.logical_w * 0.5 + (wx + st.pan_x) * st.zoom,
                    st.logical_h * 0.5 + 24.0 + (wy + st.pan_y) * st.zoom,
                )
            };

            // Constellation lines (MST per group so lines look like natural constellations without messy crossings)
            if let Some(line_br) = self.solid(st.palette.constellation_line) {
                for cg in &st.sky.constellations {
                    let idxs = &cg.star_indices;
                    if idxs.len() >= 2 {
                        let mut connected = vec![idxs[0]];
                        let mut remaining: Vec<usize> = idxs[1..].to_vec();
                        while !remaining.is_empty() {
                            let mut best_rem_pos = 0;
                            let mut best_conn_idx = connected[0];
                            let mut best_dist = f32::INFINITY;
                            for (ri, &cand) in remaining.iter().enumerate() {
                                let ca = &st.sky.stars[cand];
                                for &conn in &connected {
                                    let cb = &st.sky.stars[conn];
                                    let d = (ca.x - cb.x).powi(2) + (ca.y - cb.y).powi(2);
                                    if d < best_dist {
                                        best_dist = d;
                                        best_rem_pos = ri;
                                        best_conn_idx = conn;
                                    }
                                }
                            }
                            let next_star = remaining.remove(best_rem_pos);
                            let a = &st.sky.stars[best_conn_idx];
                            let b = &st.sky.stars[next_star];
                            let p1 = world_to_screen(a.x, a.y);
                            let p2 = world_to_screen(b.x, b.y);
                            self.rt.DrawLine(
                                pt(p1.0, p1.1),
                                pt(p2.0, p2.1),
                                &line_br,
                                (1.4 * st.zoom).clamp(0.8, 2.2),
                                None,
                            );
                            connected.push(next_star);
                        }
                    }
                    // Group title above top-most star in constellation
                    let top_y = cg
                        .star_indices
                        .iter()
                        .map(|&i| st.sky.stars[i].y)
                        .fold(f32::INFINITY, f32::min);
                    let title_pt = world_to_screen(cg.center.0, top_y - 44.0);
                    self.draw_pill(
                        &cg.title,
                        title_pt.0,
                        title_pt.1,
                        &self.fmt_small,
                        st.palette.label_bg,
                        st.palette.constellation_line,
                        st.palette.label_text,
                    );
                }
            }

            // Stars
            for star in &st.sky.stars {
                let (sx, sy) = world_to_screen(star.x, star.y);
                if sx < -80.0 || sx > st.logical_w + 80.0 || sy < -80.0 || sy > st.logical_h + 80.0
                {
                    continue;
                }
                let is_hov = st.hovered_star == Some(star.item_id);
                let alpha = if !star.matches_search {
                    0.20
                } else if star.missing {
                    0.55
                } else {
                    1.0
                };
                let r = (22.0 * st.zoom).clamp(14.0, 32.0) * if is_hov { 1.2 } else { 1.0 };

                let mut glow = if star.missing {
                    st.palette.withered_outer
                } else {
                    st.palette.star_glow
                };
                glow.a *= alpha * if is_hov { 0.95 } else { 0.55 };

                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: glow,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F { a: 0.0, ..glow },
                    },
                ];
                if let Ok(sc) = self.rt.CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) {
                    let rg_props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: pt(sx, sy),
                        gradientOriginOffset: pt(0.0, 0.0),
                        radiusX: r * 1.45,
                        radiusY: r * 1.45,
                    };
                    if let Ok(rb) = self.rt.CreateRadialGradientBrush(&rg_props, None, &sc) {
                        self.rt.FillEllipse(
                            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                                point: pt(sx, sy),
                                radiusX: r * 1.45,
                                radiusY: r * 1.45,
                            },
                            &rb,
                        );
                    }
                }

                if is_hov || (!st.search_query.trim().is_empty() && star.matches_search) {
                    let mut ring_c = st.palette.star_fruit_core;
                    ring_c.a = alpha;
                    if let Some(ring_br) = self.solid(ring_c) {
                        self.rt.DrawEllipse(
                            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                                point: pt(sx, sy),
                                radiusX: r * 0.95,
                                radiusY: r * 0.95,
                            },
                            &ring_br,
                            if is_hov { 2.0 } else { 1.3 },
                            None,
                        );
                    }
                }

                if let Some(bmp) = self.icons.get(&star.path) {
                    let isz = r * 1.15;
                    let dst = D2D_RECT_F {
                        left: sx - isz * 0.5,
                        top: sy - isz * 0.5,
                        right: sx + isz * 0.5,
                        bottom: sy + isz * 0.5,
                    };
                    self.rt.DrawBitmap(
                        bmp,
                        Some(&dst),
                        alpha,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                } else if let Some(dot) = self.solid(rgba(240, 240, 255, alpha)) {
                    self.rt.FillEllipse(
                        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                            point: pt(sx, sy),
                            radiusX: r * 0.36,
                            radiusY: r * 0.36,
                        },
                        &dot,
                    );
                }

                let mut txt_c = st.palette.label_text;
                txt_c.a *= alpha;
                let short_name = truncate_name(&star.name, 12);
                self.draw_text_centered(&short_name, sx, sy + r * 0.98 + 8.0, 96.0, &self.fmt_small, txt_c);
            }

            // Fixed HUD header bar
            let back_border = if st.hover_back {
                st.palette.star_fruit_core
            } else {
                st.palette.label_border
            };
            self.draw_pill(
                "← 返回树冠 (Esc)",
                96.0,
                32.0,
                &self.fmt_tip,
                st.palette.label_bg,
                back_border,
                st.palette.label_text,
            );

            let search_label = if st.search_query.is_empty() {
                format!("{} · 直接打字搜索 ({} 项)", st.sky.title, st.sky.stars.len())
            } else {
                format!("🔍 {} · 匹配 {} 项 (Esc 清除)", st.search_query, st.sky.match_count)
            };
            self.draw_pill(
                &search_label,
                st.logical_w * 0.5,
                32.0,
                &self.fmt_tip,
                st.palette.label_bg,
                st.palette.label_border,
                st.palette.label_text,
            );

            if let Some((msg, alpha)) = st.toast {
                if alpha > 0.02 {
                    let mut bg = st.palette.label_bg;
                    bg.a *= alpha;
                    let mut bd = st.palette.star_fruit_core;
                    bd.a *= alpha;
                    let mut fg = st.palette.label_text;
                    fg.a *= alpha;
                    self.draw_pill(
                        msg,
                        st.logical_w * 0.5,
                        64.0,
                        &self.fmt_tip,
                        bg,
                        bd,
                        fg,
                    );
                }
            }
        }

        self.end_frame(hwnd, dst_x, dst_y);
    }

    unsafe fn draw_tapered_branch(
        &self,
        p0: (f32, f32),
        c: (f32, f32),
        p1: (f32, f32),
        w0: f32,
        w1: f32,
        e: f32,
        palette: &ThemePalette,
    ) {
        let steps = 10usize;
        let mut left_pts = Vec::with_capacity(steps + 1);
        let mut right_pts = Vec::with_capacity(steps + 1);

        for i in 0..=steps {
            let t = (i as f32 / steps as f32) * e;
            let pos = quad_bezier(p0, c, p1, t);
            let t2 = (t + 0.02).min(1.0);
            let t1 = (t - 0.02).max(0.0);
            let p_next = quad_bezier(p0, c, p1, t2);
            let p_prev = quad_bezier(p0, c, p1, t1);
            let dx = p_next.0 - p_prev.0;
            let dy = p_next.1 - p_prev.1;
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let nx = -dy / len;
            let ny = dx / len;
            let hw = (w0 + (w1 - w0) * (i as f32 / steps as f32)) * 0.5;
            left_pts.push(pt(pos.0 + nx * hw, pos.1 + ny * hw));
            right_pts.push(pt(pos.0 - nx * hw, pos.1 - ny * hw));
        }

        if let Ok(geo) = self.d2d.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(left_pts[0], D2D1_FIGURE_BEGIN_FILLED);
                for &lp in &left_pts[1..] {
                    sink.AddLine(lp);
                }
                for &rp in right_pts.iter().rev() {
                    sink.AddLine(rp);
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if let Some(glow) = self.solid(palette.bark_glow) {
                        self.rt.DrawGeometry(&geo, &glow, 5.0, Some(&self.stroke_round));
                    }
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: palette.bark_base,
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: palette.bark_tip,
                        },
                    ];
                    if let Ok(sc) = self.rt.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let end = quad_bezier(p0, c, p1, e);
                        let lg_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: pt(p0.0, p0.1),
                            endPoint: pt(end.0, end.1),
                        };
                        if let Ok(lb) = self.rt.CreateLinearGradientBrush(&lg_props, None, &sc) {
                            self.rt.FillGeometry(&geo, &lb, None);
                        }
                    }
                }
            }
        }
    }

    unsafe fn draw_leaf_shape(
        &self,
        cx: f32,
        cy: f32,
        angle: f32,
        radius: f32,
        inner: D2D1_COLOR_F,
        outer: D2D1_COLOR_F,
        alpha: f32,
    ) {
        let mut prev_xf = Matrix3x2::identity();
        self.rt.GetTransform(&mut prev_xf);
        let rot = Matrix3x2::rotation_around(angle * 180.0 / PI, Vector2 { X: cx, Y: cy });
        let combined = rot * prev_xf;
        self.rt.SetTransform(&combined);

        let r = radius;
        if let Ok(geo) = self.d2d.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(pt(cx - r * 0.95, cy), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(cx - r * 0.45, cy - r * 0.92),
                    point2: pt(cx + r * 0.48, cy - r * 0.85),
                    point3: pt(cx + r * 1.10, cy),
                });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(cx + r * 0.48, cy + r * 0.85),
                    point2: pt(cx - r * 0.45, cy + r * 0.92),
                    point3: pt(cx - r * 0.95, cy),
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    let mut c0 = inner;
                    let mut c1 = outer;
                    c0.a *= alpha;
                    c1.a *= alpha;
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: c0,
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: c1,
                        },
                    ];
                    if let Ok(sc) = self.rt.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) {
                        let lg_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: pt(cx - r, cy - r * 0.5),
                            endPoint: pt(cx + r, cy + r * 0.5),
                        };
                        if let Ok(lb) = self.rt.CreateLinearGradientBrush(&lg_props, None, &sc) {
                            self.rt.FillGeometry(&geo, &lb, None);
                        }
                    }
                    if let Some(vein) = self.solid(rgba(255, 255, 255, 0.25 * alpha)) {
                        self.rt.DrawLine(
                            pt(cx - r * 0.72, cy),
                            pt(cx + r * 0.78, cy),
                            &vein,
                            1.0,
                            Some(&self.stroke_round),
                        );
                    }
                }
            }
        }
        self.rt.SetTransform(&prev_xf);
    }

    unsafe fn draw_flower_pad(
        &self,
        cx: f32,
        cy: f32,
        rot_rad: f32,
        radius: f32,
        inner: D2D1_COLOR_F,
        outer: D2D1_COLOR_F,
        alpha: f32,
    ) {
        let mut prev_xf = Matrix3x2::identity();
        self.rt.GetTransform(&mut prev_xf);

        let mut c0 = inner;
        let mut c1 = outer;
        c0.a *= alpha;
        c1.a *= alpha;

        // Soft outer petal glow
        let glow_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba(
                    (outer.r * 255.0) as u8,
                    (outer.g * 255.0) as u8,
                    (outer.b * 255.0) as u8,
                    0.34 * alpha,
                ),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F { a: 0.0, ..outer },
            },
        ];
        if let Ok(sc) = self.rt.CreateGradientStopCollection(
            &glow_stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let rg_props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: pt(cx, cy),
                gradientOriginOffset: pt(0.0, 0.0),
                radiusX: radius * 1.45,
                radiusY: radius * 1.45,
            };
            if let Ok(rb) = self.rt.CreateRadialGradientBrush(&rg_props, None, &sc) {
                self.rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: radius * 1.45,
                        radiusY: radius * 1.45,
                    },
                    &rb,
                );
            }
        }

        // 5 petals
        for k in 0..5 {
            let deg = (rot_rad + k as f32 * (2.0 * PI / 5.0)) * 180.0 / PI;
            let xf = Matrix3x2::rotation_around(deg, Vector2 { X: cx, Y: cy }) * prev_xf;
            self.rt.SetTransform(&xf);
            if let Ok(geo) = self.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(pt(cx, cy - radius * 0.20), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(cx + radius * 0.56, cy - radius * 0.42),
                        point2: pt(cx + radius * 0.52, cy - radius * 1.06),
                        point3: pt(cx, cy - radius * 1.18),
                    });
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(cx - radius * 0.52, cy - radius * 1.06),
                        point2: pt(cx - radius * 0.56, cy - radius * 0.42),
                        point3: pt(cx, cy - radius * 0.20),
                    });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    if sink.Close().is_ok() {
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: c0,
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: c1,
                            },
                        ];
                        if let Ok(sc) = self.rt.CreateGradientStopCollection(
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        ) {
                            let lg = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: pt(cx, cy - radius * 0.2),
                                endPoint: pt(cx, cy - radius * 1.18),
                            };
                            if let Ok(lb) = self.rt.CreateLinearGradientBrush(&lg, None, &sc) {
                                self.rt.FillGeometry(&geo, &lb, None);
                            }
                        }
                    }
                }
            }
        }
        self.rt.SetTransform(&prev_xf);
    }

    unsafe fn draw_leaf_or_flower(
        &self,
        leaf: &LeafNode,
        cx: f32,
        cy: f32,
        scale_f: f32,
        is_hov: bool,
        palette: &ThemePalette,
    ) {
        let r = leaf.radius * scale_f;
        let alpha = if leaf.missing { 0.78 } else { 0.98 };
        if leaf.missing {
            self.draw_leaf_shape(
                cx,
                cy,
                leaf.angle,
                r * 1.05,
                palette.withered_inner,
                palette.withered_outer,
                alpha,
            );
        } else {
            match leaf.kind {
                ItemKind::AppShortcut => {
                    let (inner, outer) =
                        palette.flower_palettes[leaf.color_idx % palette.flower_palettes.len()];
                    self.draw_flower_pad(
                        cx,
                        cy,
                        (leaf.item_id as f32) * 0.4,
                        r,
                        inner,
                        outer,
                        alpha,
                    );
                }
                ItemKind::FileOrFolder => {
                    let (inner, outer) =
                        palette.leaf_palettes[leaf.color_idx % palette.leaf_palettes.len()];
                    self.draw_leaf_shape(cx, cy, leaf.angle, r * 1.12, inner, outer, alpha);
                }
            }
        }

        if is_hov {
            if let Some(ring) = self.solid(rgba(255, 255, 255, 0.75)) {
                self.rt.DrawEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: r * 0.68,
                        radiusY: r * 0.68,
                    },
                    &ring,
                    1.5,
                    None,
                );
            }
        }

        // Embed real shell icon cleanly in the center
        if let Some(bmp) = self.icons.get(&leaf.path) {
            let isz = (r * 0.96).clamp(16.0, 32.0);
            let dst = D2D_RECT_F {
                left: cx - isz * 0.5,
                top: cy - isz * 0.5,
                right: cx + isz * 0.5,
                bottom: cy + isz * 0.5,
            };
            self.rt.DrawBitmap(
                bmp,
                Some(&dst),
                if leaf.missing { 0.52 } else { 0.98 },
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        } else {
            // Subtle center core while icon loads asynchronously
            let core_c = if leaf.missing {
                rgba(90, 72, 54, 0.8)
            } else {
                rgba(255, 250, 240, 0.9)
            };
            if let Some(br) = self.solid(core_c) {
                self.rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: 5.0 * scale_f,
                        radiusY: 5.0 * scale_f,
                    },
                    &br,
                );
            }
        }
    }

    unsafe fn draw_star_fruit(
        &self,
        sf: &StarFruitNode,
        scale_f: f32,
        wall_time: f32,
        palette: &ThemePalette,
    ) {
        let pulse = 1.0 + 0.07 * (wall_time * 3.0).sin();
        let r = 20.0 * scale_f * pulse;

        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: palette.star_fruit_core,
            },
            D2D1_GRADIENT_STOP {
                position: 0.48,
                color: palette.star_fruit_glow,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F {
                    a: 0.0,
                    ..palette.star_fruit_glow
                },
            },
        ];
        if let Ok(sc) = self.rt.CreateGradientStopCollection(
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let rg = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: pt(sf.x, sf.y),
                gradientOriginOffset: pt(0.0, 0.0),
                radiusX: r * 1.9,
                radiusY: r * 1.9,
            };
            if let Ok(rb) = self.rt.CreateRadialGradientBrush(&rg, None, &sc) {
                self.rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(sf.x, sf.y),
                        radiusX: r * 1.9,
                        radiusY: r * 1.9,
                    },
                    &rb,
                );
            }
        }

        // 4-point star silhouette inside the orb
        if let Ok(geo) = self.d2d.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                let outer = r * 1.02;
                let inner = r * 0.36;
                sink.BeginFigure(pt(sf.x, sf.y - outer), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(pt(sf.x + inner, sf.y - inner));
                sink.AddLine(pt(sf.x + outer, sf.y));
                sink.AddLine(pt(sf.x + inner, sf.y + inner));
                sink.AddLine(pt(sf.x, sf.y + outer));
                sink.AddLine(pt(sf.x - inner, sf.y + inner));
                sink.AddLine(pt(sf.x - outer, sf.y));
                sink.AddLine(pt(sf.x - inner, sf.y - inner));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if let Some(br) = self.solid(palette.star_fruit_core) {
                        self.rt.FillGeometry(&geo, &br, None);
                    }
                }
            }
        }

        let pill = format!("✦ {}", sf.count);
        self.draw_pill(
            &pill,
            sf.x,
            sf.y + r * 1.25 + 6.0,
            &self.fmt_small,
            palette.label_bg,
            palette.star_fruit_core,
            palette.label_text,
        );
    }

    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        self.dib.save_png(path)
    }
}

fn truncate_name(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn bgra_premul_to_rgba_straight(bgra: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; bgra.len()];
    for (dst, src) in out.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
        let b = src[0];
        let g = src[1];
        let r = src[2];
        let a = src[3];
        if a == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else if a == 255 {
            dst[0] = r;
            dst[1] = g;
            dst[2] = b;
            dst[3] = 255;
        } else {
            let a16 = a as u16;
            dst[0] = (((r as u16 * 255) / a16).min(255)) as u8;
            dst[1] = (((g as u16 * 255) / a16).min(255)) as u8;
            dst[2] = (((b as u16 * 255) / a16).min(255)) as u8;
            dst[3] = a;
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(tag);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn write_rgba_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let row_bytes = (w * 4) as usize;
    let mut scanlines = Vec::with_capacity((row_bytes + 1) * h as usize);
    for y in 0..h as usize {
        scanlines.push(0); // filter type 0
        let start = y * row_bytes;
        scanlines.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Zlib stream with stored (uncompressed) DEFLATE blocks
    let mut zlib = Vec::with_capacity(scanlines.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let chunks: Vec<&[u8]> = scanlines.chunks(65535).collect();
    for (i, ch) in chunks.iter().enumerate() {
        let is_last = if i + 1 == chunks.len() { 1u8 } else { 0u8 };
        zlib.push(is_last);
        let len = ch.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}
