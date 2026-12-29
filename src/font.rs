//! Anti-aliased UI text for the MODERN and GLASS themes. GDI renders Segoe UI
//! (ships with every Windows 10/11, with font linking for other scripts) into
//! an offscreen bitmap, and we keep the result as an 8-bit coverage mask that
//! tgui blends in any colour. Masks are cached per string, so a frame that
//! shows the same text as the last one does no GDI work at all.

use std::collections::HashMap;
use std::rc::Rc;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Regular,
    Bold,
    Small,
}

pub struct Mask {
    pub w: i32,
    pub h: i32,
    /// Distance from the mask's top row to the baseline.
    pub base: i32,
    /// Advance width (where the next text would start).
    pub adv: i32,
    pub a: Vec<u8>,
}

struct Face {
    font: HFONT,
    ascent: i32,
    height: i32,
}

pub struct TextRaster {
    pub scale: i32,
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u32,
    cw: i32,
    ch: i32,
    faces: [Face; 3],
    cache: HashMap<(Style, String), Rc<Mask>>,
    gamma: [u8; 256],
}

const CACHE_MAX: usize = 3000;

impl TextRaster {
    /// Fonts sized for `scale` physical pixels per layout pixel.
    pub fn new(scale: i32) -> Option<TextRaster> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let mk = |em: f32, weight: i32| {
                CreateFontW(
                    -((em * scale as f32).round() as i32),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.0 as u32,
                    OUT_TT_PRECIS.0 as u32,
                    CLIP_DEFAULT_PRECIS.0 as u32,
                    ANTIALIASED_QUALITY.0 as u32,
                    (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                    w!("Segoe UI"),
                )
            };
            let fonts = [mk(9.5, 400), mk(9.5, 600), mk(7.5, 400)];
            let mut faces = Vec::new();
            for f in fonts {
                if f.is_invalid() {
                    let _ = DeleteDC(dc);
                    return None;
                }
                SelectObject(dc, f);
                let mut tm = TEXTMETRICW::default();
                let _ = GetTextMetricsW(dc, &mut tm);
                faces.push(Face { font: f, ascent: tm.tmAscent, height: tm.tmHeight });
            }
            let cw = 2048;
            let ch = faces.iter().map(|f| f.height).max().unwrap_or(32) + 2;
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: cw,
                    biHeight: -ch,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => b,
                _ => {
                    let _ = DeleteDC(dc);
                    return None;
                }
            };
            SelectObject(dc, bmp);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            SetBkMode(dc, TRANSPARENT);
            // a touch heavier than GDI's linear coverage, so light text on a dark
            // background does not look thin
            let mut gamma = [0u8; 256];
            for (i, g) in gamma.iter_mut().enumerate() {
                *g = ((i as f32 / 255.0).powf(0.8) * 255.0).round() as u8;
            }
            let faces: [Face; 3] = faces.try_into().ok()?;
            Some(TextRaster { scale, dc, bmp, bits: bits as *mut u32, cw, ch, faces, cache: HashMap::new(), gamma })
        }
    }

    fn face(&self, st: Style) -> &Face {
        &self.faces[match st {
            Style::Regular => 0,
            Style::Bold => 1,
            Style::Small => 2,
        }]
    }

    pub fn mask(&mut self, st: Style, s: &str) -> Rc<Mask> {
        if let Some(m) = self.cache.get(&(st, s.to_string())) {
            return m.clone();
        }
        if self.cache.len() > CACHE_MAX {
            self.cache.clear();
        }
        let m = Rc::new(self.render(st, s));
        self.cache.insert((st, s.to_string()), m.clone());
        m
    }

    /// How many chars of `s` fit in `max_w` physical pixels.
    pub fn fit(&mut self, st: Style, s: &str, max_w: i32) -> usize {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut n = 0i32;
        let mut sz = SIZE::default();
        unsafe {
            SelectObject(self.dc, self.face(st).font);
            let _ = GetTextExtentExPointW(self.dc, windows::core::PCWSTR(wide.as_ptr()), wide.len() as i32, max_w, Some(&mut n), None, &mut sz);
        }
        // n counts UTF-16 units; map back to chars
        let mut units = 0;
        let mut chars = 0;
        for c in s.chars() {
            units += c.len_utf16() as i32;
            if units > n {
                break;
            }
            chars += 1;
        }
        chars
    }

    fn render(&mut self, st: Style, s: &str) -> Mask {
        let (font, ascent, height) = {
            let f = self.face(st);
            (f.font, f.ascent, f.height)
        };
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut sz = SIZE::default();
        unsafe {
            SelectObject(self.dc, font);
            let _ = GetTextExtentPoint32W(self.dc, &wide, &mut sz);
        }
        // +2: anti-aliased edges and overhangs can spill past the advance width
        let w = (sz.cx + 2).clamp(1, self.cw);
        let h = height.min(self.ch);
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.cw * self.ch) as usize) };
        for y in 0..h {
            px[(y * self.cw) as usize..(y * self.cw + w) as usize].fill(0);
        }
        unsafe {
            let _ = TextOutW(self.dc, 0, 0, &wide);
            let _ = GdiFlush();
        }
        let mut a = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                a[(y * w + x) as usize] = self.gamma[((px[(y * self.cw + x) as usize] >> 8) & 0xff) as usize];
            }
        }
        Mask { w, h, base: ascent, adv: sz.cx, a }
    }
}

impl Drop for TextRaster {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp);
            for f in &self.faces {
                let _ = DeleteObject(f.font);
            }
        }
    }
}
