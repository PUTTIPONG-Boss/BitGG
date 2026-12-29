//! tgui - Tiny Game UI. An immediate-mode widget kit that draws into a u32
//! framebuffer. Layout always uses a 400x250 logical grid; the theme decides
//! how it is drawn:
//! - 8-BIT: one buffer pixel per logical pixel, PICO-8 colours, 8x8 font,
//!   integer-scaled to the window (nearest neighbour).
//! - MODERN: the buffer is the window's own resolution (logical x scale), with
//!   anti-aliased Segoe UI text, rounded corners, thin lines, neutral greys.
//! - GLASS: MODERN drawn with see-through surfaces over Windows 11's blurred
//!   acrylic backdrop.
//! Callers keep passing the PICO-8 names; the theme maps them to its colours.

use crate::font::{Style, TextRaster};
use font8x8::legacy::BASIC_LEGACY;

pub const W: usize = 400;
pub const H: usize = 250;

/// PICO-8 palette.
pub mod pal {
    pub const BLACK: u32 = 0x000000;
    pub const NAVY: u32 = 0x1D2B53;
    pub const PURPLE: u32 = 0x7E2553;
    pub const DGREEN: u32 = 0x008751;
    pub const BROWN: u32 = 0xAB5236;
    pub const DGREY: u32 = 0x5F574F;
    pub const LGREY: u32 = 0xC2C3C7;
    pub const WHITE: u32 = 0xFFF1E8;
    pub const RED: u32 = 0xFF004D;
    pub const ORANGE: u32 = 0xFFA300;
    pub const YELLOW: u32 = 0xFFEC27;
    pub const GREEN: u32 = 0x00E436;
    pub const BLUE: u32 = 0x29ADFF;
    pub const LAVENDER: u32 = 0x83769C;
    pub const PINK: u32 = 0xFF77A8;
    pub const PEACH: u32 = 0xFFCCAA;
}
use pal::*;

/// Background colours the app paints with (mapped per theme like the palette).
pub mod bg {
    pub const WINDOW: u32 = 0x10142a;
    pub const STRIPE: u32 = 0x121830;
    pub const PANEL: u32 = 0x0a0d1c;
    pub const ROW: u32 = 0x161c38;
    pub const GRID: u32 = 0x1a2140;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    Pixel,
    Modern,
    Glass,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Pixel, Theme::Modern, Theme::Glass];
    pub fn key(self) -> &'static str {
        match self {
            Theme::Pixel => "8bit",
            Theme::Modern => "modern",
            Theme::Glass => "glass",
        }
    }
    pub fn from_key(k: &str) -> Theme {
        match k {
            "modern" => Theme::Modern,
            "glass" => Theme::Glass,
            _ => Theme::Pixel,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Theme::Pixel => "8-BIT",
            Theme::Modern => "MODERN",
            Theme::Glass => "GLASS",
        }
    }
    pub fn smooth(self) -> bool {
        self != Theme::Pixel
    }
}

#[derive(Default, Clone, Copy)]
pub struct Input {
    pub mx: i32,
    pub my: i32,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: i32,
    pub rclick: bool,
}

pub struct Ui {
    pub px: Vec<u32>,
    pub inp: Input,
    pub active: u64, // widget being dragged
    pub hot: u64,
    pub tooltip: Option<String>,
    pub frame: u64,
    pub theme: Theme,
    /// Buffer pixels per logical pixel (always 1 for 8-BIT).
    pub s: i32,
    pub bw: usize,
    pub bh: usize,
    font: Option<TextRaster>,
}

