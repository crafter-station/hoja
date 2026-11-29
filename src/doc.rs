use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use image::RgbaImage;
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::layout::{
    CropBox, DocCrops, FitMode, NormRect, cluster_page_sizes, crop_groups, detect_content_crop,
    fitted_render_plan, resolve_doc_crops, select_crop_samples,
};
use crate::recolor::PixelRect;
use crate::setup::find_pdfium_lib;

pub struct RenderedPage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub image_rects: Vec<PixelRect>,
}

pub struct PdfEngine {
    pdfium: Pdfium,
}

impl PdfEngine {
    pub fn load() -> Result<Self> {
        let lib_path = find_pdfium_lib().ok_or_else(|| {
            anyhow!("libpdfium not found. Run `hoja setup` to install the pinned pdfium library.")
        })?;
        let bindings = Pdfium::bind_to_library(&lib_path)
            .with_context(|| format!("failed to load libpdfium from {}", lib_path.display()))?;
        Ok(Self {
            pdfium: Pdfium::new(bindings),
        })
    }

    pub fn open<'a>(&'a self, path: &Path, password: Option<&str>) -> Result<PdfDocument<'a>> {
        self.pdfium
            .load_pdf_from_file(path, password)
            .map_err(|err| map_open_error(err, path, password.is_some()))
    }
}

fn map_open_error(err: PdfiumError, path: &Path, had_password: bool) -> anyhow::Error {
    let display = crate::term_text::sanitize(&path.display().to_string(), 160);
    if matches!(
        err,
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)
    ) {
        return if had_password {
            anyhow!("incorrect password for {display}")
        } else {
            anyhow!(
                "{display} is password-protected. Re-run with --password <PASS> (or set HOJA_PDF_PASSWORD)."
            )
        };
    }
    anyhow!("failed to open PDF {display}: {err}")
}

pub fn page_dimensions_pt(doc: &PdfDocument<'_>) -> Vec<(f32, f32)> {
    let total = doc.pages().len();
    let mut dims = Vec::with_capacity(total.max(0) as usize);
    for index in 0..total {
        let (w, h) = doc
            .pages()
            .page_size(index)
            .map(|rect| (rect.width().value, rect.height().value))
            .or_else(|_| {
                doc.pages()
                    .get(index)
                    .map(|page| (page.width().value, page.height().value))
            })
            .unwrap_or((612.0, 792.0));
        let w = if w.is_finite() && w > 0.0 {
            w.max(1.0)
        } else {
            612.0
        };
        let h = if h.is_finite() && h > 0.0 {
            h.max(1.0)
        } else {
            792.0
        };
        dims.push((w, h));
    }
    dims
}

pub fn compute_doc_crops(doc: &PdfDocument<'_>) -> DocCrops {
    let dims = page_dimensions_pt(doc);
    let groups = crop_groups(&dims, &cluster_page_sizes(&dims, 0.03));
    let sample_indices = select_crop_samples(&groups, dims.len());

    let mut samples: Vec<(usize, Option<CropBox>)> = Vec::with_capacity(sample_indices.len());
    let mut force_full: Vec<usize> = Vec::new();
    for idx in sample_indices {
        let Ok(page) = doc.pages().get(idx as i32) else {
            continue;
        };
        let (page_w_pt, page_h_pt) = dims.get(idx).copied().unwrap_or((612.0, 792.0));
        let sample_h = ((240.0 * page_h_pt / page_w_pt.max(1.0)).round() as u32).max(1);
        let (sample_w, sample_h) = crate::layout::clamp_render_dims(240, sample_h);
        let config = PdfRenderConfig::new()
            .set_target_width(sample_w as i32)
            .set_target_height(sample_h as i32)
            .use_lcd_text_rendering(false);
        let Ok(bitmap) = page.render_with_config(&config) else {
            continue;
        };
        let Ok(dyn_img) = bitmap.as_image() else {
            continue;
        };
        let rgba = dyn_img.to_rgba8();
        let (crop, full) = sample_crop(rgba.as_raw(), rgba.width(), rgba.height());
        if full {
            force_full.push(idx);
        }
        samples.push((idx, crop));
    }

    let mut crops = resolve_doc_crops(&dims, &samples);
    for idx in force_full {
        crops.set_page(idx, CropBox::full());
    }
    crops
}

fn sample_crop(rgba: &[u8], width: u32, height: u32) -> (Option<CropBox>, bool) {
    if crate::recolor::analyze_page(rgba, width, height).tone
        != crate::recolor::PageTone::LightPaper
    {
        return (None, true);
    }
    (detect_content_crop(rgba, width, height), false)
}

pub fn render_page_fitted(
    doc: &PdfDocument<'_>,
    page_index: i32,
    view_w_px: u32,
    view_h_px: u32,
    crop: CropBox,
    fit_mode: FitMode,
    zoom: f32,
) -> Result<RenderedPage> {
    let page = doc
        .pages()
        .get(page_index)
        .with_context(|| format!("page {} out of range", page_index + 1))?;

    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let plan = fitted_render_plan(
        page_w_pt, page_h_pt, crop, view_w_px, view_h_px, fit_mode, zoom,
    );
    let config = PdfRenderConfig::new()
        .set_target_width(plan.full_w as i32)
        .set_target_height(plan.full_h as i32)
        .use_lcd_text_rendering(false);

    let bitmap = page
        .render_with_config(&config)
        .with_context(|| format!("failed to render page {}", page_index + 1))?;

    let img = bitmap.as_image()?.to_rgba8();
    let w = img.width();
    let h = img.height();

    let mut image_rects = Vec::new();
    collect_image_rects(
        page.objects().iter(),
        page_w_pt,
        page_h_pt,
        w,
        h,
        &mut image_rects,
    );

    let cx0 = ((crop.left * w as f32).floor() as u32).min(w.saturating_sub(1));
    let cy0 = ((crop.top * h as f32).floor() as u32).min(h.saturating_sub(1));
    let cx1 = ((crop.right * w as f32).ceil() as u32).clamp(cx0 + 1, w);
    let cy1 = ((crop.bottom * h as f32).ceil() as u32).clamp(cy0 + 1, h);
    let cw = cx1 - cx0;
    let ch = cy1 - cy0;

    if cx0 == 0 && cy0 == 0 && cw == w && ch == h {
        return Ok(RenderedPage {
            rgba: img.into_raw(),
            width: w,
            height: h,
            image_rects,
        });
    }

    let raw = img.into_raw();
    let mut cropped = vec![0u8; (cw as usize) * (ch as usize) * 4];
    for row in 0..ch {
        let src_start = (((cy0 + row) as usize) * (w as usize) + (cx0 as usize)) * 4;
        let dst_start = (row as usize) * (cw as usize) * 4;
        let len = (cw as usize) * 4;
        cropped[dst_start..dst_start + len].copy_from_slice(&raw[src_start..src_start + len]);
    }

    let shifted_rects = image_rects
        .into_iter()
        .filter_map(|r| {
            let rx0 = r.x.max(cx0);
            let ry0 = r.y.max(cy0);
            let rx1 = r.x.saturating_add(r.w).min(cx1);
            let ry1 = r.y.saturating_add(r.h).min(cy1);
            if rx1 > rx0 && ry1 > ry0 {
                Some(PixelRect {
                    x: rx0 - cx0,
                    y: ry0 - cy0,
                    w: rx1 - rx0,
                    h: ry1 - ry0,
                })
            } else {
                None
            }
        })
        .collect();

    Ok(RenderedPage {
        rgba: cropped,
        width: cw,
        height: ch,
        image_rects: shifted_rects,
    })
}

pub fn extract_page_text(doc: &PdfDocument<'_>, page_index: i32) -> Result<String> {
    let page = doc
        .pages()
        .get(page_index)
        .with_context(|| format!("page {} out of range", page_index + 1))?;
    let text = page
        .text()
        .with_context(|| format!("failed to read text layer on page {}", page_index + 1))?;
    Ok(text.all())
}

