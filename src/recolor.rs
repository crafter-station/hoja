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
            let out = Oklab {
                l: neutral.l,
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

pub fn estimate_paper_and_ink(rgba: &[u8]) -> (f32, f32) {
    let pixel_count = rgba.len() / 4;
    if pixel_count == 0 {
        return (1.0, 0.0);
    }

    let step = (pixel_count / 8192).max(1);
    let mut hist = [0u32; 256];
    let mut i = 0;
    while i < pixel_count {
        let base = i * 4;
        let r = rgba[base] as i32;
        let g = rgba[base + 1] as i32;
        let b = rgba[base + 2] as i32;
        if (r - g).abs() <= 16 && (g - b).abs() <= 16 {
            let lum = ((r * 77 + g * 150 + b * 29) >> 8).clamp(0, 255) as usize;
            hist[lum] += 1;
        }
        i += step;
    }

    let mut paper_bin = 255usize;
    let mut best_count = 0u32;
    for (bin, &count) in hist.iter().enumerate().skip(180) {
        if count > best_count {
            best_count = count;
            paper_bin = bin;
        }
    }

    let mut ink_bin = 0usize;
    for (bin, &count) in hist.iter().enumerate().take(120) {
        if count > 0 {
            ink_bin = bin;
            break;
        }
    }

    let paper_l = rgb_to_oklab(Rgb::new(paper_bin as u8, paper_bin as u8, paper_bin as u8)).l;
    let ink_l = rgb_to_oklab(Rgb::new(ink_bin as u8, ink_bin as u8, ink_bin as u8)).l;
    (paper_l.max(0.7), ink_l.min(0.4))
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

    let page_area = (width as u64) * (height as u64);
    let active_masks: Vec<PixelRect> = image_rects
        .iter()
        .copied()
        .filter(|rect| {
            let area = (rect.w as u64) * (rect.h as u64);
            page_area > 0 && area * 100 < page_area * 75
        })
        .collect();

    let (paper_l, ink_l) = estimate_paper_and_ink(rgba);
    let lut = RecolorLut::build(theme, paper_l, ink_l);

    for y in 0..height {
        let row_offset = (y as usize) * (width as usize) * 4;
        for x in 0..width {
            if active_masks.iter().any(|m| {
                x >= m.x && x < m.x.saturating_add(m.w) && y >= m.y && y < m.y.saturating_add(m.h)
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
}
