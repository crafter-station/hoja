use bytemuck::{Pod, Zeroable};

pub const MAGIC: [u8; 8] = *b"HOJABD01";
pub const VERSION: u32 = 1;
pub const CURVE_TEX_WIDTH: u32 = 4096;
pub const BAND_TEX_WIDTH: u32 = 4096;

pub const PAGE_FLAG_HAS_RASTER: u32 = 1 << 0;
pub const PAGE_FLAG_CHAPTER_START: u32 = 1 << 1;

pub const GLYPH_FLAG_EVEN_ODD: u32 = 0x1000;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct BoardHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub flags: u32,

    pub chapter_count: u32,
    pub page_count: u32,
    pub glyph_catalog_count: u32,
    pub raster_region_count: u32,

    pub glyph_instance_count: u64,
    pub rect_instance_count: u64,
    pub line_rect_count: u64,
    pub total_unicode_chars: u64,

    pub curve_tex_width: u32,
    pub curve_tex_height: u32,
    pub band_tex_width: u32,
    pub band_tex_height: u32,

    pub world_min_x: f64,
    pub world_min_y: f64,
    pub world_max_x: f64,
    pub world_max_y: f64,

    pub chapters_offset: u64,
    pub pages_offset: u64,
    pub glyph_catalog_offset: u64,
    pub glyph_instances_offset: u64,
    pub rect_instances_offset: u64,
    pub line_rects_offset: u64,
    pub raster_regions_offset: u64,
    pub curve_tex_offset: u64,
    pub band_tex_offset: u64,
    pub strings_offset: u64,
    pub strings_len: u64,
    pub page_text_spans_offset: u64,
    pub page_text_offset: u64,
    pub page_text_len: u64,
    /// First 16 bytes of SHA-256 of the source PDF, binding Hybrid raster tiles to the exact PDF.
    pub source_sha256_prefix: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ChapterRecord {
    pub title_offset: u32,
    pub title_len: u32,
    pub part_offset: u32,
    pub part_len: u32,
    pub part_index: u32,
    pub chapter_index: u32,
    pub first_page: u32,
    pub page_count: u32,
    pub world_x: f64,
    pub world_y: f64,
    pub world_w: f64,
    pub world_h: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PageRecord {
    pub page_index: u32,
    pub chapter_index: u32,
    pub width: f32,
    pub height: f32,
    pub world_x: f64,
    pub world_y: f64,
    pub glyph_start: u64,
    pub glyph_count: u32,
    pub rect_start: u32,
    pub rect_count: u32,
    pub line_start: u32,
    pub line_count: u32,
    pub flags: u32,
}

/// 48 bytes, 16-byte aligned. Identical layout in Rust, Swift, and Metal.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SlugGlyphMeta {
    /// Em-space bounding box of all control points: (min_x, min_y, max_x, max_y).
    pub em_bbox: [f32; 4],
    /// Band transform: (scale_x, scale_y, offset_x, offset_y).
    pub band_transform: [f32; 4],
    /// (band_loc_x, band_loc_y, band_max_x, band_max_y | flags).
    pub glyph_data: [u32; 4],
}

/// 32 bytes, 16-byte aligned. `mat` is placed FIRST so float4 alignment matches Metal exactly.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GlyphInstance {
    /// 2x2 affine `(a, b, c, d)` mapping em-space `(ex, ey)` to page-local
    /// `origin + (a * ex + c * ey, b * ex + d * ey)`.
    pub mat: [f32; 4],
    /// Page-local origin `(tx, ty)` in points (top-down Y).
    pub origin: [f32; 2],
    /// Index into `glyph_catalog`.
    pub glyph_id: u32,
    /// Packed RGBA8 color: `r | (g << 8) | (b << 16) | (a << 24)`.
    pub rgba8: u32,
}

/// 32 bytes, 16-byte aligned.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct RectInstance {
    /// Page-local rectangle `(x, y, w, h)` in points (top-down Y).
    pub xywh: [f32; 4],
    pub rgba8: u32,
    pub flags: u32,
    pub _pad: [u32; 2],
}

/// 16 bytes, 16-byte aligned. Page-local typography line silhouette for full-board LOD.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineRect {
    pub xywh: [f32; 4],
}

/// 32 bytes, 16-byte aligned. Raster image region for Hybrid PDFium/OKLab compositing.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct RasterRegion {
    pub xywh: [f32; 4],
    pub page_index: u32,
    pub flags: u32,
    pub _pad: [u32; 2],
}

/// 16 bytes, 8-byte aligned.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PageTextSpan {
    pub offset: u64,
    pub len: u32,
    pub page_index: u32,
}

const _: () = {
    assert!(size_of::<BoardHeader>() == 240);
    assert!(size_of::<ChapterRecord>() == 64);
    assert!(size_of::<PageRecord>() == 64);
    assert!(size_of::<SlugGlyphMeta>() == 48);
    assert!(size_of::<GlyphInstance>() == 32);
    assert!(size_of::<RectInstance>() == 32);
    assert!(size_of::<LineRect>() == 16);
    assert!(size_of::<RasterRegion>() == 32);
    assert!(size_of::<PageTextSpan>() == 16);
};
