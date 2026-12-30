use anyhow::{Result, bail};
use kurbo::{BezPath, CubicBez, PathEl, Point};

use crate::board_format::{BAND_TEX_WIDTH, CURVE_TEX_WIDTH, GLYPH_FLAG_EVEN_ODD, SlugGlyphMeta};

#[derive(Clone, Copy, Debug)]
pub struct QuadCurve {
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    pub p3: [f32; 2],
}

#[inline]
fn canon_f32(v: f32) -> f32 {
    if v == 0.0 || !v.is_finite() { 0.0 } else { v }
}

#[inline]
fn pt_f32(p: Point, scale: f64) -> [f32; 2] {
    [canon_f32((p.x * scale) as f32), canon_f32((p.y * scale) as f32)]
}

#[inline]
fn dist_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

/// Convert a `kurbo::BezPath` into closed quadratic Bézier curves in normalized space
/// (scaled by `coord_scale`, e.g. `1.0 / 1000.0` for hayro outlines).
/// Guarantees:
/// - Every open subpath is explicitly closed back to its `MoveTo` point.
/// - Adjacent curves share bit-identical `f32` endpoints (`q[i+1].p1 == q[i].p3`).
/// - `-0.0` is canonicalized to `+0.0`.
/// - `tol_src` is the cubic-to-quadratic tolerance in source coordinates (e.g. `0.05` in 1000-upem).
pub fn bezpath_to_quads(path: &BezPath, coord_scale: f64, tol_src: f64) -> Vec<QuadCurve> {
    let mut curves: Vec<QuadCurve> = Vec::new();
    let mut start_src = Point::ZERO;
    let mut cur_src = Point::ZERO;
    let mut start_f32 = [0.0f32; 2];
    let mut cur_f32 = [0.0f32; 2];
    let mut has_subpath = false;
    let mut subpath_has_segs = false;

    let close_subpath = |curves: &mut Vec<QuadCurve>,
                         has_subpath: &mut bool,
                         subpath_has_segs: &mut bool,
                         cur_f32: [f32; 2],
                         start_f32: [f32; 2]| {
        if *has_subpath && *subpath_has_segs && cur_f32 != start_f32 {
            let mid = [
                canon_f32(0.5 * (cur_f32[0] + start_f32[0])),
                canon_f32(0.5 * (cur_f32[1] + start_f32[1])),
            ];
            curves.push(QuadCurve {
                p1: cur_f32,
                p2: mid,
                p3: start_f32,
            });
        }
        *has_subpath = false;
        *subpath_has_segs = false;
    };

    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                close_subpath(
                    &mut curves,
                    &mut has_subpath,
                    &mut subpath_has_segs,
                    cur_f32,
                    start_f32,
                );
                start_src = p;
                cur_src = p;
                start_f32 = pt_f32(p, coord_scale);
                cur_f32 = start_f32;
                has_subpath = true;
                subpath_has_segs = false;
            }
            PathEl::LineTo(p) => {
                if !has_subpath {
                    start_src = p;
                    cur_src = p;
                    start_f32 = pt_f32(p, coord_scale);
                    cur_f32 = start_f32;
                    has_subpath = true;
                    continue;
                }
                let p3 = pt_f32(p, coord_scale);
                if p3 != cur_f32 && dist_sq(cur_f32, p3) > 1e-14 {
                    let mid = [
                        canon_f32(0.5 * (cur_f32[0] + p3[0])),
                        canon_f32(0.5 * (cur_f32[1] + p3[1])),
                    ];
                    curves.push(QuadCurve {
                        p1: cur_f32,
                        p2: mid,
                        p3,
                    });
                    cur_f32 = p3;
                    subpath_has_segs = true;
                }
                cur_src = p;
            }
            PathEl::QuadTo(c, p) => {
                if !has_subpath {
                    start_src = p;
                    cur_src = p;
                    start_f32 = pt_f32(p, coord_scale);
                    cur_f32 = start_f32;
                    has_subpath = true;
                    continue;
                }
                let p2 = pt_f32(c, coord_scale);
                let p3 = pt_f32(p, coord_scale);
                if p3 != cur_f32 || p2 != cur_f32 {
                    curves.push(QuadCurve {
                        p1: cur_f32,
                        p2,
                        p3,
                    });
                    cur_f32 = p3;
                    subpath_has_segs = true;
                }
                cur_src = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                if !has_subpath {
                    start_src = p;
                    cur_src = p;
                    start_f32 = pt_f32(p, coord_scale);
                    cur_f32 = start_f32;
                    has_subpath = true;
                    continue;
                }
                let cubic = CubicBez::new(cur_src, c1, c2, p);
                let target_end = pt_f32(p, coord_scale);
                let quads: Vec<_> = cubic.to_quads(tol_src).collect();
                let last_idx = quads.len().saturating_sub(1);
                for (qi, (_, _, q)) in quads.into_iter().enumerate() {
                    let p2 = pt_f32(q.p1, coord_scale);
                    let p3 = if qi == last_idx {
                        target_end
                    } else {
                        pt_f32(q.p2, coord_scale)
                    };
                    if p3 != cur_f32 || p2 != cur_f32 {
                        curves.push(QuadCurve {
                            p1: cur_f32,
                            p2,
                            p3,
                        });
                        cur_f32 = p3;
                        subpath_has_segs = true;
                    }
                }
                cur_src = p;
            }
            PathEl::ClosePath => {
                close_subpath(
                    &mut curves,
                    &mut has_subpath,
                    &mut subpath_has_segs,
                    cur_f32,
                    start_f32,
                );
                cur_src = start_src;
                cur_f32 = start_f32;
            }
        }
    }

    close_subpath(
        &mut curves,
        &mut has_subpath,
        &mut subpath_has_segs,
        cur_f32,
        start_f32,
    );

    curves
}

