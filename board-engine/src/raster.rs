use std::path::Path;

use anyhow::{Context, Result, bail};
use pdfium_render::prelude::*;

use crate::bookmarks::load_pdfium;

const MAX_RASTER_DIM: u32 = 4096;
const MAX_RASTER_PIXELS: u64 = 16 * 1024 * 1024; // 16 MP (64 MiB RGBA8 max)

/// Render a PDF page via PDFium into raw RGBA8 pixels with strict dimension & pixel-budget caps.
pub fn render_page_rgba(
    pdf_path: &Path,
    page_index: u32,
    target_width: u32,
) -> Result<(Vec<u8>, u32, u32)> {
    let pdfium = load_pdfium()?;
    let doc = pdfium
        .load_pdf_from_file(pdf_path, None)
        .with_context(|| format!("failed to open PDF {}", pdf_path.display()))?;
    let page = doc
        .pages()
        .get(page_index as i32)
        .with_context(|| format!("page {page_index} out of range"))?;

    let pw = page.width().value.max(1.0) as f64;
    let ph = page.height().value.max(1.0) as f64;
    let aspect = ph / pw;

    let mut width_px = target_width.clamp(64, MAX_RASTER_DIM) as f64;
    let mut height_px = (width_px * aspect).max(1.0);
    if height_px > MAX_RASTER_DIM as f64 {
        let s = (MAX_RASTER_DIM as f64) / height_px;
        width_px = (width_px * s).max(1.0);
        height_px = MAX_RASTER_DIM as f64;
    }
    if width_px * height_px > MAX_RASTER_PIXELS as f64 {
        let s = ((MAX_RASTER_PIXELS as f64) / (width_px * height_px)).sqrt();
        width_px = (width_px * s).max(1.0);
        height_px = (height_px * s).max(1.0);
    }

    let config = PdfRenderConfig::new()
        .set_target_width(width_px.round().clamp(1.0, MAX_RASTER_DIM as f64) as i32)
        .set_maximum_height(height_px.ceil().clamp(1.0, MAX_RASTER_DIM as f64) as i32)
        .render_form_data(true);
    let bitmap = page
        .render_with_config(&config)
        .with_context(|| format!("pdfium render failed on page {page_index}"))?;
    let w = bitmap.width() as u32;
    let h = bitmap.height() as u32;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > MAX_RASTER_PIXELS {
        bail!("pdfium output dimensions out of budget ({w}x{h})");
    }
    let raw = bitmap.as_image()?.to_rgba8().into_raw();
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("rgba byte length overflow"))?;
    if raw.len() != expected {
        bail!("rgba byte length mismatch: got {} expected {expected}", raw.len());
    }
    Ok((raw, w, h))
}
