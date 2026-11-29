#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropBox {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Default for CropBox {
    fn default() -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        }
    }
}

impl CropBox {
    pub fn full() -> Self {
        Self::default()
    }

    pub fn width_frac(self) -> f32 {
        (self.right - self.left).clamp(0.1, 1.0)
    }

    pub fn height_frac(self) -> f32 {
        (self.bottom - self.top).clamp(0.1, 1.0)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn padded(self, pad: f32) -> Self {
        Self {
            left: (self.left - pad).clamp(0.0, 0.45),
            top: (self.top - pad).clamp(0.0, 0.45),
            right: (self.right + pad).clamp(0.55, 1.0),
            bottom: (self.bottom + pad).clamp(0.55, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocCrops {
    pub odd: CropBox,
    pub even: CropBox,
}

impl DocCrops {
    pub fn for_page(&self, page_index: i32) -> CropBox {
        if page_index % 2 == 0 {
            self.odd
        } else {
            self.even
        }
    }
}

pub fn detect_content_crop(rgba: &[u8], width: u32, height: u32) -> Option<CropBox> {
    if width < 8 || height < 8 || rgba.len() < (width as usize * height as usize * 4) {
        return None;
    }

    let bg_r = rgba[0] as i32;
    let bg_g = rgba[1] as i32;
    let bg_b = rgba[2] as i32;

    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for y in 0..height {
        let row = (y as usize) * (width as usize) * 4;
        for x in 0..width {
            let idx = row + (x as usize) * 4;
            let dr = (rgba[idx] as i32 - bg_r).abs();
            let dg = (rgba[idx + 1] as i32 - bg_g).abs();
            let db = (rgba[idx + 2] as i32 - bg_b).abs();
            if dr + dg + db > 36 {
                if x < min_x {
                    min_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if x > max_x {
                    max_x = x;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }

    if min_x >= max_x || min_y >= max_y {
        return None;
    }

    Some(CropBox {
        left: min_x as f32 / width as f32,
        top: min_y as f32 / height as f32,
        right: (max_x + 1) as f32 / width as f32,
        bottom: (max_y + 1) as f32 / height as f32,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitMode {
    Width,
    Page,
}

impl FitMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Width => Self::Page,
            Self::Page => Self::Width,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Width => "fit-w",
            Self::Page => "fit-p",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub dst_col: u16,
    pub dst_row: u16,
    pub dst_cols: u16,
    pub dst_rows: u16,
}

pub fn compute_placement(
    img_w: u32,
    img_h: u32,
    scroll_x: u32,
    scroll_y: u32,
    canvas_cols: u16,
    canvas_rows: u16,
    cell_w: u32,
    cell_h: u32,
) -> SourceRect {
    let view_w = (canvas_cols as u32 * cell_w).max(1);
    let view_h = (canvas_rows as u32 * cell_h).max(1);

    let w = img_w.min(view_w).max(1);
    let h = img_h.min(view_h).max(1);
    let max_x = img_w.saturating_sub(w);
    let max_y = img_h.saturating_sub(h);
    let x = scroll_x.min(max_x);
    let y = scroll_y.min(max_y);

    let dst_cols = ((w + cell_w - 1) / cell_w).min(canvas_cols as u32).max(1) as u16;
    let dst_rows = ((h + cell_h - 1) / cell_h).min(canvas_rows as u32).max(1) as u16;
    let dst_col = canvas_cols.saturating_sub(dst_cols) / 2;
    let dst_row = canvas_rows.saturating_sub(dst_rows) / 2;

    SourceRect {
        x,
        y,
        w,
        h,
        dst_col,
        dst_row,
        dst_cols,
        dst_rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_content_margins_accurately() {
        let mut rgba = vec![255u8; 100 * 100 * 4];
        for y in 20..80 {
            for x in 15..85 {
                let idx = (y * 100 + x) * 4;
                rgba[idx] = 10;
                rgba[idx + 1] = 10;
                rgba[idx + 2] = 10;
            }
        }
        let crop = detect_content_crop(&rgba, 100, 100).expect("crop detected");
        assert!((crop.left - 0.15).abs() < 0.02);
        assert!((crop.right - 0.85).abs() < 0.02);
        assert!((crop.top - 0.20).abs() < 0.02);
        assert!((crop.bottom - 0.80).abs() < 0.02);
    }

    #[test]
    fn clamps_scroll_and_centers_when_image_smaller_than_viewport() {
        let rect = compute_placement(600, 1400, 500, 900, 100, 40, 10, 20);
        assert_eq!(rect.x, 0);
        assert_eq!(rect.y, 600);
        assert_eq!(rect.w, 600);
        assert_eq!(rect.h, 800);
        assert_eq!(rect.dst_col, 20);
        assert_eq!(rect.dst_cols, 60);
        assert_eq!(rect.dst_rows, 40);
    }
}
