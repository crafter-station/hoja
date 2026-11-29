use std::collections::VecDeque;
use std::ops::RangeInclusive;

use crate::doc::RenderedPage;
use crate::layout::{CropBox, DocCrops, FitMode, NormRect, fitted_render_plan};
use crate::modes::{SpreadMode, ViewMode};
use crate::recolor::{InkMode, PixelRect};
use crate::theme::{Rgb, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSlot {
    pub page: usize,
    pub y: u64,
    pub x: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollAnchor {
    pub page: usize,
    pub frac: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripLayout {
    pub slots: Vec<PageSlot>,
    pub gap: u32,
    pub total_h: u64,
    pub strip_w: u32,
    pub spread: SpreadMode,
    pub page_view_w: u32,
}

#[allow(clippy::too_many_arguments)]
fn fitted_page_size(
    dims: &[(f32, f32)],
    crops: &DocCrops,
    crop_on: bool,
    measured: &[Option<(u32, u32)>],
    page: usize,
    view_w: u32,
    view_h: u32,
    fit: FitMode,
    zoom: f32,
) -> (u32, u32) {
    let crop = if crop_on {
        crops.for_page(page as i32)
    } else {
        CropBox::full()
    };
    let (w, h) = measured.get(page).copied().flatten().unwrap_or_else(|| {
        let (pw, ph) = dims.get(page).copied().unwrap_or((612.0, 792.0));
        let plan = fitted_render_plan(pw, ph, crop, view_w, view_h, fit, zoom);
        (plan.pred_w, plan.pred_h)
    });
    (w.max(1), h.max(1))
}

impl StripLayout {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        dims: &[(f32, f32)],
        crops: &DocCrops,
        crop_on: bool,
        measured: &[Option<(u32, u32)>],
        view_w: u32,
        view_h: u32,
        fit: FitMode,
        zoom: f32,
        gap: u32,
        mode: ViewMode,
        single_page: usize,
    ) -> Self {
        Self::build_spread(
            dims,
            crops,
            crop_on,
            measured,
            view_w,
            view_h,
            fit,
            zoom,
            gap,
            mode,
            single_page,
            SpreadMode::Single,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_spread(
        dims: &[(f32, f32)],
        crops: &DocCrops,
        crop_on: bool,
        measured: &[Option<(u32, u32)>],
        view_w: u32,
        view_h: u32,
        fit: FitMode,
        zoom: f32,
        gap: u32,
        mode: ViewMode,
        single_page: usize,
        spread: SpreadMode,
        spread_gutter: u32,
    ) -> Self {
        let pages: Vec<usize> = match mode {
            ViewMode::Continuous => (0..dims.len()).collect(),
            ViewMode::Single => {
                if dims.is_empty() {
                    Vec::new()
                } else {
                    vec![single_page.min(dims.len() - 1)]
                }
            }
        };
        let effective_gap = match mode {
            ViewMode::Continuous => gap,
            ViewMode::Single => 0,
        };
        let effective_spread = match mode {
            ViewMode::Continuous => spread,
            ViewMode::Single => SpreadMode::Single,
        };

        if effective_spread == SpreadMode::Single {
            let mut slots = Vec::with_capacity(pages.len());
            let mut y = 0u64;
            for &page in &pages {
                let (w, h) = fitted_page_size(
                    dims, crops, crop_on, measured, page, view_w, view_h, fit, zoom,
                );
                slots.push(PageSlot {
                    page,
                    y,
                    x: 0,
                    w,
                    h,
                });
                y = y
                    .saturating_add(h as u64)
                    .saturating_add(effective_gap as u64);
            }

            let total_h = slots
                .last()
                .map(|slot| slot.y.saturating_add(slot.h as u64))
                .unwrap_or(0);
            let widest = slots.iter().map(|slot| slot.w).max().unwrap_or(0);
            let strip_w = view_w.max(widest).max(1);
            for slot in &mut slots {
                slot.x = strip_w.saturating_sub(slot.w) / 2;
            }

            return Self {
                slots,
                gap: effective_gap,
                total_h,
                strip_w,
                spread: effective_spread,
                page_view_w: view_w,
            };
        }

        let gutter = spread_gutter.min(view_w / 4);
        let page_view_w = (view_w.saturating_sub(gutter) / 2).max(1);
        let sizes: Vec<(u32, u32)> = pages
            .iter()
            .map(|&page| {
                fitted_page_size(
                    dims,
                    crops,
                    crop_on,
                    measured,
                    page,
                    page_view_w,
                    view_h,
                    fit,
                    zoom,
                )
            })
            .collect();

        let mut rows: Vec<(u64, u32, u32, usize, Option<usize>)> =
            Vec::with_capacity(sizes.len().div_ceil(2));
        let mut y = 0u64;
        let mut idx = 0usize;
        while idx < sizes.len() {
            let (wl, hl) = sizes[idx];
            let right = (idx + 1 < sizes.len()).then_some(idx + 1);
            let (wr, hr) = right.map(|ri| sizes[ri]).unwrap_or((wl, 0));
            let row_w = wl.saturating_add(gutter).saturating_add(wr);
            let row_h = hl.max(hr);
            rows.push((y, row_w, row_h, idx, right));
            y = y
                .saturating_add(row_h as u64)
                .saturating_add(effective_gap as u64);
            idx += 2;
        }

        let total_h = rows
            .last()
            .map(|&(row_y, _, row_h, _, _)| row_y.saturating_add(row_h as u64))
            .unwrap_or(0);
        let widest = rows.iter().map(|row| row.1).max().unwrap_or(0);
        let strip_w = view_w.max(widest).max(1);

        let mut slots = Vec::with_capacity(sizes.len());
        for &(row_y, row_w, _, left, right) in &rows {
            let left_x = strip_w.saturating_sub(row_w) / 2;
            let (wl, hl) = sizes[left];
            slots.push(PageSlot {
                page: pages[left],
                y: row_y,
                x: left_x,
                w: wl,
                h: hl,
            });
            if let Some(ri) = right {
                let (wr, hr) = sizes[ri];
                slots.push(PageSlot {
                    page: pages[ri],
                    y: row_y,
                    x: left_x.saturating_add(wl).saturating_add(gutter),
                    w: wr,
                    h: hr,
                });
            }
        }

        Self {
            slots,
            gap: effective_gap,
            total_h,
            strip_w,
            spread: effective_spread,
            page_view_w,
        }
    }

    pub fn y_offset(&self, view_h: u32) -> u64 {
        if self.total_h < view_h as u64 {
            (view_h as u64 - self.total_h) / 2
        } else {
            0
        }
    }

    pub fn max_scroll_y(&self, view_h: u32) -> u64 {
        self.total_h.saturating_sub(view_h as u64)
    }

    pub fn max_scroll_x(&self, view_w: u32) -> u32 {
        self.strip_w.saturating_sub(view_w)
    }

    pub fn strip_x(&self, slot_idx: usize) -> u32 {
        self.slots.get(slot_idx).map(|slot| slot.x).unwrap_or(0)
    }

    pub fn row_range(&self, slot_idx: usize) -> RangeInclusive<usize> {
        if slot_idx >= self.slots.len() {
            return slot_idx..=slot_idx;
        }
        let y = self.slots[slot_idx].y;
        let mut start = slot_idx;
        while start > 0 && self.slots[start - 1].y == y {
            start -= 1;
        }
        let mut end = slot_idx;
        while end + 1 < self.slots.len() && self.slots[end + 1].y == y {
            end += 1;
        }
        start..=end
    }

    pub fn row_bottom(&self, slot_idx: usize) -> u64 {
        self.row_range(slot_idx)
            .filter_map(|idx| self.slots.get(idx))
            .map(|slot| slot.y.saturating_add(slot.h as u64))
            .max()
            .unwrap_or(0)
    }

    pub fn slot_for_page(&self, page: usize) -> Option<usize> {
        self.slots.iter().position(|slot| slot.page == page)
    }

    pub fn slot_at_doc_y(&self, dy: u64) -> usize {
        if self.slots.is_empty() {
            return 0;
        }
        let mut lo = 0usize;
        let mut hi = self.slots.len();
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            if self.slots[mid].y <= dy {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let mut idx = lo.min(self.slots.len() - 1);
        while idx > 0 && self.slots[idx - 1].y == self.slots[idx].y {
            idx -= 1;
        }
        idx
    }

    pub fn visible(&self, doc_y: u64, view_h: u32) -> RangeInclusive<usize> {
        if self.slots.is_empty() {
            return 0..=0;
        }
        let last = self.slots.len() - 1;
        if self.y_offset(view_h) > 0 {
            return 0..=last;
        }
        let start = self.slot_at_doc_y(doc_y);
        let end_row = if view_h == 0 {
            start
        } else {
            self.slot_at_doc_y(doc_y.saturating_add(view_h as u64 - 1))
        };
        let end = *self.row_range(end_row).end();
        start..=end.min(last).max(start)
    }

    pub fn center_page(&self, doc_y: u64, view_h: u32) -> usize {
        if self.slots.is_empty() {
            return 0;
        }
        let y_off = self.y_offset(view_h);
        let center_dy = doc_y.saturating_add((view_h as u64 / 2).saturating_sub(y_off));
        self.slots[self.slot_at_doc_y(center_dy)].page
    }

    pub fn page_top(&self, page: usize) -> u64 {
        self.slot_for_page(page)
            .and_then(|idx| self.slots.get(idx))
            .map(|slot| slot.y)
            .unwrap_or(0)
    }

    pub fn viewport_to_page(
        &self,
        vx: u32,
        vy: u32,
        doc_y: u64,
        scroll_x: u32,
        view_h: u32,
    ) -> Option<(usize, u32, u32)> {
        if self.slots.is_empty() {
            return None;
        }
        let y_off = self.y_offset(view_h);
        if (vy as u64) < y_off {
            return None;
        }
        let dy = doc_y.saturating_add(vy as u64 - y_off);
        let dx = scroll_x.saturating_add(vx);
        let row_start = self.slot_at_doc_y(dy);
        for slot_idx in self.row_range(row_start) {
            let Some(slot) = self.slots.get(slot_idx).copied() else {
                continue;
            };
            if dy < slot.y || dy >= slot.y.saturating_add(slot.h as u64) {
                continue;
            }
            let sx = slot.x;
            if dx < sx || dx >= sx.saturating_add(slot.w) {
                continue;
            }
            return Some((slot.page, dx - sx, (dy - slot.y) as u32));
        }
        None
    }

    pub fn visible_page_rect(
        &self,
        page: usize,
        doc_y: u64,
        scroll_x: u32,
        view_w: u32,
        view_h: u32,
    ) -> Option<PixelRect> {
        let si = self.slot_for_page(page)?;
        let slot = *self.slots.get(si)?;
        let y_off = self.y_offset(view_h);
        let dst_x = self.strip_x(si) as i64 - scroll_x as i64;
        let dst_y = slot.y as i64 - doc_y as i64 + y_off as i64;

        let x0 = dst_x.max(0);
        let y0 = dst_y.max(0);
        let x1 = dst_x.saturating_add(slot.w as i64).min(view_w as i64);
        let y1 = dst_y.saturating_add(slot.h as i64).min(view_h as i64);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(PixelRect {
            x: (x0 - dst_x) as u32,
            y: (y0 - dst_y) as u32,
            w: (x1 - x0) as u32,
            h: (y1 - y0) as u32,
        })
    }

    pub fn top_anchor(&self, doc_y: u64) -> ScrollAnchor {
        if self.slots.is_empty() {
            return ScrollAnchor { page: 0, frac: 0.0 };
        }
        let idx = self.slot_at_doc_y(doc_y);
        let slot = self.slots[idx];
        let offset = doc_y.saturating_sub(slot.y).min(slot.h as u64);
        ScrollAnchor {
            page: slot.page,
            frac: (offset as f32 / slot.h.max(1) as f32).clamp(0.0, 1.0),
        }
    }

    pub fn center_anchor(&self, doc_y: u64, view_h: u32) -> ScrollAnchor {
        if self.slots.is_empty() {
            return ScrollAnchor { page: 0, frac: 0.0 };
        }
        let y_off = self.y_offset(view_h);
        let center_dy = doc_y.saturating_add((view_h as u64 / 2).saturating_sub(y_off));
        let idx = self.slot_at_doc_y(center_dy);
        let slot = self.slots[idx];
        let offset = center_dy.saturating_sub(slot.y).min(slot.h as u64);
        ScrollAnchor {
            page: slot.page,
            frac: (offset as f32 / slot.h.max(1) as f32).clamp(0.0, 1.0),
        }
    }

    pub fn doc_y_for_top(&self, anchor: ScrollAnchor) -> u64 {
        let Some(idx) = self.slot_for_page(anchor.page) else {
            return 0;
        };
        let slot = self.slots[idx];
        let offset = (anchor.frac.clamp(0.0, 1.0) * slot.h.max(1) as f32).round() as u64;
        slot.y.saturating_add(offset)
    }

    pub fn doc_y_for_center(&self, anchor: ScrollAnchor, view_h: u32) -> u64 {
        self.doc_y_for_top(anchor).saturating_sub(view_h as u64 / 2)
    }

    pub fn preserve_scroll_x(
        old_scroll_x: u32,
        old_strip_w: u32,
        old_view_w: u32,
        new_strip_w: u32,
        new_view_w: u32,
    ) -> u32 {
        let old_strip = old_strip_w.max(1) as f64;
        let new_strip = new_strip_w.max(1) as f64;
        let old_view = old_view_w as f64;
        let new_view = new_view_w as f64;
        let old_center = old_scroll_x as f64 + old_view / 2.0;
        let frac = (old_center / old_strip).clamp(0.0, 1.0);
        let new_scroll = frac * new_strip - new_view / 2.0;
        if !new_scroll.is_finite() || new_scroll <= 0.0 {
            return 0;
        }
        let max = new_strip_w.saturating_sub(new_view_w);
        (new_scroll.round() as u64).min(max as u64) as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderKey {
    pub page: usize,
    pub view_w: u32,
    pub view_h: u32,
    pub fit: FitMode,
    pub zoom_milli: u32,
    pub crop: CropBox,
    pub ink: InkMode,
    pub bg: Rgb,
    pub fg: Rgb,
    pub doc_gen: u32,
}

pub struct PageCache {
    cap: usize,
    max_bytes: usize,
    entries: VecDeque<(RenderKey, std::sync::Arc<RenderedPage>)>,
}

impl Default for PageCache {
    fn default() -> Self {
        Self::new(5, 192 * 1024 * 1024)
    }
}

#[allow(dead_code)]
impl PageCache {
    pub fn new(cap: usize, max_bytes: usize) -> Self {
        Self {
            cap: cap.max(1),
            max_bytes: max_bytes.max(1),
            entries: VecDeque::new(),
        }
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn get(&mut self, key: &RenderKey) -> Option<&RenderedPage> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        self.entries.push_back(entry);
        self.entries.back().map(|(_, page)| page.as_ref())
    }

    pub fn peek(&self, key: &RenderKey) -> Option<&RenderedPage> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, page)| page.as_ref())
    }

    pub fn peek_arc(&self, key: &RenderKey) -> Option<std::sync::Arc<RenderedPage>> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, page)| std::sync::Arc::clone(page))
    }

    pub fn contains(&self, key: &RenderKey) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    pub fn touch(&mut self, key: &RenderKey) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == key)
            && let Some(entry) = self.entries.remove(pos)
        {
            self.entries.push_back(entry);
        }
    }

    pub fn can_insert_without_evicting(&self, extra_bytes: usize, pinned: &[usize]) -> bool {
        if pinned.len() >= self.cap {
            return false;
        }
        self.entries.len() < self.cap
            && self.total_bytes().saturating_add(extra_bytes) <= self.max_bytes
    }

    pub fn insert(&mut self, key: RenderKey, page: RenderedPage, pinned: &[usize]) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, std::sync::Arc::new(page)));

        while self.entries.len() > self.cap || self.total_bytes() > self.max_bytes {
            let evict = self.entries.iter().position(|(k, _)| {
                *k != key && !(k.doc_gen == key.doc_gen && pinned.contains(&k.page))
            });
            match evict {
                Some(pos) => {
                    self.entries.remove(pos);
                }
                None => break,
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn total_bytes(&self) -> usize {
        self.entries
            .iter()
            .map(|(_, page)| page.rgba.len())
            .fold(0usize, |acc, len| acc.saturating_add(len))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripColors {
    pub gutter: Rgb,
    pub strip: Rgb,
    pub line: Rgb,
    pub badge_edge: Rgb,
}

pub fn strip_colors(theme: Theme, ink: InkMode) -> StripColors {
    match ink {
        InkMode::Theme => StripColors {
            gutter: theme.bg,
            strip: theme.bg.mix(theme.fg, 0.08),
            line: theme.bg.mix(theme.fg, 0.22),
            badge_edge: theme.fg,
        },
        InkMode::Paper => StripColors {
            gutter: theme.bg,
            strip: theme.bg.mix(theme.fg, 0.12),
            line: theme.bg.mix(theme.fg, 0.28),
            badge_edge: Rgb::new(0x18, 0x18, 0x1b),
        },
    }
}

pub fn badge_px_rect(
    rect: NormRect,
    crop: CropBox,
    page_w: u32,
    page_h: u32,
    badge_px: u32,
) -> (i64, i64, i64) {
    let page_w = page_w.max(1) as i64;
    let page_h = page_h.max(1) as i64;
    let (rx0, ry0, rx1, _) = rect.to_cropped_px(crop, page_w as u32, page_h as u32);
    let size = (badge_px as i64).min(page_w).min(page_h).max(1);
    let (bx, by) = if rect.is_point() {
        (rx0 - size / 2, ry0 - size / 2)
    } else {
        (rx1, ry0)
    };
    let bx = bx.clamp(0, page_w.saturating_sub(size));
    let by = by.clamp(0, page_h.saturating_sub(size));
    (bx, by, size)
}

pub fn badge_norm_rect(
    rect: NormRect,
    crop: CropBox,
    page_w: u32,
    page_h: u32,
    badge_px: u32,
) -> NormRect {
    let (bx, by, size) = badge_px_rect(rect, crop, page_w, page_h, badge_px);
    NormRect::from_cropped_px(
        crop,
        page_w.max(1),
        page_h.max(1),
        PixelRect {
            x: bx.max(0) as u32,
            y: by.max(0) as u32,
            w: size.max(1) as u32,
            h: size.max(1) as u32,
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Overlay {
    pub page: usize,
    pub rect: NormRect,
    pub color: Rgb,
    pub fill_pct: u16,
    pub border_px: u32,
    pub badge_px: u32,
}

/// An [Overlay] plus decoration tuned per annotation kind.
///
/// Keeping the underline and badge style out of [Overlay] leaves existing
/// callers untouched while annotation rendering migrates to the styled path.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyledOverlay {
    pub base: Overlay,
    pub underline_px: u32,
    pub dashed: bool,
    pub hollow_badge: bool,
}

#[allow(dead_code)]
impl StyledOverlay {
    pub fn plain(base: Overlay) -> Self {
        Self {
            base,
            underline_px: 0,
            dashed: false,
            hollow_badge: false,
        }
    }
}

impl From<Overlay> for StyledOverlay {
    fn from(base: Overlay) -> Self {
        Self::plain(base)
    }
}

const UNDERLINE_MIN_PX: u32 = 2;
const UNDERLINE_MAX_PX: u32 = 4;
const DASH_ON_PX: i64 = 6;
const DASH_PERIOD_PX: i64 = 9;
const BADGE_RING_PX: i64 = 2;

#[allow(clippy::too_many_arguments)]
pub fn blend_rect(
    buf: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    color: Rgb,
    fill_pct: u16,
    border_px: u32,
) {
    let cx0 = x0.max(0);
    let cy0 = y0.max(0);
    let cx1 = x1.min(buf_w as i64);
    let cy1 = y1.min(buf_h as i64);
    if cx1 <= cx0 || cy1 <= cy0 || buf_w == 0 {
        return;
    }

    let fill = fill_pct.min(100) as u32;
    let keep = 100u32 - fill;
    let border = border_px as i64;

    for y in cy0..cy1 {
        let row = (y as usize) * (buf_w as usize) * 4;
        let on_h = border > 0 && (y < y0 + border || y >= y1 - border);
        for x in cx0..cx1 {
            let idx = row + (x as usize) * 4;
            let on_v = border > 0 && (x < x0 + border || x >= x1 - border);
            if on_h || on_v {
                buf[idx] = color.r;
                buf[idx + 1] = color.g;
                buf[idx + 2] = color.b;
                buf[idx + 3] = 255;
            } else if fill > 0 {
                buf[idx] = ((buf[idx] as u32 * keep + color.r as u32 * fill) / 100) as u8;
                buf[idx + 1] = ((buf[idx + 1] as u32 * keep + color.g as u32 * fill) / 100) as u8;
                buf[idx + 2] = ((buf[idx + 2] as u32 * keep + color.b as u32 * fill) / 100) as u8;
                buf[idx + 3] = 255;
            }
        }
    }
}

fn blit_page(
    buf: &mut [u8],
    view_w: u32,
    view_h: u32,
    page: &RenderedPage,
    dst_x: i64,
    dst_y: i64,
) {
    if page.width == 0 || page.height == 0 || view_w == 0 || view_h == 0 {
        return;
    }
    let expected = (page.width as usize)
        .saturating_mul(page.height as usize)
        .saturating_mul(4);
    if page.rgba.len() < expected {
        return;
    }

    let x0 = dst_x.max(0);
    let y0 = dst_y.max(0);
    let x1 = dst_x.saturating_add(page.width as i64).min(view_w as i64);
    let y1 = dst_y.saturating_add(page.height as i64).min(view_h as i64);
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let row_bytes = ((x1 - x0) as usize) * 4;
    for y in y0..y1 {
        let src_row = (y - dst_y) as usize;
        let src_col = (x0 - dst_x) as usize;
        let src_start = (src_row * page.width as usize + src_col) * 4;
        let dst_start = ((y as usize) * (view_w as usize) + x0 as usize) * 4;
        buf[dst_start..dst_start + row_bytes]
            .copy_from_slice(&page.rgba[src_start..src_start + row_bytes]);
    }
}

fn fill_row(buf: &mut [u8], view_w: u32, y: i64, color: Rgb) {
    if y < 0 || view_w == 0 {
        return;
    }
    let start = (y as usize) * (view_w as usize) * 4;
    let end = start + (view_w as usize) * 4;
    if end > buf.len() {
        return;
    }
    for px in buf[start..end].as_chunks_mut::<4>().0 {
        px[0] = color.r;
        px[1] = color.g;
        px[2] = color.b;
        px[3] = 255;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_badge(
    buf: &mut [u8],
    view_w: u32,
    view_h: u32,
    x: i64,
    y: i64,
    size: i64,
    fill: Rgb,
    edge: Rgb,
) {
    if size <= 0 || view_w == 0 || view_h == 0 {
        return;
    }
    let x_start = x.max(0);
    let y_start = y.max(0);
    let x_end = x.saturating_add(size).min(view_w as i64);
    let y_end = y.saturating_add(size).min(view_h as i64);

    for yy in y_start..y_end {
        let row = (yy as usize) * (view_w as usize) * 4;
        let on_h = yy == y || yy + 1 == y + size;
        for xx in x_start..x_end {
            let on_v = xx == x || xx + 1 == x + size;
            let color = if on_h || on_v { edge } else { fill };
            let idx = row + (xx as usize) * 4;
            buf[idx] = color.r;
            buf[idx + 1] = color.g;
            buf[idx + 2] = color.b;
            buf[idx + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_hollow_badge(
    buf: &mut [u8],
    view_w: u32,
    view_h: u32,
    x: i64,
    y: i64,
    size: i64,
    color: Rgb,
) {
    if size <= 0 || view_w == 0 || view_h == 0 {
        return;
    }
    let ring = BADGE_RING_PX.min((size + 1) / 2).max(1);
    let x_start = x.max(0);
    let y_start = y.max(0);
    let x_end = x.saturating_add(size).min(view_w as i64);
    let y_end = y.saturating_add(size).min(view_h as i64);

    for yy in y_start..y_end {
        let row = (yy as usize) * (view_w as usize) * 4;
        let dy = yy - y;
        let on_h = dy < ring || dy >= size - ring;
        for xx in x_start..x_end {
            let dx = xx - x;
            if !(on_h || dx < ring || dx >= size - ring) {
                continue;
            }
            let idx = row + (xx as usize) * 4;
            buf[idx] = color.r;
            buf[idx + 1] = color.g;
            buf[idx + 2] = color.b;
            buf[idx + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_underline(
    buf: &mut [u8],
    view_w: u32,
    view_h: u32,
    x0: i64,
    x1: i64,
    y0: i64,
    height: i64,
    color: Rgb,
    dashed: bool,
) {
    if height <= 0 || view_w == 0 || view_h == 0 || x1 <= x0 {
        return;
    }
    let cx0 = x0.max(0);
    let cx1 = x1.min(view_w as i64);
    let cy0 = y0.max(0);
    let cy1 = y0.saturating_add(height).min(view_h as i64);

    for y in cy0..cy1 {
        let row = (y as usize) * (view_w as usize) * 4;
        for x in cx0..cx1 {
            if dashed && (x - x0) % DASH_PERIOD_PX >= DASH_ON_PX {
                continue;
            }
            let idx = row + (x as usize) * 4;
            buf[idx] = color.r;
            buf[idx + 1] = color.g;
            buf[idx + 2] = color.b;
            buf[idx + 3] = 255;
        }
    }
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn composite_viewport<'a>(
    buf: &mut Vec<u8>,
    view_w: u32,
    view_h: u32,
    layout: &StripLayout,
    doc_y: u64,
    scroll_x: u32,
    page_px: &dyn Fn(usize) -> Option<&'a RenderedPage>,
    crop_for: &dyn Fn(usize) -> CropBox,
    colors: StripColors,
    overlays: &[Overlay],
) {
    let styled: Vec<StyledOverlay> = overlays.iter().copied().map(StyledOverlay::from).collect();
    composite_viewport_styled(
        buf, view_w, view_h, layout, doc_y, scroll_x, page_px, crop_for, colors, &styled,
    );
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn composite_viewport_styled<'a>(
    buf: &mut Vec<u8>,
    view_w: u32,
    view_h: u32,
    layout: &StripLayout,
    doc_y: u64,
    scroll_x: u32,
    page_px: &dyn Fn(usize) -> Option<&'a RenderedPage>,
    crop_for: &dyn Fn(usize) -> CropBox,
    colors: StripColors,
    overlays: &[StyledOverlay],
) {
    let len = (view_w as usize) * (view_h as usize) * 4;
    buf.clear();
    buf.resize(len, 0);
    for px in buf.as_chunks_mut::<4>().0 {
        px[0] = colors.gutter.r;
        px[1] = colors.gutter.g;
        px[2] = colors.gutter.b;
        px[3] = 255;
    }
    if view_w == 0 || view_h == 0 || layout.slots.is_empty() {
        return;
    }

    let y_off = layout.y_offset(view_h);
    let visible = layout.visible(doc_y, view_h);

    for si in visible.clone() {
        let Some(slot) = layout.slots.get(si) else {
            continue;
        };
        let dst_x = layout.strip_x(si) as i64 - scroll_x as i64;
        let dst_y = slot.y as i64 - doc_y as i64 + y_off as i64;

        if let Some(page) = page_px(slot.page) {
            blit_page(buf, view_w, view_h, page, dst_x, dst_y);
        }

        let row_end = *layout.row_range(si).end();
        if si == row_end && row_end + 1 < layout.slots.len() && layout.gap > 0 {
            let gap_y0 = layout.row_bottom(si);
            for row in 0..layout.gap as u64 {
                let screen_y = gap_y0 as i64 + row as i64 - doc_y as i64 + y_off as i64;
                if screen_y < 0 || screen_y >= view_h as i64 {
                    continue;
                }
                let color = if row == 0 || row + 1 == layout.gap as u64 {
                    colors.line
                } else {
                    colors.strip
                };
                fill_row(buf, view_w, screen_y, color);
            }
        }
    }

    for overlay in overlays {
        let base = overlay.base;
        let crop = crop_for(base.page);
        let Some(si) = layout.slot_for_page(base.page) else {
            continue;
        };
        if !visible.contains(&si) {
            continue;
        }
        let Some(slot) = layout.slots.get(si).copied() else {
            continue;
        };
        let dst_x = layout.strip_x(si) as i64 - scroll_x as i64;
        let dst_y = slot.y as i64 - doc_y as i64 + y_off as i64;
        let (rx0, ry0, rx1, ry1) = base.rect.to_cropped_px(crop, slot.w, slot.h);
        let x0 = dst_x.saturating_add(rx0);
        let y0 = dst_y.saturating_add(ry0);
        let x1 = dst_x.saturating_add(rx1);
        let y1 = dst_y.saturating_add(ry1);
        let is_point = base.rect.is_point();

        if !is_point && (base.fill_pct > 0 || base.border_px > 0) {
            blend_rect(
                buf,
                view_w,
                view_h,
                x0,
                y0,
                x1,
                y1,
                base.color,
                base.fill_pct,
                base.border_px,
            );
        }

        if !is_point && overlay.underline_px > 0 {
            let height = overlay
                .underline_px
                .clamp(UNDERLINE_MIN_PX, UNDERLINE_MAX_PX) as i64;
            let page_y0 = dst_y;
            let page_y1 = dst_y.saturating_add(slot.h as i64);
            let last_y = page_y1.saturating_sub(height).max(page_y0);
            let uy0 = (y1 + 1).clamp(page_y0, last_y);
            draw_underline(
                buf,
                view_w,
                view_h,
                x0,
                x1,
                uy0,
                height,
                base.color.mix(colors.badge_edge, 0.15),
                overlay.dashed,
            );
        }

        if base.badge_px > 0 {
            let (bx, by, size) = badge_px_rect(base.rect, crop, slot.w, slot.h, base.badge_px);
            let badge_x = dst_x.saturating_add(bx);
            let badge_y = dst_y.saturating_add(by);
            if overlay.hollow_badge {
                draw_hollow_badge(buf, view_w, view_h, badge_x, badge_y, size, base.color);
            } else {
                draw_badge(
                    buf,
                    view_w,
                    view_h,
                    badge_x,
                    badge_y,
                    size,
                    base.color,
                    colors.badge_edge,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW_W: u32 = 800;
    const VIEW_H: u32 = 600;

    fn solid_page(w: u32, h: u32, color: [u8; 3]) -> RenderedPage {
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        for px in rgba.chunks_mut(4) {
            px[0] = color[0];
            px[1] = color[1];
            px[2] = color[2];
            px[3] = 255;
        }
        RenderedPage {
            rgba,
            width: w,
            height: h,
            image_rects: Vec::new(),
        }
    }

    fn measured(pages: &[(u32, u32)]) -> Vec<Option<(u32, u32)>> {
        pages.iter().map(|&size| Some(size)).collect()
    }

    fn layout_with_measured(
        sizes: &[(u32, u32)],
        gap: u32,
        view_w: u32,
        view_h: u32,
    ) -> StripLayout {
        let dims = vec![(612.0, 792.0); sizes.len()];
        let crops = DocCrops::uniform(sizes.len(), CropBox::full());
        StripLayout::build(
            &dims,
            &crops,
            false,
            &measured(sizes),
            view_w,
            view_h,
            FitMode::Width,
            1.0,
            gap,
            ViewMode::Continuous,
            0,
        )
    }

    fn px(buf: &[u8], view_w: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * view_w as usize + x as usize) * 4;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    }

    fn colors() -> StripColors {
        StripColors {
            gutter: Rgb::new(0, 0, 0),
            strip: Rgb::new(50, 50, 50),
            line: Rgb::new(200, 200, 200),
            badge_edge: Rgb::new(255, 255, 255),
        }
    }

    #[test]
    fn stacks_pages_with_gaps() {
        let layout = layout_with_measured(&[(600, 1000), (600, 1000), (600, 1000)], 10, 800, 600);
        assert_eq!(layout.slots.len(), 3);
        assert_eq!(
            layout.slots,
            vec![
                PageSlot {
                    page: 0,
                    y: 0,
                    x: 100,
                    w: 600,
                    h: 1000
                },
                PageSlot {
                    page: 1,
                    y: 1010,
                    x: 100,
                    w: 600,
                    h: 1000
                },
                PageSlot {
                    page: 2,
                    y: 2020,
                    x: 100,
                    w: 600,
                    h: 1000
                },
            ]
        );
        assert_eq!(layout.total_h, 3020);
        assert_eq!(layout.strip_w, 800);
        assert_eq!(layout.gap, 10);

        let single = StripLayout::build(
            &[(612.0, 792.0); 4],
            &DocCrops::uniform(4, CropBox::full()),
            false,
            &measured(&[(600, 1000); 4]),
            800,
            600,
            FitMode::Width,
            1.0,
            12,
            ViewMode::Single,
            2,
        );
        assert_eq!(single.slots.len(), 1);
        assert_eq!(single.slots[0].page, 2);
        assert_eq!(single.gap, 0);
        assert_eq!(single.total_h, 1000);
    }

    #[test]
    fn gap_belongs_to_upper_page() {
        let layout = layout_with_measured(&[(600, 1000); 3], 10, 800, 600);
        assert_eq!(layout.slot_at_doc_y(0), 0);
        assert_eq!(layout.slot_at_doc_y(999), 0);
        assert_eq!(layout.slot_at_doc_y(1000), 0);
        assert_eq!(layout.slot_at_doc_y(1009), 0);
        assert_eq!(layout.slot_at_doc_y(1010), 1);
        assert_eq!(layout.slot_at_doc_y(u64::MAX), 2);
        assert_eq!(
            layout.slots[layout.slot_at_doc_y(1005)].page,
            0,
            "gap row belongs to the upper page"
        );
        let empty = StripLayout::build(
            &[],
            &DocCrops::uniform(0, CropBox::full()),
            false,
            &[],
            800,
            600,
            FitMode::Width,
            1.0,
            10,
            ViewMode::Continuous,
            0,
        );
        assert_eq!(empty.slot_at_doc_y(50), 0);
    }

    #[test]
    fn visible_spans_seam() {
        let layout = layout_with_measured(&[(600, 1000); 3], 10, 800, 600);
        assert_eq!(layout.visible(0, 600), 0..=0);
        assert_eq!(layout.visible(900, 200), 0..=1);
        assert_eq!(layout.visible(1005, 200), 0..=1);
        assert_eq!(layout.visible(1200, 100), 1..=1);
        assert_eq!(layout.visible(2400, 600), 2..=2);
        assert_eq!(layout.visible(999_999, 600), 2..=2);
        assert_eq!(layout.visible(0, 0), 0..=0);
    }

    #[test]
    fn center_page_for_status() {
        let layout = layout_with_measured(&[(600, 1000); 3], 10, 800, 600);
        assert_eq!(layout.center_page(0, 600), 0);
        assert_eq!(layout.center_page(1900, 200), 1);
        assert_eq!(layout.center_page(3000, 600), 2);

        let empty = layout_with_measured(&[], 10, 800, 600);
        assert_eq!(empty.center_page(0, 600), 0);
        assert!(empty.slots.is_empty());
        assert_eq!(empty.total_h, 0);
        assert_eq!(empty.strip_w, 800);
    }

    #[test]
    fn narrow_pages_centered_scroll_x_clamped() {
        let narrow = layout_with_measured(&[(600, 1000); 2], 10, 800, 600);
        assert_eq!(narrow.strip_w, 800);
        assert_eq!(narrow.strip_x(0), 100);
        assert_eq!(narrow.max_scroll_x(800), 0);

        let wide = layout_with_measured(&[(1400, 1000); 2], 10, 800, 600);
        assert_eq!(wide.strip_w, 1400);
        assert_eq!(wide.strip_x(0), 0);
        assert_eq!(wide.max_scroll_x(800), 600);
        assert_eq!(wide.max_scroll_x(2000), 0);

        assert_eq!(StripLayout::preserve_scroll_x(0, 800, 800, 800, 800), 0);
        assert_eq!(StripLayout::preserve_scroll_x(0, 1400, 800, 2800, 800), 400);
        assert_eq!(
            StripLayout::preserve_scroll_x(600, 1400, 800, 2800, 800),
            1600
        );
        assert_eq!(
            StripLayout::preserve_scroll_x(300, 1000, 800, 2000, 800),
            1000
        );
        assert_eq!(StripLayout::preserve_scroll_x(u32::MAX, 0, 800, 0, 800), 0);
        assert_eq!(StripLayout::preserve_scroll_x(0, 1600, 800, 1600, 400), 200);
    }

    #[test]
    fn short_doc_vertically_centered_max_scroll_zero() {
        let layout = layout_with_measured(&[(600, 500)], 0, 800, 800);
        assert_eq!(layout.total_h, 500);
        assert_eq!(layout.y_offset(800), 150);
        assert_eq!(layout.max_scroll_y(800), 0);
        assert_eq!(layout.visible(0, 800), 0..=0);
        assert_eq!(layout.viewport_to_page(0, 100, 0, 0, 800), None);
        assert_eq!(
            layout.viewport_to_page(100, 200, 0, 0, 800),
            Some((0, 0, 50))
        );
    }

    #[test]
    fn center_anchor_survives_2x_zoom_within_1px() {
        let dims = vec![(612.0, 792.0); 6];
        let crops = DocCrops::uniform(6, CropBox::full());
        let at1 = StripLayout::build(
            &dims,
            &crops,
            false,
            &[],
            VIEW_W,
            VIEW_H,
            FitMode::Width,
            1.0,
            8,
            ViewMode::Continuous,
            0,
        );
        let doc_y = 1500u64;
        let anchor = at1.center_anchor(doc_y, VIEW_H);
        assert_eq!(anchor.page, 1);
        let center_at_1 = doc_y + VIEW_H as u64 / 2;
        let slot1 = at1.slots[at1.slot_for_page(anchor.page).unwrap()];
        let target_frac = (center_at_1 - slot1.y) as f32 / slot1.h as f32;
        assert!((target_frac - anchor.frac).abs() < 1e-6);

        let at2 = StripLayout::build(
            &dims,
            &crops,
            false,
            &[],
            VIEW_W,
            VIEW_H,
            FitMode::Width,
            2.0,
            8,
            ViewMode::Continuous,
            0,
        );
        let restored = at2.doc_y_for_center(anchor, VIEW_H);
        let new_slot = at2.slots[at2.slot_for_page(anchor.page).unwrap()];
        let expected_center = new_slot.y as f64 + anchor.frac as f64 * new_slot.h as f64;
        let center = restored as f64 + VIEW_H as f64 / 2.0;
        assert!(
            (center - expected_center).abs() <= 1.0,
            "center {center} vs {expected_center}"
        );
        assert!(restored <= at2.max_scroll_y(VIEW_H));
    }

    #[test]
    fn viewport_to_page_none_in_gap_and_gutter() {
        let layout = layout_with_measured(&[(600, 1000); 3], 10, 800, 600);
        assert_eq!(layout.viewport_to_page(0, 0, 0, 0, 600), None);
        assert_eq!(layout.viewport_to_page(150, 0, 0, 0, 600), Some((0, 50, 0)));
        assert_eq!(layout.viewport_to_page(750, 0, 0, 0, 600), None);
        assert_eq!(layout.viewport_to_page(0, 45, 950, 0, 600), None);
        assert_eq!(
            layout.viewport_to_page(150, 45, 950, 0, 600),
            Some((0, 50, 995))
        );
        assert_eq!(layout.viewport_to_page(150, 55, 950, 0, 600), None);
        assert_eq!(
            layout.viewport_to_page(150, 65, 950, 0, 600),
            Some((1, 50, 5))
        );
        assert_eq!(
            layout.viewport_to_page(0, 0, 1010, 200, 600),
            Some((1, 100, 0))
        );
        assert_eq!(layout.viewport_to_page(150, 200, 2900, 0, 600), None);
    }

    #[test]
    fn composite_divider_rows() {
        let layout = layout_with_measured(&[(600, 1000); 2], 4, 600, 1200);
        let page0 = solid_page(600, 1000, [10, 20, 30]);
        let page1 = solid_page(600, 1000, [40, 50, 60]);
        let lookup = |page: usize| -> Option<&RenderedPage> {
            match page {
                0 => Some(&page0),
                1 => Some(&page1),
                _ => None,
            }
        };
        let crop = |_: usize| CropBox::full();
        let mut buf = Vec::new();
        composite_viewport(
            &mut buf,
            600,
            1200,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );

        assert_eq!(px(&buf, 600, 0, 0), [10, 20, 30, 255]);
        assert_eq!(px(&buf, 600, 0, 999), [10, 20, 30, 255]);
        assert_eq!(px(&buf, 600, 0, 1000), [200, 200, 200, 255]);
        assert_eq!(px(&buf, 600, 300, 1001), [50, 50, 50, 255]);
        assert_eq!(px(&buf, 600, 599, 1002), [50, 50, 50, 255]);
        assert_eq!(px(&buf, 600, 0, 1003), [200, 200, 200, 255]);
        assert_eq!(px(&buf, 600, 0, 1004), [40, 50, 60, 255]);
        assert_eq!(buf.len(), 600usize * 1200 * 4);
    }

    #[test]
    fn zero_gap_stacks_pages_flush_without_divider() {
        let layout = layout_with_measured(&[(600, 1000); 2], 0, 600, 1200);
        assert_eq!(layout.gap, 0);
        assert_eq!(
            layout.slots[0].y + layout.slots[0].h as u64,
            layout.slots[1].y,
            "seamless pages must touch edge to edge"
        );
        assert_eq!(layout.total_h, 2000);

        let page0 = solid_page(600, 1000, [10, 20, 30]);
        let page1 = solid_page(600, 1000, [40, 50, 60]);
        let lookup = |page: usize| -> Option<&RenderedPage> {
            match page {
                0 => Some(&page0),
                1 => Some(&page1),
                _ => None,
            }
        };
        let crop = |_: usize| CropBox::full();
        let mut buf = Vec::new();
        composite_viewport(
            &mut buf,
            600,
            1200,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );
        assert_eq!(px(&buf, 600, 0, 999), [10, 20, 30, 255]);
        assert_eq!(px(&buf, 600, 300, 1000), [40, 50, 60, 255]);
        assert_eq!(px(&buf, 600, 599, 1000), [40, 50, 60, 255]);
    }

    #[test]
    fn composite_clips_partial_page() {
        let layout = layout_with_measured(&[(600, 1000); 2], 10, 600, 400);
        let page0 = solid_page(600, 1000, [10, 20, 30]);
        let page1 = solid_page(600, 1000, [90, 100, 110]);
        let lookup = |page: usize| -> Option<&RenderedPage> {
            match page {
                0 => Some(&page0),
                1 => Some(&page1),
                _ => None,
            }
        };
        let crop = |_: usize| CropBox::full();
        let mut buf = Vec::new();

        composite_viewport(
            &mut buf,
            600,
            400,
            &layout,
            500,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );
        assert_eq!(px(&buf, 600, 0, 0), [10, 20, 30, 255]);
        assert_eq!(px(&buf, 600, 599, 399), [10, 20, 30, 255]);

        composite_viewport(
            &mut buf,
            600,
            400,
            &layout,
            900,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );
        assert_eq!(px(&buf, 600, 0, 99), [10, 20, 30, 255]);
        assert_eq!(px(&buf, 600, 0, 100), [200, 200, 200, 255]);
        assert_eq!(px(&buf, 600, 0, 200), [90, 100, 110, 255]);

        composite_viewport(
            &mut buf,
            600,
            400,
            &layout,
            4000,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );
        for (x, y) in [(0, 0), (300, 200), (599, 399)] {
            assert_eq!(px(&buf, 600, x, y), [0, 0, 0, 255]);
        }
    }

    #[test]
    fn overlay_maps_with_crop() {
        let layout = layout_with_measured(&[(400, 600)], 0, 400, 600);
        let page = solid_page(400, 600, [10, 20, 30]);
        let crop_box = CropBox {
            left: 0.1,
            top: 0.1,
            right: 0.9,
            bottom: 0.9,
        };
        let lookup = |_: usize| -> Option<&RenderedPage> { Some(&page) };
        let crop = move |_: usize| crop_box;
        let rect = NormRect {
            x0: 0.1,
            y0: 0.1,
            x1: 0.5,
            y1: 0.5,
        };
        // The overlay rect maps through the page crop, not the raw page.
        let (rx0, ry0, rx1, ry1) = rect.to_cropped_px(crop_box, 400, 600);
        assert_eq!((rx0, ry0), (0, 0));
        assert!((200..=201).contains(&rx1), "crop-mapped right edge {rx1}");
        assert!((300..=301).contains(&ry1), "crop-mapped bottom edge {ry1}");

        let overlay = Overlay {
            page: 0,
            rect,
            color: Rgb::new(255, 0, 0),
            fill_pct: 100,
            border_px: 0,
            badge_px: 8,
        };
        let mut buf = Vec::new();
        composite_viewport(
            &mut buf,
            400,
            600,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[overlay],
        );

        let red = [255, 0, 0, 255];
        let paper = [10, 20, 30, 255];
        let edge = [255, 255, 255, 255];
        assert_eq!(px(&buf, 400, 1, 1), red);
        assert_eq!(px(&buf, 400, rx1 as u32 - 1, ry1 as u32 - 1), red);
        assert_eq!(px(&buf, 400, rx1 as u32 + 20, 1), paper);
        assert_eq!(px(&buf, 400, 1, ry1 as u32 + 20), paper);
        assert_eq!(px(&buf, 400, rx1 as u32, ry0 as u32), edge);
        assert_eq!(px(&buf, 400, rx1 as u32 + 3, 3), red);

        let point_overlay = Overlay {
            rect: NormRect {
                x0: 0.5,
                y0: 0.5,
                x1: 0.5,
                y1: 0.5,
            },
            border_px: 0,
            ..overlay
        };
        let (px0, py0, _, _) = point_overlay.rect.to_cropped_px(crop_box, 400, 600);
        composite_viewport(
            &mut buf,
            400,
            600,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[point_overlay],
        );
        assert_eq!(px(&buf, 400, 10, 10), paper);
        assert_eq!(px(&buf, 400, px0 as u32 - 4, py0 as u32 - 4), edge);
        assert_eq!(px(&buf, 400, px0 as u32 - 1, py0 as u32 - 1), red);

        let off_page = Overlay { page: 7, ..overlay };
        composite_viewport(
            &mut buf,
            400,
            600,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[off_page],
        );
        assert_eq!(px(&buf, 400, 10, 10), paper);
    }

    fn key(page: usize) -> RenderKey {
        RenderKey {
            page,
            view_w: 800,
            view_h: 600,
            fit: FitMode::Width,
            zoom_milli: 1000,
            crop: CropBox::full(),
            ink: InkMode::Theme,
            bg: Rgb::new(0, 0, 0),
            fg: Rgb::new(255, 255, 255),
            doc_gen: 1,
        }
    }

    fn tiny_page(w: u32, h: u32) -> RenderedPage {
        solid_page(w, h, [1, 2, 3])
    }

    #[test]
    fn cache_lru_and_byte_budget_and_pinned() {
        let mut cache = PageCache::new(2, 64 * 1024 * 1024);
        cache.insert(key(0), tiny_page(4, 4), &[]);
        cache.insert(key(1), tiny_page(4, 4), &[]);
        assert!(cache.get(&key(0)).is_some());
        cache.insert(key(2), tiny_page(4, 4), &[]);
        assert!(cache.contains(&key(0)), "recently used entry survived");
        assert!(!cache.contains(&key(1)), "LRU entry evicted");
        assert!(cache.contains(&key(2)));
        assert_eq!(cache.len(), 2);

        let mut pinned = PageCache::new(2, 64 * 1024 * 1024);
        pinned.insert(key(0), tiny_page(4, 4), &[0]);
        pinned.insert(key(1), tiny_page(4, 4), &[0]);
        pinned.insert(key(2), tiny_page(4, 4), &[0]);
        assert!(pinned.contains(&key(0)), "pinned page kept");
        assert!(!pinned.contains(&key(1)));
        assert!(pinned.contains(&key(2)));
        assert_eq!(pinned.len(), 2);

        let mut budget = PageCache::new(10, 3000);
        budget.insert(key(0), tiny_page(20, 20), &[]);
        assert_eq!(budget.total_bytes(), 1600);
        budget.insert(key(1), tiny_page(20, 20), &[]);
        assert!(budget.total_bytes() <= budget.max_bytes());
        assert_eq!(budget.len(), 1);
        assert!(budget.contains(&key(1)));
        assert!(!budget.contains(&key(0)));

        budget.clear();
        assert!(budget.is_empty());
        assert_eq!(budget.total_bytes(), 0);
        assert_eq!(PageCache::default().cap(), 5);
        assert_eq!(PageCache::default().max_bytes(), 192 * 1024 * 1024);
    }

    #[test]
    fn cache_key_miss_on_zoom_ink_theme_docgen() {
        let mut cache = PageCache::new(4, 64 * 1024 * 1024);
        let base = key(0);
        cache.insert(base, tiny_page(4, 4), &[]);
        assert!(cache.contains(&base));
        assert!(cache.peek(&base).is_some());

        let misses = [
            RenderKey {
                zoom_milli: 2000,
                ..base
            },
            RenderKey {
                ink: InkMode::Paper,
                ..base
            },
            RenderKey {
                bg: Rgb::new(9, 9, 9),
                ..base
            },
            RenderKey {
                fg: Rgb::new(9, 9, 9),
                ..base
            },
            RenderKey { doc_gen: 2, ..base },
            RenderKey {
                view_w: 900,
                ..base
            },
            RenderKey {
                fit: FitMode::Page,
                ..base
            },
            RenderKey {
                crop: CropBox {
                    left: 0.1,
                    top: 0.1,
                    right: 0.9,
                    bottom: 0.9,
                },
                ..base
            },
        ];
        for miss in misses {
            assert!(!cache.contains(&miss), "{miss:?}");
            assert!(cache.peek(&miss).is_none());
        }
        assert!(cache.contains(&base), "base key untouched by misses");

        cache.insert(base, tiny_page(4, 4), &[]);
        assert_eq!(cache.len(), 1, "duplicate key deduped");
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let empty = StripLayout::build(
            &[],
            &DocCrops::uniform(0, CropBox::full()),
            false,
            &[],
            0,
            0,
            FitMode::Page,
            0.0,
            0,
            ViewMode::Single,
            0,
        );
        assert!(empty.slots.is_empty());
        assert_eq!(empty.max_scroll_y(0), 0);
        assert_eq!(empty.max_scroll_x(u32::MAX), 0);
        assert_eq!(empty.y_offset(0), 0);
        assert_eq!(empty.visible(0, 0), 0..=0);
        assert_eq!(empty.viewport_to_page(0, 0, u64::MAX, u32::MAX, 0), None);
        assert_eq!(empty.strip_x(9), 0);
        assert_eq!(empty.slot_for_page(3), None);
        assert_eq!(empty.page_top(3), 0);
        assert_eq!(
            empty.top_anchor(u64::MAX),
            ScrollAnchor { page: 0, frac: 0.0 }
        );
        assert_eq!(
            empty.center_anchor(u64::MAX, u32::MAX),
            ScrollAnchor { page: 0, frac: 0.0 }
        );
        assert_eq!(empty.doc_y_for_top(ScrollAnchor { page: 9, frac: 1.0 }), 0);
        assert_eq!(
            empty.doc_y_for_center(ScrollAnchor { page: 9, frac: 1.0 }, u32::MAX),
            0
        );

        let mut buf = Vec::new();
        let none = |_: usize| -> Option<&RenderedPage> { None };
        let full = |_: usize| CropBox::full();
        composite_viewport(
            &mut buf,
            0,
            0,
            &empty,
            u64::MAX,
            u32::MAX,
            &none,
            &full,
            colors(),
            &[],
        );
        assert!(buf.is_empty());

        let layout = layout_with_measured(&[(600, 1000)], 5, 800, 600);
        composite_viewport(
            &mut buf,
            800,
            600,
            &layout,
            u64::MAX,
            u32::MAX,
            &none,
            &full,
            colors(),
            &[],
        );
        assert_eq!(buf.len(), 800usize * 600 * 4);
        assert_eq!(px(&buf, 800, 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn short_doc_center_page_accounts_for_vertical_centering() {
        let layout = layout_with_measured(&[(400, 100); 4], 0, 800, 800);
        assert_eq!(layout.total_h, 400);
        assert_eq!(layout.y_offset(800), 200);
        assert_eq!(layout.center_page(0, 800), 2);
        let anchor = layout.center_anchor(0, 800);
        assert_eq!(anchor.page, 2);
        assert!((anchor.frac - 0.0).abs() < 1e-4);
    }

    #[test]
    fn visible_page_rect_tracks_pan_and_clip() {
        let layout = layout_with_measured(&[(600, 1000), (600, 1000)], 10, 800, 600);
        assert_eq!(
            layout.visible_page_rect(0, 500, 0, 800, 600),
            Some(PixelRect {
                x: 0,
                y: 500,
                w: 600,
                h: 500
            })
        );
        assert_eq!(layout.visible_page_rect(1, 0, 0, 800, 600), None);
        assert_eq!(layout.visible_page_rect(9, 0, 0, 800, 600), None);

        let wide = layout_with_measured(&[(1400, 1000)], 0, 800, 600);
        assert_eq!(
            wide.visible_page_rect(0, 0, 200, 800, 600),
            Some(PixelRect {
                x: 200,
                y: 0,
                w: 800,
                h: 600
            })
        );

        let short = layout_with_measured(&[(600, 400)], 0, 800, 800);
        assert_eq!(
            short.visible_page_rect(0, 0, 0, 800, 800),
            Some(PixelRect {
                x: 0,
                y: 0,
                w: 600,
                h: 400
            })
        );
    }

    #[test]
    fn badge_rect_clamps_inside_page() {
        let crop = CropBox {
            left: 0.1,
            top: 0.1,
            right: 0.9,
            bottom: 0.9,
        };
        let rect = NormRect {
            x0: 0.85,
            y0: 0.1,
            x1: 0.9,
            y1: 0.2,
        };
        let (bx, by, size) = badge_px_rect(rect, crop, 400, 600, 8);
        assert_eq!(size, 8);
        assert!(bx >= 0 && bx + size <= 400, "{bx}");
        assert!(by >= 0 && by + size <= 600, "{by}");

        let point = NormRect {
            x0: 1.0,
            y0: 0.0,
            x1: 1.0,
            y1: 0.0,
        };
        let (px, py, psize) = badge_px_rect(point, crop, 400, 600, 10);
        assert!(px >= 0 && px + psize <= 400, "{px}");
        assert!(py >= 0 && py + psize <= 600, "{py}");

        let norm = badge_norm_rect(rect, crop, 400, 600, 8);
        assert!(norm.x1 <= 1.0 && norm.y1 <= 1.0);
        assert!(!norm.is_point());
    }

    #[test]
    fn cache_touch_and_capacity_estimate() {
        let mut cache = PageCache::new(2, 64 * 1024 * 1024);
        cache.insert(key(0), tiny_page(4, 4), &[]);
        cache.insert(key(1), tiny_page(4, 4), &[]);
        cache.touch(&key(0));
        cache.insert(key(2), tiny_page(4, 4), &[]);
        assert!(cache.contains(&key(0)));
        assert!(!cache.contains(&key(1)));

        let mut small = PageCache::new(2, 1000);
        assert!(small.can_insert_without_evicting(200, &[0]));
        small.insert(key(0), tiny_page(4, 4), &[]);
        small.insert(key(1), tiny_page(4, 4), &[]);
        assert!(!small.can_insert_without_evicting(0, &[0, 1]));

        let roomy = PageCache::new(5, 1000);
        assert!(roomy.can_insert_without_evicting(100, &[0]));
        assert!(!roomy.can_insert_without_evicting(2000, &[0]));
        assert!(!roomy.can_insert_without_evicting(100, &[0, 1, 2, 3, 4]));
    }

    fn styled_overlay(rect: NormRect) -> StyledOverlay {
        StyledOverlay {
            base: Overlay {
                page: 0,
                rect,
                color: Rgb::new(255, 0, 0),
                fill_pct: 100,
                border_px: 0,
                badge_px: 0,
            },
            underline_px: 2,
            dashed: false,
            hollow_badge: false,
        }
    }

    fn composite_styled(overlay: StyledOverlay, buf: &mut Vec<u8>) {
        let layout = layout_with_measured(&[(400, 600)], 0, 400, 600);
        let page = solid_page(400, 600, [10, 20, 30]);
        let lookup = |_: usize| -> Option<&RenderedPage> { Some(&page) };
        let crop = |_: usize| CropBox::full();
        composite_viewport_styled(
            buf,
            400,
            600,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[overlay],
        );
    }

    #[test]
    fn underline_solid_draws_below_text_rect_without_touching_text() {
        let rect = NormRect {
            x0: 0.25,
            y0: 0.25,
            x1: 0.75,
            y1: 0.5,
        };
        let (rx0, ry0, rx1, ry1) = rect.to_cropped_px(CropBox::full(), 400, 600);
        assert_eq!((rx0, ry0, rx1, ry1), (100, 150, 300, 300));

        let overlay = styled_overlay(rect);
        let mut buf = Vec::new();
        composite_styled(overlay, &mut buf);

        let red = [255, 0, 0, 255];
        let paper = [10, 20, 30, 255];
        let underline = Rgb::new(255, 0, 0).mix(colors().badge_edge, 0.15);
        let line = [underline.r, underline.g, underline.b, 255];
        assert_ne!(line, red, "underline color differs from the fill");

        assert_eq!(px(&buf, 400, 150, 149), paper, "above the text rect");
        assert_eq!(px(&buf, 400, 150, 150), red, "first text row");
        assert_eq!(px(&buf, 400, 150, 299), red, "last text row untouched");
        assert_eq!(px(&buf, 400, 150, 300), paper, "gap before the underline");
        assert_eq!(px(&buf, 400, 150, 301), line, "first underline row");
        assert_eq!(px(&buf, 400, 150, 302), line, "second underline row");
        assert_eq!(px(&buf, 400, 150, 303), paper, "underline height is 2px");
        assert_eq!(px(&buf, 400, 99, 301), paper, "left of the underline");
        assert_eq!(px(&buf, 400, 100, 301), line);
        assert_eq!(px(&buf, 400, 299, 301), line);
        assert_eq!(px(&buf, 400, 300, 301), paper, "right of the underline");
    }

    #[test]
    fn underline_dashed_alternates_6_on_3_off() {
        let rect = NormRect {
            x0: 0.25,
            y0: 0.25,
            x1: 0.75,
            y1: 0.5,
        };
        let overlay = StyledOverlay {
            underline_px: 3,
            dashed: true,
            ..styled_overlay(rect)
        };
        let mut buf = Vec::new();
        composite_styled(overlay, &mut buf);

        let paper = [10, 20, 30, 255];
        let underline = Rgb::new(255, 0, 0).mix(colors().badge_edge, 0.15);
        let line = [underline.r, underline.g, underline.b, 255];

        for x in 100..=117u32 {
            let expected = if (x - 100) % 9 < 6 { line } else { paper };
            assert_eq!(px(&buf, 400, x, 301), expected, "dash pixel at x={x}");
            assert_eq!(px(&buf, 400, x, 303), expected, "dash rows share x={x}");
        }
        assert_eq!(px(&buf, 400, 105, 301), line, "6th dash pixel on");
        assert_eq!(px(&buf, 400, 106, 301), paper, "7th dash pixel off");
        assert_eq!(px(&buf, 400, 108, 301), paper, "9th dash pixel off");
        assert_eq!(px(&buf, 400, 109, 301), line, "pattern restarts at 9");
        assert_eq!(
            px(&buf, 400, 400 - 1, 301),
            paper,
            "underline ends at rect x1"
        );
    }

    #[test]
    fn hollow_badge_draws_ring_with_transparent_center() {
        let rect = NormRect {
            x0: 0.25,
            y0: 0.25,
            x1: 0.75,
            y1: 0.5,
        };
        let overlay = StyledOverlay {
            base: Overlay {
                fill_pct: 0,
                badge_px: 8,
                ..styled_overlay(rect).base
            },
            hollow_badge: true,
            ..styled_overlay(rect)
        };
        let mut buf = Vec::new();
        composite_styled(overlay, &mut buf);

        let (bx, by, size) = badge_px_rect(rect, CropBox::full(), 400, 600, 8);
        assert_eq!((bx, by, size), (300, 150, 8));
        let bx = bx as u32;
        let by = by as u32;
        let size = size as u32;

        let red = [255, 0, 0, 255];
        let paper = [10, 20, 30, 255];

        assert_eq!(px(&buf, 400, bx, by), red, "top-left ring corner");
        assert_eq!(px(&buf, 400, bx + size - 1, by), red, "top-right ring");
        assert_eq!(px(&buf, 400, bx, by + size - 1), red, "bottom-left ring");
        assert_eq!(
            px(&buf, 400, bx + size - 1, by + size - 1),
            red,
            "bottom-right ring"
        );
        assert_eq!(px(&buf, 400, bx + 3, by + 3), paper, "hollow center");
        assert_eq!(px(&buf, 400, bx + 4, by + 4), paper, "hollow center");
        assert_eq!(px(&buf, 400, bx + 5, by + 5), paper, "hollow center");
        assert_eq!(px(&buf, 400, bx, by + 4), red, "left ring edge");
        assert_eq!(px(&buf, 400, bx + size - 1, by + 4), red, "right ring edge");
        assert_eq!(px(&buf, 400, bx + size, by + 4), paper, "outside the badge");
        assert_eq!(px(&buf, 400, bx + 3, by - 1), paper, "above the badge");
    }

    #[test]
    fn strip_colors_follow_ink_mode() {
        let theme = Theme {
            bg: Rgb::new(30, 30, 46),
            fg: Rgb::new(205, 214, 244),
            source: crate::theme::ThemeSource::Osc,
        };
        let themed = strip_colors(theme, InkMode::Theme);
        assert_eq!(themed.gutter, theme.bg);
        assert_eq!(themed.strip, theme.bg.mix(theme.fg, 0.08));
        assert_eq!(themed.line, theme.bg.mix(theme.fg, 0.22));
        assert_eq!(themed.badge_edge, theme.fg);

        let paper = strip_colors(theme, InkMode::Paper);
        assert_eq!(paper.gutter, theme.bg);
        assert_eq!(paper.strip, theme.bg.mix(theme.fg, 0.12));
        assert_eq!(paper.line, theme.bg.mix(theme.fg, 0.28));
        assert_eq!(paper.badge_edge, Rgb::new(0x18, 0x18, 0x1b));
    }

    #[test]
    fn cache_evicts_other_docs_same_page_number() {
        let mut cache = PageCache::new(5, 192 * 1024 * 1024);
        for doc_gen in 1..=22u32 {
            let key = RenderKey {
                page: 0,
                view_w: 1200,
                view_h: 720,
                fit: FitMode::Width,
                zoom_milli: 1000,
                crop: CropBox::full(),
                ink: InkMode::Theme,
                bg: Rgb::new(0x1e, 0x1e, 0x2e),
                fg: Rgb::new(0xcd, 0xd6, 0xf4),
                doc_gen,
            };
            let page = RenderedPage {
                width: 100,
                height: 100,
                rgba: vec![0u8; 100 * 100 * 4],
                image_rects: Vec::new(),
            };
            cache.insert(key, page, &[0]);
        }
        assert_eq!(cache.len(), 5, "page 0 of other docs must be evicted");
    }

    fn layout_spread(
        sizes: &[(u32, u32)],
        gap: u32,
        view_w: u32,
        view_h: u32,
        gutter: u32,
    ) -> StripLayout {
        let dims = vec![(612.0, 792.0); sizes.len()];
        let crops = DocCrops::uniform(sizes.len(), CropBox::full());
        StripLayout::build_spread(
            &dims,
            &crops,
            false,
            &measured(sizes),
            view_w,
            view_h,
            FitMode::Width,
            1.0,
            gap,
            ViewMode::Continuous,
            0,
            SpreadMode::Dual,
            gutter,
        )
    }

    #[test]
    fn spread_pairs_pages_into_rows() {
        let layout = layout_spread(&[(380, 500); 5], 10, 800, 600, 40);
        assert_eq!(layout.spread, SpreadMode::Dual);
        assert_eq!(layout.page_view_w, 380);
        assert_eq!(layout.slots.len(), 5);
        assert_eq!(layout.strip_w, 800);
        assert_eq!(layout.total_h, 1520);

        let row_of = |page: usize| layout.slots[layout.slot_for_page(page).unwrap()];
        assert_eq!(row_of(0).x, 0);
        assert_eq!(row_of(1).x, 420);
        assert_eq!(row_of(0).y, row_of(1).y);
        assert_eq!(row_of(2).x, 0);
        assert_eq!(row_of(3).x, 420);
        assert_eq!(row_of(2).y, row_of(3).y);
        assert_eq!(row_of(4).x, 0, "odd last page sits alone on the left");
        assert_eq!(row_of(0).y, 0);
        assert_eq!(row_of(2).y, 510);
        assert_eq!(row_of(4).y, 1020);

        assert_eq!(layout.row_range(1), 0..=1);
        assert_eq!(layout.row_range(3), 2..=3);
        assert_eq!(layout.row_range(4), 4..=4);
        assert_eq!(layout.row_bottom(1), 500);
        assert_eq!(layout.row_bottom(4), 1520);
    }

    #[test]
    fn spread_gutter_clamps_and_splits_view() {
        let wide = layout_spread(&[(100, 100); 2], 0, 1000, 600, 900);
        assert_eq!(wide.page_view_w, 375, "gutter clamps to view_w / 4");

        let none = layout_spread(&[(100, 100); 2], 0, 800, 600, 0);
        assert_eq!(none.page_view_w, 400);

        let tiny = layout_spread(&[(100, 100); 2], 0, 1, 600, 0);
        assert_eq!(tiny.page_view_w, 1, "page view never collapses to zero");
    }

    #[test]
    fn single_view_mode_ignores_dual_spread() {
        let dims = vec![(612.0, 792.0); 3];
        let crops = DocCrops::uniform(3, CropBox::full());
        let layout = StripLayout::build_spread(
            &dims,
            &crops,
            false,
            &measured(&[(600, 1000); 3]),
            800,
            600,
            FitMode::Width,
            1.0,
            10,
            ViewMode::Single,
            1,
            SpreadMode::Dual,
            40,
        );
        assert_eq!(layout.spread, SpreadMode::Single);
        assert_eq!(layout.page_view_w, 800);
        assert_eq!(layout.slots.len(), 1);
        assert_eq!(layout.slots[0].page, 1);
        assert_eq!(layout.slots[0].x, 100);
        assert_eq!(layout.total_h, 1000);
    }

    #[test]
    fn build_matches_build_spread_single() {
        let sizes = [(600, 1000), (700, 900), (500, 1200), (600, 800)];
        let dims = vec![(612.0, 792.0); sizes.len()];
        let crops = DocCrops::uniform(sizes.len(), CropBox::full());
        let plain = StripLayout::build(
            &dims,
            &crops,
            false,
            &measured(&sizes),
            800,
            600,
            FitMode::Width,
            1.0,
            10,
            ViewMode::Continuous,
            0,
        );
        let explicit = StripLayout::build_spread(
            &dims,
            &crops,
            false,
            &measured(&sizes),
            800,
            600,
            FitMode::Width,
            1.0,
            10,
            ViewMode::Continuous,
            0,
            SpreadMode::Single,
            24,
        );
        assert_eq!(plain, explicit);
    }

    #[test]
    fn spread_viewport_to_page_hits_left_right_and_gutter() {
        let layout = layout_spread(&[(380, 500); 3], 4, 800, 600, 40);
        assert_eq!(
            layout.viewport_to_page(100, 10, 0, 0, 600),
            Some((0, 100, 10))
        );
        assert_eq!(
            layout.viewport_to_page(379, 10, 0, 0, 600),
            Some((0, 379, 10))
        );
        assert_eq!(layout.viewport_to_page(380, 10, 0, 0, 600), None, "gutter");
        assert_eq!(layout.viewport_to_page(419, 10, 0, 0, 600), None, "gutter");
        assert_eq!(
            layout.viewport_to_page(430, 10, 0, 0, 600),
            Some((1, 10, 10))
        );
        assert_eq!(
            layout.viewport_to_page(799, 10, 0, 0, 600),
            Some((1, 379, 10))
        );
        assert_eq!(layout.viewport_to_page(800, 10, 0, 0, 600), None);

        assert_eq!(
            layout.viewport_to_page(100, 10, 510, 0, 600),
            Some((2, 100, 16))
        );
        assert_eq!(
            layout.viewport_to_page(430, 10, 510, 0, 600),
            None,
            "solo page owns only the left column"
        );
    }

    #[test]
    fn spread_visible_includes_both_pages_of_row() {
        let layout = layout_spread(&[(380, 500); 5], 4, 800, 150, 40);
        assert_eq!(layout.visible(0, 100), 0..=1);
        assert_eq!(
            layout.visible(500, 100),
            0..=3,
            "row straddle adds next row"
        );
        assert_eq!(layout.visible(1000, 50), 2..=4);
        assert_eq!(layout.visible(1500, 50), 4..=4);
    }

    #[test]
    fn spread_composite_gap_bar_clears_taller_page() {
        let sizes = [(300, 100), (300, 160), (300, 80)];
        let layout = layout_spread(&sizes, 4, 640, 244, 20);
        assert_eq!(layout.page_view_w, 310);
        assert_eq!(layout.slots[0].x, 10);
        assert_eq!(layout.slots[1].x, 330);
        assert_eq!(layout.slots[0].y, 0);
        assert_eq!(layout.slots[1].y, 0);
        assert_eq!(layout.slots[2].y, 164);
        assert_eq!(layout.row_bottom(0), 160);

        let page0 = solid_page(300, 100, [10, 20, 30]);
        let page1 = solid_page(300, 160, [40, 50, 60]);
        let page2 = solid_page(300, 80, [70, 80, 90]);
        let lookup = |page: usize| -> Option<&RenderedPage> {
            match page {
                0 => Some(&page0),
                1 => Some(&page1),
                2 => Some(&page2),
                _ => None,
            }
        };
        let crop = |_: usize| CropBox::full();
        let mut buf = Vec::new();
        composite_viewport(
            &mut buf,
            640,
            244,
            &layout,
            0,
            0,
            &lookup,
            &crop,
            colors(),
            &[],
        );

        let left = [10, 20, 30, 255];
        let right = [40, 50, 60, 255];
        let last = [70, 80, 90, 255];
        let gutter = [0, 0, 0, 255];
        let line = [200, 200, 200, 255];
        let strip = [50, 50, 50, 255];

        assert_eq!(px(&buf, 640, 100, 99), left);
        assert_eq!(px(&buf, 640, 400, 159), right);
        assert_eq!(
            px(&buf, 640, 400, 100),
            right,
            "short left page must not paint a bar over the taller right page"
        );
        assert_eq!(px(&buf, 640, 10, 100), gutter, "column under short page");
        assert_eq!(px(&buf, 640, 400, 160), line, "row bottom line spans width");
        assert_eq!(px(&buf, 640, 400, 161), strip);
        assert_eq!(px(&buf, 640, 400, 162), strip);
        assert_eq!(px(&buf, 640, 400, 163), line);
        assert_eq!(
            px(&buf, 640, 100, 164),
            last,
            "next row starts below the bar"
        );
        assert_eq!(px(&buf, 640, 400, 164), gutter);
        assert_eq!(layout.total_h, 244);
    }
}
