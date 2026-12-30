use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use pdfium_render::prelude::*;

use crate::bookmarks::load_pdfium;

/// Compact binary framing emitted to stdout by `hoja-board text-boxes`:
///
/// Header (8 bytes):
///   - magic: `[u8; 4]` = `b"HJTX"`
///   - count: `u32` LE  (number of character records following)
///
/// Per-character record (20 bytes, little-endian):
///   - `codepoint: u32`  (Unicode scalar value)
///   - `x0: f32`         (normalized `[0..1]`, left -> right in rotated display space)
///   - `y0: f32`         (normalized `[0..1]`, top -> bottom in rotated display space)
///   - `x1: f32`         (normalized `[0..1]`, left -> right)
///   - `y1: f32`         (normalized `[0..1]`, top -> bottom)
pub const HJTX_MAGIC: [u8; 4] = *b"HJTX";

/// Compute the intersected visible crop box `(x0, y0, x1, y1)` in PDF user-space (Y-up),
/// matching Hayro's `crop_box ∩ media_box` semantics.
fn visible_crop_box(page: &PdfPage) -> (f32, f32, f32, f32) {
    let bounds = page.boundaries();
    let media = bounds
        .media()
        .ok()
        .map(|b| b.bounds)
        .unwrap_or_else(|| PdfRect::new_from_values(0.0, 0.0, page.height().value, page.width().value));
    let m_x0 = media.left().value.min(media.right().value);
    let m_x1 = media.left().value.max(media.right().value);
    let m_y0 = media.bottom().value.min(media.top().value);
    let m_y1 = media.bottom().value.max(media.top().value);

    if let Ok(crop) = bounds.crop() {
        let cr = crop.bounds;
        let c_x0 = cr.left().value.min(cr.right().value);
        let c_x1 = cr.left().value.max(cr.right().value);
        let c_y0 = cr.bottom().value.min(cr.top().value);
        let c_y1 = cr.bottom().value.max(cr.top().value);
        let ix0 = m_x0.max(c_x0);
        let ix1 = m_x1.min(c_x1);
        let iy0 = m_y0.max(c_y0);
        let iy1 = m_y1.min(c_y1);
        if ix1 - ix0 > 1.0 && iy1 - iy0 > 1.0 {
            return (ix0, iy0, ix1, iy1);
        }
    }
    (m_x0, m_y0, m_x1, m_y1)
}

/// Transform a PDF user-space rect `(lx, by, rx, ty)` inside `crop = (cx0, cy0, cx1, cy1)`
/// under clockwise page rotation (`0 | 90 | 180 | 270`) into normalized top-down `[0..1]` display coords.
pub(crate) fn normalize_rect_for_rotation(
    lx: f32,
    by: f32,
    rx: f32,
    ty: f32,
    crop: (f32, f32, f32, f32),
    rotation_cw_deg: u16,
) -> Option<[f32; 4]> {
    let (cx0, cy0, cx1, cy1) = crop;
    let cw = (cx1 - cx0).max(1.0);
    let ch = (cy1 - cy0).max(1.0);
    let (rw, rh) = match rotation_cw_deg % 360 {
        90 | 270 => (ch, cw),
        _ => (cw, ch),
    };

    let corners = [(lx, by), (rx, by), (lx, ty), (rx, ty)];
    let mut nx0 = f32::INFINITY;
    let mut ny0 = f32::INFINITY;
    let mut nx1 = f32::NEG_INFINITY;
    let mut ny1 = f32::NEG_INFINITY;

    for (px, py) in corners {
        let ux = px - cx0;
        let uy = py - cy0;
        let (dx, dy) = match rotation_cw_deg % 360 {
            90 => (uy, ux),
            180 => (cw - ux, uy),
            270 => (ch - uy, cw - ux),
            _ => (ux, ch - uy),
        };
        let sx = (dx / rw).clamp(0.0, 1.0);
        let sy = (dy / rh).clamp(0.0, 1.0);
        nx0 = nx0.min(sx);
        ny0 = ny0.min(sy);
        nx1 = nx1.max(sx);
        ny1 = ny1.max(sy);
    }

    if !nx0.is_finite() || !ny0.is_finite() || !nx1.is_finite() || !ny1.is_finite() {
        return None;
    }
    Some([nx0, ny0, nx1, ny1])
}

fn page_rotation_cw_deg(page: &PdfPage) -> u16 {
    match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 90,
        Ok(PdfPageRenderRotation::Degrees180) => 180,
        Ok(PdfPageRenderRotation::Degrees270) => 270,
        _ => 0,
    }
}

fn encode_page_text_boxes(page: &PdfPage) -> Vec<u8> {
    let crop = visible_crop_box(page);
    let rot_deg = page_rotation_cw_deg(page);

    let mut records: Vec<(u32, f32, f32, f32, f32)> = Vec::new();
    if let Ok(text) = page.text() {
        let chars = text.chars();
        records.reserve(chars.len());
        for ch in chars.iter() {
            let Some(unicode) = ch.unicode_char() else {
                continue;
            };
            if unicode == '\u{FEFF}' || unicode == '\u{0000}' {
                continue;
            }
            let rect = match ch.tight_bounds() {
                Ok(r) => r,
                Err(_) => match ch.loose_bounds() {
                    Ok(r) => r,
                    Err(_) => continue,
                },
            };
            let lx = rect.left().value.min(rect.right().value);
            let rx = rect.left().value.max(rect.right().value);
            let by = rect.bottom().value.min(rect.top().value);
            let ty = rect.bottom().value.max(rect.top().value);

            let Some([nx0, ny0, nx1, ny1]) =
                normalize_rect_for_rotation(lx, by, rx, ty, crop, rot_deg)
            else {
                continue;
            };

            let is_ws = unicode.is_whitespace();
            if !is_ws && (nx1 - nx0) < 0.0001 && (ny1 - ny0) < 0.0001 {
                continue;
            }
            records.push((unicode as u32, nx0, ny0, nx1, ny1));
        }
    }

    let mut out = Vec::with_capacity(8 + records.len() * 20);
    out.extend_from_slice(&HJTX_MAGIC);
    out.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for (cp, x0, y0, x1, y1) in records {
        out.extend_from_slice(&cp.to_le_bytes());
        out.extend_from_slice(&x0.to_le_bytes());
        out.extend_from_slice(&y0.to_le_bytes());
        out.extend_from_slice(&x1.to_le_bytes());
        out.extend_from_slice(&y1.to_le_bytes());
    }
    out
}