pub struct SlugAtlas {
    /// RGBA32Float texels: 4 f32s per texel, row width = CURVE_TEX_WIDTH (4096).
    curve_texels: Vec<[f32; 4]>,
    curve_x: u32,
    curve_y: u32,

    /// RG16Uint texels: 2 u16s per texel, row width = BAND_TEX_WIDTH (4096).
    band_texels: Vec<[u16; 2]>,
    band_x: u32,
    band_y: u32,

    pub catalog: Vec<SlugGlyphMeta>,
    pub total_curves: u64,
}

impl SlugAtlas {
    pub fn new() -> Self {
        Self {
            curve_texels: Vec::with_capacity(CURVE_TEX_WIDTH as usize * 32),
            curve_x: 0,
            curve_y: 0,
            band_texels: Vec::with_capacity(BAND_TEX_WIDTH as usize * 32),
            band_x: 0,
            band_y: 0,
            catalog: Vec::with_capacity(2048),
            total_curves: 0,
        }
    }

    fn ensure_curve_row(&mut self, y: u32) {
        let needed = (y as usize + 1) * CURVE_TEX_WIDTH as usize;
        if self.curve_texels.len() < needed {
            self.curve_texels.resize(needed, [0.0; 4]);
        }
    }

    fn ensure_band_row(&mut self, y: u32) {
        let needed = (y as usize + 1) * BAND_TEX_WIDTH as usize;
        if self.band_texels.len() < needed {
            self.band_texels.resize(needed, [0; 2]);
        }
    }

    fn alloc_curve_pair(&mut self) -> Result<(u16, u16)> {
        if self.curve_x + 2 > CURVE_TEX_WIDTH {
            self.curve_x = 0;
            self.curve_y += 1;
        }
        if self.curve_y >= 16384 {
            bail!("Slug curve texture exceeded 16384 rows");
        }
        let loc = (self.curve_x as u16, self.curve_y as u16);
        self.ensure_curve_row(self.curve_y);
        self.curve_x += 2;
        Ok(loc)
    }

    fn alloc_band_run(&mut self, len: u32) -> Result<(u32, u32)> {
        if len > BAND_TEX_WIDTH {
            bail!("Single band run ({len}) exceeds band texture width ({BAND_TEX_WIDTH})");
        }
        if self.band_x + len > BAND_TEX_WIDTH {
            self.band_x = 0;
            self.band_y += 1;
        }
        if self.band_y >= 16384 {
            bail!("Slug band texture exceeded 16384 rows");
        }
        let loc = (self.band_x, self.band_y);
        self.ensure_band_row(self.band_y);
        self.band_x += len;
        Ok(loc)
    }

    /// Add an empty placeholder glyph (e.g., space or hidden glyph) at catalog index.
    pub fn push_empty_glyph(&mut self) -> u32 {
        let id = self.catalog.len() as u32;
        self.catalog.push(SlugGlyphMeta {
            em_bbox: [0.0, 0.0, 0.0, 0.0],
            band_transform: [0.0, 0.0, 0.0, 0.0],
            glyph_data: [0, 0, 0, 0],
        });
        id
    }

    /// Pack a glyph or vector shape into the Slug curve & band textures.
    /// Returns its catalog `glyph_id`.
    pub fn pack_curves(&mut self, curves: &[QuadCurve], even_odd: bool) -> Result<u32> {
        if curves.is_empty() {
            return Ok(self.push_empty_glyph());
        }

        // Compute tight control-point bounding box.
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for c in curves {
            for p in [c.p1, c.p2, c.p3] {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
            }
        }
        if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
            return Ok(self.push_empty_glyph());
        }