#[derive(Clone, Copy)]
pub struct R {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const fn r(x: i32, y: i32, w: i32, h: i32) -> R {
    R { x, y, w, h }
}

impl R {
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

pub fn id(s: &str, n: usize) -> u64 {
    // FNV-1a
    let mut h: u64 = 0xcbf29ce484222325 ^ (n as u64).wrapping_mul(0x9E3779B97F4A7C15);
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// ---------------------------------------------------------------- colour

const OPAQUE: u32 = 0xFF00_0000;

/// Premultiplied ARGB from an RGB colour and an alpha 0..1.
fn argb(rgb: u32, a: f32) -> u32 {
    let a8 = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    let ch = |sh: u32| ((((rgb >> sh) & 255) * a8 + 127) / 255) << sh;
    (a8 << 24) | ch(16) | ch(8) | ch(0)
}

/// Premultiplied colour times a coverage 0..255.
#[inline]
fn mul(c: u32, k: u32) -> u32 {
    if k >= 255 {
        return c;
    }
    let ch = |sh: u32| ((((c >> sh) & 255) * k + 127) / 255) << sh;
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Premultiplied source-over.
#[inline]
fn over(d: u32, s: u32) -> u32 {
    let a = s >> 24;
    if a >= 255 {
        return s;
    }
    if a == 0 {
        return d;
    }
    let ia = 255 - a;
    let ch = |sh: u32| (((s >> sh) & 255) + (((d >> sh) & 255) * ia + 127) / 255).min(255) << sh;
    ch(24) | ch(16) | ch(8) | ch(0)
}

fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let ch = |sh: u32| {
        let x = ((a >> sh) & 255) as f32;
        let y = ((b >> sh) & 255) as f32;
        ((x + (y - x) * t).round() as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

/// Accent colours shared by MODERN and GLASS: the PICO-8 hues, calmer.
fn modern_accent(c: u32) -> Option<u32> {
    Some(match c {
        RED => 0xf0525b,
        ORANGE => 0xf59e42,
        YELLOW => 0xe8c547,
        GREEN => 0x45c97a,
        BLUE => 0x4a9eff,
        PINK => 0xe46aa6,
        LAVENDER => 0x9d8fd0,
        PEACH => 0xf0b48a,
        PURPLE => 0xb07ae8,
        BROWN => 0xb5805c,
        DGREEN => 0x2f9e62,
        WHITE => 0xededf0,
        _ => return None,
    })
}

fn modern_col(c: u32, text: bool) -> u32 {
    if let Some(a) = modern_accent(c) {
        return a | OPAQUE;
    }
    OPAQUE
        | match c {
            bg::WINDOW | bg::STRIPE => 0x141416,
            bg::PANEL => 0x1b1b1e,
            bg::ROW => 0x19191c,
            bg::GRID => 0x26262a,
            BLACK if text => 0x121214,
            BLACK => 0x222226,
            NAVY => 0x2c2c31,
            DGREY if text => 0x7d7d85,
            DGREY => 0x36363c,
            LGREY if text => 0xb8b8bf,
            LGREY => 0x8a8a92,
            o => o,
        }
}

fn glass_col(c: u32, text: bool) -> u32 {
    if let Some(a) = modern_accent(c) {
        return a | OPAQUE;
    }
    match c {
        bg::WINDOW | bg::STRIPE => argb(0x101014, 0.42),
        bg::PANEL => argb(0xffffff, 0.05),
        bg::ROW => argb(0xffffff, 0.035),
        bg::GRID => argb(0xffffff, 0.08),
        BLACK if text => 0x121214 | OPAQUE,
        BLACK => argb(0x000000, 0.30),
        NAVY => argb(0xffffff, 0.11),
        DGREY if text => 0x9a9aa3 | OPAQUE,
        DGREY => argb(0xffffff, 0.13),
        LGREY if text => 0xd2d2d8 | OPAQUE,
        LGREY => argb(0xffffff, 0.45),
        o => o | OPAQUE,
    }
}

/// MODERN/GLASS show text in sentence case ("ENGINE OFF" -> "Engine off").
/// All-caps words become lowercase except acronyms and names; words with
/// digits or '+' (hotkeys) stay as they are; mixed-case text is untouched.
pub fn display_case(s: &str) -> String {
    const KEEP: &[&str] = &[
        "EQ", "GG", "FPS", "RAM", "MB", "GB", "KB", "NVENC", "QSV", "AMF", "SW", "AAC", "DSP", "VAD", "OK", "PC", "CPU",
        "GPU", "USB", "HDR", "ID", "UI", "REC", "AI", "HDMI", "NVIDIA", "AMD", "LG", "HP", "MSI", "UHD", "HD", "TV",
        "VB", "OS", "EN", "TH", "SHA", "URL", "MP4", "N/A", "LED", "RGB",
    ];
    const NAMES: &[(&str, &str)] = &[
        ("BITGG", "BitGG"),
        ("STEELSERIES", "SteelSeries"),
        ("SONAR", "Sonar"),
        ("WINDOWS", "Windows"),
        ("DISCORD", "Discord"),
        ("INTEL", "Intel"),
        ("ARCTIS", "Arctis"),
        ("NOVA", "Nova"),
        ("GITHUB", "GitHub"),
        ("VADS", "VADs"),
        ("HZ", "Hz"),
        ("DB", "dB"),
        ("KHZ", "kHz"),
        ("KBPS", "kbps"),
        ("MBPS", "Mbps"),
        ("I", "I"),
    ];
    let mut out = String::with_capacity(s.len());
    let mut first_lowered = None;
    for (i, tok) in s.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let letters = tok.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let core: String = tok.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '/').collect();
        let keep = letters < 2
            || tok.chars().any(|c| c.is_lowercase() || c.is_ascii_digit() || c == '+' || c == '_' || c == '\\')
            || KEEP.contains(&core.as_str());
        // units glued to numbers: +6DB -> +6 dB, 1080P -> 1080p, 60S -> 60s
        let unit = ["DB", "P", "S", "MS"].iter().find(|u| {
            core.len() > u.len() && core.ends_with(*u) && core[..core.len() - u.len()].chars().all(|c| c.is_ascii_digit())
        });
        if let Some(u) = unit {
            let cut = tok.len() - u.len();
            out.push_str(&tok[..cut]);
            if *u == "DB" {
                out.push_str(" dB");
            } else {
                out.push_str(&tok[cut..].to_lowercase());
            }
        } else if keep {
            out.push_str(tok);
        } else if let Some((_, n)) = NAMES.iter().find(|(k, _)| *k == core) {
            out.push_str(&tok.replace(&core, n));
        } else {
            if first_lowered.is_none() && out.trim().is_empty() {
                first_lowered = Some(out.len());
            }
            out.push_str(&tok.to_lowercase());
        }
    }
    // capitalise the first word when we lowered it
    if let Some(at) = first_lowered {
        if let Some((j, c)) = out[at..].char_indices().find(|(_, c)| c.is_alphabetic()) {
            let up: String = c.to_uppercase().collect();
            out.replace_range(at + j..at + j + c.len_utf8(), &up);
        }
    }
    out
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            px: vec![0; W * H],
            inp: Input::default(),
            active: 0,
            hot: 0,
            tooltip: None,
            frame: 0,
            theme: Theme::Pixel,
            s: 1,
            bw: W,
            bh: H,
            font: None,
        }
    }

    /// Theme and buffer scale for the next frames (scale only matters for the
    /// smooth themes: the window's integer multiple of 400x250).
    pub fn set_layout(&mut self, theme: Theme, scale: i32) {
        let s = if theme.smooth() { scale.clamp(1, 8) } else { 1 };
        if theme == self.theme && s == self.s {
            return;
        }
        self.theme = theme;
        self.s = s;
        self.bw = W * s as usize;
        self.bh = H * s as usize;
        self.px = vec![0; self.bw * self.bh];
        if !theme.smooth() {
            self.font = None;
        } else if self.font.as_ref().map(|f| f.scale != s).unwrap_or(true) {
            self.font = TextRaster::new(s);
        }
    }

    pub fn smooth(&self) -> bool {
        self.theme.smooth()
    }

    pub fn begin(&mut self) {
        self.hot = 0;
        self.tooltip = None;
        self.frame += 1;
    }

    pub fn end(&mut self) {
        if !self.inp.down {
            self.active = 0;
        }
        self.inp.pressed = false;
        self.inp.released = false;
        self.inp.wheel = 0;
        self.inp.rclick = false;
    }

    /// Fill colour in the active theme.
    pub fn fc(&self, c: u32) -> u32 {
        match self.theme {
            Theme::Pixel => c,
            Theme::Modern => modern_col(c, false),
            Theme::Glass => glass_col(c, false),
        }
    }
    /// Text colour in the active theme.
    fn tc(&self, c: u32) -> u32 {
        match self.theme {
            Theme::Pixel => c,
            Theme::Modern => modern_col(c, true),
            Theme::Glass => glass_col(c, true),
        }
    }

    // ------------------------------------------------------------ raw pixels

    /// Fill a buffer-pixel rectangle with an already-mapped colour.
    fn fill_px(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u32) {
        let x0 = x0.clamp(0, self.bw as i32) as usize;
        let x1 = x1.clamp(0, self.bw as i32) as usize;
        let y0 = y0.clamp(0, self.bh as i32) as usize;
        let y1 = y1.clamp(0, self.bh as i32) as usize;
        if x1 <= x0 {
            return;
        }
        let blend = self.smooth() && (c >> 24) < 255;
        for y in y0..y1 {
            let row = &mut self.px[y * self.bw + x0..y * self.bw + x1];
            if blend {
                for p in row {
                    *p = over(*p, c);
                }
            } else {
                row.fill(c);
            }
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, c: u32, k: u32) {
        if k == 0 || x < 0 || y < 0 || x >= self.bw as i32 || y >= self.bh as i32 {
            return;
        }
        let i = y as usize * self.bw + x as usize;
        self.px[i] = over(self.px[i], mul(c, k));
    }

    /// Anti-aliased rounded rectangle in buffer pixels; `border` 0 = none.
    fn rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rad: f32, fill: u32, border: u32) {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        if hw <= 0.0 || hh <= 0.0 {
            return;
        }
        let rad = rad.min(hw).min(hh).max(0.0);
        let bw = if border != 0 { 1.0 } else { 0.0 };
        let iy0 = (y0.floor() as i32).max(0);
        let iy1 = (y1.ceil() as i32).min(self.bh as i32);
        let ix0 = (x0.floor() as i32).max(0);
        let ix1 = (x1.ceil() as i32).min(self.bw as i32);
        for y in iy0..iy1 {
            let dy = (y as f32 + 0.5 - cy).abs() - (hh - rad);
            for x in ix0..ix1 {
                let dx = (x as f32 + 0.5 - cx).abs() - (hw - rad);
                let d = if dx > 0.0 && dy > 0.0 { dx.hypot(dy) - rad } else { dx.max(dy) - rad };
                let outer = (0.5 - d).clamp(0.0, 1.0);
                if outer <= 0.0 {
                    continue;
                }
                let inner = (0.5 - (d + bw)).clamp(0.0, 1.0);
                let i = y as usize * self.bw + x as usize;
                if inner > 0.0 && fill != 0 {
                    self.px[i] = over(self.px[i], mul(fill, (inner * 255.0) as u32));
                }
                let ring = outer - inner;
                if ring > 0.0 && border != 0 {
                    self.px[i] = over(self.px[i], mul(border, (ring * 255.0) as u32));
                }
            }
        }
    }

    /// Logical rect -> buffer pixels as floats.
    fn pr(&self, q: R) -> (f32, f32, f32, f32) {
        let s = self.s as f32;
        (q.x as f32 * s, q.y as f32 * s, (q.x + q.w) as f32 * s, (q.y + q.h) as f32 * s)
    }

    fn radius(&self) -> f32 {
        1.6 * self.s as f32
    }

    // ------------------------------------------------------------ drawing

    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: u32) {
        if !self.smooth() {
            if x >= 0 && y >= 0 && (x as usize) < W && (y as usize) < H {
                self.px[y as usize * W + x as usize] = c;
            }
        } else {
            self.fill(r(x, y, 1, 1), c);
        }
    }

