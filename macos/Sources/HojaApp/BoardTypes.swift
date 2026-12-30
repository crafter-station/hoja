import Foundation
import simd

let HOJA_BOARD_MAGIC: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8) = (
    0x48, 0x4F, 0x4A, 0x41, 0x42, 0x44, 0x30, 0x31 // "HOJABD01"
)
let HOJA_BOARD_VERSION: UInt32 = 1
let PAGE_FLAG_HAS_RASTER: UInt32 = 1 << 0
let PAGE_FLAG_CHAPTER_START: UInt32 = 1 << 1

struct BoardHeader {
    var magic: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8)
    var version: UInt32
    var flags: UInt32

    var chapterCount: UInt32
    var pageCount: UInt32
    var glyphCatalogCount: UInt32
    var rasterRegionCount: UInt32

    var glyphInstanceCount: UInt64
    var rectInstanceCount: UInt64
    var lineRectCount: UInt64
    var totalUnicodeChars: UInt64

    var curveTexWidth: UInt32
    var curveTexHeight: UInt32
    var bandTexWidth: UInt32
    var bandTexHeight: UInt32

    var worldMinX: Double
    var worldMinY: Double
    var worldMaxX: Double
    var worldMaxY: Double

    var chaptersOffset: UInt64
    var pagesOffset: UInt64
    var glyphCatalogOffset: UInt64
    var glyphInstancesOffset: UInt64
    var rectInstancesOffset: UInt64
    var lineRectsOffset: UInt64
    var rasterRegionsOffset: UInt64
    var curveTexOffset: UInt64
    var bandTexOffset: UInt64
    var stringsOffset: UInt64
    var stringsLen: UInt64
    var pageTextSpansOffset: UInt64
    var pageTextOffset: UInt64
    var pageTextLen: UInt64
    var sourceSha256Lo: UInt64
    var sourceSha256Hi: UInt64
}

struct ChapterRecord {
    var titleOffset: UInt32
    var titleLen: UInt32
    var partOffset: UInt32
    var partLen: UInt32
    var partIndex: UInt32
    var chapterIndex: UInt32
    var firstPage: UInt32
    var pageCount: UInt32
    var worldX: Double
    var worldY: Double
    var worldW: Double
    var worldH: Double
}

struct PageRecord {
    var pageIndex: UInt32
    var chapterIndex: UInt32
    var width: Float
    var height: Float
    var worldX: Double
    var worldY: Double
    var glyphStart: UInt64
    var glyphCount: UInt32
    var rectStart: UInt32
    var rectCount: UInt32
    var lineStart: UInt32
    var lineCount: UInt32
    var flags: UInt32
}

struct SlugGlyphMeta {
    var emBBox: SIMD4<Float>
    var bandTransform: SIMD4<Float>
    var glyphData: SIMD4<UInt32>
}

struct GlyphInstance {
    var mat: SIMD4<Float>
    var origin: SIMD2<Float>
    var glyphId: UInt32
    var rgba8: UInt32
}

struct RectInstance {
    var xywh: SIMD4<Float>
    var rgba8: UInt32
    var flags: UInt32
    var pad0: UInt32
    var pad1: UInt32
}

struct LineRect {
    var xywh: SIMD4<Float>
}

struct RasterRegion {
    var xywh: SIMD4<Float>
    var pageIndex: UInt32
    var flags: UInt32
    var pad0: UInt32
    var pad1: UInt32
}

struct PageTextSpan {
    var offset: UInt64
    var len: UInt32
    var pageIndex: UInt32
}

/// GPU-side per-visible-page sheet instance (32 bytes, 16-byte aligned).
struct PageSheetGPU {
    var relPos: SIMD2<Float>
    var size: SIMD2<Float>
    var flags: UInt32
    var chapterIndex: UInt32
    var highlight: Float
    var dimAmount: Float
}

/// GPU-side camera uniforms shared across all passes (112 bytes, 16-byte aligned).
struct CameraUniforms {
    var pageOffset: SIMD2<Float>
    var zoomScale: SIMD2<Float>
    var pxPerUnit: Float
    var gammaInv: Float
    var lineScaleY: Float
    var lineAlpha: Float
    var paperColor: SIMD4<Float>
    var inkColor: SIMD4<Float>
    var recolorMode: Float // 0.0 = Paper Light, 1.0 = Silver Point OKLab Dark, 2.0 = E Ink Carta, 3.0 = E Ink Kaleido
    var lodStride: UInt32
    var focusFade: Float   // 1.0 = crisp active page, <1.0 = dimmed neighbor page in reading focus
    var einkGrain: Float   // 0.0..1.0 page-space microcapsule/fiber grain amplitude
    var einkTintScale: SIMD4<Float> // xyz = linear RGB chromatic adaptation * luminanceScale, w = relative black floor
    var einkParams: SIMD4<Float>    // x = kaleido chroma, y = photoDither16 (0/1), z = deskFactor, w = contrastExp
}

/// GPU-side uniforms for the subtle procedural spatial dot-grid desk pass (64 bytes, 16-byte aligned).
struct DeskUniforms {
    var camPos: SIMD2<Float>
    var halfViewWorld: SIMD2<Float>
    var pxPerUnit: Float
    var recolorMode: Float
    var gridOpacity: Float
    var step0: Float
    var step1: Float
    var fade0: Float
    var fade1: Float
    var pad: Float
    var deskTintScale: SIMD4<Float>
}

/// 48 bytes, 16-byte aligned. GPU quad for highlights, underlines (solid/dotted), and active text selection.
struct AnnotQuadGPU {
    var relRect: SIMD4<Float>
    var color: SIMD4<Float>
    var style: UInt32
    var flags: UInt32
    var pad0: UInt32
    var pad1: UInt32
}

enum BoardLayoutCheck {
    static func assertSizes() {
        precondition(MemoryLayout<BoardHeader>.stride == 240, "BoardHeader stride mismatch")
        precondition(MemoryLayout<ChapterRecord>.stride == 64, "ChapterRecord stride mismatch")
        precondition(MemoryLayout<PageRecord>.stride == 64, "PageRecord stride mismatch")
        precondition(MemoryLayout<SlugGlyphMeta>.stride == 48, "SlugGlyphMeta stride mismatch")
        precondition(MemoryLayout<GlyphInstance>.stride == 32, "GlyphInstance stride mismatch")
        precondition(MemoryLayout<RectInstance>.stride == 32, "RectInstance stride mismatch")
        precondition(MemoryLayout<LineRect>.stride == 16, "LineRect stride mismatch")
        precondition(MemoryLayout<RasterRegion>.stride == 32, "RasterRegion stride mismatch")
        precondition(MemoryLayout<PageTextSpan>.stride == 16, "PageTextSpan stride mismatch")
        precondition(MemoryLayout<PageSheetGPU>.stride == 32, "PageSheetGPU stride mismatch")
        precondition(MemoryLayout<CameraUniforms>.stride == 112, "CameraUniforms stride mismatch")
        precondition(MemoryLayout<DeskUniforms>.stride == 64, "DeskUniforms stride mismatch")
        precondition(MemoryLayout<AnnotQuadGPU>.stride == 48, "AnnotQuadGPU stride mismatch")
    }
}