        let width = (max_x - min_x).max(1e-5);
        let height = (max_y - min_y).max(1e-5);

        // High-resolution band subdivision (up to 16x16 bands) minimizes per-pixel
        // curve loop iterations in slug_fs for 120+ FPS at high visible-glyph counts.
        let target_bands = ((curves.len() as f32) * 0.5).ceil().clamp(4.0, 16.0) as u32;
        let num_h_bands = target_bands.min(256);
        let num_v_bands = target_bands.min(256);

        let band_scale_x = (num_v_bands as f32) / width;
        let band_scale_y = (num_h_bands as f32) / height;
        let band_offset_x = -min_x * band_scale_x;
        let band_offset_y = -min_y * band_scale_y;

        // Pack every curve into 2 adjacent RGBA32Float texels on the same row.
        let mut curve_locs: Vec<(u16, u16)> = Vec::with_capacity(curves.len());
        for c in curves {
            let (cx, cy) = self.alloc_curve_pair()?;
            let base = (cy as usize) * (CURVE_TEX_WIDTH as usize) + (cx as usize);
            self.curve_texels[base] = [c.p1[0], c.p1[1], c.p2[0], c.p2[1]];
            self.curve_texels[base + 1] = [c.p3[0], c.p3[1], 0.0, 0.0];
            curve_locs.push((cx, cy));
        }
        self.total_curves += curves.len() as u64;

        // Assign curves to horizontal bands and sort each band descending by max_x.
        let eps_y = height * (1.0 / 1024.0) + 1e-6;
        let eps_x = width * (1.0 / 1024.0) + 1e-6;

        let mut h_bands: Vec<Vec<(f32, (u16, u16))>> = vec![Vec::new(); num_h_bands as usize];
        let mut v_bands: Vec<Vec<(f32, (u16, u16))>> = vec![Vec::new(); num_v_bands as usize];

        for (i, c) in curves.iter().enumerate() {
            let loc = curve_locs[i];
            let c_min_y = c.p1[1].min(c.p2[1]).min(c.p3[1]);
            let c_max_y = c.p1[1].max(c.p2[1]).max(c.p3[1]);
            let c_min_x = c.p1[0].min(c.p2[0]).min(c.p3[0]);
            let c_max_x = c.p1[0].max(c.p2[0]).max(c.p3[0]);

            // Exclude completely horizontal curves from horizontal bands.
            if c_max_y > c_min_y {
                let b0 = (((c_min_y - eps_y) * band_scale_y + band_offset_y).floor() as i32)
                    .clamp(0, num_h_bands as i32 - 1) as usize;
                let b1 = (((c_max_y + eps_y) * band_scale_y + band_offset_y).floor() as i32)
                    .clamp(0, num_h_bands as i32 - 1) as usize;
                for band in &mut h_bands[b0..=b1] {
                    band.push((c_max_x, loc));
                }
            }

            // Exclude completely vertical curves from vertical bands.
            if c_max_x > c_min_x {
                let b0 = (((c_min_x - eps_x) * band_scale_x + band_offset_x).floor() as i32)
                    .clamp(0, num_v_bands as i32 - 1) as usize;
                let b1 = (((c_max_x + eps_x) * band_scale_x + band_offset_x).floor() as i32)
                    .clamp(0, num_v_bands as i32 - 1) as usize;
                for band in &mut v_bands[b0..=b1] {
                    band.push((c_max_y, loc));
                }
            }
        }

        for band in &mut h_bands {
            band.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        }
        for band in &mut v_bands {
            band.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        }

        // Allocate glyph header [h_bands][v_bands] on ONE single row.
        let header_len = num_h_bands + num_v_bands;
        let (gx, gy) = self.alloc_band_run(header_len)?;
        let glyph_linear = (gy as u64) * (BAND_TEX_WIDTH as u64) + (gx as u64);

        // Emit horizontal band lists (each strictly on ONE row).
        for (bi, band) in h_bands.iter().enumerate() {
            let hdr_idx = (gy as usize) * (BAND_TEX_WIDTH as usize) + (gx as usize) + bi;
            if band.is_empty() {
                self.band_texels[hdr_idx] = [0, 0];
                continue;
            }
            let count = band.len() as u32;
            let (lx, ly) = self.alloc_band_run(count)?;
            let list_linear = (ly as u64) * (BAND_TEX_WIDTH as u64) + (lx as u64);
            let rel_offset = list_linear - glyph_linear;
            if rel_offset > u16::MAX as u64 {
                bail!("Slug glyph band offset overflow ({rel_offset} > 65535)");
            }
            self.band_texels[hdr_idx] = [count as u16, rel_offset as u16];
            let dst = (ly as usize) * (BAND_TEX_WIDTH as usize) + (lx as usize);
            for (ci, &(_, (cx, cy))) in band.iter().enumerate() {
                self.band_texels[dst + ci] = [cx, cy];
            }
        }

