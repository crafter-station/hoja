use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use sha2::{Digest, Sha256};
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::util::TransformExt;
use hayro_interpret::{
    BlendMode, ClipPath, Context as HayroContext, Device, DrawMode, DrawProps, FillRule, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, SoftMask, interpret_page,
};
use hayro_syntax::Pdf;
use kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Shape, Stroke, StrokeOpts};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::board_format::{
    BAND_TEX_WIDTH, BoardHeader, CURVE_TEX_WIDTH, ChapterRecord, GlyphInstance, LineRect, MAGIC,
    PAGE_FLAG_CHAPTER_START, PAGE_FLAG_HAS_RASTER, PageRecord, PageTextSpan, RasterRegion,
    RectInstance, VERSION,
};
use crate::bookmarks::extract_chapters;
use crate::slug_pack::{QuadCurve, SlugAtlas, bezpath_to_quads};

const ALIGN_16K: u64 = 16384;

#[inline]
fn align_up(v: u64, align: u64) -> u64 {
    (v + align - 1) & !(align - 1)
}

#[inline]
fn paint_to_rgba8(paint: &Paint<'_>) -> u32 {
    match paint {
        Paint::Color(c) => {
            let [r, g, b, a] = c.to_rgba().to_rgba8();
            (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24)
        }
        Paint::Pattern(_) => 0xFF00_0000,
    }
}

#[derive(Clone)]
struct RawGlyph {
    key: u128,
    mat: [f32; 4],
    origin: [f32; 2],
    rgba8: u32,
}

struct PageExtract {
    page_index: u32,
    width: f32,
    height: f32,
    glyphs: Vec<RawGlyph>,
    rects: Vec<RectInstance>,
    lines: Vec<LineRect>,
    rasters: Vec<RasterRegion>,
    text: String,
    unicode_count: u64,
}

struct WorkerResult {
    pages: Vec<PageExtract>,
    unique_shapes: FxHashMap<u128, (Vec<QuadCurve>, bool)>,
}

struct PageDevice<'a> {
    page_index: u32,
    page_w: f32,
    page_h: f32,
    unique_shapes: &'a mut FxHashMap<u128, (Vec<QuadCurve>, bool)>,
    glyphs: Vec<RawGlyph>,
    rects: Vec<RectInstance>,
    rasters: Vec<RasterRegion>,
    line_samples: Vec<(f32, f32, f32, f32)>,
    text: String,
    unicode_count: u64,
    last_text_y: f32,
    last_text_x: f32,
    has_text: bool,
    opacity_stack: Vec<f32>,
}

impl<'a> PageDevice<'a> {
    fn new(
        page_index: u32,
        page_w: f32,
        page_h: f32,
        unique_shapes: &'a mut FxHashMap<u128, (Vec<QuadCurve>, bool)>,
    ) -> Self {
        Self {
            page_index,
            page_w,
            page_h,
            unique_shapes,
            glyphs: Vec::with_capacity(2048),
            rects: Vec::with_capacity(16),
            rasters: Vec::new(),
            line_samples: Vec::with_capacity(2048),
            text: String::with_capacity(2048),
            unicode_count: 0,
            last_text_y: 0.0,
            last_text_x: 0.0,
            has_text: false,
            opacity_stack: Vec::new(),
        }
    }

    fn effective_rgba(&self, paint: &Paint<'_>) -> u32 {
        let mut rgba = paint_to_rgba8(paint);
        if !self.opacity_stack.is_empty() {
            let mut mul = 1.0f32;
            for &op in &self.opacity_stack {
                mul *= op;
            }
            let a = (((rgba >> 24) & 0xFF) as f32 * mul).round().clamp(0.0, 255.0) as u32;
            rgba = (rgba & 0x00FF_FFFF) | (a << 24);
        }
        rgba
    }

    fn push_rect_from_page_box(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgba8: u32) {
        if (rgba8 >> 24) == 0 {
            return;
        }
        let lx = x0.min(x1);
        let ly = y0.min(y1);
        let w = (x1 - x0).abs();
        let h = (y1 - y0).abs();
        if !lx.is_finite() || !ly.is_finite() || w < 1e-4 || h < 1e-4 {
            return;
        }
        // Ignore full-page solid white background fills (our Metal sheet draws the page background).
        let r = rgba8 & 0xFF;
        let g = (rgba8 >> 8) & 0xFF;
        let b = (rgba8 >> 16) & 0xFF;
        if r >= 250 && g >= 250 && b >= 250 && w >= self.page_w * 0.9 && h >= self.page_h * 0.9 {
            return;
        }
        self.rects.push(RectInstance {
            xywh: [lx, ly, w, h],
            rgba8,
            flags: 0,
            _pad: [0, 0],
        });
    }