    pub fn fill(&mut self, q: R, c: u32) {
        let s = self.s;
        let c = self.fc(c);
        self.fill_px(q.x * s, q.y * s, (q.x + q.w) * s, (q.y + q.h) * s, c);
    }

    /// Fill with an exact RGB colour, whatever the theme (theme previews).
    pub fn fill_raw(&mut self, q: R, rgb: u32) {
        let s = self.s;
        let c = if self.smooth() { rgb | OPAQUE } else { rgb };
        self.fill_px(q.x * s, q.y * s, (q.x + q.w) * s, (q.y + q.h) * s, c);
    }

    pub fn clear(&mut self, c: u32) {
        let c = self.fc(c);
        self.px.fill(c);
    }

    /// The window background for the active theme.
    pub fn background(&mut self) {
        self.clear(bg::WINDOW);
        if !self.smooth() {
            // scanline-ish background stripes
            for y in (0..H as i32).step_by(4) {
                self.hline(0, y, W as i32, bg::STRIPE);
            }
        }
    }

    /// Horizontal line; one buffer pixel thick (centred in the logical row)
    /// in the smooth themes.
    pub fn hline(&mut self, x: i32, y: i32, w: i32, c: u32) {
        if !self.smooth() {
            return self.fill(r(x, y, w, 1), c);
        }
        let s = self.s;
        let c = self.fc(c);
        let py = y * s + s / 2;
        self.fill_px(x * s, py, (x + w) * s, py + 1, c);
    }
    pub fn vline(&mut self, x: i32, y: i32, h: i32, c: u32) {
        if !self.smooth() {
            return self.fill(r(x, y, 1, h), c);
        }
        let s = self.s;
        let c = self.fc(c);
        let px = x * s + s / 2;
        self.fill_px(px, y * s, px + 1, (y + h) * s, c);
    }

