use std::path::Path;

use anyhow::{Context, Result, anyhow};
use image::RgbaImage;
use pdfium_render::prelude::*;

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

#[derive(Debug, Clone)]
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

fn collect_image_rects<'a>(
    objects: impl Iterator<Item = PdfPageObject<'a>>,
    page_w_pt: f32,
    page_h_pt: f32,
    px_w: u32,
    px_h: u32,
    out: &mut Vec<PixelRect>,
) {
    let sx = px_w as f32 / page_w_pt;
    let sy = px_h as f32 / page_h_pt;

    for obj in objects {
        match obj {
            PdfPageObject::Image(img) => {
                if let Ok(bounds) = img.bounds() {
                    let x0 = (bounds.left().value * sx).floor().clamp(0.0, px_w as f32) as u32;
                    let x1 = (bounds.right().value * sx).ceil().clamp(0.0, px_w as f32) as u32;
                    let y0 = ((page_h_pt - bounds.top().value) * sy)
                        .floor()
                        .clamp(0.0, px_h as f32) as u32;
                    let y1 = ((page_h_pt - bounds.bottom().value) * sy)
                        .ceil()
                        .clamp(0.0, px_h as f32) as u32;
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
                collect_image_rects(form.iter(), page_w_pt, page_h_pt, px_w, px_h, out);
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
}