    fn emit_filled_path_as_slug(&mut self, page_path: &BezPath, rgba8: u32, even_odd: bool) {
        if (rgba8 >> 24) == 0 || page_path.elements().is_empty() {
            return;
        }
        let bbox = page_path.bounding_box();
        let bw = bbox.width();
        let bh = bbox.height();
        if !bw.is_finite() || !bh.is_finite() || bw < 1e-4 || bh < 1e-4 {
            return;
        }
        // Fast path: axis-aligned single rectangle (covers fraction bars, radical overbars, rules).
        if let Some(r) = is_axis_aligned_rect(page_path) {
            self.push_rect_from_page_box(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32, rgba8);
            return;
        }

        // Normalize arbitrary vector path into local [0, 1] x [0, 1] space and hash for deduplication
        // (repeated arrowheads, brackets, commutative diagram strokes deduplicate cleanly!).
        let norm = Affine::scale_non_uniform(1.0 / bw, 1.0 / bh)
            * Affine::translate((-bbox.x0, -bbox.y0));
        let local_path = norm * page_path;
        let quads = bezpath_to_quads(&local_path, 1.0, 0.001);
        if quads.is_empty() {
            return;
        }
        let shape_key = hash_quads(&quads, even_odd);
        self.unique_shapes
            .entry(shape_key)
            .or_insert((quads, even_odd));

        self.glyphs.push(RawGlyph {
            key: shape_key,
            mat: [bw as f32, 0.0, 0.0, bh as f32],
            origin: [bbox.x0 as f32, bbox.y0 as f32],
            rgba8,
        });
    }

    fn build_line_silhouettes(&self) -> Vec<LineRect> {
        if self.line_samples.is_empty() {
            return Vec::new();
        }
        let mut pts = self.line_samples.clone();
        pts.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));

        let mut lines: Vec<LineRect> = Vec::with_capacity(64);
        let mut cur_min_x = pts[0].0;
        let mut cur_max_x = pts[0].2;
        let mut cur_y_ref = pts[0].1;
        let mut cur_min_y = pts[0].1;
        let mut cur_max_y = pts[0].3;

        for &(x0, y0, x1, y1) in &pts[1..] {
            let line_h = (cur_max_y - cur_min_y).max(4.0);
            let same_line = (y0 - cur_y_ref).abs() <= line_h * 0.65;
            let small_gap = x0 <= cur_max_x + line_h * 3.5;
            if same_line && small_gap {
                cur_min_x = cur_min_x.min(x0);
                cur_max_x = cur_max_x.max(x1);
                cur_min_y = cur_min_y.min(y0);
                cur_max_y = cur_max_y.max(y1);
            } else {
                let w = (cur_max_x - cur_min_x).max(2.0);
                let h = (cur_max_y - cur_min_y).clamp(2.5, 28.0);
                lines.push(LineRect {
                    xywh: [cur_min_x, cur_min_y, w, h],
                });
                cur_min_x = x0;
                cur_max_x = x1;
                cur_y_ref = y0;
                cur_min_y = y0;
                cur_max_y = y1;
            }
        }
        let w = (cur_max_x - cur_min_x).max(2.0);
        let h = (cur_max_y - cur_min_y).clamp(2.5, 28.0);
        lines.push(LineRect {
            xywh: [cur_min_x, cur_min_y, w, h],
        });
        lines
    }
}

fn is_axis_aligned_rect(path: &BezPath) -> Option<Rect> {
    let elems = path.elements();
    if elems.len() < 4 || elems.len() > 6 {
        return None;
    }
    let mut pts = [Point::ZERO; 5];
    let mut n = 0usize;
    for el in elems {
        match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => {
                if n >= 5 {
                    return None;
                }
                pts[n] = p;
                n += 1;
            }
            PathEl::ClosePath => {}
            _ => return None,
        }
    }
    if n < 4 {
        return None;
    }
    if n == 5 && (pts[4] - pts[0]).hypot() > 1e-3 {
        return None;
    }
    let corners = &pts[..4];
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        if dx > 1e-3 && dy > 1e-3 {
            return None;
        }
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in corners {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    Some(Rect::new(min_x, min_y, max_x, max_y))
}

fn hash_quads(quads: &[QuadCurve], even_odd: bool) -> u128 {
    // High bit set to separate vector path keys from hayro glyph keys cleanly.
    let mut h1: u64 = if even_odd { 0x9E37_79B9_7F4A_7C15 } else { 0xBF58_476D_1CE4_E5B9 };
    let mut h2: u64 = 0x94D0_49BB_1331_11EB;
    for q in quads {
        for p in [q.p1, q.p2, q.p3] {
            let qx = (p[0] * 4096.0).round() as i32 as u32 as u64;
            let qy = (p[1] * 4096.0).round() as i32 as u32 as u64;
            let v = (qx << 32) | qy;
            h1 = h1.wrapping_mul(0x1000_0000_01B3).wrapping_add(v ^ (h2 >> 17));
            h2 = h2.wrapping_mul(0xD6E8_FEB8_6659_FD93).wrapping_add(v.rotate_left(19));
        }
    }
    (((h1 | (1u64 << 63)) as u128) << 64) | (h2 as u128)
}