    /// Chunky 8-bit box: 1px outline with notched corners.
    /// Smooth themes: rounded rectangle with a hairline border.
    pub fn boxed(&mut self, q: R, bg: u32, border: u32) {
        if self.smooth() {
            let (x0, y0, x1, y1) = self.pr(q);
            let (f, b) = (self.fc(bg), self.fc(border));
            let rad = self.radius();
            return self.rrect(x0, y0, x1, y1, rad, f, b);
        }
        self.fill(r(q.x + 1, q.y + 1, q.w - 2, q.h - 2), bg);
        self.hline(q.x + 1, q.y, q.w - 2, border);
        self.hline(q.x + 1, q.y + q.h - 1, q.w - 2, border);
        self.vline(q.x, q.y + 1, q.h - 2, border);
        self.vline(q.x + q.w - 1, q.y + 1, q.h - 2, border);
    }

    /// Just the outline of `boxed` (hover rings).
    pub fn outline(&mut self, q: R, c: u32) {
        if self.smooth() {
            let (x0, y0, x1, y1) = self.pr(q);
            let b = self.fc(c);
            let rad = self.radius();
            return self.rrect(x0, y0, x1, y1, rad, 0, b);
        }
        self.hline(q.x + 1, q.y, q.w - 2, c);
        self.hline(q.x + 1, q.y + q.h - 1, q.w - 2, c);
        self.vline(q.x, q.y + 1, q.h - 2, c);
        self.vline(q.x + q.w - 1, q.y + 1, q.h - 2, c);
    }

    /// Bevelled raised panel (light top-left, dark bottom-right); flat in the
    /// smooth themes.
    pub fn bevel(&mut self, q: R, bg: u32, hi: u32, lo: u32) {
        if self.smooth() {
            return self.boxed(q, bg, 0);
        }
        self.fill(q, bg);
        self.hline(q.x, q.y, q.w, hi);
        self.vline(q.x, q.y, q.h, hi);
        self.hline(q.x, q.y + q.h - 1, q.w, lo);
        self.vline(q.x + q.w - 1, q.y, q.h, lo);
    }

    /// A filled dot (LEDs, handles): square in 8-BIT, round otherwise.
    pub fn dot(&mut self, q: R, c: u32) {
        if self.smooth() {
            let (x0, y0, x1, y1) = self.pr(q);
            let f = self.fc(c);
            return self.rrect(x0, y0, x1, y1, (x1 - x0).max(y1 - y0), f, 0);
        }
        self.fill(q, c);
    }

    /// EQ handle centred on (x, y).
    pub fn handle(&mut self, x: i32, y: i32, c: u32) {
        if self.smooth() {
            let s = self.s as f32;
            let (cx, cy) = (x as f32 * s + s / 2.0, y as f32 * s + s / 2.0);
            let rr = 3.2 * s;
            let (f, b) = (self.fc(bg::PANEL), self.fc(c));
            self.rrect(cx - rr, cy - rr, cx + rr, cy + rr, rr, f, b);
            let rr = 1.3 * s;
            return self.rrect(cx - rr, cy - rr, cx + rr, cy + rr, rr, b, 0);
        }
        self.boxed(r(x - 3, y - 3, 7, 7), BLACK, c);
        self.put(x, y, c);
    }

