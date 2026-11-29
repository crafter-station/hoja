use crate::theme::{Rgb, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InkMode {
    Theme,
    Paper,
}

impl InkMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Theme => Self::Paper,
            Self::Paper => Self::Theme,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Paper => "paper",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTone {
    LightPaper,
    Dark,
    Chromatic,
    MidGray,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageAnalysis {
    pub tone: PageTone,
    pub bg: Rgb,
    pub coverage: f32,
}

pub fn analyze_page(rgba: &[u8], width: u32, height: u32) -> PageAnalysis {
    if width < 8 || height < 8 || rgba.len() < (width as usize * height as usize * 4) {
        return PageAnalysis {
            tone: PageTone::LightPaper,
            bg: Rgb::new(255, 255, 255),
            coverage: 1.0,
        };
    }

    let pixels = (width as u64) * (height as u64);
    let stride = (pixels / 16384).isqrt().max(1) as u32;
    let ring = (width.min(height) / 32).max(2);

    let mut counts = vec![0u32; 4096];
    let mut sums = vec![[0u64; 3]; 4096];

    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            if x < ring || x >= width - ring || y < ring || y >= height - ring {
                let idx = ((y as usize) * width as usize + x as usize) * 4;
                let bucket = (((rgba[idx] >> 4) as usize) << 8)
                    | (((rgba[idx + 1] >> 4) as usize) << 4)
                    | ((rgba[idx + 2] >> 4) as usize);
                counts[bucket] += 1;
                sums[bucket][0] += rgba[idx] as u64;
                sums[bucket][1] += rgba[idx + 1] as u64;
                sums[bucket][2] += rgba[idx + 2] as u64;
            }
            x += stride;
        }
        y += stride;
    }

    let mut mode_bucket = 0usize;
    for (bucket, &count) in counts.iter().enumerate() {
        if count > counts[mode_bucket] {
            mode_bucket = bucket;
        }
    }
    if counts[mode_bucket] == 0 {
        return PageAnalysis {
            tone: PageTone::LightPaper,
            bg: Rgb::new(255, 255, 255),
            coverage: 1.0,
        };
    }

    let count = counts[mode_bucket] as u64;
    let bg = Rgb::new(
        (sums[mode_bucket][0] / count) as u8,
        (sums[mode_bucket][1] / count) as u8,
        (sums[mode_bucket][2] / count) as u8,
    );

    let mut sampled = 0u64;
    let mut close = 0u64;
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let idx = ((y as usize) * width as usize + x as usize) * 4;
            let dr = (rgba[idx] as i32 - bg.r as i32).abs();
            let dg = (rgba[idx + 1] as i32 - bg.g as i32).abs();
            let db = (rgba[idx + 2] as i32 - bg.b as i32).abs();
            if dr + dg + db <= 24 {
                close += 1;
            }
            sampled += 1;
            x += stride;
        }
        y += stride;
    }
    let coverage = close as f32 / sampled.max(1) as f32;

    let lab = rgb_to_oklab(bg);
    let chroma = lab.a.hypot(lab.b);
    let tone = if coverage < 0.30 {
        PageTone::Busy
    } else if lab.l < 0.45 {
        PageTone::Dark
    } else if chroma > 0.06 {
        PageTone::Chromatic
    } else if lab.l < 0.70 {
        PageTone::MidGray
    } else {
        PageTone::LightPaper
    };

    PageAnalysis { tone, bg, coverage }
}

#[derive(Debug, Clone, Copy)]
struct Oklab {
    l: f32,
    a: f32,
    b: f32,
}