pub fn extract_text_in_cropped_rect(
    doc: &PdfDocument<'_>,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    rect: PixelRect,
) -> Result<String> {
    let page = doc
        .pages()
        .get(page_index)
        .with_context(|| format!("page {} out of range", page_index + 1))?;

    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let cw = cropped_w.max(1) as f32;
    let ch = cropped_h.max(1) as f32;

    let norm_x0 = crop.left + (rect.x as f32 / cw) * crop.width_frac();
    let norm_x1 = crop.left + ((rect.x + rect.w) as f32 / cw) * crop.width_frac();
    let norm_y0 = crop.top + (rect.y as f32 / ch) * crop.height_frac();
    let norm_y1 = crop.top + ((rect.y + rect.h) as f32 / ch) * crop.height_frac();

    let left_pt = (norm_x0 * page_w_pt).clamp(0.0, page_w_pt);
    let right_pt = (norm_x1 * page_w_pt).clamp(left_pt, page_w_pt);
    let top_pt = ((1.0 - norm_y0) * page_h_pt).clamp(0.0, page_h_pt);
    let bottom_pt = ((1.0 - norm_y1) * page_h_pt).clamp(0.0, top_pt);

    let pdf_rect = PdfRect::new(
        PdfPoints::new(bottom_pt),
        PdfPoints::new(left_pt),
        PdfPoints::new(top_pt),
        PdfPoints::new(right_pt),
    );
    let text = page
        .text()
        .with_context(|| format!("failed to read text layer on page {}", page_index + 1))?;
    Ok(text.inside_rect(pdf_rect))
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextSelection {
    pub rects: Vec<NormRect>,
    pub quote: String,
}

const MIN_LINE_DIM: f32 = 1e-4;
const MERGE_VERTICAL_OVERLAP: f32 = 0.45;
const MERGE_HORIZONTAL_GAP: f32 = 0.035;
const LINE_PAD_Y: f32 = 0.0015;

fn union_rect(a: NormRect, b: NormRect) -> NormRect {
    NormRect {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

pub fn merge_line_rects(mut rects: Vec<NormRect>) -> Vec<NormRect> {
    rects.retain(|r| r.x1 - r.x0 >= MIN_LINE_DIM && r.y1 - r.y0 >= MIN_LINE_DIM);
    let mut merged: Vec<NormRect> = Vec::with_capacity(rects.len());
    for rect in rects {
        if let Some(last) = merged.last_mut() {
            let overlap = last.y1.min(rect.y1) - last.y0.max(rect.y0);
            let min_h = (last.y1 - last.y0).min(rect.y1 - rect.y0);
            let same_line = overlap >= MERGE_VERTICAL_OVERLAP * min_h
                && rect.x0 <= last.x1 + MERGE_HORIZONTAL_GAP
                && rect.x1 >= last.x0 - MERGE_HORIZONTAL_GAP;
            if same_line {
                *last = union_rect(*last, rect);
                continue;
            }
        }
        merged.push(rect);
    }
    merged
        .into_iter()
        .filter_map(|r| NormRect::new_clamped(r.x0, r.y0 - LINE_PAD_Y, r.x1, r.y1 + LINE_PAD_Y))
        .collect()
}

pub fn bounding_norm_rect(rects: &[NormRect]) -> Option<NormRect> {
    let (first, rest) = rects.split_first()?;
    Some(rest.iter().fold(*first, |acc, r| union_rect(acc, *r)))
}

fn char_near<'a>(
    chars: &'a PdfPageTextChars<'_>,
    x: PdfPoints,
    y: PdfPoints,
) -> Option<PdfPageTextChar<'a>> {
    if let Some(found) = chars.get_char_near_point(x, PdfPoints::new(24.0), y, PdfPoints::new(16.0))
    {
        return Some(found);
    }
    chars.get_char_near_point(x, PdfPoints::new(48.0), y, PdfPoints::new(28.0))
}

pub fn select_text_between_cropped_pixels(
    doc: &PdfDocument<'_>,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    start_px: (u32, u32),
    end_px: (u32, u32),
) -> Option<TextSelection> {
    let page = doc.pages().get(page_index).ok()?;
    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let cw = cropped_w.max(1) as f32;
    let ch = cropped_h.max(1) as f32;

    let to_point = |(px, py): (u32, u32)| {
        let norm_x = crop.left + (px as f32 / cw) * crop.width_frac();
        let norm_y = crop.top + (py as f32 / ch) * crop.height_frac();
        (
            PdfPoints::new((norm_x * page_w_pt).clamp(0.0, page_w_pt)),
            PdfPoints::new(((1.0 - norm_y) * page_h_pt).clamp(0.0, page_h_pt)),
        )
    };
    let (start_x, start_y) = to_point(start_px);
    let (end_x, end_y) = to_point(end_px);

    let text = page.text().ok()?;
    let chars = text.chars();
    if chars.is_empty() {
        return None;
    }

    let start_char = char_near(&chars, start_x, start_y)?;
    let end_char = char_near(&chars, end_x, end_y)?;

    let lo = start_char.index().min(end_char.index());
    let hi = start_char.index().max(end_char.index());
    let count = hi - lo + 1;

    let mut quote = String::with_capacity(count);
    for idx in lo..=hi {
        let Some(ch) = chars.get(idx).ok().and_then(|c| c.unicode_char()) else {
            continue;
        };
        match ch {
            '\r' | '\n' => {
                if !quote.is_empty() && !quote.ends_with(' ') {
                    quote.push(' ');
                }
            }
            _ => quote.push(ch),
        }
    }

    let mut rects = Vec::new();
    for seg in text.segments_subset(lo, count).iter() {
        let bounds = seg.bounds();
        let Some(rect) = NormRect::new_clamped(
            bounds.left().value / page_w_pt,
            1.0 - bounds.top().value / page_h_pt,
            bounds.right().value / page_w_pt,
            1.0 - bounds.bottom().value / page_h_pt,
        ) else {
            continue;
        };
        if rect.x1 - rect.x0 < MIN_LINE_DIM || rect.y1 - rect.y0 < MIN_LINE_DIM {
            continue;
        }
        rects.push(rect);
    }
    if rects.is_empty() {
        return None;
    }

    Some(TextSelection {
        rects: merge_line_rects(rects),
        quote: quote.trim().to_string(),
    })
}

pub fn render_region_paper_2x(
    doc: &PdfDocument<'_>,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    rect: PixelRect,
) -> Result<RgbaImage> {
    let page = doc
        .pages()
        .get(page_index)
        .with_context(|| format!("page {} out of range", page_index + 1))?;

    let cw = cropped_w.max(1) as f32;
    let ch = cropped_h.max(1) as f32;

    let norm_x0 = (crop.left + (rect.x as f32 / cw) * crop.width_frac()).clamp(0.0, 1.0);
    let norm_x1 =
        (crop.left + ((rect.x + rect.w) as f32 / cw) * crop.width_frac()).clamp(norm_x0, 1.0);
    let norm_y0 = (crop.top + (rect.y as f32 / ch) * crop.height_frac()).clamp(0.0, 1.0);
    let norm_y1 =
        (crop.top + ((rect.y + rect.h) as f32 / ch) * crop.height_frac()).clamp(norm_y0, 1.0);

    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let target_full_w =
        (((cropped_w as f32 / crop.width_frac()) * 2.0).round() as u32).clamp(800, 3600);
    let target_full_h = ((target_full_w as f32 * page_h_pt / page_w_pt).round() as u32).max(1);
    let (target_full_w, target_full_h) =
        crate::layout::clamp_render_dims(target_full_w, target_full_h);
    let config = PdfRenderConfig::new()
        .set_target_width(target_full_w as i32)
        .set_target_height(target_full_h as i32)
        .use_lcd_text_rendering(false);
    let bitmap = page
        .render_with_config(&config)
        .with_context(|| format!("failed to render page {}", page_index + 1))?;
    let full_img = bitmap.as_image()?.to_rgba8();
    let fw = full_img.width();
    let fh = full_img.height();

    let x0 = ((norm_x0 * fw as f32).floor() as u32).min(fw.saturating_sub(1));
    let y0 = ((norm_y0 * fh as f32).floor() as u32).min(fh.saturating_sub(1));
    let x1 = ((norm_x1 * fw as f32).ceil() as u32).clamp(x0 + 1, fw);
    let y1 = ((norm_y1 * fh as f32).ceil() as u32).clamp(y0 + 1, fh);

    Ok(image::imageops::crop_imm(&full_img, x0, y0, x1 - x0, y1 - y0).to_image())
}

pub fn export_page_png(
    doc: &PdfDocument<'_>,
    page_index: i32,
    width_px: u32,
    out_path: &Path,
) -> Result<()> {
    let page = doc
        .pages()
        .get(page_index)
        .with_context(|| format!("page {} out of range", page_index + 1))?;
    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let target_w = width_px.clamp(200, 4096);
    let target_h = ((target_w as f32 * page_h_pt / page_w_pt).round() as u32).max(1);
    let (target_w, target_h) = crate::layout::clamp_render_dims(target_w, target_h);
    let config = PdfRenderConfig::new()
        .set_target_width(target_w as i32)
        .set_target_height(target_h as i32)
        .use_lcd_text_rendering(false);
    let bitmap = page
        .render_with_config(&config)
        .with_context(|| format!("failed to render page {}", page_index + 1))?;
    let img = bitmap.as_image()?.to_rgba8();
    img.save(out_path)
        .with_context(|| format!("failed to write {}", out_path.display()))?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub page_index: i32,
    pub norm_x0: f32,
    pub norm_y0: f32,
    pub norm_x1: f32,
    pub norm_y1: f32,
}

impl SearchHit {
    pub fn rect(&self) -> NormRect {
        NormRect {
            x0: self.norm_x0,
            y0: self.norm_y0,
            x1: self.norm_x1,
            y1: self.norm_y1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineEntry {
    pub title: String,
    pub page_index: i32,
    pub depth: usize,
}

pub fn search_document(doc: &PdfDocument<'_>, query: &str) -> Vec<SearchHit> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let options = PdfSearchOptions::new().match_case(false);
    let mut hits = Vec::new();
    let total = doc.pages().len();

    for page_index in 0..total {
        let Ok(page) = doc.pages().get(page_index) else {
            continue;
        };
        let page_w = page.width().value.max(1.0);
        let page_h = page.height().value.max(1.0);
        let Ok(text) = page.text() else {
            continue;
        };
        let Ok(search) = text.search(trimmed, &options) else {
            continue;
        };
        for segments in search.iter(PdfSearchDirection::SearchForward) {
            let mut left = f32::MAX;
            let mut right = f32::MIN;
            let mut bottom = f32::MAX;
            let mut top = f32::MIN;
            let mut any = false;
            for seg in segments.iter() {
                let b = seg.bounds();
                left = left.min(b.left().value);
                right = right.max(b.right().value);
                bottom = bottom.min(b.bottom().value);
                top = top.max(b.top().value);
                any = true;
            }
            if any && right > left && top > bottom {
                hits.push(SearchHit {
                    page_index,
                    norm_x0: (left / page_w).clamp(0.0, 1.0),
                    norm_x1: (right / page_w).clamp(0.0, 1.0),
                    norm_y0: (1.0 - top / page_h).clamp(0.0, 1.0),
                    norm_y1: (1.0 - bottom / page_h).clamp(0.0, 1.0),
                });
            }
        }
    }

    hits
}

const MAX_BOOKMARKS: usize = 10_000;
const MAX_BOOKMARK_DEPTH: usize = 32;

pub fn extract_outline(doc: &PdfDocument<'_>) -> Vec<OutlineEntry> {
    let mut out = Vec::new();
    let Some(root) = doc.bookmarks().root() else {
        return out;
    };
    let mut stack: Vec<(PdfBookmark<'_>, usize)> = vec![(root, 0)];
    let mut visited = 0usize;
    while let Some((bookmark, depth)) = stack.pop() {
        if visited >= MAX_BOOKMARKS || out.len() >= MAX_BOOKMARKS {
            break;
        }
        visited += 1;

        let raw = bookmark.title().unwrap_or_default();
        let title = crate::term_text::sanitize(&raw, 200);
        if !title.is_empty()
            && let Some(dest) = bookmark.destination()
            && let Ok(page_index) = dest.page_index()
        {
            out.push(OutlineEntry {
                title,
                page_index,
                depth,
            });
        }

        if let Some(sibling) = bookmark.next_sibling() {
            stack.push((sibling, depth));
        }
        if depth < MAX_BOOKMARK_DEPTH
            && let Some(child) = bookmark.first_child()
        {
            stack.push((child, depth + 1));
        }
    }
    out
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct TextMatch {
    pub page: i32,
    pub rects: Vec<NormRect>,
    pub quote: String,
    pub context: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum MatchError {
    PageOutOfRange { page: i32, total: i32 },
    EmptyNeedle,
    NoMatch { candidates: Vec<(i32, String)> },
    Ambiguous { matches: Vec<TextMatch> },
}

impl std::fmt::Display for MatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PageOutOfRange { page, total } => {
                write!(
                    f,
                    "page {page} is out of range (document has {total} pages)"
                )
            }
            Self::EmptyNeedle => write!(f, "match text is empty after normalization"),
            Self::NoMatch { candidates } => {
                if candidates.is_empty() {
                    write!(f, "no match on the page")
                } else {
                    let hints: Vec<&str> =
                        candidates.iter().map(|(_, text)| text.as_str()).collect();
                    write!(
                        f,
                        "no match on the page; closest text: {}",
                        hints.join(" | ")
                    )
                }
            }
            Self::Ambiguous { matches } => write!(
                f,
                "{} matches on the page; pass --occurrence to pick one",
                matches.len()
            ),
        }
    }
}

impl std::error::Error for MatchError {}

const CONTEXT_CHARS: usize = 30;
const CANDIDATE_SNIPPET_CHARS: usize = 80;
const MAX_CANDIDATES: usize = 3;
const MIN_CANDIDATE_WORD_CHARS: usize = 3;

fn fold_char(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        '\u{2018}' | '\u{2019}' => "'",
        '\u{201C}' | '\u{201D}' => "\"",
        '\u{2013}' | '\u{2014}' => "-",
        '\u{00AD}' | '\u{200B}' | '\u{FEFF}' => "",
        _ => return None,
    })
}

fn push_normalized(out: &mut String, map: &mut Vec<usize>, ch: char, index: usize) {
    if ch.is_whitespace() {
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
            map.push(index);
        }
        return;
    }
    for lower in ch.to_lowercase() {
        out.push(lower);
        map.push(index);
    }
}

fn hyphen_join_resume(raw: &[(usize, char)], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < raw.len() && matches!(raw[j].1, ' ' | '\t') {
        j += 1;
    }
    if j >= raw.len() || !matches!(raw[j].1, '\r' | '\n') {
        return None;
    }
    while j < raw.len() && raw[j].1.is_whitespace() {
        j += 1;
    }
    if j < raw.len() && raw[j].1.is_alphabetic() {
        Some(j)
    } else {
        None
    }
}

pub fn normalize_char_stream(raw: &[(usize, char)]) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(raw.len());
    let mut map: Vec<usize> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let (index, ch) = raw[i];
        if ch == '-'
            && let Some(resume) = hyphen_join_resume(raw, i)
        {
            i = resume;
            continue;
        }
        i += 1;
        match fold_char(ch) {
            Some(folded) => {
                for folded_ch in folded.chars() {
                    push_normalized(&mut out, &mut map, folded_ch, index);
                }
            }
            None => push_normalized(&mut out, &mut map, ch, index),
        }
    }
    while out.ends_with(' ') {
        out.pop();
        map.pop();
    }
    (out, map)
}