impl<'a> Device<'a> for PageDevice<'_> {
    fn draw_rect(&mut self, rect: &Rect, props: DrawProps<'a>, draw_mode: &DrawMode) {
        let rgba8 = self.effective_rgba(&props.paint);
        if (rgba8 >> 24) == 0 {
            return;
        }
        let c = props.transform.as_coeffs();
        let axis_aligned = c[1].abs() < 1e-4 && c[2].abs() < 1e-4;
        if axis_aligned && matches!(draw_mode, DrawMode::Fill(_)) {
            let p0 = props.transform * Point::new(rect.x0, rect.y0);
            let p1 = props.transform * Point::new(rect.x1, rect.y1);
            self.push_rect_from_page_box(p0.x as f32, p0.y as f32, p1.x as f32, p1.y as f32, rgba8);
            return;
        }
        self.draw_path(&rect.to_path(0.1), props, draw_mode);
    }

    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, draw_mode: &DrawMode) {
        let rgba8 = self.effective_rgba(&props.paint);
        if (rgba8 >> 24) == 0 || path.elements().is_empty() {
            return;
        }
        match draw_mode {
            DrawMode::Fill(rule) => {
                let page_path = props.transform * path;
                self.emit_filled_path_as_slug(
                    &page_path,
                    rgba8,
                    matches!(rule, FillRule::EvenOdd),
                );
            }
            DrawMode::Stroke(sp) => {
                let lw = if sp.line_width <= 1e-4 {
                    // PDF hairline: clamp to a thin visible width (~0.45 pt in user space).
                    let scale = props.transform.as_coeffs()[0]
                        .hypot(props.transform.as_coeffs()[1])
                        .max(1e-3);
                    0.45 / scale
                } else {
                    sp.line_width as f64
                };
                // Fast path: single horizontal or vertical line segment -> crisp RectInstance.
                if sp.dash_array.is_empty() && path.elements().len() == 2
                    && let (PathEl::MoveTo(a), PathEl::LineTo(b)) =
                        (path.elements()[0], path.elements()[1])
                {
                    let pa = props.transform * a;
                    let pb = props.transform * b;
                    let dx = (pb.x - pa.x).abs();
                    let dy = (pb.y - pa.y).abs();
                    if dy < 1e-3 && dx > 1e-3 {
                        let scale_y = props.transform.as_coeffs()[2]
                            .hypot(props.transform.as_coeffs()[3])
                            .max(1e-3);
                        let half = 0.5 * lw * scale_y;
                        self.push_rect_from_page_box(
                            pa.x.min(pb.x) as f32,
                            (pa.y - half) as f32,
                            pa.x.max(pb.x) as f32,
                            (pa.y + half) as f32,
                            rgba8,
                        );
                        return;
                    }
                    if dx < 1e-3 && dy > 1e-3 {
                        let scale_x = props.transform.as_coeffs()[0]
                            .hypot(props.transform.as_coeffs()[1])
                            .max(1e-3);
                        let half = 0.5 * lw * scale_x;
                        self.push_rect_from_page_box(
                            (pa.x - half) as f32,
                            pa.y.min(pb.y) as f32,
                            (pa.x + half) as f32,
                            pa.y.max(pb.y) as f32,
                            rgba8,
                        );
                        return;
                    }
                }
                let mut stroke = Stroke::new(lw)
                    .with_caps(match sp.line_cap {
                        Cap::Butt => Cap::Butt,
                        Cap::Round => Cap::Round,
                        Cap::Square => Cap::Square,
                    })
                    .with_join(match sp.line_join {
                        Join::Bevel => Join::Bevel,
                        Join::Miter => Join::Miter,
                        Join::Round => Join::Round,
                    })
                    .with_miter_limit(sp.miter_limit as f64);
                if !sp.dash_array.is_empty() {
                    let dashes: Vec<f64> = sp.dash_array.iter().map(|&d| d as f64).collect();
                    stroke = stroke.with_dashes(sp.dash_offset as f64, dashes);
                }
                // Stroke in user space, then apply CTM (non-uniform scale -> elliptical pen).
                // Always NonZero fill for kurbo::stroke output!
                let stroked_user = kurbo::stroke(path.iter(), &stroke, &StrokeOpts::default(), 0.25);
                let page_path = props.transform * stroked_user;
                self.emit_filled_path_as_slug(&page_path, rgba8, false);
            }
            DrawMode::FillAndStroke(rule, sp) => {
                let page_path = props.transform * path;
                self.emit_filled_path_as_slug(
                    &page_path,
                    rgba8,
                    matches!(rule, FillRule::EvenOdd),
                );
                self.draw_path(path, props, &DrawMode::Stroke(sp.clone()));
            }
            DrawMode::Invisible => {}
        }
    }

    fn push_clip_path(&mut self, _clip_path: &ClipPath) {}

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        _mask: Option<SoftMask<'a>>,
        _blend_mode: BlendMode,
        _isolated: bool,
        _knockout: bool,
    ) {
        self.opacity_stack.push(opacity.clamp(0.0, 1.0));
    }

    fn draw_glyph_run(
        &mut self,
        glyph_run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        if matches!(draw_mode, DrawMode::Invisible) {
            return;
        }
        let rgba8 = self.effective_rgba(&props.paint);
        if (rgba8 >> 24) == 0 {
            return;
        }

        for pg in glyph_run.glyphs() {
            match &**pg {
                Glyph::Outline(og) => {
                    // hayro normalizes OutlineGlyph::outline() to 1000 upem, and pg.transform()
                    // includes 1/1000. We store Slug curves scaled by 1/1000 (em-space ~[0,1]),
                    // so compose with Affine::scale(1000.0) to get clean font-size point matrices.
                    let full = props.transform * pg.transform() * Affine::scale(1000.0);
                    let c = full.as_coeffs();
                    let det = c[0] * c[3] - c[1] * c[2];
                    if !det.is_finite() || det.abs() < 1e-10 {
                        continue;
                    }

                    // Extract Unicode for full-text search index.
                    let tx = c[4] as f32;
                    let ty = c[5] as f32;
                    let font_size = (c[0].hypot(c[1])).max(c[2].hypot(c[3])) as f32;
                    if let Some(uni) = og.as_unicode() {
                        let non_empty = match &uni {
                            hayro_cmap::BfString::Char(_) => true,
                            hayro_cmap::BfString::String(s) => !s.is_empty(),
                        };
                        if non_empty {
                            if self.has_text {
                                if (ty - self.last_text_y).abs() > font_size * 0.6 {
                                    self.text.push('\n');
                                } else if tx - self.last_text_x > font_size * 0.28 {
                                    self.text.push(' ');
                                }
                            }
                            match uni {
                                hayro_cmap::BfString::Char(ch) => {
                                    self.text.push(ch);
                                    self.unicode_count += 1;
                                }
                                hayro_cmap::BfString::String(s) => {
                                    self.unicode_count += s.chars().count() as u64;
                                    self.text.push_str(&s);
                                }
                            }
                            let adv = og.advance_width().unwrap_or(500.0) / 1000.0 * font_size;
                            self.last_text_y = ty;
                            self.last_text_x = tx + adv;
                            self.has_text = true;
                        }
                    }

                    let key = og.identifier().glyph_key();
                    let curves_non_empty = match self.unique_shapes.get(&key) {
                        Some((q, _)) => !q.is_empty(),
                        None => {
                            let outline = og.outline();
                            let quads = bezpath_to_quads(&outline, 1.0 / 1000.0, 0.05);
                            let ne = !quads.is_empty();
                            self.unique_shapes.insert(key, (quads, false));
                            ne
                        }
                    };

                    if curves_non_empty {
                        self.glyphs.push(RawGlyph {
                            key,
                            mat: [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32],
                            origin: [tx, ty],
                            rgba8,
                        });
                        // Approximate glyph ink box for LOD line silhouettes.
                        let gw = (og.advance_width().unwrap_or(520.0) / 1000.0 * font_size).max(1.5);
                        let gh = font_size.max(3.0);
                        self.line_samples.push((tx, ty - gh * 0.8, tx + gw, ty + gh * 0.2));
                    }
                }
                Glyph::Type3(t3) => {
                    t3.interpret(self, props.transform, pg.transform(), &props.paint);
                }
            }
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        // In hayro-interpret, `props.transform` maps image pixel space `[0..width, 0..height]`
        // into page coordinates (see hayro_interpret::x_object::image).
        let iw = image.width().max(1) as f64;
        let ih = image.height().max(1) as f64;
        let corners = [
            props.transform * Point::new(0.0, 0.0),
            props.transform * Point::new(iw, 0.0),
            props.transform * Point::new(0.0, ih),
            props.transform * Point::new(iw, ih),
        ];
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for p in corners {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let w = (max_x - min_x).max(0.0) as f32;
        let h = (max_y - min_y).max(0.0) as f32;
        if w > 1.0 && h > 1.0 {
            self.rasters.push(RasterRegion {
                xywh: [min_x as f32, min_y as f32, w, h],
                page_index: self.page_index,
                flags: 0,
                _pad: [0, 0],
            });
        }
    }

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {
        self.opacity_stack.pop();
    }
}

pub struct BuildStats {
    pub pages: u32,
    pub chapters: u32,
    pub unique_glyphs: u32,
    pub total_curves: u64,
    pub glyph_instances: u64,
    pub rect_instances: u64,
    pub line_rects: u64,
    pub raster_regions: u32,
    pub total_unicode_chars: u64,
    pub curve_tex_dim: (u32, u32),
    pub band_tex_dim: (u32, u32),
    pub output_bytes: u64,
    pub extract_ms: f64,
    pub pack_ms: f64,
    pub write_ms: f64,
}

pub fn build_board(
    pdf_path: &Path,
    out_path: &Path,
    max_pages: Option<usize>,
    cols_per_row: u32,
) -> Result<BuildStats> {
    let t_start = Instant::now();
    let raw = Arc::new(
        std::fs::read(pdf_path)
            .with_context(|| format!("failed to read {}", pdf_path.display()))?,
    );
    let pdf = Pdf::new(Arc::clone(&raw)).map_err(|e| anyhow!("pdf parse error: {e:?}"))?;
    let total_pages = pdf.pages().len().min(max_pages.unwrap_or(usize::MAX));
    if total_pages == 0 {
        anyhow::bail!("PDF has 0 pages");
    }

    // Extract chapter hierarchy from PDF bookmarks via PDFium.
    let chapters_info = extract_chapters(pdf_path, total_pages as u32);

    // Parallel page extraction with Rayon.
    let n_threads = rayon::current_num_threads().max(1);
    let chunk_size = (total_pages / (n_threads * 2)).max(16);
    let ranges: Vec<(usize, usize)> = (0..total_pages)
        .step_by(chunk_size)
        .map(|s| (s, (s + chunk_size).min(total_pages)))
        .collect();

    let workers: Vec<WorkerResult> = ranges
        .into_par_iter()
        .map(|(start, end)| {
            let local_pdf = Pdf::new(Arc::clone(&raw)).expect("pdf reopen");
            let pages = local_pdf.pages();
            let cache = InterpreterCache::new();
            let settings = InterpreterSettings::default();
            let mut unique_shapes: FxHashMap<u128, (Vec<QuadCurve>, bool)> = FxHashMap::default();
            let mut out_pages = Vec::with_capacity(end - start);

            for i in start..end {
                let page = &pages[i];
                let (pw, ph) = page.render_dimensions();
                let mut ctx = HayroContext::new(
                    page.initial_transform(true).to_kurbo(),
                    Rect::new(0.0, 0.0, pw as f64, ph as f64),
                    &cache,
                    local_pdf.xref(),
                    settings.clone(),
                );
                let mut dev = PageDevice::new(i as u32, pw, ph, &mut unique_shapes);
                interpret_page(page, &mut ctx, &mut dev);
                let lines = dev.build_line_silhouettes();
                out_pages.push(PageExtract {
                    page_index: i as u32,
                    width: pw,
                    height: ph,
                    glyphs: dev.glyphs,
                    rects: dev.rects,
                    lines,
                    rasters: dev.rasters,
                    text: dev.text,
                    unicode_count: dev.unicode_count,
                });
            }
            WorkerResult {
                pages: out_pages,
                unique_shapes,
            }
        })
        .collect();

    let extract_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    let t_pack = Instant::now();

    // Merge unique shapes & pack Slug Curve/Band textures.
    let mut atlas = SlugAtlas::new();
    let mut key_to_id: FxHashMap<u128, u32> = FxHashMap::default();
    for w in &workers {
        for (&key, (quads, even_odd)) in &w.unique_shapes {
            if !key_to_id.contains_key(&key) {
                let gid = atlas.pack_curves(quads, *even_odd)?;
                key_to_id.insert(key, gid);
            }
        }
    }
    atlas.finalize_non_empty();
    atlas.validate()?;

    // Flatten pages in order.
    let mut all_pages: Vec<PageExtract> = Vec::with_capacity(total_pages);
    for w in workers {
        all_pages.extend(w.pages);
    }
    all_pages.sort_unstable_by_key(|p| p.page_index);

    // Spatial book-wall layout:
    // For multi-chapter books (e.g. Stacks Project 119 chapters / 7,692 pages), arrange
    // chapters across a balanced multi-column gallery wall (~16:10 aspect ratio) so the
    // full-board overview fills a widescreen display edge-to-edge while every chapter stays
    // an intact horizontal block with its own header!
    let page_gap_x = 30.0f64;
    let page_gap_y = 44.0f64;
    let chapter_header_h = 96.0f64;
    let chapter_gap_y = 120.0f64;
    let part_gap_y = 220.0f64;
    let wall_col_gap_x = 720.0f64;

    let (num_wall_cols, max_cols) = if chapters_info.len() >= 24 && total_pages >= 400 {
        // Large multi-chapter books (e.g. Stacks Project / Math Academy Way): 5 balanced columns.
        (5usize, (cols_per_row.min(24)).max(10) as usize)
    } else if chapters_info.len() >= 10 && total_pages >= 500 {
        (4usize, (cols_per_row.min(20)).max(10) as usize)
    } else if chapters_info.len() >= 8 && total_pages >= 160 {
        (3usize, (cols_per_row.min(18)).max(10) as usize)
    } else if chapters_info.len() >= 4 && total_pages >= 70 {
        (2usize, (cols_per_row.min(16)).max(8) as usize)
    } else {
        (1usize, cols_per_row.max(1) as usize)
    };

    let mut strings_buf: Vec<u8> = Vec::new();
    let mut intern_str = |s: &str| -> (u32, u32) {
        let off = strings_buf.len() as u32;
        strings_buf.extend_from_slice(s.as_bytes());
        (off, s.len() as u32)
    };

    let mut chapter_records: Vec<ChapterRecord> = Vec::with_capacity(chapters_info.len());
    let mut page_records: Vec<PageRecord> = Vec::with_capacity(total_pages);
    let mut glyph_instances: Vec<GlyphInstance> = Vec::new();
    let mut rect_instances: Vec<RectInstance> = Vec::new();
    let mut line_rects: Vec<LineRect> = Vec::new();
    let mut raster_regions: Vec<RasterRegion> = Vec::new();
    let mut page_text_spans: Vec<PageTextSpan> = Vec::with_capacity(total_pages);
    let mut page_text_blob: Vec<u8> = Vec::new();
    let mut total_unicode_chars = 0u64;

    // Pre-reserve approximate capacities.
    let total_g: usize = all_pages.iter().map(|p| p.glyphs.len()).sum();
    let total_r: usize = all_pages.iter().map(|p| p.rects.len()).sum();
    let total_l: usize = all_pages.iter().map(|p| p.lines.len()).sum();
    glyph_instances.reserve(total_g);
    rect_instances.reserve(total_r);
    line_rects.reserve(total_l);

    // Pre-compute each chapter's height so we split chapters sequentially into balanced wall columns
    // (reading order top-to-bottom within column 1, then column 2, then column 3!).
    let ch_est_heights: Vec<f64> = chapters_info
        .iter()
        .map(|ch| {
            let rows = (ch.page_count as usize).div_ceil(max_cols).max(1) as f64;
            let avg_h = all_pages
                .get(ch.first_page as usize)
                .map(|p| p.height as f64)
                .unwrap_or(792.0);
            chapter_header_h + rows * avg_h + (rows - 1.0) * page_gap_y + chapter_gap_y
        })
        .collect();
    let total_est_h: f64 = ch_est_heights.iter().sum();
    let target_col_h = total_est_h / (num_wall_cols as f64);

    let mut ch_wall_col: Vec<usize> = Vec::with_capacity(chapters_info.len());
    let mut cur_col = 0usize;
    let mut acc_h = 0.0f64;
    for (ci, &eh) in ch_est_heights.iter().enumerate() {
        if cur_col + 1 < num_wall_cols && acc_h > 0.0 && acc_h + eh * 0.5 > target_col_h {
            // Prefer breaking cleanly between chapters (even better at Part boundaries if close).
            cur_col += 1;
            acc_h = 0.0;
        }
        ch_wall_col.push(cur_col);
        acc_h += eh;
        let _ = ci;
    }

    // Compute exact column widths first (using max page width * max_cols).
    let sample_pw = all_pages.first().map(|p| p.width as f64).unwrap_or(612.0);
    let col_stride_x = (max_cols as f64) * (sample_pw + page_gap_x) - page_gap_x + wall_col_gap_x;

    // Map each page to its chapter & compute exact world coordinates.
    let mut page_world: Vec<(f64, f64, u32, bool)> = vec![(0.0, 0.0, 0, false); total_pages];
    let mut col_cursor_y = vec![0.0f64; num_wall_cols];
    let mut col_prev_part: Vec<Option<u32>> = vec![None; num_wall_cols];
    let mut world_max_x = 0.0f64;
    let mut world_max_y = 0.0f64;

    for (ci, ch) in chapters_info.iter().enumerate() {
        let wc = ch_wall_col[ci];
        let base_x = (wc as f64) * col_stride_x;
        if let Some(pp) = col_prev_part[wc]
            && pp != ch.part_index
        {
            col_cursor_y[wc] += part_gap_y;
        }
        col_prev_part[wc] = Some(ch.part_index);

        let ch_y = col_cursor_y[wc];
        col_cursor_y[wc] += chapter_header_h;

        let first = ch.first_page as usize;
        let end = ((ch.first_page + ch.page_count) as usize).min(total_pages);
        let mut row_x = 0.0f64;
        let mut row_h = 0.0f64;
        let mut col = 0usize;
        let mut ch_max_w = 0.0f64;

        for pi in first..end {
            let pw = all_pages[pi].width as f64;
            let ph = all_pages[pi].height as f64;
            if col >= max_cols {
                col_cursor_y[wc] += row_h + page_gap_y;
                row_x = 0.0;
                row_h = 0.0;
                col = 0;
            }
            page_world[pi] = (base_x + row_x, col_cursor_y[wc], ci as u32, pi == first);
            row_x += pw + page_gap_x;
            row_h = row_h.max(ph);
            ch_max_w = ch_max_w.max(row_x - page_gap_x);
            col += 1;
        }
        if col > 0 {
            col_cursor_y[wc] += row_h;
        }
        let ch_h = col_cursor_y[wc] - ch_y;
        world_max_x = world_max_x.max(base_x + ch_max_w);
        world_max_y = world_max_y.max(col_cursor_y[wc]);

        let (title_offset, title_len) = intern_str(&ch.title);
        let (part_offset, part_len) = intern_str(&ch.part_title);
        chapter_records.push(ChapterRecord {
            title_offset,
            title_len,
            part_offset,
            part_len,
            part_index: ch.part_index,
            chapter_index: ci as u32,
            first_page: ch.first_page,
            page_count: (end.saturating_sub(first)) as u32,
            world_x: base_x,
            world_y: ch_y,
            world_w: ch_max_w,
            world_h: ch_h,
        });

        col_cursor_y[wc] += chapter_gap_y;
    }

    // Emit flat arrays per page.
    for (pi, pe) in all_pages.into_iter().enumerate() {
        let (wx, wy, ch_idx, is_first) = page_world[pi];
        let glyph_start = glyph_instances.len() as u64;
        for rg in pe.glyphs {
            if let Some(&gid) = key_to_id.get(&rg.key) {
                glyph_instances.push(GlyphInstance {
                    mat: rg.mat,
                    origin: rg.origin,
                    glyph_id: gid,
                    rgba8: rg.rgba8,
                });
            }
        }
        let glyph_count = (glyph_instances.len() as u64 - glyph_start) as u32;

        let rect_start = rect_instances.len() as u32;
        rect_instances.extend(pe.rects);
        let rect_count = rect_instances.len() as u32 - rect_start;

        let line_start = line_rects.len() as u32;
        line_rects.extend(pe.lines);
        let line_count = line_rects.len() as u32 - line_start;

        let has_raster = !pe.rasters.is_empty();
        raster_regions.extend(pe.rasters);

        let text_off = page_text_blob.len() as u64;
        page_text_blob.extend_from_slice(pe.text.as_bytes());
        let text_len = pe.text.len() as u32;
        page_text_spans.push(PageTextSpan {
            offset: text_off,
            len: text_len,
            page_index: pe.page_index,
        });
        total_unicode_chars += pe.unicode_count;

        let mut flags = 0u32;
        if has_raster {
            flags |= PAGE_FLAG_HAS_RASTER;
        }
        if is_first {
            flags |= PAGE_FLAG_CHAPTER_START;
        }

        page_records.push(PageRecord {
            page_index: pe.page_index,
            chapter_index: ch_idx,
            width: pe.width,
            height: pe.height,
            world_x: wx,
            world_y: wy,
            glyph_start,
            glyph_count,
            rect_start,
            rect_count,
            line_start,
            line_count,
            flags,
        });
    }

    let pack_ms = t_pack.elapsed().as_secs_f64() * 1000.0;
    let t_write = Instant::now();

    // Compute 16 KiB-aligned section offsets for Apple Silicon zero-copy mmap -> Metal buffers.
    let chapters_bytes: &[u8] = bytemuck::cast_slice(&chapter_records);
    let pages_bytes: &[u8] = bytemuck::cast_slice(&page_records);
    let catalog_bytes: &[u8] = bytemuck::cast_slice(&atlas.catalog);
    let glyphs_bytes: &[u8] = bytemuck::cast_slice(&glyph_instances);
    let rects_bytes: &[u8] = bytemuck::cast_slice(&rect_instances);
    let lines_bytes: &[u8] = bytemuck::cast_slice(&line_rects);
    let rasters_bytes: &[u8] = bytemuck::cast_slice(&raster_regions);
    let curve_bytes: &[u8] = atlas.curve_bytes();
    let band_bytes: &[u8] = atlas.band_bytes();
    let spans_bytes: &[u8] = bytemuck::cast_slice(&page_text_spans);

    let mut cursor = align_up(size_of::<BoardHeader>() as u64, ALIGN_16K);
    let mut place = |len: usize| -> u64 {
        let off = cursor;
        cursor = align_up(cursor + (len as u64).max(16), ALIGN_16K);
        off
    };

    let chapters_offset = place(chapters_bytes.len());
    let pages_offset = place(pages_bytes.len());
    let glyph_catalog_offset = place(catalog_bytes.len());
    let glyph_instances_offset = place(glyphs_bytes.len());
    let rect_instances_offset = place(rects_bytes.len());
    let line_rects_offset = place(lines_bytes.len());
    let raster_regions_offset = place(rasters_bytes.len());
    let curve_tex_offset = place(curve_bytes.len());
    let band_tex_offset = place(band_bytes.len());
    let strings_offset = place(strings_buf.len());
    let page_text_spans_offset = place(spans_bytes.len());
    let page_text_offset = place(page_text_blob.len());
    let total_file_size = align_up(cursor, ALIGN_16K);

    let digest = Sha256::digest(&*raw);
    let mut source_sha256_prefix = [0u8; 16];
    source_sha256_prefix.copy_from_slice(&digest[..16]);

    let header = BoardHeader {
        magic: MAGIC,
        version: VERSION,
        flags: 0,
        chapter_count: chapter_records.len() as u32,
        page_count: page_records.len() as u32,
        glyph_catalog_count: atlas.catalog.len() as u32,
        raster_region_count: raster_regions.len() as u32,
        glyph_instance_count: glyph_instances.len() as u64,
        rect_instance_count: rect_instances.len() as u64,
        line_rect_count: line_rects.len() as u64,
        total_unicode_chars,
        curve_tex_width: CURVE_TEX_WIDTH,
        curve_tex_height: atlas.curve_tex_height(),
        band_tex_width: BAND_TEX_WIDTH,
        band_tex_height: atlas.band_tex_height(),
        world_min_x: 0.0,
        world_min_y: 0.0,
        world_max_x,
        world_max_y,
        chapters_offset,
        pages_offset,
        glyph_catalog_offset,
        glyph_instances_offset,
        rect_instances_offset,
        line_rects_offset,
        raster_regions_offset,
        curve_tex_offset,
        band_tex_offset,
        strings_offset,
        strings_len: strings_buf.len() as u64,
        page_text_spans_offset,
        page_text_offset,
        page_text_len: page_text_blob.len() as u64,
        source_sha256_prefix,
    };

    // Atomic write via unique exclusive temp file + rename (safe under concurrent writers and mmap readers).
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let parent_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("board");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut tmp_path = None;
    let mut tmp_file = None;
    for _ in 0..32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let cand = parent_dir.join(format!(".{stem}.{pid}.{nanos}.{seq}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&cand) {
            Ok(f) => {
                tmp_path = Some(cand);
                tmp_file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let tmp_path = tmp_path.ok_or_else(|| anyhow!("failed to allocate unique temp file"))?;
    let f = tmp_file.expect("temp file");

    let write_res: Result<()> = (|| {
        let mut w = BufWriter::with_capacity(4 * 1024 * 1024, f);
        let mut written = 0u64;
        let zeros = vec![0u8; ALIGN_16K as usize];

        let mut write_at = |offset: u64, data: &[u8]| -> Result<()> {
            assert!(offset >= written);
            let mut pad = offset - written;
            while pad > 0 {
                let n = (pad as usize).min(zeros.len());
                w.write_all(&zeros[..n])?;
                pad -= n as u64;
                written += n as u64;
            }
            if !data.is_empty() {
                w.write_all(data)?;
                written += data.len() as u64;
            }
            Ok(())
        };

        write_at(0, bytemuck::bytes_of(&header))?;
        write_at(chapters_offset, chapters_bytes)?;
        write_at(pages_offset, pages_bytes)?;
        write_at(glyph_catalog_offset, catalog_bytes)?;
        write_at(glyph_instances_offset, glyphs_bytes)?;
        write_at(rect_instances_offset, rects_bytes)?;
        write_at(line_rects_offset, lines_bytes)?;
        write_at(raster_regions_offset, rasters_bytes)?;
        write_at(curve_tex_offset, curve_bytes)?;
        write_at(band_tex_offset, band_bytes)?;
        write_at(strings_offset, &strings_buf)?;
        write_at(page_text_spans_offset, spans_bytes)?;
        write_at(page_text_offset, &page_text_blob)?;
        write_at(total_file_size, &[])?;
        w.flush()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp_path, out_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }

    let write_ms = t_write.elapsed().as_secs_f64() * 1000.0;

    Ok(BuildStats {
        pages: header.page_count,
        chapters: header.chapter_count,
        unique_glyphs: header.glyph_catalog_count,
        total_curves: atlas.total_curves,
        glyph_instances: header.glyph_instance_count,
        rect_instances: header.rect_instance_count,
        line_rects: header.line_rect_count,
        raster_regions: header.raster_region_count,
        total_unicode_chars: header.total_unicode_chars,
        curve_tex_dim: (header.curve_tex_width, header.curve_tex_height),
        band_tex_dim: (header.band_tex_width, header.band_tex_height),
        output_bytes: total_file_size,
        extract_ms,
        pack_ms,
        write_ms,
    })
}