fn srgb_to_linear(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(x: f32) -> u8 {
    let clamped = x.clamp(0.0, 1.0);
    let s = if clamped <= 0.0031308 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

fn rgb_to_oklab(rgb: Rgb) -> Oklab {
    let r = srgb_to_linear(rgb.r);
    let g = srgb_to_linear(rgb.g);
    let b = srgb_to_linear(rgb.b);

    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    Oklab {
        l: 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        a: 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        b: 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    }
}

fn oklab_to_linear_rgb(c: Oklab) -> (f32, f32, f32) {
    let l_ = c.l + 0.3963377774 * c.a + 0.2158037573 * c.b;
    let m_ = c.l - 0.1055613458 * c.a - 0.0638541728 * c.b;
    let s_ = c.l - 0.0894841775 * c.a - 1.2914855480 * c.b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (r, g, b)
}

fn in_gamut(r: f32, g: f32, b: f32) -> bool {
    (-0.001..=1.001).contains(&r) && (-0.001..=1.001).contains(&g) && (-0.001..=1.001).contains(&b)
}

fn oklab_to_rgb_clamped(c: Oklab) -> Rgb {
    let (r, g, b) = oklab_to_linear_rgb(c);
    if in_gamut(r, g, b) {
        return Rgb::new(linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b));
    }

    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..8 {
        let mid = 0.5 * (lo + hi);
        let probe = Oklab {
            l: c.l,
            a: c.a * mid,
            b: c.b * mid,
        };
        let (pr, pg, pb) = oklab_to_linear_rgb(probe);
        if in_gamut(pr, pg, pb) {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let final_lab = Oklab {
        l: c.l,
        a: c.a * lo,
        b: c.b * lo,
    };
    let (fr, fg, fb) = oklab_to_linear_rgb(final_lab);
    Rgb::new(linear_to_srgb(fr), linear_to_srgb(fg), linear_to_srgb(fb))
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub struct RecolorLut {
    gray: [Rgb; 256],
    cube: Vec<Rgb>,
}

impl RecolorLut {
    pub fn build(theme: Theme, paper_l: f32, ink_l: f32) -> Self {
        let bg = rgb_to_oklab(theme.bg);
        let fg = rgb_to_oklab(theme.fg);
        let denom = (paper_l - ink_l).max(0.05);

        let transfer = |rgb: Rgb| -> Rgb {
            let lab = rgb_to_oklab(rgb);
            let t = ((paper_l - lab.l) / denom).clamp(0.0, 1.0);
            let neutral = Oklab {
                l: lerp(bg.l, fg.l, t),
                a: lerp(bg.a, fg.a, t),
                b: lerp(bg.b, fg.b, t),
            };
            let chroma = lab.a.hypot(lab.b);
            let w = smoothstep(0.03, 0.08, chroma);
            let out_l = if bg.l < fg.l {
                // On dark terminals, colored ink strokes (syntax tokens, links, colored
                // labels) need higher lightness than their inverted paper value so they
                // stay crisp and legible without washing out light pastel diagram fills.
                let ink_boost = w * smoothstep(0.22, 0.50, t) * 0.62;
                lerp(neutral.l, fg.l.max(0.80), ink_boost)
            } else {
                neutral.l
            };
            let out = Oklab {
                l: out_l,
                a: lerp(neutral.a, lab.a, w),
                b: lerp(neutral.b, lab.b, w),
            };
            oklab_to_rgb_clamped(out)
        };

        let mut gray = [Rgb::new(0, 0, 0); 256];
        for (i, slot) in gray.iter_mut().enumerate() {
            let v = i as u8;
            *slot = transfer(Rgb::new(v, v, v));
        }

        let mut cube = vec![Rgb::new(0, 0, 0); 64 * 64 * 64];
        for ri in 0..64 {
            let r = ((ri * 255 + 31) / 63) as u8;
            for gi in 0..64 {
                let g = ((gi * 255 + 31) / 63) as u8;
                for bi in 0..64 {
                    let b = ((bi * 255 + 31) / 63) as u8;
                    let idx = (ri << 12) | (gi << 6) | bi;
                    cube[idx] = transfer(Rgb::new(r, g, b));
                }
            }
        }

        Self { gray, cube }
    }

    #[inline]
    pub fn map(&self, r: u8, g: u8, b: u8) -> Rgb {
        if r == g && g == b {
            return self.gray[r as usize];
        }
        let idx = (((r as usize) >> 2) << 12) | (((g as usize) >> 2) << 6) | ((b as usize) >> 2);
        self.cube[idx]
    }
}

pub fn estimate_paper_and_ink_bins(rgba: &[u8]) -> (u8, u8) {
    let pixel_count = rgba.len() / 4;
    if pixel_count == 0 {
        return (255, 0);
    }

    let step = (pixel_count / 8192).max(1);
    let mut hist = [0u32; 256];
    let mut neutral_total = 0u32;
    let mut i = 0;
    while i < pixel_count {
        let base = i * 4;
        let r = rgba[base] as i32;
        let g = rgba[base + 1] as i32;
        let b = rgba[base + 2] as i32;
        if (r - g).abs() <= 16 && (g - b).abs() <= 16 {
            let lum = ((r * 77 + g * 150 + b * 29) >> 8).clamp(0, 255) as usize;
            hist[lum] += 1;
            neutral_total += 1;
        }
        i += step;
    }

    // Prefer the brightest significant neutral background bin (>= 2% of neutral samples)
    // so pages mostly covered by a shaded code card still anchor paper to the true margin
    // white (255), while cream/aged scanned pages still anchor to their actual paper tone.
    let min_paper_count = (neutral_total / 50).max(1);
    let mut paper_bin = 255usize;
    let mut found_bright = false;
    for bin in (180..=255).rev() {
        if hist[bin] >= min_paper_count {
            paper_bin = bin;
            found_bright = true;
            break;
        }
    }
    if !found_bright {
        let mut best_count = 0u32;
        for (bin, &count) in hist.iter().enumerate().skip(180) {
            if count > best_count {
                best_count = count;
                paper_bin = bin;
            }
        }
    }

    let mut ink_bin = 0usize;
    for (bin, &count) in hist.iter().enumerate().take(120) {
        if count > 0 {
            ink_bin = bin;
            break;
        }
    }

    (paper_bin as u8, ink_bin as u8)
}

#[allow(dead_code)]
pub fn estimate_paper_and_ink(rgba: &[u8]) -> (f32, f32) {
    let (paper_bin, ink_bin) = estimate_paper_and_ink_bins(rgba);
    let paper_l = rgb_to_oklab(Rgb::new(paper_bin, paper_bin, paper_bin)).l;
    let ink_l = rgb_to_oklab(Rgb::new(ink_bin, ink_bin, ink_bin)).l;
    (paper_l.max(0.7), ink_l.min(0.4))
}

fn with_cached_lut<R>(
    theme: Theme,
    paper_bin: u8,
    ink_bin: u8,
    f: impl FnOnce(&RecolorLut) -> R,
) -> R {
    use std::cell::RefCell;
    type CacheKey = (Rgb, Rgb, u8, u8);
    thread_local! {
        static LUT_CACHE: RefCell<Vec<(CacheKey, RecolorLut)>> = const { RefCell::new(Vec::new()) };
    }
    let key: CacheKey = (theme.bg, theme.fg, paper_bin, ink_bin);
    LUT_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
            let last = cache.len() - 1;
            if pos != last {
                let entry = cache.remove(pos);
                cache.push(entry);
            }
            return f(&cache[last].1);
        }
        let paper_l = rgb_to_oklab(Rgb::new(paper_bin, paper_bin, paper_bin))
            .l
            .max(0.7);
        let ink_l = rgb_to_oklab(Rgb::new(ink_bin, ink_bin, ink_bin)).l.min(0.4);
        let lut = RecolorLut::build(theme, paper_l, ink_l);
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push((key, lut));
        let last = cache.len() - 1;
        f(&cache[last].1)
    })
}

fn is_white_bg_diagram(
    rgba: &[u8],
    width: u32,
    height: u32,
    rect: PixelRect,
    theme_is_light: bool,
) -> bool {
    let x0 = rect.x.min(width);
    let y0 = rect.y.min(height);
    let x1 = rect.x.saturating_add(rect.w).min(width);
    let y1 = rect.y.saturating_add(rect.h).min(height);
    let rw = x1.saturating_sub(x0);
    let rh = y1.saturating_sub(y0);
    if rw < 4 || rh < 4 {
        return false;
    }

    let bw = (rw.min(rh) / 32).max(2);
    let step = ((((rw as u64) * (rh as u64)) / 8192) as f64).sqrt().floor() as u32;
    let step = step.max(1);

    let mut border_total = 0u32;
    let mut border_white = 0u32;
    let mut border_light = 0u32;
    let mut top_total = 0u32;
    let mut top_white = 0u32;
    let mut total = 0u32;
    let mut white = 0u32;
    let mut light_canvas = 0u32;
    let mut light_gray = 0u32;
    let mut chroma_seen = [false; 4096];
    let mut chroma_buckets = 0u32;

    let cut_top = y0 <= 2;
    let cut_bottom = y1.saturating_add(2) >= height;
    let cut_left = x0 <= 2;
    let cut_right = x1.saturating_add(2) >= width;
    let mut y = y0;
    while y < y1 {
        let row = (y as usize) * (width as usize) * 4;
        let on_top_edge = !cut_top && y < y0 + bw;
        let on_bottom_edge = !cut_bottom && y >= y1.saturating_sub(bw);
        let mut x = x0;
        while x < x1 {
            let idx = row + (x as usize) * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let is_w = r >= 245 && g >= 245 && b >= 245;
            let is_light = r >= 224 && g >= 224 && b >= 224 && (max_c - min_c) <= 18;
            let is_light_gray = r >= 195 && g >= 195 && b >= 195 && (max_c - min_c) <= 18;
            total += 1;
            if is_w {
                white += 1;
            }
            if is_light {
                light_canvas += 1;
            }
            if is_light_gray {
                light_gray += 1;
            }
            if max_c - min_c >= 24 {
                let bucket =
                    (((r >> 4) as usize) << 8) | (((g >> 4) as usize) << 4) | ((b >> 4) as usize);
                if !chroma_seen[bucket] {
                    chroma_seen[bucket] = true;
                    chroma_buckets += 1;
                }
            }
            let on_left_edge = !cut_left && x < x0 + bw;
            let on_right_edge = !cut_right && x >= x1.saturating_sub(bw);
            if on_top_edge {
                top_total += 1;
                if is_w {
                    top_white += 1;
                }
            }
            if on_left_edge || on_right_edge || on_top_edge || on_bottom_edge {
                border_total += 1;
                if is_w {
                    border_white += 1;
                }
                if is_light_gray {
                    border_light += 1;
                }
            }
            x += step;
        }
        y += step;
    }

    if total == 0 {
        return false;
    }
    let total_frac = white as f32 / total as f32;
    let light_frac = light_canvas as f32 / total as f32;
    let light_gray_frac = light_gray as f32 / total as f32;
    // Monochrome black-on-white pages/screenshots (e.g. framed LaTeX figures) always recolor.
    if rw >= 32 && rh >= 32 && chroma_buckets <= 8 && (0.65..=0.995).contains(&total_frac) {
        return true;
    }
    if border_total == 0 {
        return false;
    }
    let border_frac = border_white as f32 / border_total as f32;
    let border_light_frac = border_light as f32 / border_total as f32;
    let top_frac = if top_total > 0 {
        top_white as f32 / top_total as f32
    } else {
        0.0
    };

    if rw < 32 || rh < 32 {
        return border_frac >= 0.40 && (0.25..=0.995).contains(&total_frac);
    }

    if theme_is_light && (border_frac >= 0.70 || border_light_frac >= 0.85) {
        return true;
    }

    total_frac <= 0.995
        && ((border_frac >= 0.80 && total_frac >= 0.65)
            || (border_frac >= 0.72 && light_frac >= 0.65)
            || (border_light_frac >= 0.85 && light_frac >= 0.55)
            || (border_frac >= 0.85 && total_frac >= 0.42 && chroma_buckets <= 96)
            || (border_frac >= 0.90 && total_frac >= 0.28 && chroma_buckets <= 160)
            || (!cut_top && top_frac >= 0.80 && total_frac >= 0.22)
            || (light_gray_frac >= 0.42 && total_frac >= 0.18 && border_light_frac >= 0.45))
}

fn tighten_colorbar_mask(rgba: &[u8], width: u32, height: u32, rect: PixelRect) -> PixelRect {
    let x0 = rect.x.min(width);
    let y0 = rect.y.min(height);
    let x1 = rect.x.saturating_add(rect.w).min(width);
    let y1 = rect.y.saturating_add(rect.h).min(height);
    let rw = x1.saturating_sub(x0);
    let rh = y1.saturating_sub(y0);
    let is_narrow_strip =
        (rw < 96 && rh >= rw.saturating_mul(3)) || (rh < 96 && rw >= rh.saturating_mul(3));
    if !is_narrow_strip || rw < 4 || rh < 4 {
        return rect;
    }

    let mut border_total = 0u32;
    let mut border_white = 0u32;
    let mut chroma_px = 0u64;
    let mut min_cx = u32::MAX;
    let mut max_cx = 0u32;
    let mut min_cy = u32::MAX;
    let mut max_cy = 0u32;

    for y in y0..y1 {
        let row = (y as usize) * (width as usize) * 4;
        for x in x0..x1 {
            let idx = row + (x as usize) * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            if x == x0 || x + 1 == x1 || y == y0 || y + 1 == y1 {
                border_total += 1;
                if r >= 245 && g >= 245 && b >= 245 {
                    border_white += 1;
                }
            }
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            if max_c - min_c >= 24 {
                chroma_px += 1;
                min_cx = min_cx.min(x);
                max_cx = max_cx.max(x);
                min_cy = min_cy.min(y);
                max_cy = max_cy.max(y);
            }
        }
    }

    if border_total == 0
        || (border_white as f32 / border_total as f32) < 0.35
        || min_cx > max_cx
        || min_cy > max_cy
    {
        return rect;
    }

    let core_w = max_cx - min_cx + 1;
    let core_h = max_cy - min_cy + 1;
    let core_area = (core_w as u64) * (core_h as u64);
    if chroma_px.saturating_mul(4) < core_area {
        return rect;
    }

    PixelRect {
        x: min_cx,
        y: min_cy,
        w: core_w,
        h: core_h,
    }
}

pub fn recolor_page_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    theme: Theme,
    image_rects: &[PixelRect],
) {
    if analyze_page(rgba, width, height).tone != PageTone::LightPaper {
        return;
    }

    let theme_is_light = rgb_to_oklab(theme.bg).l > 0.75;
    let page_area = (width as u64) * (height as u64);
    let active_masks: Vec<PixelRect> = image_rects
        .iter()
        .copied()
        .filter(|rect| {
            // Hairlines and LaTeX/dvips rules compiled as 1-15 px bitmap strips must
            // recolor with the surrounding text instead of staying pitch black on dark bg.
            if rect.w < 16 || rect.h < 16 {
                return false;
            }
            let area = (rect.w as u64) * (rect.h as u64);
            page_area > 0 && area * 100 < page_area * 75
        })
        .map(|rect| tighten_colorbar_mask(rgba, width, height, rect))
        .filter(|rect| {
            // White-background line diagrams (e.g. rasterized TikZ/flowcharts) blend into
            // the terminal theme while photos and tightened colorbar cores remain masked.
            !is_white_bg_diagram(rgba, width, height, *rect, theme_is_light)
        })
        .collect();

    let (paper_bin, ink_bin) = estimate_paper_and_ink_bins(rgba);
    with_cached_lut(theme, paper_bin, ink_bin, |lut| {
        for y in 0..height {
            let row_offset = (y as usize) * (width as usize) * 4;
            for x in 0..width {
                if active_masks.iter().any(|m| {
                    x >= m.x
                        && x < m.x.saturating_add(m.w)
                        && y >= m.y
                        && y < m.y.saturating_add(m.h)
                }) {
                    continue;
                }
                let idx = row_offset + (x as usize) * 4;
                let mapped = lut.map(rgba[idx], rgba[idx + 1], rgba[idx + 2]);
                rgba[idx] = mapped.r;
                rgba[idx + 1] = mapped.g;
                rgba[idx + 2] = mapped.b;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeSource;

    fn dark_theme() -> Theme {
        Theme {
            bg: Rgb::new(0x1e, 0x1e, 0x2e),
            fg: Rgb::new(0xcd, 0xd6, 0xf4),
            source: ThemeSource::Osc,
        }
    }

    #[test]
    fn paper_maps_to_bg_and_ink_maps_to_fg() {
        let theme = dark_theme();
        let lut = RecolorLut::build(theme, 1.0, 0.0);
        let bg = lut.map(255, 255, 255);
        let fg = lut.map(0, 0, 0);
        assert!((bg.r as i32 - theme.bg.r as i32).abs() <= 2);
        assert!((bg.g as i32 - theme.bg.g as i32).abs() <= 2);
        assert!((bg.b as i32 - theme.bg.b as i32).abs() <= 2);
        assert!((fg.r as i32 - theme.fg.r as i32).abs() <= 2);
        assert!((fg.g as i32 - theme.fg.g as i32).abs() <= 2);
        assert!((fg.b as i32 - theme.fg.b as i32).abs() <= 2);
    }

    #[test]
    fn colored_plot_preserves_red_hue_instead_of_inverting_to_cyan() {
        let theme = dark_theme();
        let lut = RecolorLut::build(theme, 1.0, 0.0);
        let mapped = lut.map(200, 30, 30);
        assert!(mapped.r > mapped.g + 40);
        assert!(mapped.r > mapped.b + 40);
    }

    #[test]
    fn small_raster_photo_is_masked_but_full_page_scan_is_recolored() {
        let theme = dark_theme();
        let mut rgba = vec![255u8; 100 * 100 * 4];
        let photo = PixelRect {
            x: 10,
            y: 10,
            w: 20,
            h: 20,
        };
        recolor_page_rgba(&mut rgba, 100, 100, theme, &[photo]);
        let photo_idx = (15 * 100 + 15) * 4;
        assert_eq!(rgba[photo_idx], 255);
        let bg_idx = 0;
        assert!((rgba[bg_idx] as i32 - theme.bg.r as i32).abs() <= 2);

        let mut scanned = vec![255u8; 100 * 100 * 4];
        let full_scan = PixelRect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        recolor_page_rgba(&mut scanned, 100, 100, theme, &[full_scan]);
        assert!((scanned[0] as i32 - theme.bg.r as i32).abs() <= 2);
    }

    fn solid(width: u32, height: u32, color: Rgb) -> Vec<u8> {
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        for px in rgba.chunks_mut(4) {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
            px[3] = 255;
        }
        rgba
    }

    fn gradient(width: u32, height: u32) -> Vec<u8> {
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y as usize) * width as usize + x as usize) * 4;
                rgba[idx] = (x % 256) as u8;
                rgba[idx + 1] = (y % 256) as u8;
                rgba[idx + 2] = 0x40;
                rgba[idx + 3] = 255;
            }
        }
        rgba
    }

    #[test]
    fn analyze_page_classifies() {
        let white = analyze_page(&solid(64, 64, Rgb::new(255, 255, 255)), 64, 64);
        assert_eq!(white.tone, PageTone::LightPaper);
        assert!((white.coverage - 1.0).abs() < 1e-3);

        let dark = analyze_page(&solid(64, 64, Rgb::new(24, 24, 27)), 64, 64);
        assert_eq!(dark.tone, PageTone::Dark);

        let blue = analyze_page(&solid(64, 64, Rgb::new(0x25, 0x63, 0xeb)), 64, 64);
        assert_eq!(blue.tone, PageTone::Chromatic);

        let gray = analyze_page(&solid(64, 64, Rgb::new(0x88, 0x88, 0x88)), 64, 64);
        assert_eq!(gray.tone, PageTone::MidGray);

        let busy = analyze_page(&gradient(128, 128), 128, 128);
        assert_eq!(busy.tone, PageTone::Busy);
        assert!(busy.coverage < 0.30);

        let tiny = analyze_page(&[0u8; 4], 1, 1);
        assert_eq!(tiny.tone, PageTone::LightPaper);
        assert_eq!(tiny.coverage, 1.0);
    }

    #[test]
    fn dark_slide_untouched() {
        let theme = dark_theme();
        let original = solid(80, 80, Rgb::new(24, 24, 27));
        let mut rgba = original.clone();
        recolor_page_rgba(&mut rgba, 80, 80, theme, &[]);
        assert_eq!(rgba, original);
    }

    #[test]
    fn chromatic_slide_untouched() {
        let theme = dark_theme();
        let original = solid(80, 80, Rgb::new(0x20, 0x50, 0xa0));
        let mut rgba = original.clone();
        recolor_page_rgba(&mut rgba, 80, 80, theme, &[]);
        assert_eq!(rgba, original);
    }

    #[test]
    fn mid_gray_untouched() {
        let theme = dark_theme();
        let original = solid(80, 80, Rgb::new(0x88, 0x88, 0x88));
        let mut rgba = original.clone();
        recolor_page_rgba(&mut rgba, 80, 80, theme, &[]);
        assert_eq!(rgba, original);
    }

    #[test]
    fn busy_full_bleed_untouched() {
        let theme = dark_theme();
        let original = gradient(128, 128);
        let mut rgba = original.clone();
        recolor_page_rgba(&mut rgba, 128, 128, theme, &[]);
        assert_eq!(rgba, original);
    }

    #[test]
    fn cream_scan_still_recolored() {
        let theme = dark_theme();
        let cream = Rgb::new(0xfd, 0xf6, 0xe3);
        let analysis = analyze_page(&solid(80, 80, cream), 80, 80);
        assert_eq!(analysis.tone, PageTone::LightPaper);
        let mut rgba = solid(80, 80, cream);
        recolor_page_rgba(&mut rgba, 80, 80, theme, &[]);
        assert_ne!(&rgba[..3], &[cream.r, cream.g, cream.b]);
        assert!((rgba[0] as i32 - theme.bg.r as i32).abs() <= 4);
    }

    #[test]
    fn thin_hairline_rule_is_recolored_not_masked() {
        let theme = dark_theme();
        let mut rgba = solid(160, 120, Rgb::new(255, 255, 255));
        for y in 40..42 {
            for x in 20..140 {
                let idx = (y * 160 + x) * 4;
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
            }
        }
        let rule = PixelRect {
            x: 20,
            y: 40,
            w: 120,
            h: 2,
        };
        recolor_page_rgba(&mut rgba, 160, 120, theme, &[rule]);
        let idx = (40 * 160 + 50) * 4;
        assert!(
            (rgba[idx] as i32 - theme.fg.r as i32).abs() <= 4,
            "expected light theme.fg on table rule, got {:?}",
            &rgba[idx..idx + 3]
        );
    }

    #[test]
    fn white_background_line_diagram_is_recolored_into_theme() {
        let theme = dark_theme();
        let mut rgba = solid(200, 200, Rgb::new(255, 255, 255));
        // Draw a green triangle outline + black label inside (20..120, 20..120).
        for x in 40..100 {
            let idx = (50 * 200 + x) * 4;
            rgba[idx] = 20;
            rgba[idx + 1] = 140;
            rgba[idx + 2] = 30;
            let idx2 = (70 * 200 + x) * 4;
            rgba[idx2] = 0;
            rgba[idx2 + 1] = 0;
            rgba[idx2 + 2] = 0;
        }
        let diagram = PixelRect {
            x: 20,
            y: 20,
            w: 100,
            h: 100,
        };
        recolor_page_rgba(&mut rgba, 200, 200, theme, &[diagram]);
        let bg_idx = (25 * 200 + 25) * 4;
        assert!((rgba[bg_idx] as i32 - theme.bg.r as i32).abs() <= 4);
        let green_idx = (50 * 200 + 50) * 4;
        assert!(rgba[green_idx + 1] > rgba[green_idx] + 20);
        let ink_idx = (70 * 200 + 50) * 4;
        assert!((rgba[ink_idx] as i32 - theme.fg.r as i32).abs() <= 4);
    }

    #[test]
    fn seaborn_light_neutral_plot_is_recolored_and_photo_stays_masked() {
        let theme = dark_theme();
        let mut rgba = solid(200, 200, Rgb::new(255, 255, 255));
        // Seaborn-like light neutral lavender plot background (#eaeaf2) with colored curves.
        for y in 26..114 {
            for x in 26..114 {
                let idx = (y * 200 + x) * 4;
                rgba[idx] = 234;
                rgba[idx + 1] = 234;
                rgba[idx + 2] = 242;
            }
        }
        for x in 32..108 {
            let idx = (60 * 200 + x) * 4;
            rgba[idx] = 210;
            rgba[idx + 1] = 50;
            rgba[idx + 2] = 50;
        }
        let plot = PixelRect {
            x: 20,
            y: 20,
            w: 100,
            h: 100,
        };
        recolor_page_rgba(&mut rgba, 200, 200, theme, &[plot]);
        let bg_idx = (22 * 200 + 22) * 4;
        assert!((rgba[bg_idx] as i32 - theme.bg.r as i32).abs() <= 4);
        let curve = (60 * 200 + 60) * 4;
        assert!(rgba[curve] > rgba[curve + 1] + 20);

        // Real dark/colorful photograph (non-white border) must remain untouched.
        let mut photo_page = solid(200, 200, Rgb::new(255, 255, 255));
        for y in 20..120 {
            for x in 20..120 {
                let idx = (y * 200 + x) * 4;
                photo_page[idx] = 40;
                photo_page[idx + 1] = 90;
                photo_page[idx + 2] = 170;
            }
        }
        recolor_page_rgba(&mut photo_page, 200, 200, theme, &[plot]);
        let inside = (60 * 200 + 60) * 4;
        assert_eq!(&photo_page[inside..inside + 3], &[40, 90, 170]);
    }

    #[test]
    fn small_white_bg_arrow_icon_is_recolored() {
        let theme = dark_theme();
        let mut rgba = solid(160, 160, Rgb::new(255, 255, 255));
        // 18x42 icon rect with white background and a red arrow down the middle.
        for y in 45..77 {
            for x in 56..62 {
                let idx = (y * 160 + x) * 4;
                rgba[idx] = 220;
                rgba[idx + 1] = 20;
                rgba[idx + 2] = 20;
            }
        }
        let icon = PixelRect {
            x: 50,
            y: 40,
            w: 18,
            h: 42,
        };
        recolor_page_rgba(&mut rgba, 160, 160, theme, &[icon]);
        let corner = (41 * 160 + 51) * 4;
        assert!((rgba[corner] as i32 - theme.bg.r as i32).abs() <= 4);
        let arrow = (60 * 160 + 58) * 4;
        assert!(rgba[arrow] > rgba[arrow + 1] + 40);
    }

    #[test]
    fn colorbar_strip_keeps_rainbow_and_recolors_white_tick_margin() {
        let theme = dark_theme();
        let mut rgba = solid(200, 240, Rgb::new(255, 255, 255));
        // Colorbar rect at x=120..160 (w=40), y=20..220 (h=200):
        // Left half (122..138, 24..216) = rainbow bar; right half (142..156) = black tick text on white.
        for y in 24..216 {
            for x in 122..138 {
                let idx = (y * 200 + x) * 4;
                rgba[idx] = 20;
                rgba[idx + 1] = 40;
                rgba[idx + 2] = 210;
            }
        }
        for y in (30..210).step_by(20) {
            for x in 144..154 {
                let idx = (y * 200 + x) * 4;
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
            }
        }
        let colorbar = PixelRect {
            x: 120,
            y: 20,
            w: 40,
            h: 200,
        };
        recolor_page_rgba(&mut rgba, 200, 240, theme, &[colorbar]);
        // Rainbow core keeps exact original blue color.
        let bar_px = (100 * 200 + 130) * 4;
        assert_eq!(&rgba[bar_px..bar_px + 3], &[20, 40, 210]);
        // White margin behind tick labels melts into dark theme.bg.
        let margin_px = (100 * 200 + 148) * 4;
        assert!((rgba[margin_px] as i32 - theme.bg.r as i32).abs() <= 4);
        // Black tick digit recolors to light theme.fg.
        let tick_px = (30 * 200 + 148) * 4;
        assert!((rgba[tick_px] as i32 - theme.fg.r as i32).abs() <= 4);
    }

    #[test]
    fn cached_lut_matches_fresh_build_byte_for_byte() {
        let theme = dark_theme();
        let mut a = solid(80, 80, Rgb::new(250, 248, 244));
        for x in 10..40 {
            let idx = (20 * 80 + x) * 4;
            a[idx] = 200;
            a[idx + 1] = 35;
            a[idx + 2] = 45;
        }
        let mut b = a.clone();
        // First call populates thread-local cache; second call hits cache.
        recolor_page_rgba(&mut a, 80, 80, theme, &[]);
        recolor_page_rgba(&mut b, 80, 80, theme, &[]);
        assert_eq!(a, b);
    }

    #[test]
    fn light_theme_blends_white_bordered_diagram_into_terminal_bg() {
        let light = Theme {
            bg: Rgb::new(0xf5, 0xf5, 0xf5),
            fg: Rgb::new(0x18, 0x18, 0x1b),
            source: ThemeSource::Fallback,
        };
        let mut rgba = solid(200, 200, Rgb::new(255, 255, 255));
        // Colorful pink/blue manifold filling >60% of the inner rect with white border
        for y in 30..170 {
            for x in 30..170 {
                let idx = (y * 200 + x) * 4;
                rgba[idx] = 240;
                rgba[idx + 1] = 175;
                rgba[idx + 2] = 195;
            }
        }
        let rect = PixelRect {
            x: 15,
            y: 15,
            w: 170,
            h: 170,
        };
        recolor_page_rgba(&mut rgba, 200, 200, light, &[rect]);
        // White border inside the image rect now blends cleanly to light.bg (#f5f5f5), not stuck at #ffffff.
        let border_px = (20 * 200 + 20) * 4;
        assert!(
            (rgba[border_px] as i32 - light.bg.r as i32).abs() <= 4,
            "expected white border to match light bg {}, got {:?}",
            light.bg.r,
            &rgba[border_px..border_px + 3]
        );
    }

    #[test]
    fn dark_theme_lifts_syntax_highlight_colors_for_crisp_contrast() {
        let silver_dark = Theme {
            bg: Rgb::new(0x17, 0x17, 0x17),
            fg: Rgb::new(0xb4, 0xb4, 0xb4),
            source: ThemeSource::Fallback,
        };
        let lut = RecolorLut::build(silver_dark, 1.0, 0.0);
        // Crimson keyword (#a71d5d) and blue function/link (#1d5fa7) on white paper
        let kw = lut.map(0xa7, 0x1d, 0x5d);
        let fn_blue = lut.map(0x1d, 0x5f, 0xa7);
        assert!(
            rgb_to_oklab(kw).l >= 0.62,
            "keyword contrast too low on dark bg: {kw:?} L={}",
            rgb_to_oklab(kw).l
        );
        assert!(
            rgb_to_oklab(fn_blue).l >= 0.62,
            "blue syntax/link contrast too low on dark bg: {fn_blue:?} L={}",
            rgb_to_oklab(fn_blue).l
        );
    }

    #[test]
    fn rounded_light_card_diagram_recolors_in_dark_mode_and_text_strip_is_not_colorbar() {
        let theme = dark_theme();
        let mut rgba = solid(320, 120, Rgb::new(255, 255, 255));
        // Rounded light-gray (#f4f4f4) card filling a wide strip with sparse colored anti-alias pixels
        for y in 10..50 {
            for x in 10..310 {
                let idx = (y * 320 + x) * 4;
                rgba[idx] = 244;
                rgba[idx + 1] = 244;
                rgba[idx + 2] = 244;
            }
        }
        // Two tiny colored specks on opposite ends of the strip (simulating JPEG ringing on text)
        for &(x, y) in &[(40usize, 30usize), (280, 30)] {
            let idx = (y * 320 + x) * 4;
            rgba[idx] = 180;
            rgba[idx + 1] = 80;
            rgba[idx + 2] = 80;
        }
        let strip = PixelRect {
            x: 10,
            y: 10,
            w: 300,
            h: 40,
        };
        assert_eq!(tighten_colorbar_mask(&rgba, 320, 120, strip), strip);
        recolor_page_rgba(&mut rgba, 320, 120, theme, &[strip]);
        let bg_px = (25 * 320 + 160) * 4;
        assert!(
            rgba[bg_px] < 80 && rgba[bg_px + 1] < 80 && rgba[bg_px + 2] < 80,
            "light-gray diagram card should blend into dark theme, got {:?}",
            &rgba[bg_px..bg_px + 3]
        );
    }

    #[test]
    fn paper_bin_stays_white_when_code_block_covers_most_of_page() {
        // 80% of page is a shaded code block (luma 236), 20% is white margin (255).
        let mut rgba = solid(200, 200, Rgb::new(255, 255, 255));
        for y in 10..190 {
            for x in 10..190 {
                let idx = (y * 200 + x) * 4;
                rgba[idx] = 236;
                rgba[idx + 1] = 236;
                rgba[idx + 2] = 236;
            }
        }
        let (paper_bin, _) = estimate_paper_and_ink_bins(&rgba);
        assert_eq!(paper_bin, 255);
    }

    #[test]
    fn sliced_top_cut_diagram_and_framed_bw_screenshot_recolor_in_dark_mode() {
        let theme = dark_theme();
        // 1. Diagram sliced at top edge (y0 == 0) with colored boxes crossing the cut line
        let mut rgba = solid(300, 200, Rgb::new(255, 255, 255));
        for y in 0..40 {
            for x in 40..260 {
                let idx = (y * 300 + x) * 4;
                rgba[idx] = 160;
                rgba[idx + 1] = 190;
                rgba[idx + 2] = 245;
            }
        }
        let rect = PixelRect {
            x: 20,
            y: 0,
            w: 260,
            h: 120,
        };
        recolor_page_rgba(&mut rgba, 300, 200, theme, &[rect]);
        let white_corner = (100 * 300 + 30) * 4;
        assert!(
            rgba[white_corner] < 60,
            "sliced diagram white background must recolor dark, got {:?}",
            &rgba[white_corner..white_corner + 3]
        );

        // 2. Framed black-on-white LaTeX screenshot (black 2px outer frame, 80% white paper)
        let mut bw = solid(300, 200, Rgb::new(255, 255, 255));
        for x in 20..280 {
            for &y in &[20usize, 21, 178, 179] {
                let idx = (y * 300 + x) * 4;
                bw[idx] = 0;
                bw[idx + 1] = 0;
                bw[idx + 2] = 0;
            }
        }
        for y in 20..180 {
            for &x in &[20usize, 21, 278, 279] {
                let idx = (y * 300 + x) * 4;
                bw[idx] = 0;
                bw[idx + 1] = 0;
                bw[idx + 2] = 0;
            }
        }
        let bw_rect = PixelRect {
            x: 20,
            y: 20,
            w: 260,
            h: 160,
        };
        recolor_page_rgba(&mut bw, 300, 200, theme, &[bw_rect]);
        let paper_inside = (100 * 300 + 150) * 4;
        assert!(
            bw[paper_inside] < 60,
            "framed B&W LaTeX figure must recolor dark, got {:?}",
            &bw[paper_inside..paper_inside + 3]
        );

        // 3. White-top highlighted text/code figure where pastel highlights touch left edge (#65)
        let mut hl = solid(300, 200, Rgb::new(255, 255, 255));
        for y in 40..200 {
            if (y / 14) % 2 == 0 {
                for x in 20..260 {
                    let idx = (y * 300 + x) * 4;
                    hl[idx] = 185;
                    hl[idx + 1] = 215;
                    hl[idx + 2] = 248;
                }
            }
        }
        let hl_rect = PixelRect {
            x: 20,
            y: 20,
            w: 260,
            h: 180,
        };
        recolor_page_rgba(&mut hl, 300, 200, theme, &[hl_rect]);
        let white_gap = (25 * 300 + 25) * 4;
        assert!(
            hl[white_gap] < 60,
            "white-top highlighted text figure must recolor dark, got {:?}",
            &hl[white_gap..white_gap + 3]
        );
    }
}