pub fn extract_page_text_boxes(pdf_path: &Path, page_index: u32) -> Result<Vec<u8>> {
    let pdfium = load_pdfium()?;
    let doc = pdfium
        .load_pdf_from_file(pdf_path, None)
        .with_context(|| format!("PDFium failed to open {}", pdf_path.display()))?;
    let total = doc.pages().len() as u32;
    if page_index >= total {
        anyhow::bail!(
            "page index {} out of range (0..{})",
            page_index,
            total.saturating_sub(1)
        );
    }
    let page = doc
        .pages()
        .get(page_index as i32)
        .with_context(|| format!("PDFium failed to load page {}", page_index))?;
    Ok(encode_page_text_boxes(&page))
}

pub fn write_page_text_boxes_stdout(pdf_path: &Path, page_index: u32) -> Result<()> {
    let bytes = extract_page_text_boxes(pdf_path, page_index)?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&bytes)?;
    stdout.flush()?;
    Ok(())
}

/// Persistent stdio worker mode: opens the PDF once via PDFium and serves
/// newline-delimited 0-based page indices with binary `HJTX` frames (`~3-6 ms/page`).
pub fn serve_text_boxes(pdf_path: &Path) -> Result<()> {
    use std::io::BufRead;

    let pdfium = load_pdfium()?;
    let doc = pdfium
        .load_pdf_from_file(pdf_path, None)
        .with_context(|| format!("PDFium failed to open {}", pdf_path.display()))?;
    let total = doc.pages().len() as u32;

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    let mut line = String::new();
    let mut reader = stdin.lock();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "quit" {
            break;
        }
        let bytes = match trimmed.parse::<u32>() {
            Ok(pi) if pi < total => match doc.pages().get(pi as i32) {
                Ok(page) => encode_page_text_boxes(&page),
                Err(_) => {
                    let mut empty = Vec::with_capacity(8);
                    empty.extend_from_slice(&HJTX_MAGIC);
                    empty.extend_from_slice(&0u32.to_le_bytes());
                    empty
                }
            },
            _ => {
                let mut empty = Vec::with_capacity(8);
                empty.extend_from_slice(&HJTX_MAGIC);
                empty.extend_from_slice(&0u32.to_le_bytes());
                empty
            }
        };
        if stdout.write_all(&bytes).is_err() || stdout.flush().is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_maps_top_left_consistently() {
        // Unrotated crop: 100x200 at (10, 20)..(110, 220).
        // Box near unrotated top-left: x=[10, 20], y=[200, 220] -> ux=[0, 10], uy=[180, 200].
        let crop = (10.0, 20.0, 110.0, 220.0);
        let r0 = normalize_rect_for_rotation(10.0, 200.0, 20.0, 220.0, crop, 0).unwrap();
        assert!((r0[0] - 0.0).abs() < 1e-4 && (r0[1] - 0.0).abs() < 1e-4);
        assert!((r0[2] - 0.1).abs() < 1e-4 && (r0[3] - 0.1).abs() < 1e-4);

        // 90 CW: unrotated top-left moves to display top-right (x=[0.9, 1.0], y=[0.0, 0.1]).
        let r90 = normalize_rect_for_rotation(10.0, 200.0, 20.0, 220.0, crop, 90).unwrap();
        assert!((r90[0] - 0.9).abs() < 1e-4 && (r90[1] - 0.0).abs() < 1e-4);
        assert!((r90[2] - 1.0).abs() < 1e-4 && (r90[3] - 0.1).abs() < 1e-4);

        // 180 CW: unrotated top-left moves to display bottom-right (x=[0.9, 1.0], y=[0.9, 1.0]).
        let r180 = normalize_rect_for_rotation(10.0, 200.0, 20.0, 220.0, crop, 180).unwrap();
        assert!((r180[0] - 0.9).abs() < 1e-4 && (r180[1] - 0.9).abs() < 1e-4);
        assert!((r180[2] - 1.0).abs() < 1e-4 && (r180[3] - 1.0).abs() < 1e-4);

        // 270 CW: unrotated top-left moves to display bottom-left (x=[0.0, 0.1], y=[0.9, 1.0]).
        let r270 = normalize_rect_for_rotation(10.0, 200.0, 20.0, 220.0, crop, 270).unwrap();
        assert!((r270[0] - 0.0).abs() < 1e-4 && (r270[1] - 0.9).abs() < 1e-4);
        assert!((r270[2] - 0.1).abs() < 1e-4 && (r270[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn hjtx_header_is_valid_when_sample_pdf_exists() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let sample = std::path::PathBuf::from(home)
            .join("Library/Caches/hoja/boards/the-math-academy-way.pdf");
        if !sample.exists() {
            return;
        }
        let bytes = extract_page_text_boxes(&sample, 0).expect("extract page 0");
        assert!(bytes.len() >= 8);
        assert_eq!(&bytes[0..4], b"HJTX");
        let count = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 8 + count * 20);
        assert!(count > 10, "expected characters on page 0, got {}", count);
    }
}