        // Emit vertical band lists (each strictly on ONE row).
        for (bi, band) in v_bands.iter().enumerate() {
            let hdr_idx = (gy as usize) * (BAND_TEX_WIDTH as usize)
                + (gx as usize)
                + (num_h_bands as usize)
                + bi;
            if band.is_empty() {
                self.band_texels[hdr_idx] = [0, 0];
                continue;
            }
            let count = band.len() as u32;
            let (lx, ly) = self.alloc_band_run(count)?;
            let list_linear = (ly as u64) * (BAND_TEX_WIDTH as u64) + (lx as u64);
            let rel_offset = list_linear - glyph_linear;
            if rel_offset > u16::MAX as u64 {
                bail!("Slug glyph vband offset overflow ({rel_offset} > 65535)");
            }
            self.band_texels[hdr_idx] = [count as u16, rel_offset as u16];
            let dst = (ly as usize) * (BAND_TEX_WIDTH as usize) + (lx as usize);
            for (ci, &(_, (cx, cy))) in band.iter().enumerate() {
                self.band_texels[dst + ci] = [cx, cy];
            }
        }

        let band_max_x = num_v_bands - 1;
        let band_max_y = (num_h_bands - 1) | if even_odd { GLYPH_FLAG_EVEN_ODD } else { 0 };
        let id = self.catalog.len() as u32;
        self.catalog.push(SlugGlyphMeta {
            em_bbox: [canon_f32(min_x), canon_f32(min_y), canon_f32(max_x), canon_f32(max_y)],
            band_transform: [
                canon_f32(band_scale_x),
                canon_f32(band_scale_y),
                canon_f32(band_offset_x),
                canon_f32(band_offset_y),
            ],
            glyph_data: [gx, gy, band_max_x, band_max_y],
        });
        Ok(id)
    }

    pub fn curve_tex_height(&self) -> u32 {
        let rows = (self.curve_texels.len() / CURVE_TEX_WIDTH as usize) as u32;
        rows.max(1)
    }

    pub fn band_tex_height(&self) -> u32 {
        let rows = (self.band_texels.len() / BAND_TEX_WIDTH as usize) as u32;
        rows.max(1)
    }

    pub fn curve_bytes(&self) -> &[u8] {
        if self.curve_texels.is_empty() {
            return &[];
        }
        bytemuck::cast_slice(&self.curve_texels)
    }

    pub fn band_bytes(&self) -> &[u8] {
        if self.band_texels.is_empty() {
            return &[];
        }
        bytemuck::cast_slice(&self.band_texels)
    }

    pub fn finalize_non_empty(&mut self) {
        self.ensure_curve_row(0);
        self.ensure_band_row(0);
    }

    /// Strict validator checking all 7 Slug Metal invariants before writing `.hoja-board`.
    pub fn validate(&self) -> Result<()> {
        let curve_h = self.curve_tex_height();
        let band_h = self.band_tex_height();

        for (i, t) in self.curve_texels.iter().enumerate() {
            for &v in t {
                if !v.is_finite() || v.to_bits() == (-0.0f32).to_bits() {
                    bail!("curve texel {i} has non-finite or -0.0 value");
                }
            }
        }

        for (gid, g) in self.catalog.iter().enumerate() {
            if g.em_bbox == [0.0; 4] && g.glyph_data == [0; 4] {
                continue;
            }
            let gx = g.glyph_data[0];
            let gy = g.glyph_data[1];
            let band_max_x = g.glyph_data[2];
            let band_max_y = g.glyph_data[3] & 0x00FF;
            let num_h = band_max_y + 1;
            let num_v = band_max_x + 1;

            // Invariant 1: header fits on a single row.
            if gx + num_h + num_v > BAND_TEX_WIDTH || gy >= band_h {
                bail!("glyph {gid} header out of band texture bounds ({gx},{gy}) len={}", num_h + num_v);
            }

            let check_list = |hdr_x: u32, is_horiz: bool| -> Result<()> {
                let hdr = self.band_texels[(gy * BAND_TEX_WIDTH + hdr_x) as usize];
                let count = hdr[0] as u32;
                let offset = hdr[1] as u32;
                if count == 0 {
                    return Ok(());
                }
                let raw_x = gx + offset;
                let ly = gy + (raw_x >> 12);
                let lx = raw_x & (BAND_TEX_WIDTH - 1);
                // Invariant 2: band list fits on one row.
                if lx + count > BAND_TEX_WIDTH || ly >= band_h {
                    bail!("glyph {gid} band list straddles row or OOB: ({lx},{ly}) count={count}");
                }
                let mut prev_key = f32::INFINITY;
                for ci in 0..count {
                    let cloc = self.band_texels[(ly * BAND_TEX_WIDTH + lx + ci) as usize];
                    let cx = cloc[0] as u32;
                    let cy = cloc[1] as u32;
                    // Invariant 4: curve pair fits on one row.
                    if cx + 1 >= CURVE_TEX_WIDTH || cy >= curve_h {
                        bail!("glyph {gid} curve loc OOB: ({cx},{cy})");
                    }
                    let c0 = self.curve_texels[(cy * CURVE_TEX_WIDTH + cx) as usize];
                    let c1 = self.curve_texels[(cy * CURVE_TEX_WIDTH + cx + 1) as usize];
                    let key = if is_horiz {
                        c0[0].max(c0[2]).max(c1[0])
                    } else {
                        c0[1].max(c0[3]).max(c1[1])
                    };
                    // Invariant 6: strictly descending sort key for early break.
                    if key > prev_key + 1e-6 {
                        bail!("glyph {gid} band list not sorted descending ({key} > {prev_key})");
                    }
                    prev_key = key;
                }
                Ok(())
            };

            for bi in 0..num_h {
                check_list(gx + bi, true)?;
            }
            for bi in 0..num_v {
                check_list(gx + num_h + bi, false)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    #[test]
    fn open_subpath_closes_and_validates() {
        let mut bp = BezPath::new();
        bp.move_to((0.0, 0.0));
        bp.line_to((500.0, 0.0));
        bp.line_to((250.0, 700.0));
        // deliberately no close_path()
        let quads = bezpath_to_quads(&bp, 0.001, 0.05);
        assert_eq!(quads.len(), 3);
        assert_eq!(quads[0].p1, quads[2].p3);
        assert_eq!(quads[0].p3, quads[1].p1);
        assert_eq!(quads[1].p3, quads[2].p1);

        let mut atlas = SlugAtlas::new();
        atlas.pack_curves(&quads, false).unwrap();
        atlas.validate().unwrap();
    }

    #[test]
    fn cubic_to_quads_shared_endpoints_bit_equal() {
        let mut bp = BezPath::new();
        bp.move_to((0.0, 0.0));
        bp.curve_to((100.0, 800.0), (700.0, 800.0), (800.0, 0.0));
        bp.curve_to((700.0, -400.0), (100.0, -400.0), (0.0, 0.0));
        bp.close_path();

        let quads = bezpath_to_quads(&bp, 0.001, 0.05);
        assert!(quads.len() >= 4);
        for i in 0..quads.len() {
            let next = (i + 1) % quads.len();
            assert_eq!(quads[i].p3, quads[next].p1);
        }
        let mut atlas = SlugAtlas::new();
        atlas.pack_curves(&quads, true).unwrap();
        atlas.validate().unwrap();
        assert_ne!(atlas.catalog[0].glyph_data[3] & GLYPH_FLAG_EVEN_ODD, 0);
    }

    #[test]
    fn row_wrap_boundary_invariants_hold() {
        let rect = kurbo::Rect::new(10.0, 20.0, 410.0, 720.0).to_path(0.1);
        let quads = bezpath_to_quads(&rect, 0.001, 0.05);
        let mut atlas = SlugAtlas::new();
        // Pack enough glyphs to force multiple row wraps across 4096 texels.
        for _ in 0..1200 {
            atlas.pack_curves(&quads, false).unwrap();
        }
        assert!(atlas.curve_tex_height() >= 2);
        assert!(atlas.band_tex_height() >= 2);
        atlas.validate().unwrap();
    }

    #[test]
    fn negative_zero_is_canonicalized() {
        let mut bp = BezPath::new();
        bp.move_to((-0.0, -0.0));
        bp.line_to((100.0, -0.0));
        bp.line_to((100.0, 100.0));
        bp.close_path();
        let quads = bezpath_to_quads(&bp, 0.001, 0.05);
        for q in &quads {
            for p in [q.p1, q.p2, q.p3] {
                assert_ne!(p[0].to_bits(), (-0.0f32).to_bits());
                assert_ne!(p[1].to_bits(), (-0.0f32).to_bits());
            }
        }
    }
}