pub fn normalize_needle(s: &str) -> String {
    let raw: Vec<(usize, char)> = s.chars().enumerate().collect();
    normalize_char_stream(&raw).0
}

fn collect_char_stream(chars: &PdfPageTextChars<'_>) -> Vec<(usize, char)> {
    chars
        .iter()
        .filter_map(|c| c.unicode_char().map(|ch| (c.index(), ch)))
        .collect()
}

fn find_all(hay: &[char], needle: &[char]) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    if needle.is_empty() || needle.len() > hay.len() {
        return hits;
    }
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == *needle {
            hits.push((i, i + needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    hits
}

fn find_from(hay: &[char], needle: &[char], start: usize) -> Option<(usize, usize)> {
    if needle.is_empty() || start >= hay.len() {
        return None;
    }
    hay[start..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| (start + offset, start + offset + needle.len()))
}

fn distinct_char_ranges(spans: &[(usize, usize)], orig: &[usize]) -> Vec<(usize, usize)> {
    let mut seen: Vec<(usize, usize)> = Vec::new();
    for &(start, end) in spans {
        let (Some(&lo), Some(&hi)) = (
            orig.get(start),
            end.checked_sub(1).and_then(|last| orig.get(last)),
        ) else {
            continue;
        };
        if seen.contains(&(lo, hi)) {
            continue;
        }
        seen.push((lo, hi));
    }
    seen
}

fn distinct_spans_with_range(
    spans: &[(usize, usize)],
    orig: &[usize],
) -> Vec<(usize, usize, usize)> {
    let mut seen: Vec<(usize, usize, usize)> = Vec::new();
    for &(start, end) in spans {
        let (Some(&lo), Some(&hi)) = (
            orig.get(start),
            end.checked_sub(1).and_then(|last| orig.get(last)),
        ) else {
            continue;
        };
        if seen
            .iter()
            .any(|&(seen_lo, seen_hi, _)| seen_lo == lo && seen_hi == hi)
        {
            continue;
        }
        seen.push((lo, hi, end));
    }
    seen
}

fn char_text(chars: &PdfPageTextChars<'_>, lo: usize, hi: usize) -> String {
    let mut out = String::new();
    for idx in lo..=hi {
        let Ok(ch) = chars.get(idx) else {
            continue;
        };
        let Some(ch) = ch.unicode_char() else {
            continue;
        };
        match ch {
            '\r' | '\n' => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

fn context_text(chars: &PdfPageTextChars<'_>, lo: usize, hi: usize) -> String {
    char_text(
        chars,
        lo.saturating_sub(CONTEXT_CHARS),
        hi.saturating_add(CONTEXT_CHARS),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_match_span(
    text: &PdfPageText<'_>,
    chars: &PdfPageTextChars<'_>,
    page_w_pt: f32,
    page_h_pt: f32,
    lo: usize,
    hi: usize,
    page: i32,
) -> Option<TextMatch> {
    if hi < lo {
        return None;
    }
    let count = hi - lo + 1;
    let mut rects = Vec::new();
    for seg in text.segments_subset(lo, count).iter() {
        let bounds = seg.bounds();
        let Some(rect) = NormRect::new_clamped(
            bounds.left().value / page_w_pt,
            1.0 - bounds.top().value / page_h_pt,
            bounds.right().value / page_w_pt,
            1.0 - bounds.bottom().value / page_h_pt,
        ) else {
            continue;
        };
        if rect.x1 - rect.x0 < MIN_LINE_DIM || rect.y1 - rect.y0 < MIN_LINE_DIM {
            continue;
        }
        rects.push(rect);
    }
    let rects = merge_line_rects(rects);
    if rects.is_empty() {
        return None;
    }
    let quote = char_text(chars, lo, hi);
    if quote.is_empty() {
        return None;
    }
    Some(TextMatch {
        page,
        rects,
        quote,
        context: context_text(chars, lo, hi),
    })
}

fn longest_word(chars: &[char]) -> Option<String> {
    let mut best: &[char] = &[];
    let mut start: Option<usize> = None;
    for (idx, ch) in chars.iter().enumerate() {
        if ch.is_alphabetic() {
            start.get_or_insert(idx);
        } else if let Some(begin) = start.take()
            && idx - begin > best.len()
        {
            best = &chars[begin..idx];
        }
    }
    if let Some(begin) = start
        && chars.len() - begin > best.len()
    {
        best = &chars[begin..];
    }
    if best.len() < MIN_CANDIDATE_WORD_CHARS {
        return None;
    }
    Some(best.iter().collect())
}

fn page_candidates(
    chars: &PdfPageTextChars<'_>,
    orig: &[usize],
    hay: &[char],
    needle: &[char],
    page: i32,
) -> Vec<(i32, String)> {
    let Some(word) = longest_word(needle) else {
        return Vec::new();
    };
    let probe: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    for (start, end) in find_all(hay, &probe).into_iter().take(MAX_CANDIDATES) {
        let (Some(lo), Some(hi)) = (
            orig.get(start).copied(),
            orig.get(end.saturating_sub(1)).copied(),
        ) else {
            continue;
        };
        let snippet: String = char_text(
            chars,
            lo.saturating_sub(CONTEXT_CHARS),
            hi.saturating_add(CONTEXT_CHARS),
        )
        .chars()
        .take(CANDIDATE_SNIPPET_CHARS)
        .collect();
        if !snippet.is_empty() {
            out.push((page, snippet));
        }
    }
    out
}

#[allow(dead_code)]
pub fn resolve_text_match(
    doc: &PdfDocument<'_>,
    page_1based: i32,
    needle: &str,
    occurrence: Option<usize>,
    all: bool,
) -> Result<Vec<TextMatch>, MatchError> {
    let total = doc.pages().len().max(0);
    if page_1based < 1 || page_1based > total {
        return Err(MatchError::PageOutOfRange {
            page: page_1based,
            total,
        });
    }
    let norm_needle: Vec<char> = normalize_needle(needle).chars().collect();
    if norm_needle.is_empty() {
        return Err(MatchError::EmptyNeedle);
    }
    let page_index = page_1based - 1;
    let page = doc
        .pages()
        .get(page_index)
        .map_err(|_| MatchError::PageOutOfRange {
            page: page_1based,
            total,
        })?;
    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let Ok(text) = page.text() else {
        return Err(MatchError::NoMatch {
            candidates: Vec::new(),
        });
    };
    let chars = text.chars();
    let raw = collect_char_stream(&chars);
    let (norm_haystack, orig) = normalize_char_stream(&raw);
    let hay: Vec<char> = norm_haystack.chars().collect();

    let mut matches = Vec::new();
    let spans = find_all(&hay, &norm_needle);
    for (lo, hi) in distinct_char_ranges(&spans, &orig) {
        if let Some(found) =
            build_match_span(&text, &chars, page_w_pt, page_h_pt, lo, hi, page_index)
        {
            matches.push(found);
        }
    }

    if matches.is_empty() {
        return Err(MatchError::NoMatch {
            candidates: page_candidates(&chars, &orig, &hay, &norm_needle, page_index),
        });
    }

    if let Some(k) = occurrence {
        if k >= 1 && k <= matches.len() {
            return Ok(vec![matches[k - 1].clone()]);
        }
        let candidates = matches
            .iter()
            .take(MAX_CANDIDATES)
            .map(|m| {
                (
                    m.page,
                    m.quote.chars().take(CANDIDATE_SNIPPET_CHARS).collect(),
                )
            })
            .collect();
        return Err(MatchError::NoMatch { candidates });
    }

    if matches.len() > 1 && !all {
        return Err(MatchError::Ambiguous { matches });
    }

    Ok(matches)
}

#[allow(dead_code)]
pub fn resolve_text_span(
    doc: &PdfDocument<'_>,
    page_1based: i32,
    from_needle: &str,
    to_needle: &str,
) -> Result<TextMatch, MatchError> {
    let total = doc.pages().len().max(0);
    if page_1based < 1 || page_1based > total {
        return Err(MatchError::PageOutOfRange {
            page: page_1based,
            total,
        });
    }
    let from: Vec<char> = normalize_needle(from_needle).chars().collect();
    let to: Vec<char> = normalize_needle(to_needle).chars().collect();
    if from.is_empty() || to.is_empty() {
        return Err(MatchError::EmptyNeedle);
    }
    let page_index = page_1based - 1;
    let page = doc
        .pages()
        .get(page_index)
        .map_err(|_| MatchError::PageOutOfRange {
            page: page_1based,
            total,
        })?;
    let page_w_pt = page.width().value.max(1.0);
    let page_h_pt = page.height().value.max(1.0);
    let Ok(text) = page.text() else {
        return Err(MatchError::NoMatch {
            candidates: Vec::new(),
        });
    };
    let chars = text.chars();
    let raw = collect_char_stream(&chars);
    let (norm_haystack, orig) = normalize_char_stream(&raw);
    let hay: Vec<char> = norm_haystack.chars().collect();

    let from_spans = find_all(&hay, &from);
    let from_starts = distinct_spans_with_range(&from_spans, &orig);
    if from_starts.is_empty() {
        return Err(MatchError::NoMatch {
            candidates: page_candidates(&chars, &orig, &hay, &from, page_index),
        });
    }
    if from_starts.len() > 1 {
        let matches = from_starts
            .iter()
            .filter_map(|&(lo, hi, _)| {
                build_match_span(&text, &chars, page_w_pt, page_h_pt, lo, hi, page_index)
            })
            .collect();
        return Err(MatchError::Ambiguous { matches });
    }

    let (from_lo, _, from_norm_end) = from_starts[0];
    let Some((_, to_end)) = find_from(&hay, &to, from_norm_end) else {
        return Err(MatchError::NoMatch {
            candidates: page_candidates(&chars, &orig, &hay, &to, page_index),
        });
    };

    let Some(hi) = orig.get(to_end.saturating_sub(1)).copied() else {
        return Err(MatchError::NoMatch {
            candidates: Vec::new(),
        });
    };
    build_match_span(&text, &chars, page_w_pt, page_h_pt, from_lo, hi, page_index).ok_or(
        MatchError::NoMatch {
            candidates: Vec::new(),
        },
    )
}

const DOC_META_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DocMetaCache {
    version: u32,
    crops: Vec<[f32; 4]>,
    outline: Vec<OutlineEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

fn is_generic_title(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.chars().count() < 3 {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("arxiv:")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.ends_with(".pdf")
        || lower.ends_with(".tex")
        || lower.ends_with(".dvi")
        || lower.ends_with(".docx")
        || lower.ends_with(".ps")
    {
        return true;
    }
    if matches!(
        lower.as_str(),
        "untitled" | "document" | "presentation" | "slide" | "slides" | "paper" | "draft"
    ) || lower.starts_with("microsoft word")
        || lower.starts_with("powerpoint")
        || lower.starts_with("latex")
    {
        return true;
    }
    let alpha_count = trimmed.chars().filter(|c| c.is_alphabetic()).count();
    alpha_count < 3
}

fn looks_like_frontmatter_noise(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if lower.contains("arxiv:")
        || lower.contains("http://")
        || lower.contains("https://")
        || lower.contains('@')
        || lower.contains("provided proper attribution")
        || lower.contains("hereby grants permission")
        || lower.contains("reproduce the tables")
        || lower.contains("preprint")
        || lower.contains("under review")
        || lower.contains("proceedings of")
        || lower.contains("copyright")
        || lower.contains("accepted at")
        || lower.contains("submitted to")
    {
        return true;
    }
    let alpha = line.chars().filter(|c| c.is_alphabetic()).count();
    alpha < 3
}

fn looks_like_author_or_section(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if lower == "abstract"
        || lower.starts_with("1 introduction")
        || lower.starts_with("1. introduction")
        || lower.contains("university")
        || lower.contains("institute")
        || lower.contains("department")
        || lower.contains("laboratory")
        || lower.contains("deepmind")
        || lower.contains("google")
        || lower.contains("openai")
        || lower.contains("anthropic")
        || lower.contains("microsoft")
        || lower.contains("meta ai")
        || lower.contains('@')
        || line.contains('*')
        || line.contains('†')
        || line.contains('‡')
    {
        return true;
    }
    // Common short "First Last" author line (2-3 capitalized words with no colon or lowercase connector)
    let words: Vec<&str> = line.split_whitespace().collect();
    (2..=3).contains(&words.len())
        && !line.contains(':')
        && words.iter().all(|w| {
            let mut chars = w.chars();
            chars.next().is_some_and(|c| c.is_uppercase())
                && chars.all(|c| c.is_alphabetic() || c == '.' || c == '-')
        })
}

fn extract_largest_font_title(doc: &PdfDocument<'_>) -> Option<String> {
    let page = doc.pages().get(0).ok()?;
    let page_w = page.width().value.max(1.0);
    let page_h = page.height().value.max(1.0);
    let text = page.text().ok()?;
    let chars = text.chars();
    let count = chars.len().min(900);

    let mut items: Vec<(char, f32)> = Vec::with_capacity(count);
    let mut max_font = 0.0f32;
    for idx in 0..count {
        let Ok(ch) = chars.get(idx) else {
            continue;
        };
        let Some(unicode) = ch.unicode_char() else {
            continue;
        };
        let font = ch.scaled_font_size().value;
        let in_top_region = ch
            .loose_bounds()
            .map(|b| b.top().value >= page_h * 0.40 && b.left().value >= page_w * 0.05)
            .unwrap_or(true);
        if in_top_region && unicode.is_alphanumeric() && font.is_finite() && font > max_font {
            max_font = font;
        }
        items.push((unicode, if in_top_region { font } else { 0.0 }));
    }

    if max_font < 11.0 {
        return None;
    }

    let threshold = max_font * 0.88;
    let mut buf = String::new();
    let mut started = false;
    let mut alpha_seen = 0usize;
    for (ch, font) in items {
        if ch == '\r' || ch == '\n' || ch.is_whitespace() {
            if started && !buf.ends_with(' ') {
                buf.push(' ');
            }
            continue;
        }
        if font >= threshold {
            started = true;
            if ch.is_alphabetic() {
                alpha_seen += 1;
            }
            buf.push(ch);
        } else if started && alpha_seen >= 3 {
            break;
        }
    }

    let cleaned = crate::term_text::sanitize(&buf, 96);
    if !is_generic_title(&cleaned) && !looks_like_frontmatter_noise(&cleaned) {
        Some(cleaned)
    } else {
        None
    }
}

pub fn extract_document_title(doc: &PdfDocument<'_>) -> Option<String> {
    if let Some(tag) = doc.metadata().get(PdfDocumentMetadataTagType::Title) {
        let cleaned = crate::term_text::sanitize(tag.value(), 96);
        if !is_generic_title(&cleaned) {
            return Some(cleaned);
        }
    }

    if let Some(title) = extract_largest_font_title(doc) {
        return Some(title);
    }

    let page1 = extract_page_text(doc, 0).ok()?;
    let lines: Vec<String> = page1
        .lines()
        .map(|line| crate::term_text::sanitize(line, 120))
        .filter(|line| !line.is_empty())
        .collect();

    for (idx, line) in lines.iter().enumerate().take(16) {
        if looks_like_frontmatter_noise(line) || looks_like_author_or_section(line) {
            continue;
        }
        let mut title = line.clone();
        if title.chars().count() < 75
            && !title.ends_with('.')
            && let Some(next) = lines.get(idx + 1)
            && !looks_like_frontmatter_noise(next)
            && !looks_like_author_or_section(next)
            && next.chars().count() < 75
        {
            title.push(' ');
            title.push_str(next);
        }
        let title = crate::term_text::sanitize(&title, 96);
        if !is_generic_title(&title) {
            return Some(title);
        }
    }
    None
}

pub fn cached_doc_title(path: &Path) -> Option<String> {
    let cache = doc_meta_cache_path(path)?;
    let raw = std::fs::read(cache).ok()?;
    let dto: DocMetaCache = serde_json::from_slice(&raw).ok()?;
    if dto.version != DOC_META_VERSION {
        return None;
    }
    dto.title.filter(|t| !is_generic_title(t))
}

fn doc_meta_cache_path(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    hasher.update(modified.as_nanos().to_le_bytes());
    hasher.update(meta.len().to_le_bytes());
    let digest = hasher.finalize();
    let mut key = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    Some(
        dirs::cache_dir()?
            .join("hoja")
            .join("meta")
            .join(format!("{key}.json")),
    )
}

fn read_doc_meta(
    path: &Path,
    total_pages: usize,
) -> Option<(DocCrops, Vec<OutlineEntry>, Option<String>)> {
    let raw = std::fs::read(path).ok()?;
    let dto: DocMetaCache = serde_json::from_slice(&raw).ok()?;
    if dto.version != DOC_META_VERSION || dto.crops.len() != total_pages {
        return None;
    }
    let mut crops = DocCrops::uniform(total_pages, CropBox::full());
    for (idx, rect) in dto.crops.iter().enumerate() {
        let [left, top, right, bottom] = *rect;
        if ![left, top, right, bottom].iter().all(|v| v.is_finite()) {
            continue;
        }
        let crop = CropBox {
            left: left.clamp(0.0, 1.0),
            top: top.clamp(0.0, 1.0),
            right: right.clamp(0.0, 1.0),
            bottom: bottom.clamp(0.0, 1.0),
        };
        if crop.right <= crop.left || crop.bottom <= crop.top {
            continue;
        }
        crops.set_page(idx, crop);
    }
    Some((crops, dto.outline, dto.title))
}

fn write_doc_meta(
    path: &Path,
    crops: &DocCrops,
    outline: &[OutlineEntry],
    title: Option<&str>,
) -> std::io::Result<()> {
    let Some(dir) = path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(dir)?;
    let dto = DocMetaCache {
        version: DOC_META_VERSION,
        crops: (0..crops.len())
            .map(|idx| {
                let crop = crops.for_page(idx as i32);
                [crop.left, crop.top, crop.right, crop.bottom]
            })
            .collect(),
        outline: outline.to_vec(),
        title: title.map(str::to_string),
    };
    let json = serde_json::to_vec(&dto).map_err(std::io::Error::other)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("meta.json");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, &json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[allow(dead_code)]
pub fn load_or_compute_doc_meta(
    path: &Path,
    doc: &PdfDocument<'_>,
) -> (DocCrops, Vec<OutlineEntry>) {
    let (crops, outline, _) = load_or_compute_doc_meta_with_title(path, doc);
    (crops, outline)
}

pub fn load_or_compute_doc_meta_with_title(
    path: &Path,
    doc: &PdfDocument<'_>,
) -> (DocCrops, Vec<OutlineEntry>, Option<String>) {
    let total = doc.pages().len().max(0) as usize;
    let cache_path = doc_meta_cache_path(path);
    if let Some(cache) = cache_path.as_deref()
        && let Some((crops, outline, cached_title)) = read_doc_meta(cache, total)
    {
        if cached_title.is_some() {
            return (crops, outline, cached_title);
        }
        let title = extract_document_title(doc);
        if title.is_some() {
            let _ = write_doc_meta(cache, &crops, &outline, title.as_deref());
        }
        return (crops, outline, title);
    }
    let crops = compute_doc_crops(doc);
    let outline = extract_outline(doc);
    let title = extract_document_title(doc);
    if let Some(cache) = cache_path.as_deref() {
        let _ = write_doc_meta(cache, &crops, &outline, title.as_deref());
    }
    (crops, outline, title)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Page(i32),
    Web(String),
    Mailto(String),
    Blocked(String),
}

fn valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

pub fn classify_uri(raw: &str) -> LinkTarget {
    let trimmed = raw.trim();
    if trimmed.len() > 2048 {
        return LinkTarget::Blocked("too-long".into());
    }
    if trimmed
        .chars()
        .any(|ch| ch <= '\u{20}' || ch == '\u{7f}' || !ch.is_ascii())
    {
        return LinkTarget::Blocked("invalid".into());
    }
    let Some(colon) = trimmed.find(':') else {
        return LinkTarget::Blocked("no-scheme".into());
    };
    let scheme = &trimmed[..colon];
    if !valid_scheme(scheme) {
        return LinkTarget::Blocked("no-scheme".into());
    }
    let rest = &trimmed[colon + 1..];
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let Some(after) = rest.strip_prefix("//") else {
                return LinkTarget::Blocked("invalid".into());
            };
            let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
            let authority = &after[..authority_end];
            if authority.is_empty() || authority.contains('@') {
                return LinkTarget::Blocked("invalid".into());
            }
            let host = if authority.starts_with('[') {
                match authority.find(']') {
                    Some(end) => &authority[..=end],
                    None => return LinkTarget::Blocked("invalid".into()),
                }
            } else {
                authority.split(':').next().unwrap_or("")
            };
            let host_ok = !host.trim_matches(['[', ']']).is_empty()
                && host.chars().all(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | ':' | '[' | ']')
                });
            if !host_ok {
                return LinkTarget::Blocked("invalid".into());
            }
            LinkTarget::Web(trimmed.to_string())
        }
        "mailto" => {
            if rest.is_empty() {
                LinkTarget::Blocked("invalid".into())
            } else {
                LinkTarget::Mailto(trimmed.to_string())
            }
        }
        other => LinkTarget::Blocked(other.to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn link_target_at_cropped_pixel(
    doc: &PdfDocument<'_>,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    px_x: u32,
    px_y: u32,
) -> Option<LinkTarget> {
    let page = doc.pages().get(page_index).ok()?;
    let page_w = page.width().value.max(1.0);
    let page_h = page.height().value.max(1.0);

    let norm_x = crop.left + (px_x as f32 / cropped_w.max(1) as f32) * crop.width_frac();
    let norm_y = crop.top + (px_y as f32 / cropped_h.max(1) as f32) * crop.height_frac();
    let pt_x = norm_x * page_w;
    let pt_y = (1.0 - norm_y) * page_h;

    for link in page.links().iter() {
        let Ok(rect) = link.rect() else {
            continue;
        };
        if pt_x < rect.left().value
            || pt_x > rect.right().value
            || pt_y < rect.bottom().value
            || pt_y > rect.top().value
        {
            continue;
        }
        if let Some(dest) = link.destination()
            && let Ok(target) = dest.page_index()
        {
            return Some(LinkTarget::Page(target));
        }
        let Some(action) = link.action() else {
            continue;
        };
        return match action {
            PdfAction::LocalDestination(dest) => dest
                .destination()
                .ok()
                .and_then(|dst| dst.page_index().ok())
                .map(LinkTarget::Page),
            PdfAction::Uri(uri) => uri.uri().ok().map(|value| classify_uri(&value)),
            PdfAction::RemoteDestination(_) => Some(LinkTarget::Blocked("remote-goto".into())),
            PdfAction::EmbeddedDestination(_) => Some(LinkTarget::Blocked("embedded".into())),
            PdfAction::Launch(_) => Some(LinkTarget::Blocked("launch".into())),
            PdfAction::Unsupported(_) => Some(LinkTarget::Blocked("unsupported".into())),
        };
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Affine2D {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine2D {
    const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn from_pdf_matrix(m: PdfMatrix) -> Self {
        Self {
            a: m.a(),
            b: m.b(),
            c: m.c(),
            d: m.d(),
            e: m.e(),
            f: m.f(),
        }
    }

    /// Returns a transform that applies `self` first, then `outer`.
    fn then(self, outer: Self) -> Self {
        Self {
            a: outer.a * self.a + outer.c * self.b,
            b: outer.b * self.a + outer.d * self.b,
            c: outer.a * self.c + outer.c * self.d,
            d: outer.b * self.c + outer.d * self.d,
            e: outer.a * self.e + outer.c * self.f + outer.e,
            f: outer.b * self.e + outer.d * self.f + outer.f,
        }
    }

    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    fn transform_bounds(
        self,
        left: f32,
        bottom: f32,
        right: f32,
        top: f32,
    ) -> (f32, f32, f32, f32) {
        let corners = [
            self.apply(left, bottom),
            self.apply(left, top),
            self.apply(right, bottom),
            self.apply(right, top),
        ];
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (x, y) in corners {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        (min_x, min_y, max_x, max_y)
    }
}

fn intersect_bounds(
    a: (f32, f32, f32, f32),
    b: (f32, f32, f32, f32),
) -> Option<(f32, f32, f32, f32)> {
    let left = a.0.max(b.0);
    let bottom = a.1.max(b.1);
    let right = a.2.min(b.2);
    let top = a.3.min(b.3);
    if right > left && top > bottom {
        Some((left, bottom, right, top))
    } else {
        None
    }
}

fn collect_image_rects<'a>(
    objects: impl Iterator<Item = PdfPageObject<'a>>,
    page_w_pt: f32,
    page_h_pt: f32,
    px_w: u32,
    px_h: u32,
    out: &mut Vec<PixelRect>,
) {
    collect_image_rects_transformed(
        objects,
        Affine2D::IDENTITY,
        (0.0, 0.0, page_w_pt, page_h_pt),
        page_w_pt,
        page_h_pt,
        px_w,
        px_h,
        0,
        out,
    );
}

fn intersect_clip_path(
    obj: &PdfPageObject<'_>,
    ctm: Affine2D,
    mut clip_pt: (f32, f32, f32, f32),
) -> Option<(f32, f32, f32, f32)> {
    let Some(clip) = obj.get_clip_path() else {
        return Some(clip_pt);
    };
    for path_idx in 0..clip.len() {
        let Ok(segments) = clip.get(path_idx) else {
            continue;
        };
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for seg in segments.iter() {
            let (px, py) = seg.point();
            let (x, y) = (px.value, py.value);
            if x.is_finite() && y.is_finite() {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        if max_x > min_x && max_y > min_y {
            let world = ctm.transform_bounds(min_x, min_y, max_x, max_y);
            clip_pt = intersect_bounds(world, clip_pt)?;
        }
    }
    Some(clip_pt)
}

#[allow(clippy::too_many_arguments)]
fn collect_image_rects_transformed<'a>(
    objects: impl Iterator<Item = PdfPageObject<'a>>,
    ctm: Affine2D,
    clip_pt: (f32, f32, f32, f32),
    page_w_pt: f32,
    page_h_pt: f32,
    px_w: u32,
    px_h: u32,
    depth: usize,
    out: &mut Vec<PixelRect>,
) {
    if depth > 16 {
        return;
    }
    let sx = px_w as f32 / page_w_pt;
    let sy = px_h as f32 / page_h_pt;

    for obj in objects {
        let Some(obj_clip) = intersect_clip_path(&obj, ctm, clip_pt) else {
            continue;
        };
        match obj {
            PdfPageObject::Image(img) => {
                if let Ok(bounds) = img.bounds() {
                    let world = ctm.transform_bounds(
                        bounds.left().value,
                        bounds.bottom().value,
                        bounds.right().value,
                        bounds.top().value,
                    );
                    let Some((left, bottom, right, top)) = intersect_bounds(world, obj_clip) else {
                        continue;
                    };
                    let x0 = (left * sx).floor().clamp(0.0, px_w as f32) as u32;
                    let x1 = (right * sx).ceil().clamp(0.0, px_w as f32) as u32;
                    let y0 = ((page_h_pt - top) * sy).floor().clamp(0.0, px_h as f32) as u32;
                    let y1 = ((page_h_pt - bottom) * sy).ceil().clamp(0.0, px_h as f32) as u32;
                    if x1 > x0 && y1 > y0 {
                        out.push(PixelRect {
                            x: x0,
                            y: y0,
                            w: x1 - x0,
                            h: y1 - y0,
                        });
                    }
                }
            }
            PdfPageObject::XObjectForm(form) => {
                let next_clip = match PdfPageObjectCommon::bounds(&form) {
                    Ok(bounds) => {
                        let world = ctm.transform_bounds(
                            bounds.left().value,
                            bounds.bottom().value,
                            bounds.right().value,
                            bounds.top().value,
                        );
                        match intersect_bounds(world, obj_clip) {
                            Some(clipped) => clipped,
                            None => continue,
                        }
                    }
                    Err(_) => obj_clip,
                };
                let form_ctm = form
                    .matrix()
                    .map(Affine2D::from_pdf_matrix)
                    .unwrap_or(Affine2D::IDENTITY);
                let next_ctm = form_ctm.then(ctm);
                collect_image_rects_transformed(
                    form.iter(),
                    next_ctm,
                    next_clip,
                    page_w_pt,
                    page_h_pt,
                    px_w,
                    px_h,
                    depth + 1,
                    out,
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recolor::recolor_page_rgba;
    use crate::theme::{Rgb, Theme, ThemeSource};
    use std::path::PathBuf;
    use std::time::Instant;

    fn pdfium_engine() -> (std::sync::MutexGuard<'static, ()>, PdfEngine) {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let engine = PdfEngine::load().unwrap_or_else(|_| PdfEngine {
            // Fixture tests share one process-wide pdfium binding; only the first test can bind
            // the library, so later tests reuse the bindings already installed.
            pdfium: Pdfium::default(),
        });
        (guard, engine)
    }

    #[test]
    fn renders_and_recolors_arxiv_fixture_when_present() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open fixture");
        assert_eq!(doc.pages().len(), 15);

        let crops = compute_doc_crops(&doc);
        assert_eq!(crops.len(), 15);
        assert!(crops.for_page(0).left > 0.05 && crops.for_page(0).right < 0.95);
        assert!(crops.for_page(1).left > 0.05 && crops.for_page(1).right < 0.95);

        let t0 = Instant::now();
        let mut page =
            render_page_fitted(&doc, 0, 1200, 1600, crops.for_page(0), FitMode::Width, 1.0)
                .expect("render page 0");
        let render_ms = t0.elapsed().as_millis();

        let theme = Theme {
            bg: Rgb::new(0x1e, 0x1e, 0x2e),
            fg: Rgb::new(0xcd, 0xd6, 0xf4),
            source: ThemeSource::Osc,
        };
        let t1 = Instant::now();
        recolor_page_rgba(
            &mut page.rgba,
            page.width,
            page.height,
            theme,
            &page.image_rects,
        );
        let recolor_ms = t1.elapsed().as_millis();

        assert!(page.width > 400 && page.height > 400);
        assert!((page.rgba[0] as i32 - theme.bg.r as i32).abs() <= 2);
        assert!((page.rgba[1] as i32 - theme.bg.g as i32).abs() <= 2);
        assert!((page.rgba[2] as i32 - theme.bg.b as i32).abs() <= 2);
        eprintln!(
            "fixture 1706.03762 p1: {}x{} render={}ms recolor={}ms",
            page.width, page.height, render_ms, recolor_ms
        );

        let hits = search_document(&doc, "Scaled Dot-Product");
        assert!(!hits.is_empty());
        let outline = extract_outline(&doc);
        assert!(!outline.is_empty());
        assert!(hits[0].rect().x1 >= hits[0].rect().x0);
    }

    #[test]
    fn classify_uri_matrix() {
        assert_eq!(
            classify_uri("https://example.com/a?b=1"),
            LinkTarget::Web("https://example.com/a?b=1".into())
        );
        assert_eq!(
            classify_uri(" HTTP://Example.com "),
            LinkTarget::Web("HTTP://Example.com".into())
        );
        assert_eq!(
            classify_uri("mailto:test@example.com"),
            LinkTarget::Mailto("mailto:test@example.com".into())
        );
        assert_eq!(
            classify_uri("javascript:alert(1)"),
            LinkTarget::Blocked("javascript".into())
        );
        assert_eq!(
            classify_uri("file:///etc/passwd"),
            LinkTarget::Blocked("file".into())
        );
        assert_eq!(
            classify_uri("data:text/html,hi"),
            LinkTarget::Blocked("data".into())
        );
        assert_eq!(
            classify_uri("ftp://example.com/x"),
            LinkTarget::Blocked("ftp".into())
        );
        assert_eq!(
            classify_uri("example.com/x"),
            LinkTarget::Blocked("no-scheme".into())
        );
        assert_eq!(
            classify_uri("https://"),
            LinkTarget::Blocked("invalid".into())
        );
        assert_eq!(
            classify_uri("https:example.com"),
            LinkTarget::Blocked("invalid".into())
        );
        assert_eq!(
            classify_uri("https://user:pass@example.com/"),
            LinkTarget::Blocked("invalid".into())
        );
        assert_eq!(
            classify_uri("https://exa\u{0}mple.com"),
            LinkTarget::Blocked("invalid".into())
        );
        assert_eq!(
            classify_uri(&format!("https://example.com/{}", "a".repeat(2100))),
            LinkTarget::Blocked("too-long".into())
        );
        assert_eq!(
            classify_uri("mailto:"),
            LinkTarget::Blocked("invalid".into())
        );
        assert_eq!(
            classify_uri("https://[::1]:8080/x"),
            LinkTarget::Web("https://[::1]:8080/x".into())
        );
    }

    #[test]
    fn map_open_error_suggests_password() {
        let path = PathBuf::from("/tmp/secret.pdf");
        let err = map_open_error(
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError),
            &path,
            false,
        );
        let msg = err.to_string();
        assert!(msg.contains("--password"), "{msg}");
        assert!(msg.contains("HOJA_PDF_PASSWORD"), "{msg}");

        let err = map_open_error(
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError),
            &path,
            true,
        );
        assert!(err.to_string().contains("incorrect password"), "{err}");

        let err = map_open_error(
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::Unknown),
            &path,
            false,
        );
        assert!(err.to_string().contains("failed to open PDF"), "{err}");
    }

    #[test]
    fn page_dimensions_match_page_width_height() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open fixture");
        let dims = page_dimensions_pt(&doc);
        assert_eq!(dims.len(), doc.pages().len().max(0) as usize);
        let page = doc.pages().get(0).expect("page 0");
        assert!((dims[0].0 - page.width().value).abs() < 0.5);
        assert!((dims[0].1 - page.height().value).abs() < 0.5);
        assert!(
            page_dimensions_pt(&doc)
                .iter()
                .all(|(w, h)| *w >= 1.0 && *h >= 1.0)
        );
    }

    #[test]
    fn colored_pages_keep_full_crop() {
        let mut dark = vec![0u8; 64 * 64 * 4];
        for px in dark.chunks_mut(4) {
            px[0] = 24;
            px[1] = 24;
            px[2] = 27;
            px[3] = 255;
        }
        assert_eq!(sample_crop(&dark, 64, 64), (None, true));

        let mut paper = vec![255u8; 100 * 100 * 4];
        for y in 20..80 {
            for x in 15..85 {
                let idx = (y * 100 + x) * 4;
                paper[idx] = 10;
                paper[idx + 1] = 10;
                paper[idx + 2] = 10;
            }
        }
        let (paper_crop, paper_full) = sample_crop(&paper, 100, 100);
        assert!(!paper_full);
        let crop = paper_crop.expect("light paper keeps a content crop");
        assert!(crop.left > 0.05 && crop.right < 0.95, "{crop:?}");

        let mut busy = vec![0u8; 128 * 128 * 4];
        for y in 0..128u32 {
            for x in 0..128u32 {
                let idx = ((y as usize) * 128 + x as usize) * 4;
                busy[idx] = (x % 256) as u8;
                busy[idx + 1] = (y % 256) as u8;
                busy[idx + 2] = 0x40;
                busy[idx + 3] = 255;
            }
        }
        assert_eq!(sample_crop(&busy, 128, 128), (None, true));
    }

    #[test]
    fn merge_line_rects_merges_same_line_keeps_separate_lines_and_columns() {
        let a = NormRect {
            x0: 0.10,
            y0: 0.20,
            x1: 0.30,
            y1: 0.24,
        };
        let b = NormRect {
            x0: 0.31,
            y0: 0.20,
            x1: 0.52,
            y1: 0.24,
        };
        let next_line = NormRect {
            x0: 0.10,
            y0: 0.26,
            x1: 0.40,
            y1: 0.30,
        };
        let left_col = NormRect {
            x0: 0.10,
            y0: 0.40,
            x1: 0.42,
            y1: 0.44,
        };
        let right_col = NormRect {
            x0: 0.58,
            y0: 0.40,
            x1: 0.90,
            y1: 0.44,
        };
        let merged = merge_line_rects(vec![a, b, next_line, left_col, right_col]);
        assert_eq!(merged.len(), 4, "{merged:?}");

        assert!((merged[0].x0 - 0.10).abs() < 1e-4);
        assert!((merged[0].x1 - 0.52).abs() < 1e-4);
        assert!((merged[0].y0 - (0.20 - LINE_PAD_Y)).abs() < 1e-4);
        assert!((merged[0].y1 - (0.24 + LINE_PAD_Y)).abs() < 1e-4);

        assert!((merged[1].x1 - 0.40).abs() < 1e-4);
        assert!((merged[1].y0 - (0.26 - LINE_PAD_Y)).abs() < 1e-4);

        assert!((merged[2].x1 - 0.42).abs() < 1e-4);
        assert!((merged[3].x0 - 0.58).abs() < 1e-4);

        assert!(merge_line_rects(Vec::new()).is_empty());
        let dot = NormRect {
            x0: 0.2,
            y0: 0.2,
            x1: 0.2,
            y1: 0.2,
        };
        assert!(merge_line_rects(vec![dot]).is_empty());
    }

    #[test]
    fn select_text_between_cropped_pixels_returns_multiline_rects_on_arxiv_fixture() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open fixture");
        let crop = compute_doc_crops(&doc).for_page(0);
        let rendered = render_page_fitted(&doc, 0, 1200, 1600, crop, FitMode::Width, 1.0)
            .expect("render page 0");
        let (cropped_w, cropped_h) = (rendered.width, rendered.height);

        let page = doc.pages().get(0).expect("page 0");
        let page_w = page.width().value.max(1.0);
        let page_h = page.height().value.max(1.0);
        let text = page.text().expect("text layer");

        let hit = search_document(&doc, "Abstract")
            .into_iter()
            .find(|h| h.page_index == 0)
            .expect("abstract heading on page 0");
        let heading_bottom = (1.0 - hit.rect().y1) * page_h;

        let mut lines: Vec<(f32, f32, f32, f32)> = text
            .segments()
            .iter()
            .map(|seg| {
                let b = seg.bounds();
                (
                    b.top().value,
                    b.bottom().value,
                    b.left().value,
                    b.right().value,
                )
            })
            .filter(|line| {
                let (top, _, left, right) = *line;
                top < heading_bottom - 1.0 && top > heading_bottom - 80.0 && right - left > 200.0
            })
            .collect();
        lines.sort_by(|a, b| b.0.total_cmp(&a.0));
        let first = *lines.first().expect("first abstract body line");
        let second = *lines
            .iter()
            .find(|line| (line.0 - first.0).abs() > 4.0)
            .expect("second abstract body line");
        assert!(second.0 < first.0);

        let to_px = |x_pt: f32, y_pt: f32| -> (u32, u32) {
            let nx = x_pt / page_w;
            let ny = 1.0 - y_pt / page_h;
            let px = ((nx - crop.left) / crop.width_frac() * cropped_w as f32)
                .clamp(0.0, cropped_w as f32 - 1.0);
            let py = ((ny - crop.top) / crop.height_frac() * cropped_h as f32)
                .clamp(0.0, cropped_h as f32 - 1.0);
            (px.round() as u32, py.round() as u32)
        };
        let start_px = to_px(first.2 + 0.5, (first.0 + first.1) * 0.5);
        let end_px = to_px(second.3 - 0.5, (second.0 + second.1) * 0.5);

        let selection = select_text_between_cropped_pixels(
            &doc, 0, crop, cropped_w, cropped_h, start_px, end_px,
        )
        .expect("selection across two lines");
        assert!(selection.rects.len() >= 2, "{:?}", selection.rects);
        assert!(
            selection.rects[0].y0 < selection.rects[1].y0,
            "{:?}",
            selection.rects
        );
        assert!(!selection.quote.is_empty());
        assert!(selection.quote.contains(' '), "{:?}", selection.quote);
        assert!(
            selection.quote.split_whitespace().count() >= 5,
            "{:?}",
            selection.quote
        );
        for rect in &selection.rects {
            assert!(rect.x0 >= 0.0 && rect.x1 <= 1.0 && rect.y0 >= 0.0 && rect.y1 <= 1.0);
            assert!(rect.x1 > rect.x0 && rect.y1 > rect.y0);
        }
        let bounds = bounding_norm_rect(&selection.rects).expect("union");
        assert!(bounds.y1 - bounds.y0 > 0.01);
    }

    #[test]
    fn normalize_char_stream_folds_ligatures_quotes_and_line_end_hyphens() {
        let input = "The ﬁnal “Trans-\nformer” – it’s\u{00AD} ﬁne";
        let raw: Vec<(usize, char)> = input.chars().enumerate().collect();
        let (norm, map) = normalize_char_stream(&raw);
        assert_eq!(norm, "the final \"transformer\" - it's fine");
        assert_eq!(map.len(), norm.chars().count(), "one origin per char");
        assert!(map.windows(2).all(|w| w[0] <= w[1]), "origins stay ordered");
        assert!(map.iter().all(|&idx| idx < raw.len()));
        assert_eq!(normalize_needle(input), norm, "needle folds identically");
        assert!(!norm.contains("trans-"));

        let joined: Vec<(usize, char)> = "trans-\r\n  former".chars().enumerate().collect();
        assert_eq!(normalize_char_stream(&joined).0, "transformer");
        let joined_spaces: Vec<(usize, char)> = "trans-   \nformer".chars().enumerate().collect();
        assert_eq!(normalize_char_stream(&joined_spaces).0, "transformer");
        let dashed: Vec<(usize, char)> = "well-known".chars().enumerate().collect();
        assert_eq!(normalize_char_stream(&dashed).0, "well-known");

        let spaced: Vec<(usize, char)> = "  A\t\tB\n\nC  ".chars().enumerate().collect();
        assert_eq!(normalize_char_stream(&spaced).0, "a b c");
        assert_eq!(normalize_needle("   "), "");
    }

    #[test]
    fn span_endpoint_search_survives_overlapping_matches() {
        let hay: Vec<char> = "ababa".chars().collect();
        let needle: Vec<char> = "aba".chars().collect();
        let global = find_all(&hay, &needle);
        assert_eq!(
            global,
            vec![(0, 3)],
            "non-overlapping scan swallows the overlapping hit"
        );
        assert!(global.iter().all(|(start, _)| *start < 1));
        assert_eq!(find_from(&hay, &needle, 1), Some((2, 5)));
        assert_eq!(find_from(&hay, &needle, 0), Some((0, 3)));
        assert_eq!(find_from(&hay, &needle, 5), None);
        assert_eq!(find_from(&hay, &[], 0), None);
        assert_eq!(find_from(&hay, &needle, 9), None);
    }

    #[test]
    fn ligature_expansion_collapses_duplicate_char_ranges() {
        let raw = vec![(7usize, '\u{FB03}')];
        let (hay, orig) = normalize_char_stream(&raw);
        assert_eq!(hay, "ffi");
        assert_eq!(orig, vec![7, 7, 7]);
        let hay_chars: Vec<char> = hay.chars().collect();

        let single: Vec<char> = "f".chars().collect();
        let spans = find_all(&hay_chars, &single);
        assert_eq!(spans, vec![(0, 1), (1, 2)], "both expanded f glyphs match");
        assert_eq!(distinct_char_ranges(&spans, &orig), vec![(7, 7)]);

        let pair: Vec<char> = "fi".chars().collect();
        let spans = find_all(&hay_chars, &pair);
        assert_eq!(spans, vec![(1, 3)]);
        assert_eq!(distinct_char_ranges(&spans, &orig), vec![(7, 7)]);

        let from_spans = find_all(&hay_chars, &single);
        let distinct = distinct_spans_with_range(&from_spans, &orig);
        assert_eq!(distinct, vec![(7, 7, 1)], "one span start per PDF glyph");
        assert_eq!(distinct.len(), 1, "a ligature never makes a span ambiguous");

        assert!(distinct_char_ranges(&[(0, 1)], &[]).is_empty());
        assert!(distinct_spans_with_range(&[(0, 1)], &[]).is_empty());
    }

    fn page_char_stream(text: &PdfPageText<'_>) -> Vec<(usize, char)> {
        text.chars()
            .iter()
            .filter_map(|c| c.unicode_char().map(|ch| (c.index(), ch)))
            .collect()
    }

    #[test]
    fn resolve_text_match_multiline_and_disambiguation_on_arxiv_fixture() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open fixture");

        let page = doc.pages().get(0).expect("page 0");
        let text = page.text().expect("text layer");
        let raw = page_char_stream(&text);
        let (hay, map) = normalize_char_stream(&raw);
        let hay_chars: Vec<char> = hay.chars().collect();
        let mut split = None;
        for k in 40..hay_chars.len().saturating_sub(40) {
            let (prev, next) = (map[k - 1], map[k]);
            if next > prev + 1 && raw[prev + 1..next].iter().any(|(_, ch)| *ch == '\n') {
                split = Some(k);
                break;
            }
        }
        let mid = split.expect("a normalized position that crosses a line break");
        let needle: String = hay_chars[mid - 25..=mid + 25].iter().collect();
        let needle = needle.trim().to_string();
        assert!(!needle.is_empty());

        let matches =
            resolve_text_match(&doc, 1, &needle, None, false).expect("multi-line phrase resolves");
        assert_eq!(matches.len(), 1, "{needle:?}");
        let found = &matches[0];
        assert_eq!(found.page, 0);
        assert!(
            found.rects.len() >= 2,
            "each line keeps its own rect: {:?}",
            found.rects
        );
        assert!(found.rects[0].y0 < found.rects[1].y0, "{:?}", found.rects);
        assert!(found.quote.chars().count() >= 20, "{:?}", found.quote);
        assert!(!found.context.is_empty());
        assert!(found.context.chars().count() > found.quote.chars().count());
        for rect in &found.rects {
            assert!(rect.x0 >= 0.0 && rect.x1 <= 1.0 && rect.y0 >= 0.0 && rect.y1 <= 1.0);
            assert!(rect.x1 > rect.x0 && rect.y1 > rect.y0);
        }

        let ambiguous = resolve_text_match(&doc, 1, "attention", None, false);
        let repeated = match ambiguous {
            Err(MatchError::Ambiguous { matches }) => matches,
            other => panic!("expected ambiguous matches, got {other:?}"),
        };
        assert!(repeated.len() > 1);

        let all = resolve_text_match(&doc, 1, "attention", None, true).expect("all occurrences");
        assert_eq!(all.len(), repeated.len());
        let second =
            resolve_text_match(&doc, 1, "attention", Some(2), false).expect("occurrence 2");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0], all[1].clone());
        assert!(matches!(
            resolve_text_match(&doc, 1, "attention", Some(99), false),
            Err(MatchError::NoMatch { .. })
        ));

        match resolve_text_match(&doc, 1, "attention is all you ned", None, false) {
            Err(MatchError::NoMatch { candidates }) => {
                assert!(!candidates.is_empty(), "candidates hint at nearby text");
                assert_eq!(candidates[0].0, 0);
                assert!(
                    candidates[0].1.to_lowercase().contains("attention"),
                    "{:?}",
                    candidates
                );
            }
            other => panic!("expected no match, got {other:?}"),
        }
        assert!(matches!(
            resolve_text_match(&doc, 99, "attention", None, false),
            Err(MatchError::PageOutOfRange {
                page: 99,
                total: 15
            })
        ));
        assert!(matches!(
            resolve_text_match(&doc, 1, "  \u{200B} ", None, false),
            Err(MatchError::EmptyNeedle)
        ));

        let span = resolve_text_span(&doc, 1, "attention is all you need", "abstract")
            .expect("span between two anchors");
        assert_eq!(span.page, 0);
        assert!(span.rects.len() >= 2, "{:?}", span.rects);
        let lowered = span.quote.to_lowercase();
        assert!(lowered.starts_with("attention"), "{:?}", span.quote);
        assert!(lowered.contains("abstract"), "{:?}", span.quote);
        assert!(span.rects.iter().map(|r| r.y0).fold(0.0f32, f32::max) > 0.0);
    }

    #[test]
    fn meta_cache_roundtrip_crops_and_outline() {
        let dir = std::env::temp_dir().join(format!("hoja-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("meta.json");

        let mut crops = DocCrops::uniform(3, CropBox::full());
        crops.set_page(
            0,
            CropBox {
                left: 0.1,
                top: 0.05,
                right: 0.92,
                bottom: 0.97,
            },
        );
        crops.set_page(
            2,
            CropBox {
                left: 0.0,
                top: 0.0,
                right: 0.5,
                bottom: 0.5,
            },
        );
        let outline = vec![
            OutlineEntry {
                title: "1 Introduction".into(),
                page_index: 0,
                depth: 0,
            },
            OutlineEntry {
                title: "2 Model".into(),
                page_index: 1,
                depth: 1,
            },
        ];

        write_doc_meta(&path, &crops, &outline, Some("Attention Is All You Need"))
            .expect("write cache");
        let key_path = doc_meta_cache_path(&path).expect("cache key for an existing file");
        assert_eq!(
            key_path.extension().and_then(|ext| ext.to_str()),
            Some("json")
        );
        assert_eq!(
            key_path.parent().and_then(|dir| dir.file_name()),
            Some(std::ffi::OsStr::new("meta"))
        );
        let (back_crops, back_outline, back_title) = read_doc_meta(&path, 3).expect("read cache");
        assert_eq!(back_crops, crops);
        assert_eq!(back_outline, outline);
        assert_eq!(back_title.as_deref(), Some("Attention Is All You Need"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "cache file is private");
        }

        assert!(read_doc_meta(&path, 4).is_none(), "page count mismatch");
        let json = std::fs::read_to_string(&path).expect("raw");
        assert!(json.contains("\"version\":1"));
        std::fs::write(&path, b"{not json").expect("corrupt");
        assert!(read_doc_meta(&path, 3).is_none(), "corrupt cache ignored");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn meta_cache_reuses_disk_entry_on_second_open() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open fixture");

        let cache = doc_meta_cache_path(&fixture).expect("cache path");
        let _ = std::fs::remove_file(&cache);
        let (crops, outline) = load_or_compute_doc_meta(&fixture, &doc);
        assert_eq!(crops.len(), doc.pages().len() as usize);
        assert!(!outline.is_empty());
        assert!(cache.is_file(), "cache written to {}", cache.display());

        let (cached_crops, cached_outline) = load_or_compute_doc_meta(&fixture, &doc);
        assert_eq!(cached_crops, crops);
        assert_eq!(cached_outline, outline);
    }

    #[test]
    fn affine_2d_composes_and_transforms_xobject_form_bounds() {
        let inner = Affine2D {
            a: 0.5,
            b: 0.0,
            c: 0.0,
            d: 0.5,
            e: 10.0,
            f: 20.0,
        };
        let outer = Affine2D {
            a: 2.0,
            b: 0.0,
            c: 0.0,
            d: 2.0,
            e: 100.0,
            f: 200.0,
        };
        let combined = inner.then(outer);
        let (l, b, r, t) = combined.transform_bounds(0.0, 0.0, 40.0, 60.0);
        assert!((l - 120.0).abs() < 1e-4);
        assert!((b - 240.0).abs() < 1e-4);
        assert!((r - 160.0).abs() < 1e-4);
        assert!((t - 300.0).abs() < 1e-4);

        let clipped = intersect_bounds((l, b, r, t), (100.0, 250.0, 150.0, 290.0)).expect("clip");
        assert_eq!(clipped, (120.0, 250.0, 150.0, 290.0));
        assert!(intersect_bounds((0.0, 0.0, 10.0, 10.0), (20.0, 20.0, 30.0, 30.0)).is_none());
    }

    #[test]
    fn figure_6_xobject_form_images_stay_within_figure_region() {
        let Some(arxiv_dir) = crate::source::arxiv_cache_dir().ok() else {
            return;
        };
        let pdf_path = arxiv_dir.join("2305.10601.pdf");
        if !pdf_path.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&pdf_path, None).expect("open 2305.10601");
        let total = doc.pages().len();
        let fig6_page = (0..total)
            .find(|&p| {
                extract_page_text(&doc, p)
                    .map(|t| t.contains("Figure 6: In Mini Crosswords"))
                    .unwrap_or(false)
            })
            .expect("find Figure 6 page");
        let rendered = render_page_fitted(
            &doc,
            fig6_page,
            1200,
            1600,
            CropBox::full(),
            FitMode::Width,
            1.0,
        )
        .expect("render fig6 page");
        for rect in &rendered.image_rects {
            let bottom_frac = (rect.y + rect.h) as f32 / rendered.height as f32;
            assert!(
                bottom_frac < 0.45,
                "image rect {rect:?} (bottom_frac={bottom_frac:.3}) leaked past Figure 6 into body text on page {}",
                fig6_page + 1
            );
        }
    }

    #[test]
    fn extract_document_title_reads_real_paper_titles() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&fixture, None).expect("open 1706.03762");
        let title = extract_document_title(&doc).expect("title for 1706.03762");
        assert!(
            title.contains("Attention Is All You Need"),
            "unexpected 1706.03762 title: {title:?}"
        );

        if let Ok(arxiv_dir) = crate::source::arxiv_cache_dir() {
            let tot = arxiv_dir.join("2305.10601.pdf");
            if tot.is_file() {
                let doc2 = engine.open(&tot, None).expect("open 2305.10601");
                let title2 = extract_document_title(&doc2).expect("title for 2305.10601");
                assert!(
                    title2.contains("Tree of Thoughts"),
                    "unexpected 2305.10601 title: {title2:?}"
                );
            }
        }
    }

    #[test]
    fn ntm_clip_path_trims_masked_heatmap_bounds() {
        let pdf_path = PathBuf::from("/tmp/hoja-ilya-pdfs/15_ntm_1410.5401.pdf");
        if !pdf_path.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let (_pdfium, engine) = pdfium_engine();
        let doc = engine.open(&pdf_path, None).expect("open NTM");
        let rendered =
            render_page_fitted(&doc, 15, 1200, 1600, CropBox::full(), FitMode::Width, 1.0)
                .expect("render NTM p16");
        assert!(!rendered.image_rects.is_empty());
        for rect in &rendered.image_rects {
            if rect.w < 16 || rect.h < 16 {
                continue;
            }
            let right_frac = (rect.x + rect.w) as f32 / rendered.width as f32;
            let bottom_frac = (rect.y + rect.h) as f32 / rendered.height as f32;
            assert!(
                right_frac < 0.76,
                "unclipped image rect {rect:?} (right_frac={right_frac:.3}) leaked past heatmap right edge"
            );
            assert!(
                bottom_frac < 0.41,
                "unclipped image rect {rect:?} (bottom_frac={bottom_frac:.3}) leaked below heatmap onto Time label"
            );
        }
    }
}
