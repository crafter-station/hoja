use std::path::Path;

use anyhow::{Context, Result, anyhow};
use image::RgbaImage;
use pdfium_render::prelude::*;

use crate::layout::{CropBox, DocCrops, FitMode, detect_content_crop};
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

    pub fn open<'a>(&'a self, path: &Path) -> Result<PdfDocument<'a>> {
        self.pdfium
            .load_pdf_from_file(path, None)
            .with_context(|| format!("failed to open PDF {}", path.display()))
    }
}

fn aggregate_crops(boxes: &[CropBox]) -> Option<CropBox> {
    if boxes.is_empty() {
        return None;
    }
    if boxes.len() < 3 {
        return boxes.iter().copied().reduce(CropBox::union);
    }
    let mut lefts: Vec<f32> = boxes.iter().map(|b| b.left).collect();
    let mut tops: Vec<f32> = boxes.iter().map(|b| b.top).collect();
    let mut rights: Vec<f32> = boxes.iter().map(|b| b.right).collect();
    let mut bottoms: Vec<f32> = boxes.iter().map(|b| b.bottom).collect();

    lefts.sort_by(f32::total_cmp);
    tops.sort_by(f32::total_cmp);
    rights.sort_by(f32::total_cmp);
    bottoms.sort_by(f32::total_cmp);

    Some(CropBox {
        left: lefts[1],
        top: tops[1],
        right: rights[rights.len() - 2],
        bottom: bottoms[bottoms.len() - 2],
    })
}

pub fn compute_doc_crops(doc: &PdfDocument<'_>) -> DocCrops {
    let total = doc.pages().len();
    let sample_limit = total.min(12);
    let mut odd_boxes = Vec::new();
    let mut even_boxes = Vec::new();

    for idx in 0..sample_limit {
        let Ok(page) = doc.pages().get(idx) else {
            continue;
        };
        let config = PdfRenderConfig::new()
            .set_target_width(240)
            .use_lcd_text_rendering(false);
        let Ok(bitmap) = page.render_with_config(&config) else {
            continue;
        };
        let Ok(dyn_img) = bitmap.as_image() else {
            continue;
        };
        let rgba = dyn_img.to_rgba8();
        if let Some(c) = detect_content_crop(rgba.as_raw(), rgba.width(), rgba.height()) {
            if idx % 2 == 0 {
                odd_boxes.push(c);
            } else {
                even_boxes.push(c);
            }
        }
    }

    let odd = aggregate_crops(&odd_boxes);
    let even = aggregate_crops(&even_boxes);
    let odd_box = odd.or(even).map(|c| c.padded(0.02)).unwrap_or_default();
    let even_box = even.or(odd).map(|c| c.padded(0.02)).unwrap_or(odd_box);
    DocCrops {
        odd: odd_box,
        even: even_box,
    }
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
    let cropped_w_pt = page_w_pt * crop.width_frac();
    let cropped_h_pt = page_h_pt * crop.height_frac();

    let base_scale = match fit_mode {
        FitMode::Width => view_w_px as f32 / cropped_w_pt,
        FitMode::Page => (view_w_px as f32 / cropped_w_pt).min(view_h_px as f32 / cropped_h_pt),
    };
    let scale = (base_scale * zoom).clamp(0.2, 8.0);

    let max_full_w = (2400.0 / crop.width_frac()).min(3200.0) as u32;
    let full_w = ((page_w_pt * scale).round() as u32).clamp(64, max_full_w);
    let config = PdfRenderConfig::new()
        .set_target_width(full_w as i32)
        .use_lcd_text_rendering(false);

    let bitmap = page
        .render_with_config(&config)
        .with_context(|| format!("failed to render page {}", page_index + 1))?;

    let img = bitmap.as_image()?.to_rgba8();
    let w = img.width();
    let h = img.height();

    let mut image_rects = Vec::new();
    collect_image_rects(page.objects().iter(), page_w_pt, page_h_pt, w, h, &mut image_rects);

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
    let norm_x1 = (crop.left + ((rect.x + rect.w) as f32 / cw) * crop.width_frac()).clamp(norm_x0, 1.0);
    let norm_y0 = (crop.top + (rect.y as f32 / ch) * crop.height_frac()).clamp(0.0, 1.0);
    let norm_y1 = (crop.top + ((rect.y + rect.h) as f32 / ch) * crop.height_frac()).clamp(norm_y0, 1.0);

    let target_full_w = (((cropped_w as f32 / crop.width_frac()) * 2.0).round() as u32).clamp(800, 3600);
    let config = PdfRenderConfig::new()
        .set_target_width(target_full_w as i32)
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
    let config = PdfRenderConfig::new()
        .set_target_width(width_px.clamp(200, 4096) as i32)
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

pub fn extract_outline(doc: &PdfDocument<'_>) -> Vec<OutlineEntry> {
    let mut out = Vec::new();
    if let Some(root) = doc.bookmarks().root() {
        collect_bookmarks(root, 0, &mut out);
    }
    out
}

fn collect_bookmarks<'a>(bookmark: PdfBookmark<'a>, depth: usize, out: &mut Vec<OutlineEntry>) {
    let mut current = Some(bookmark);
    while let Some(bm) = current {
        let title = bm.title().unwrap_or_default().trim().to_string();
        if !title.is_empty()
            && let Some(dest) = bm.destination()
            && let Ok(page_index) = dest.page_index()
        {
            out.push(OutlineEntry {
                title,
                page_index: page_index as i32,
                depth,
            });
        }
        if let Some(child) = bm.first_child() {
            collect_bookmarks(child, depth + 1, out);
        }
        current = bm.next_sibling();
    }
}

pub fn link_destination_at_cropped_pixel(
    doc: &PdfDocument<'_>,
    page_index: i32,
    crop: CropBox,
    cropped_w: u32,
    cropped_h: u32,
    px_x: u32,
    px_y: u32,
) -> Option<i32> {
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
        if pt_x >= rect.left().value
            && pt_x <= rect.right().value
            && pt_y >= rect.bottom().value
            && pt_y <= rect.top().value
            && let Some(dest) = link.destination()
            && let Ok(target) = dest.page_index()
        {
            return Some(target as i32);
        }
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

    #[test]
    fn renders_and_recolors_arxiv_fixture_when_present() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/1706.03762.pdf");
        if !fixture.is_file() || find_pdfium_lib().is_none() {
            return;
        }
        let engine = PdfEngine::load().expect("load pdfium");
        let doc = engine.open(&fixture).expect("open fixture");
        assert_eq!(doc.pages().len(), 15);

        let crops = compute_doc_crops(&doc);
        assert!(crops.odd.left > 0.05 && crops.odd.right < 0.95);

        let t0 = Instant::now();
        let mut page = render_page_fitted(
            &doc,
            0,
            1200,
            1600,
            crops.for_page(0),
            FitMode::Width,
            1.0,
        )
        .expect("render page 0");
        let render_ms = t0.elapsed().as_millis();

        let theme = Theme {
            bg: Rgb::new(0x1e, 0x1e, 0x2e),
            fg: Rgb::new(0xcd, 0xd6, 0xf4),
            source: ThemeSource::Osc,
        };
        let t1 = Instant::now();
        recolor_page_rgba(&mut page.rgba, page.width, page.height, theme, &page.image_rects);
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
    }
}

