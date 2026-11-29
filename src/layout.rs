use crate::recolor::PixelRect;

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

#[derive(Debug, Clone, PartialEq)]
pub struct DocCrops {
    per_page: Vec<CropBox>,
}

impl DocCrops {
    #[allow(dead_code)]
    pub fn uniform(total: usize, crop: CropBox) -> Self {
        Self {
            per_page: vec![crop; total],
        }
    }

    pub fn for_page(&self, page_index: i32) -> CropBox {
        if page_index < 0 {
            return CropBox::full();
        }
        self.per_page
            .get(page_index as usize)
            .copied()
            .unwrap_or_else(CropBox::full)
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.per_page.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.per_page.is_empty()
    }

    pub fn set_page(&mut self, page: usize, crop: CropBox) {
        if let Some(slot) = self.per_page.get_mut(page) {
            *slot = crop;
        }
    }
}

pub fn aggregate_crops(boxes: &[CropBox]) -> Option<CropBox> {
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

pub fn cluster_page_sizes(dims: &[(f32, f32)], tol: f32) -> Vec<usize> {
    let mut reps: Vec<(f32, f32)> = Vec::new();
    let mut ids = Vec::with_capacity(dims.len());
    for &(w, h) in dims {
        let found = reps.iter().position(|&(rw, rh)| {
            (w - rw).abs() / rw.max(1.0) <= tol && (h - rh).abs() / rh.max(1.0) <= tol
        });
        match found {
            Some(idx) => ids.push(idx),
            None => {
                reps.push((w, h));
                ids.push(reps.len() - 1);
            }
        }
    }
    ids
}

pub fn crop_groups(dims: &[(f32, f32)], class_ids: &[usize]) -> Vec<Vec<usize>> {
    let mut classes: Vec<Vec<usize>> = Vec::new();
    for (idx, &class) in class_ids.iter().enumerate() {
        if class >= classes.len() {
            classes.resize(class + 1, Vec::new());
        }
        classes[class].push(idx);
    }

    let mut groups = Vec::new();
    for members in classes {
        if members.is_empty() {
            continue;
        }
        let (w, h) = dims[members[0]];
        if h >= w && members.len() >= 6 {
            let odd: Vec<usize> = members.iter().copied().filter(|idx| idx % 2 == 0).collect();
            let even: Vec<usize> = members.iter().copied().filter(|idx| idx % 2 == 1).collect();
            if !odd.is_empty() {
                groups.push(odd);
            }
            if !even.is_empty() {
                groups.push(even);
            }
        } else {
            groups.push(members);
        }
    }
    groups
}

pub fn select_crop_samples(groups: &[Vec<usize>], total: usize) -> Vec<usize> {
    if total <= 48 {
        return (0..total).collect();
    }

    let mut picked: Vec<usize> = Vec::new();
    for group in groups {
        if group.is_empty() {
            continue;
        }
        let take = group.len().min(6);
        if take == 1 {
            picked.push(group[0]);
            continue;
        }
        for slot in 0..take {
            let pos = (slot * (group.len() - 1)) / (take - 1);
            picked.push(group[pos]);
        }
    }
    if total > 0 {
        picked.push(0);
        picked.push(total - 1);
    }
    picked.retain(|idx| *idx < total);
    picked.sort_unstable();
    picked.dedup();

    if picked.len() > 40 && picked.len() > 1 {
        let last = *picked.last().unwrap_or(&0);
        picked.truncate(39);
        picked.push(last);
        picked.sort_unstable();
        picked.dedup();
    }
    picked
}

pub fn resolve_doc_crops(dims: &[(f32, f32)], samples: &[(usize, Option<CropBox>)]) -> DocCrops {
    let total = dims.len();
    let groups = crop_groups(dims, &cluster_page_sizes(dims, 0.03));
    let mut per_page = vec![CropBox::full(); total];
    let mut owner: Vec<Option<usize>> = vec![None; total];
    let mut group_crop: Vec<CropBox> = Vec::with_capacity(groups.len());

    for group in &groups {
        let boxes: Vec<CropBox> = samples
            .iter()
            .filter(|(idx, _)| group.contains(idx))
            .filter_map(|(_, crop)| *crop)
            .collect();
        let g = aggregate_crops(&boxes)
            .map(|crop| crop.padded(0.02))
            .unwrap_or_else(CropBox::full);
        let gi = group_crop.len();
        group_crop.push(g);
        for &idx in group {
            if idx < total {
                per_page[idx] = g;
                owner[idx] = Some(gi);
            }
        }
    }

    for &(idx, own) in samples {
        let Some(own) = own else {
            continue;
        };
        if idx >= total {
            continue;
        }
        let Some(gi) = owner[idx] else {
            continue;
        };
        let g = group_crop[gi];
        let o = own.padded(0.02);
        let extends_left = o.left < g.left - 0.005;
        let extends_other =
            o.top < g.top - 0.005 || o.right > g.right + 0.005 || o.bottom > g.bottom + 0.005;
        // arXiv-style vertical margin stamp on page 0: strip the left overhang
        // instead of widening the crop, as long as nothing else extends.
        let left_stamp_only = extends_left
            && !extends_other
            && o.right <= g.right + 0.02
            && o.top >= g.top - 0.02
            && o.bottom <= g.bottom + 0.02;
        if idx == 0 && groups[gi].len() >= 3 && left_stamp_only {
            continue;
        }
        if extends_left || extends_other {
            per_page[idx] = g.union(o);
        }
    }

    DocCrops { per_page }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl NormRect {
    pub fn new_clamped(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Self> {
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return None;
        }
        let (x0, x1) = (x0.min(x1), x0.max(x1));
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        Some(Self {
            x0: x0.clamp(0.0, 1.0),
            y0: y0.clamp(0.0, 1.0),
            x1: x1.clamp(0.0, 1.0),
            y1: y1.clamp(0.0, 1.0),
        })
    }

    pub fn is_point(&self) -> bool {
        (self.x1 - self.x0) < 1e-4 && (self.y1 - self.y0) < 1e-4
    }

    pub fn from_cropped_px(crop: CropBox, cw: u32, ch: u32, r: PixelRect) -> Self {
        let cw = cw.max(1) as f32;
        let ch = ch.max(1) as f32;
        let x0 = crop.left + (r.x as f32 / cw) * crop.width_frac();
        let x1 = crop.left + ((r.x + r.w) as f32 / cw) * crop.width_frac();
        let y0 = crop.top + (r.y as f32 / ch) * crop.height_frac();
        let y1 = crop.top + ((r.y + r.h) as f32 / ch) * crop.height_frac();
        Self::new_clamped(x0, y0, x1, y1).unwrap_or(Self {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 0.0,
        })
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn to_cropped_px(&self, crop: CropBox, cw: u32, ch: u32) -> (i64, i64, i64, i64) {
        let cw = cw.max(1) as f32;
        let ch = ch.max(1) as f32;
        let wf = crop.width_frac();
        let hf = crop.height_frac();
        let x0 = (((self.x0 - crop.left) / wf) * cw).clamp(0.0, cw).floor() as i64;
        let x1 = (((self.x1 - crop.left) / wf) * cw).clamp(0.0, cw).ceil() as i64;
        let y0 = (((self.y0 - crop.top) / hf) * ch).clamp(0.0, ch).floor() as i64;
        let y1 = (((self.y1 - crop.top) / hf) * ch).clamp(0.0, ch).ceil() as i64;
        (x0, y0, x1, y1)
    }

    pub fn contains(&self, nx: f32, ny: f32, tol_x: f32, tol_y: f32) -> bool {
        nx >= self.x0 - tol_x
            && nx <= self.x1 + tol_x
            && ny >= self.y0 - tol_y
            && ny <= self.y1 + tol_y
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderPlan {
    pub scale: f32,
    pub full_w: u32,
    pub full_h: u32,
    pub pred_w: u32,
    pub pred_h: u32,
}

pub const MAX_RENDER_PIXELS: u64 = 16_000_000;
pub const MAX_RENDER_HEIGHT: u32 = 4096;

pub fn clamp_render_dims(full_w: u32, full_h: u32) -> (u32, u32) {
    let mut full_w = full_w.max(1);
    let mut full_h = full_h.max(1);
    if full_h > MAX_RENDER_HEIGHT {
        let shrink = MAX_RENDER_HEIGHT as f64 / full_h as f64;
        full_h = MAX_RENDER_HEIGHT;
        full_w = ((full_w as f64 * shrink).round() as u32).max(1);
    }
    let pixels = full_w as u64 * full_h as u64;
    if pixels > MAX_RENDER_PIXELS {
        let down = (MAX_RENDER_PIXELS as f64 / pixels as f64).sqrt();
        full_w = ((full_w as f64 * down).floor() as u32).max(1);
        full_h = ((full_h as f64 * down).floor() as u32).max(1);
    }
    (full_w.max(1), full_h.max(1))
}

pub fn fitted_render_plan(
    page_w_pt: f32,
    page_h_pt: f32,
    crop: CropBox,
    view_w_px: u32,
    view_h_px: u32,
    fit_mode: FitMode,
    zoom: f32,
) -> RenderPlan {
    let pw = page_w_pt.max(1.0);
    let ph = page_h_pt.max(1.0);
    let cropped_w_pt = pw * crop.width_frac();
    let cropped_h_pt = ph * crop.height_frac();

    let base_scale = match fit_mode {
        FitMode::Width => view_w_px.max(1) as f32 / cropped_w_pt,
        FitMode::Page => {
            (view_w_px.max(1) as f32 / cropped_w_pt).min(view_h_px.max(1) as f32 / cropped_h_pt)
        }
    };
    let scale = (base_scale * zoom).clamp(0.2, 8.0);

    let max_full_w = (2400.0 / crop.width_frac()).min(3200.0) as u32;
    let full_w = ((pw * scale).round() as u32).clamp(64, max_full_w);
    let full_h = ((full_w as f32 * ph / pw).round() as u32).max(1);
    let (full_w, full_h) = clamp_render_dims(full_w, full_h);

    let cx0 = ((crop.left * full_w as f32).floor() as u32).min(full_w.saturating_sub(1));
    let cy0 = ((crop.top * full_h as f32).floor() as u32).min(full_h.saturating_sub(1));
    let cx1 = ((crop.right * full_w as f32).ceil() as u32).clamp(cx0 + 1, full_w);
    let cy1 = ((crop.bottom * full_h as f32).ceil() as u32).clamp(cy0 + 1, full_h);

    RenderPlan {
        scale,
        full_w,
        full_h,
        pred_w: cx1 - cx0,
        pred_h: cy1 - cy0,
    }
}

#[allow(dead_code)]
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

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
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

    let dst_cols = w.div_ceil(cell_w).min(canvas_cols as u32).max(1) as u16;
    let dst_rows = h.div_ceil(cell_h).min(canvas_rows as u32).max(1) as u16;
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

    fn body_crop(page: usize) -> Option<CropBox> {
        Some(CropBox {
            left: 0.10,
            top: 0.10,
            right: 0.90,
            bottom: 0.90,
        })
        .map(|c| {
            if page.is_multiple_of(2) {
                c
            } else {
                CropBox { left: 0.06, ..c }
            }
        })
    }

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

    #[test]
    fn cluster_tolerates_3pct() {
        let dims = [
            (612.0, 792.0),
            (613.0, 793.0),
            (595.3, 841.9),
            (1200.0, 900.0),
            (611.0, 791.0),
        ];
        let ids = cluster_page_sizes(&dims, 0.03);
        assert_eq!(ids[0], ids[1]);
        assert_eq!(ids[0], ids[4]);
        assert_ne!(ids[0], ids[2]);
        assert_ne!(ids[0], ids[3]);
        assert_ne!(ids[2], ids[3]);
    }

    #[test]
    fn mixed_sizes_get_independent_crops() {
        let mut dims = vec![(612.0, 792.0); 6];
        dims.extend(vec![(1200.0, 900.0); 4]);
        let mut samples: Vec<(usize, Option<CropBox>)> =
            (0..10).map(|idx| (idx, body_crop(idx))).collect();
        for sample in samples.iter_mut().skip(6) {
            sample.1 = Some(CropBox {
                left: 0.30,
                top: 0.20,
                right: 0.70,
                bottom: 0.80,
            });
        }
        let crops = resolve_doc_crops(&dims, &samples);
        assert_eq!(crops.len(), 10);
        assert!((crops.for_page(0).left - 0.08).abs() < 1e-4);
        assert!((crops.for_page(1).left - 0.04).abs() < 1e-4);
        assert!((crops.for_page(6).left - 0.28).abs() < 1e-4);
        assert!((crops.for_page(9).right - 0.72).abs() < 1e-4);
    }

    #[test]
    fn full_bleed_cover_not_clipped_by_body_crop() {
        let dims = vec![(612.0, 792.0); 10];
        let mut samples: Vec<(usize, Option<CropBox>)> =
            (0..10).map(|idx| (idx, body_crop(idx))).collect();
        samples[0] = (
            0,
            Some(CropBox {
                left: 0.0,
                top: 0.0,
                right: 1.0,
                bottom: 1.0,
            }),
        );
        let crops = resolve_doc_crops(&dims, &samples);
        let cover = crops.for_page(0);
        assert!(cover.left <= 0.001 && cover.right >= 0.999);
        assert!(cover.top <= 0.001 && cover.bottom >= 0.999);
        assert!(
            (crops.for_page(1).left - 0.08).abs() < 1e-4
                || (crops.for_page(1).left - 0.04).abs() < 1e-4
        );
    }

    #[test]
    fn odd_even_book_margins_preserved() {
        let dims = vec![(595.3, 841.9); 12];
        let samples: Vec<(usize, Option<CropBox>)> =
            (0..12).map(|idx| (idx, body_crop(idx))).collect();
        let crops = resolve_doc_crops(&dims, &samples);
        let even_page = crops.for_page(4);
        let odd_page = crops.for_page(5);
        assert!(even_page.left > odd_page.left);
        assert!((even_page.left - 0.08).abs() < 1e-4);
        assert!((odd_page.left - 0.04).abs() < 1e-4);
    }

    #[test]
    fn for_page_out_of_range_full() {
        let crops = DocCrops::uniform(
            3,
            CropBox {
                left: 0.1,
                top: 0.1,
                right: 0.9,
                bottom: 0.9,
            },
        );
        assert_eq!(crops.for_page(2).left, 0.1);
        assert_eq!(crops.for_page(3), CropBox::full());
        assert_eq!(crops.for_page(-1), CropBox::full());
        assert_eq!(crops.len(), 3);
        assert!(!crops.is_empty());
        assert!(DocCrops::uniform(0, CropBox::full()).is_empty());
    }

    #[test]
    fn select_samples_first_last_capped() {
        let dims: Vec<(f32, f32)> = (0..1000)
            .map(|idx| {
                if idx % 100 < 50 {
                    (612.0, 792.0)
                } else {
                    (1200.0, 900.0)
                }
            })
            .collect();
        let groups = crop_groups(&dims, &cluster_page_sizes(&dims, 0.03));
        let samples = select_crop_samples(&groups, dims.len());
        assert!(samples.len() <= 40, "{}", samples.len());
        assert_eq!(samples[0], 0);
        assert_eq!(*samples.last().unwrap(), 999);
        let mut sorted = samples.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, samples);
        assert_eq!(
            select_crop_samples(&groups, 20),
            (0..20).collect::<Vec<_>>()
        );
    }

    #[test]
    fn aggregate_crops() {
        assert!(super::aggregate_crops(&[]).is_none());
        let a = CropBox {
            left: 0.1,
            top: 0.2,
            right: 0.8,
            bottom: 0.9,
        };
        let b = CropBox { left: 0.12, ..a };
        assert_eq!(super::aggregate_crops(&[a]).unwrap(), a);
        assert_eq!(super::aggregate_crops(&[a, b]).unwrap(), a.union(b));

        let boxes = [
            a,
            b,
            CropBox {
                left: 0.11,
                right: 0.85,
                ..a
            },
            CropBox {
                left: 0.13,
                right: 0.86,
                ..a
            },
        ];
        let agg = super::aggregate_crops(&boxes).expect("aggregate");
        assert!((agg.left - 0.11).abs() < 1e-6);
        assert!((agg.right - 0.85).abs() < 1e-6);
    }

    #[test]
    fn norm_rect_round_trip_within_1px() {
        let crop = CropBox {
            left: 0.12,
            top: 0.08,
            right: 0.88,
            bottom: 0.94,
        };
        let rect = PixelRect {
            x: 40,
            y: 60,
            w: 100,
            h: 30,
        };
        let norm = NormRect::from_cropped_px(crop, 400, 600, rect);
        let (x0, y0, x1, y1) = norm.to_cropped_px(crop, 400, 600);
        assert!((x0 - 40).abs() <= 1, "{x0}");
        assert!((y0 - 60).abs() <= 1, "{y0}");
        assert!((x1 - 140).abs() <= 1, "{x1}");
        assert!((y1 - 90).abs() <= 1, "{y1}");
        assert!(!norm.is_point());
        assert!(norm.contains(norm.x0, norm.y0, 0.0, 0.0));
        assert!(!norm.contains(norm.x0 - 0.01, norm.y0, 0.0, 0.0));
        assert!(norm.contains(norm.x0 - 0.01, norm.y0, 0.02, 0.0));
    }

    #[test]
    fn norm_rect_new_clamped_rejects_nan_and_sorts() {
        assert!(NormRect::new_clamped(f32::NAN, 0.0, 1.0, 1.0).is_none());
        assert!(NormRect::new_clamped(0.0, f32::INFINITY, 1.0, 1.0).is_none());
        let rect = NormRect::new_clamped(0.8, 0.7, 0.2, 0.1).expect("sorted");
        assert_eq!(rect.x0, 0.2);
        assert_eq!(rect.y0, 0.1);
        assert_eq!(rect.x1, 0.8);
        assert_eq!(rect.y1, 0.7);
        let clamped = NormRect::new_clamped(-1.0, -1.0, 2.0, 2.0).expect("clamped");
        assert_eq!(
            clamped,
            NormRect {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            }
        );
        assert!(
            NormRect::new_clamped(0.5, 0.5, 0.5, 0.5)
                .unwrap()
                .is_point()
        );
    }

    #[test]
    fn fitted_plan_matches_legacy_formula() {
        let cases = [
            (
                (612.0f32, 792.0f32),
                CropBox {
                    left: 0.1,
                    top: 0.1,
                    right: 0.9,
                    bottom: 0.9,
                },
                1200u32,
                800u32,
                FitMode::Width,
                1.0f32,
            ),
            (
                (612.0, 792.0),
                CropBox::full(),
                1200,
                800,
                FitMode::Page,
                2.0,
            ),
            (
                (1200.0, 900.0),
                CropBox {
                    left: 0.05,
                    top: 0.0,
                    right: 0.95,
                    bottom: 1.0,
                },
                900,
                700,
                FitMode::Page,
                0.6,
            ),
            (
                (595.3, 841.9),
                CropBox {
                    left: 0.0,
                    top: 0.0,
                    right: 1.0,
                    bottom: 1.0,
                },
                1,
                1,
                FitMode::Width,
                3.5,
            ),
        ];
        for ((page_w, page_h), crop, view_w, view_h, fit, zoom) in cases {
            let plan = fitted_render_plan(page_w, page_h, crop, view_w, view_h, fit, zoom);

            let pw = page_w.max(1.0);
            let ph = page_h.max(1.0);
            let cropped_w_pt = pw * crop.width_frac();
            let cropped_h_pt = ph * crop.height_frac();
            let base_scale = match fit {
                FitMode::Width => view_w.max(1) as f32 / cropped_w_pt,
                FitMode::Page => {
                    (view_w.max(1) as f32 / cropped_w_pt).min(view_h.max(1) as f32 / cropped_h_pt)
                }
            };
            let scale = (base_scale * zoom).clamp(0.2, 8.0);
            let max_full_w = (2400.0 / crop.width_frac()).min(3200.0) as u32;
            let full_w = ((pw * scale).round() as u32).clamp(64, max_full_w);
            let full_h = ((full_w as f32 * ph / pw).round() as u32).max(1);
            let cx0 = ((crop.left * full_w as f32).floor() as u32).min(full_w.saturating_sub(1));
            let cy0 = ((crop.top * full_h as f32).floor() as u32).min(full_h.saturating_sub(1));
            let cx1 = ((crop.right * full_w as f32).ceil() as u32).clamp(cx0 + 1, full_w);
            let cy1 = ((crop.bottom * full_h as f32).ceil() as u32).clamp(cy0 + 1, full_h);

            assert_eq!(plan.full_w, full_w);
            assert_eq!(plan.full_h, full_h);
            assert!((plan.scale - scale).abs() < 1e-6);
            assert_eq!(plan.pred_w, cx1 - cx0);
            assert_eq!(plan.pred_h, cy1 - cy0);
            assert!(plan.full_w >= 64 && plan.full_w <= max_full_w);
            assert!(plan.pred_w >= 1 && plan.pred_h >= 1);
        }
    }

    #[test]
    fn doc_crops_set_page_overrides_one_page() {
        let mut crops = DocCrops::uniform(3, CropBox::full());
        let tight = CropBox {
            left: 0.1,
            top: 0.1,
            right: 0.9,
            bottom: 0.9,
        };
        crops.set_page(1, tight);
        assert_eq!(crops.for_page(1), tight);
        assert_eq!(crops.for_page(0), CropBox::full());
        crops.set_page(9, tight);
        assert_eq!(crops.for_page(5), CropBox::full());
    }

    #[test]
    fn fitted_plan_bounds_super_tall_pages() {
        let plan = fitted_render_plan(
            612.0,
            40_000.0,
            CropBox::full(),
            800,
            600,
            FitMode::Width,
            1.0,
        );
        assert!(plan.full_h <= MAX_RENDER_HEIGHT, "{}", plan.full_h);
        assert!(
            (plan.full_w as u64) * (plan.full_h as u64) <= MAX_RENDER_PIXELS,
            "{plan:?}"
        );
        assert!(plan.pred_w >= 1 && plan.pred_h >= 1);

        let huge = fitted_render_plan(
            4000.0,
            4000.0,
            CropBox::full(),
            4000,
            4000,
            FitMode::Width,
            8.0,
        );
        assert!(
            (huge.full_w as u64) * (huge.full_h as u64) <= MAX_RENDER_PIXELS,
            "{huge:?}"
        );

        let (w, h) = clamp_render_dims(100, 100_000);
        assert!(h <= MAX_RENDER_HEIGHT);
        assert!((w as u64) * (h as u64) <= MAX_RENDER_PIXELS);
    }

    #[test]
    fn arxiv_page0_left_stamp_still_stripped() {
        let dims = vec![(612.0, 792.0); 10];
        let body = CropBox {
            left: 0.10,
            top: 0.10,
            right: 0.90,
            bottom: 0.90,
        };
        let mut samples: Vec<(usize, Option<CropBox>)> =
            (0..10).map(|idx| (idx, Some(body))).collect();
        samples[0] = (
            0,
            Some(CropBox {
                left: 0.005,
                ..body
            }),
        );

        let crops = resolve_doc_crops(&dims, &samples);
        let page0 = crops.for_page(0);
        assert!(page0.left > 0.05, "stamp was not stripped: {page0:?}");
        assert!((page0.left - 0.08).abs() < 1e-4, "{page0:?}");
        assert!((page0.right - 0.92).abs() < 1e-4, "{page0:?}");

        // The same left overhang on a short group is real content, not a stamp.
        let short_dims = vec![(612.0, 792.0); 2];
        let short = resolve_doc_crops(
            &short_dims,
            &[
                (
                    0,
                    Some(CropBox {
                        left: 0.005,
                        ..body
                    }),
                ),
                (1, Some(body)),
            ],
        );
        assert!(short.for_page(0).left <= 0.001, "{:?}", short.for_page(0));
    }
}