    /// A curve through one point per logical column (EQ response).
    pub fn curve(&mut self, pts: &[(i32, f32)], c: u32) {
        if !self.smooth() {
            let mut prev: Option<i32> = None;
            for &(x, y) in pts {
                let y = y.round() as i32;
                let y0 = prev.unwrap_or(y);
                let (a, b) = if y0 < y { (y0, y) } else { (y, y0) };
                self.vline(x, a, b - a + 1, c);
                prev = Some(y);
            }
            return;
        }
        if pts.len() < 2 {
            return;
        }
        let s = self.s as f32;
        let p: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x as f32 * s + s / 2.0, y * s + s / 2.0)).collect();
        let half = (0.55 * s).max(0.9);
        // coverage buffer over the curve's bounding box, so overlapping
        // segment ends don't blend twice
        let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in &p {
            minx = minx.min(x);
            maxx = maxx.max(x);
            miny = miny.min(y);
            maxy = maxy.max(y);
        }
        let bx0 = ((minx - half - 1.0).floor() as i32).max(0);
        let by0 = ((miny - half - 1.0).floor() as i32).max(0);
        let bx1 = ((maxx + half + 1.0).ceil() as i32).min(self.bw as i32);
        let by1 = ((maxy + half + 1.0).ceil() as i32).min(self.bh as i32);
        if bx1 <= bx0 || by1 <= by0 {
            return;
        }
        let cw = (bx1 - bx0) as usize;
        let mut cov = vec![0u8; cw * (by1 - by0) as usize];
        for seg in p.windows(2) {
            let ((ax, ay), (bx, by)) = (seg[0], seg[1]);
            let x0 = ((ax.min(bx) - half - 1.0).floor() as i32).max(bx0);
            let x1 = ((ax.max(bx) + half + 1.0).ceil() as i32).min(bx1);
            let y0 = ((ay.min(by) - half - 1.0).floor() as i32).max(by0);
            let y1 = ((ay.max(by) + half + 1.0).ceil() as i32).min(by1);
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = (dx * dx + dy * dy).max(1e-6);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (qx, qy) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                    let t = ((qx * dx + qy * dy) / len2).clamp(0.0, 1.0);
                    let d = (qx - t * dx).hypot(qy - t * dy);
                    let k = ((half + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                    let i = (y - by0) as usize * cw + (x - bx0) as usize;
                    if k > cov[i] {
                        cov[i] = k;
                    }
                }
            }
        }
        let c = self.fc(c);
        for y in by0..by1 {
            for x in bx0..bx1 {
                let k = cov[(y - by0) as usize * cw + (x - bx0) as usize];
                self.blend_px(x, y, c, k as u32);
            }
        }
    }

    // ------------------------------------------------------------ text

    fn style_for(&self, bold: bool) -> Style {
        if bold {
            Style::Bold
        } else {
            Style::Regular
        }
    }

    /// Smooth-theme text with its baseline where the 8x8 font has it (row 7).
    /// Returns the advance in logical pixels.
    fn stext(&mut self, x: i32, y: i32, s: &str, c: u32, st: Style, base_row: i32) -> i32 {
        let text = display_case(s);
        let Some(font) = self.font.as_mut() else {
            return self.ptext(x, y, s, c);
        };
        let m = font.mask(st, &text);
        let sc = self.s;
        let top = (y + base_row) * sc - m.base;
        let x0 = x * sc;
        let col = self.tc(c);
        for yy in 0..m.h {
            for xx in 0..m.w {
                let k = m.a[(yy * m.w + xx) as usize];
                if k != 0 {
                    self.blend_px(x0 + xx, top + yy, col, k as u32);
                }
            }
        }
        (m.adv + sc - 1) / sc
    }

    /// Width of `s` in logical pixels as `text` would draw it.
    pub fn text_w(&mut self, s: &str) -> i32 {
        if !self.smooth() {
            return s.chars().count() as i32 * 8;
        }
        let text = display_case(s);
        let sc = self.s;
        match self.font.as_mut() {
            Some(f) => (f.mask(Style::Regular, &text).adv + sc - 1) / sc,
            None => s.chars().count() as i32 * 8,
        }
    }

    pub fn glyph(&mut self, x: i32, y: i32, ch: char, c: u32) {
        let i = ch as usize;
        let g = if i < 128 { BASIC_LEGACY[i] } else { BASIC_LEGACY[b'?' as usize] };
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits & (1 << col) != 0 {
                    self.put(x + col, y + row as i32, c);
                }
            }
        }
    }

    /// The 8x8 pixel font.
    fn ptext(&mut self, x: i32, y: i32, s: &str, c: u32) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            self.glyph(cx, y, ch.to_ascii_uppercase(), c);
            cx += 8;
        }
        cx - x
    }

    /// Text in the theme's font. Returns width in logical pixels.
    pub fn text(&mut self, x: i32, y: i32, s: &str, c: u32) -> i32 {
        if self.smooth() {
            return self.stext(x, y, s, c, Style::Regular, 7);
        }
        self.ptext(x, y, s, c)
    }

    /// Tiny text for version numbers (3x5 pixel digits in 8-BIT).
    /// Returns width in pixels.
    pub fn text_tiny(&mut self, x: i32, y: i32, s: &str, c: u32) -> i32 {
        if self.smooth() {
            if c == BLACK {
                return 0; // the 8-bit drop shadow
            }
            return self.stext(x, y, s, c, Style::Small, 5);
        }
        let mut cx = x;
        for ch in s.chars() {
            let Some((w, rows)) = tiny_glyph(ch) else { continue };
            for (ry, bits) in rows.iter().enumerate() {
                for col in 0..w {
                    if bits & (0b100 >> col) != 0 {
                        self.put(cx + col, y + ry as i32, c);
                    }
                }
            }
            cx += w + 1;
        }
        cx - x
    }

    /// Text with a 1px drop shadow (the classic arcade look); semibold in the
    /// smooth themes.
    pub fn text_s(&mut self, x: i32, y: i32, s: &str, c: u32) -> i32 {
        if self.smooth() {
            let st = self.style_for(true);
            return self.stext(x, y, s, c, st, 7);
        }
        self.text(x + 1, y + 1, s, BLACK);
        self.text(x, y, s, c)
    }

    pub fn text_c(&mut self, q: R, s: &str, c: u32) {
        let w = self.text_w(s);
        self.text(q.x + (q.w - w) / 2, q.y + (q.h - 8) / 2, s, c);
    }

    /// Centred text, cut to fit the box.
    pub fn text_c_fit(&mut self, q: R, s: &str, c: u32) {
        let max = ((q.w - 4) / 8).max(1) as usize;
        if !self.smooth() {
            let t: String = s.chars().take(max).collect();
            return self.text_c(q, &t, c);
        }
        let t = self.cut(s, q.w - 4);
        self.text_c(q, &t, c);
    }

    /// `s` cut with an ellipsis to fit `max_w` logical pixels (smooth themes).
    fn cut(&mut self, s: &str, max_w: i32) -> String {
        let text = display_case(s);
        let sc = self.s;
        let Some(f) = self.font.as_mut() else { return text };
        if f.mask(Style::Regular, &text).adv <= max_w * sc {
            return text;
        }
        let ell = f.mask(Style::Regular, "\u{2026}").adv;
        let n = f.fit(Style::Regular, &text, (max_w * sc - ell).max(0));
        let mut t: String = text.chars().take(n).collect();
        t.truncate(t.trim_end().len());
        t.push('\u{2026}');
        t
    }

    /// Text clipped to `max` characters (adds '~'); in the smooth themes, to the
    /// width those characters take in 8-BIT (adds an ellipsis).
    pub fn text_fit(&mut self, x: i32, y: i32, s: &str, max: usize, c: u32) {
        if self.smooth() {
            let t = self.cut(s, max as i32 * 8);
            self.text(x, y, &t, c);
            return;
        }
        if s.chars().count() <= max {
            self.text(x, y, s, c);
        } else {
            let t: String = s.chars().take(max.saturating_sub(1)).collect();
            let w = self.text(x, y, &t, c);
            self.glyph(x + w, y, '~', c);
        }
    }

    // ------------------------------------------------------------ widgets

    fn hover(&self, q: R) -> bool {
        q.has(self.inp.mx, self.inp.my)
    }

    pub fn button(&mut self, q: R, label: &str, accent: u32) -> bool {
        let hov = self.hover(q);
        let pressed = hov && self.inp.down;
        if self.smooth() {
            let (bg, fg) = if pressed { (accent, BLACK) } else if hov { (NAVY, WHITE) } else { (BLACK, LGREY) };
            self.boxed(q, bg, if pressed { accent } else { DGREY });
            let label = match label {
                "<" => "\u{2039}",
                ">" => "\u{203A}",
                l => l,
            };
            self.text_c_fit(q, label, fg);
            return hov && self.inp.released;
        }
        let (bg, fg) = if pressed { (accent, BLACK) } else if hov { (NAVY, accent) } else { (BLACK, LGREY) };
        let off = if pressed { 1 } else { 0 };
        if !pressed {
            self.fill(r(q.x + 1, q.y + q.h, q.w - 1, 1), DGREY); // drop shadow
            self.fill(r(q.x + q.w, q.y + 1, 1, q.h - 1), DGREY);
        }
        self.boxed(r(q.x + off, q.y + off, q.w, q.h), bg, if hov { accent } else { DGREY });
        self.text_c(r(q.x + off, q.y + off, q.w, q.h), label, fg);
        hov && self.inp.released
    }

    /// Toggle: lit LED style.
    pub fn toggle(&mut self, q: R, label: &str, on: &mut bool, accent: u32) -> bool {
        let hov = self.hover(q);
        if self.smooth() {
            let (bg, fg) = if *on { (accent, BLACK) } else if hov { (NAVY, WHITE) } else { (BLACK, LGREY) };
            self.boxed(q, bg, if *on { accent } else { DGREY });
            self.text_c_fit(q, label, fg);
        } else {
            let bg = if *on { accent } else { BLACK };
            let fg = if *on { BLACK } else if hov { accent } else { LGREY };
            self.boxed(q, bg, if hov || *on { accent } else { DGREY });
            self.text_c(q, label, fg);
        }
        if hov && self.inp.released {
            *on = !*on;
            return true;
        }
        false
    }

    /// Small "< value >" spinner. Returns -1 / +1 when an arrow is clicked.
    pub fn spinner(&mut self, q: R, label: &str, accent: u32) -> i32 {
        let mut d = 0;
        if self.button(r(q.x, q.y, 12, q.h), "<", accent) {
            d = -1;
        }
        if self.button(r(q.x + q.w - 12, q.y, 12, q.h), ">", accent) {
            d = 1;
        }
        let inner = r(q.x + 14, q.y, q.w - 28, q.h);
        self.boxed(inner, BLACK, DGREY);
        self.text_c_fit(inner, label, WHITE);
        if self.hover(inner) && self.inp.wheel != 0 {
            d = -self.inp.wheel.signum();
        }
        d
    }

    /// Spinner whose value box also opens a list: (arrow step, box clicked).
    pub fn spinner_list(&mut self, q: R, label: &str, accent: u32) -> (i32, bool) {
        let d = self.spinner(q, label, accent);
        let inner = r(q.x + 14, q.y, q.w - 28, q.h);
        let hov = self.hover(inner);
        if hov {
            self.outline(inner, accent);
        }
        (d, hov && self.inp.released)
    }

    fn drag_value(&mut self, wid: u64, q: R, v: &mut f32, vertical: bool, step: f32) -> bool {
        let hov = self.hover(q);
        if hov && self.inp.pressed {
            self.active = wid;
        }
        let mut changed = false;
        if self.active == wid && self.inp.down {
            let t = if vertical {
                1.0 - (self.inp.my - q.y - 2) as f32 / (q.h - 4) as f32
            } else {
                (self.inp.mx - q.x - 2) as f32 / (q.w - 4) as f32
            };
            let nv = t.clamp(0.0, 1.0);
            changed = nv != *v;
            *v = nv;
        }
        if hov && self.inp.wheel != 0 {
            *v = (*v + self.inp.wheel as f32 * step).clamp(0.0, 1.0);
            changed = true;
        }
        changed
    }

    /// Smooth slider: thin track, accent fill, round knob.
    fn smooth_slider(&mut self, wid: u64, q: R, v: f32, accent: u32, vertical: bool) {
        let hot = self.hover(q) || self.active == wid;
        let (x0, y0, x1, y1) = self.pr(q);
        let s = self.s as f32;
        let tw = (1.4 * s).max(3.0);
        let kr = if vertical { (x1 - x0) * 0.3 } else { (y1 - y0) * 0.38 }.min(4.5 * s) * if hot { 1.12 } else { 1.0 };
        let (track, acc, knob) = (self.fc(NAVY), self.fc(accent), self.fc(WHITE));
        if vertical {
            let cx = (x0 + x1) / 2.0;
            let (a, b) = (y0 + kr, y1 - kr);
            let ky = b - v * (b - a);
            self.rrect(cx - tw / 2.0, a, cx + tw / 2.0, b, tw, track, 0);
            self.rrect(cx - tw / 2.0, ky, cx + tw / 2.0, b, tw, acc, 0);
            self.rrect(cx - kr, ky - kr, cx + kr, ky + kr, kr, knob, 0);
        } else {
            let cy = (y0 + y1) / 2.0;
            let (a, b) = (x0 + kr, x1 - kr);
            let kx = a + v * (b - a);
            self.rrect(a, cy - tw / 2.0, b, cy + tw / 2.0, tw, track, 0);
            self.rrect(a, cy - tw / 2.0, kx, cy + tw / 2.0, tw, acc, 0);
            self.rrect(kx - kr, cy - kr, kx + kr, cy + kr, kr, knob, 0);
        }
    }

    /// Vertical fader with block-segment fill. Value 0..1.
    pub fn vslider(&mut self, wid: u64, q: R, v: &mut f32, accent: u32) -> bool {
        let changed = self.drag_value(wid, q, v, true, 0.03);
        if self.smooth() {
            self.smooth_slider(wid, q, *v, accent, true);
            return changed;
        }
        let hov = self.hover(q);
        self.boxed(q, BLACK, if hov || self.active == wid { accent } else { DGREY });
        let inner_h = q.h - 4;
        let segs = inner_h / 3;
        let lit = (*v * segs as f32).round() as i32;
        for s in 0..segs {
            let y = q.y + q.h - 3 - (s + 1) * 3 + 1;
            let c = if s < lit { accent } else { NAVY };
            self.fill(r(q.x + 2, y, q.w - 4, 2), c);
        }
        changed
    }

    /// Horizontal slider, value 0..1.
    pub fn hslider(&mut self, wid: u64, q: R, v: &mut f32, accent: u32) -> bool {
        let changed = self.drag_value(wid, q, v, false, 0.02);
        if self.smooth() {
            self.smooth_slider(wid, q, *v, accent, false);
            return changed;
        }
        let hov = self.hover(q);
        self.boxed(q, BLACK, if hov || self.active == wid { accent } else { DGREY });
        let segs = (q.w - 4) / 3;
        let lit = (*v * segs as f32).round() as i32;
        for s in 0..segs {
            let c = if s < lit { accent } else { NAVY };
            self.fill(r(q.x + 2 + s * 3, q.y + 2, 2, q.h - 4), c);
        }
        changed
    }

    /// Vertical LED meter (0..1 linear amplitude, drawn in dB-ish scale).
    pub fn meter(&mut self, q: R, amp: f32) {
        let db = 20.0 * amp.max(1e-5).log10();
        let t = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        if self.smooth() {
            let (x0, y0, x1, y1) = self.pr(q);
            let well = self.fc(BLACK);
            self.rrect(x0, y0, x1, y1, 0.8 * self.s as f32, well, 0);
            let (g, yl, rd) = (modern_col(GREEN, false), modern_col(YELLOW, false), modern_col(RED, false));
            let top = y1 - t * (y1 - y0);
            for y in (top.floor() as i32).max(y0 as i32)..(y1 as i32) {
                let f = (y1 - y as f32) / (y1 - y0);
                let c = if f < 0.65 {
                    g
                } else if f < 0.85 {
                    lerp_rgb(g, yl, (f - 0.65) / 0.2) | OPAQUE
                } else {
                    lerp_rgb(yl, rd, ((f - 0.85) / 0.15).min(1.0)) | OPAQUE
                };
                let k = if (y as f32) < top { ((y as f32 + 1.0 - top) * 255.0) as u32 } else { 255 };
                for x in (x0 as i32)..(x1 as i32) {
                    self.blend_px(x, y, c, k);
                }
            }
            return;
        }
        self.fill(q, BLACK);
        let segs = q.h / 2;
        let lit = (t * segs as f32) as i32;
        for s in 0..segs {
            let y = q.y + q.h - (s + 1) * 2;
            let frac = s as f32 / segs as f32;
            let on = if frac > 0.9 { RED } else if frac > 0.7 { YELLOW } else { GREEN };
            let off = if frac > 0.9 { 0x3a0011 } else if frac > 0.7 { 0x3a3500 } else { 0x00351a };
            self.fill(r(q.x, y, q.w, 1), if s < lit { on } else { off });
        }
    }

    pub fn tip(&mut self, q: R, s: &str) {
        if self.hover(q) {
            self.tooltip = Some(s.to_string());
        }
    }

    /// A floating panel (lists, dialogs, tooltips): opaque in every theme.
    pub fn popup(&mut self, q: R, border: u32) {
        if self.smooth() {
            let (x0, y0, x1, y1) = self.pr(q);
            let s = self.s as f32;
            let rad = self.radius();
            let shadow = argb(0x000000, 0.35);
            self.rrect(x0 - s, y0, x1 + s, y1 + 2.0 * s, rad + s, shadow, 0);
            let solid = (if self.theme == Theme::Glass { 0x1e1e22 } else { 0x1b1b1e }) | OPAQUE;
            let b = self.fc(DGREY);
            return self.rrect(x0, y0, x1, y1, rad, solid, b);
        }
        self.fill(r(q.x + 2, q.y + 2, q.w, q.h), DGREY); // drop shadow
        self.boxed(q, BLACK, border);
    }

    /// Draw the pending tooltip next to the mouse.
    pub fn draw_tooltip(&mut self) {
        let Some(t) = self.tooltip.clone() else { return };
        let w = self.text_w(&t) + 6;
        let x = (self.inp.mx + 8).min(W as i32 - w - 1);
        let y = (self.inp.my + 10).min(H as i32 - 13);
        if self.smooth() {
            self.popup(r(x, y, w, 12), DGREY);
            self.text(x + 3, y + 2, &t, WHITE);
        } else {
            self.boxed(r(x, y, w, 12), BLACK, YELLOW);
            self.text(x + 3, y + 2, &t, YELLOW);
        }
    }

    pub fn clicked_in(&self, q: R) -> bool {
        self.hover(q) && self.inp.released
    }

    pub fn wheel_in(&self, q: R) -> i32 {
        if self.hover(q) {
            self.inp.wheel
        } else {
            0
        }
    }

    /// Copy the frame into a window-sized buffer, centred. 8-BIT is scaled by
    /// an integer factor (nearest neighbour); the smooth themes already match
    /// the window. Pixels go out as premultiplied ARGB (8-BIT and MODERN fully
    /// opaque). Returns (scale, off_x, off_y) for mouse mapping.
    pub fn blit(&self, dst: &mut [u32], dw: usize, dh: usize) -> (usize, usize, usize) {
        if self.smooth() {
            let ox = dw.saturating_sub(self.bw) / 2;
            let oy = dh.saturating_sub(self.bh) / 2;
            dst.fill(self.fc(bg::WINDOW));
            let cw = self.bw.min(dw - ox);
            for y in 0..self.bh.min(dh - oy) {
                let d0 = (oy + y) * dw + ox;
                dst[d0..d0 + cw].copy_from_slice(&self.px[y * self.bw..y * self.bw + cw]);
            }
            return (self.s as usize, ox, oy);
        }
        let s = (dw / W).min(dh / H).max(1);
        let ox = dw.saturating_sub(W * s) / 2;
        let oy = dh.saturating_sub(H * s) / 2;
        dst.fill(0x0b0f1f | OPAQUE);
        for y in 0..H {
            let src = &self.px[y * W..y * W + W];
            let ty0 = oy + y * s;
            if ty0 >= dh {
                break;
            }
            // build first scaled row, then copy it s-1 times
            let row_start = ty0 * dw + ox;
            {
                let row = &mut dst[row_start..(row_start + (W * s).min(dw - ox))];
                for (x, &c) in src.iter().enumerate() {
                    let a = x * s;
                    if a >= row.len() {
                        break;
                    }
                    let b = (a + s).min(row.len());
                    row[a..b].fill(c | OPAQUE);
                }
            }
            for k in 1..s {
                let ty = ty0 + k;
                if ty >= dh {
                    break;
                }
                let len = (W * s).min(dw - ox);
                dst.copy_within(row_start..row_start + len, ty * dw + ox);
            }
        }
        (s, ox, oy)
    }

    /// The frame as opaque 0RGB pixels (screenshots), `bw` x `bh`.
    pub fn snapshot(&self) -> Vec<u32> {
        let back = 0x202024; // what GLASS sits on, for a file without transparency
        self.px
            .iter()
            .map(|&p| {
                if !self.smooth() {
                    return p;
                }
                let a = p >> 24;
                let o = over(back | OPAQUE, p);
                if a == 255 {
                    p & 0xffffff
                } else {
                    o & 0xffffff
                }
            })
            .collect()
    }
}

/// 3x5 pixel glyph as (width, rows): digits, '.', 'v', '-'. Each row is 3 bits,
/// bit 2 = leftmost pixel. Shared by `Ui::text_tiny` and the tray battery icon.
pub fn tiny_glyph(ch: char) -> Option<(i32, [u8; 5])> {
    Some(match ch {
        '0' => (3, [0b111, 0b101, 0b101, 0b101, 0b111]),
        '1' => (3, [0b010, 0b110, 0b010, 0b010, 0b111]),
        '2' => (3, [0b111, 0b001, 0b111, 0b100, 0b111]),
        '3' => (3, [0b111, 0b001, 0b111, 0b001, 0b111]),
        '4' => (3, [0b101, 0b101, 0b111, 0b001, 0b001]),
        '5' => (3, [0b111, 0b100, 0b111, 0b001, 0b111]),
        '6' => (3, [0b111, 0b100, 0b111, 0b101, 0b111]),
        '7' => (3, [0b111, 0b001, 0b001, 0b010, 0b010]),
        '8' => (3, [0b111, 0b101, 0b111, 0b101, 0b111]),
        '9' => (3, [0b111, 0b101, 0b111, 0b001, 0b111]),
        'v' | 'V' => (3, [0b000, 0b000, 0b101, 0b101, 0b010]),
        '-' => (3, [0b000, 0b000, 0b111, 0b000, 0b000]),
        '.' => (1, [0b000, 0b000, 0b000, 0b000, 0b100]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_case_for_labels() {
        assert_eq!(display_case("ENGINE OFF"), "Engine off");
        assert_eq!(display_case("EQ ON"), "EQ on");
        assert_eq!(display_case("SONAR VADS: ON"), "Sonar VADs: on");
        assert_eq!(display_case("SAVE KEY CTRL+ALT+S"), "Save key CTRL+ALT+S");
        assert_eq!(display_case("1K"), "1K");
        assert_eq!(display_case("Speakers (Realtek(R) Audio)"), "Speakers (Realtek(R) Audio)");
        assert_eq!(display_case("OUTPUT -> Speakers"), "Output -> Speakers");
        assert_eq!(display_case("BUFFER 30S"), "Buffer 30s");
        assert_eq!(display_case("+6DB"), "+6 dB");
        assert_eq!(display_case("1080P"), "1080p");
        assert_eq!(display_case(""), "");
    }

    #[test]
    fn premultiplied_blend() {
        assert_eq!(over(0xFF00_0000, 0xFFFF_FFFF), 0xFFFF_FFFF);
        assert_eq!(over(0xFF00_0000, argb(0xffffff, 0.5)) & 0xff, 128);
        assert_eq!(mul(0xFFFF_FFFF, 0), 0);
    }
}
