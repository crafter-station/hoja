import CryptoKit
import Foundation
import Metal
import Darwin

struct ChapterItem: Identifiable {
    let id: Int
    let partIndex: Int
    let partTitle: String
    let title: String
    let firstPage: Int
    let pageCount: Int
    let worldX: Double
    let worldY: Double
    let worldW: Double
    let worldH: Double
}

struct SearchHit: Identifiable {
    let id: Int
    let pageIndex: Int
    let chapterTitle: String
    let snippet: String
}

/// RAII owner of the read-only mmap + file descriptor.
/// Strongly captured by every `makeBuffer(bytesNoCopy:)` deallocator so in-flight
/// Metal GPU command buffers can never outlive the underlying mapping, and any
/// throw during `BoardStore.init` automatically releases both mmap and fd.
final class MmapOwner {
    let fd: Int32
    let ptr: UnsafeMutableRawPointer
    let size: Int

    init(path: String) throws {
        let fd = Darwin.open(path, O_RDONLY | O_NONBLOCK)
        guard fd >= 0 else {
            throw NSError(domain: "HojaBoard", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to open \(path)"])
        }
        var st = stat()
        guard fstat(fd, &st) == 0,
              (st.st_mode & S_IFMT) == S_IFREG,
              st.st_size >= MemoryLayout<BoardHeader>.stride else {
            Darwin.close(fd)
            throw NSError(domain: "HojaBoard", code: 2, userInfo: [NSLocalizedDescriptionKey: "Invalid .hoja-board file size or type"])
        }
        let size = Int(st.st_size)
        let raw = Darwin.mmap(nil, size, PROT_READ, MAP_PRIVATE, fd, 0)
        guard raw != MAP_FAILED, let ptr = raw else {
            Darwin.close(fd)
            throw NSError(domain: "HojaBoard", code: 3, userInfo: [NSLocalizedDescriptionKey: "mmap failed for \(path)"])
        }
        madvise(ptr, size, MADV_RANDOM)
        self.fd = fd
        self.ptr = ptr
        self.size = size
    }

    deinit {
        Darwin.munmap(ptr, size)
        Darwin.close(fd)
    }
}

final class BoardStore {
    let url: URL
    let sourcePdfURL: URL?
    let header: BoardHeader
    let loadTimeMs: Double

    private let mmapOwner: MmapOwner

    let chapters: [ChapterItem]
    let chapterFigureCounts: [Int]
    let pages: UnsafeBufferPointer<PageRecord>
    let rasterRegionsByPage: [Int: [RasterRegion]]
    let textSpans: UnsafeBufferPointer<PageTextSpan>
    let pageTextBytes: UnsafeRawBufferPointer

    let glyphCatalogBuffer: MTLBuffer
    let glyphInstancesBuffer: MTLBuffer
    let rectInstancesBuffer: MTLBuffer
    let lineRectsBuffer: MTLBuffer
    let linePageIdsBuffer: MTLBuffer
    let curveTexture: MTLTexture
    let bandTexture: MTLTexture

    private static func fail(_ code: Int, _ msg: String) -> NSError {
        NSError(domain: "HojaBoard", code: code, userInfo: [NSLocalizedDescriptionKey: msg])
    }

    private static func validateSection(
        name: String,
        offset uOffset: UInt64,
        count uCount: UInt64,
        stride: Int,
        alignment: Int,
        fileSize: Int
    ) throws -> (offset: Int, byteLen: Int) {
        guard let offset = Int(exactly: uOffset), offset >= 0, offset <= fileSize else {
            throw fail(10, "Section \(name) offset out of bounds")
        }
        guard let count = Int(exactly: uCount), count >= 0 else {
            throw fail(11, "Section \(name) count overflow")
        }
        let (byteLen, overflow) = count.multipliedReportingOverflow(by: stride)
        guard !overflow, byteLen >= 0, byteLen <= fileSize - offset else {
            throw fail(12, "Section \(name) exceeds file size")
        }
        if alignment > 1 && byteLen > 0 && (offset % alignment) != 0 {
            throw fail(13, "Section \(name) misaligned (offset=\(offset), align=\(alignment))")
        }
        return (offset, byteLen)
    }

    private static func verifySourcePdfFingerprint(pdfURL: URL, header: BoardHeader) -> URL? {
        guard header.sourceSha256Lo != 0 || header.sourceSha256Hi != 0 else {
            return nil
        }
        let fd = Darwin.open(pdfURL.path, O_RDONLY | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        defer { _ = Darwin.close(fd) }
        var st = stat()
        guard Darwin.fstat(fd, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG else {
            return nil
        }
        let fh = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
        var hasher = SHA256()
        while autoreleasepool(invoking: {
            let chunk = try? fh.read(upToCount: 1024 * 1024)
            guard let chunk = chunk, !chunk.isEmpty else { return false }
            hasher.update(data: chunk)
            return true
        }) {}
        let digest = Array(hasher.finalize())
        let lo = digest.prefix(8).enumerated().reduce(UInt64(0)) { $0 | (UInt64($1.element) << ($1.offset * 8)) }
        let hi = digest.dropFirst(8).prefix(8).enumerated().reduce(UInt64(0)) { $0 | (UInt64($1.element) << ($1.offset * 8)) }
        if lo == header.sourceSha256Lo && hi == header.sourceSha256Hi {
            return pdfURL
        }
        fputs("[HOJA] warning: --pdf fingerprint does not match board header; disabling Hybrid raster fallback\n", stderr)
        return nil
    }

    init(url: URL, sourcePdfURL: URL?, device: MTLDevice, commandQueue: MTLCommandQueue) throws {
        BoardLayoutCheck.assertSizes()
        let t0 = CFAbsoluteTimeGetCurrent()
        self.url = url

        let owner = try MmapOwner(path: url.path)
        self.mmapOwner = owner
        let ptr = owner.ptr
        let mapSize = owner.size

        let hdr = ptr.load(as: BoardHeader.self)
        let magicOk = withUnsafeBytes(of: hdr.magic) { a in
            withUnsafeBytes(of: HOJA_BOARD_MAGIC) { b in a.elementsEqual(b) }
        }
        guard magicOk, hdr.version == HOJA_BOARD_VERSION else {
            throw Self.fail(4, "Unrecognized .hoja-board magic or version")
        }
        guard hdr.pageCount > 0 else {
            throw Self.fail(5, "Board has 0 pages")
        }
        guard hdr.curveTexWidth == 4096, hdr.bandTexWidth == 4096,
              hdr.curveTexHeight >= 1, hdr.curveTexHeight <= 16384,
              hdr.bandTexHeight >= 1, hdr.bandTexHeight <= 16384 else {
            throw Self.fail(6, "Invalid Slug atlas dimensions")
        }
        self.header = hdr

        if let pdf = sourcePdfURL {
            self.sourcePdfURL = Self.verifySourcePdfFingerprint(pdfURL: pdf, header: hdr)
        } else {
            self.sourcePdfURL = nil
        }

        // Validate every section offset, count, stride, and alignment BEFORE binding any pointer.
        let chSec = try Self.validateSection(
            name: "chapters", offset: hdr.chaptersOffset, count: UInt64(hdr.chapterCount),
            stride: MemoryLayout<ChapterRecord>.stride, alignment: MemoryLayout<ChapterRecord>.alignment, fileSize: mapSize
        )
        let pgSec = try Self.validateSection(
            name: "pages", offset: hdr.pagesOffset, count: UInt64(hdr.pageCount),
            stride: MemoryLayout<PageRecord>.stride, alignment: MemoryLayout<PageRecord>.alignment, fileSize: mapSize
        )
        let catSec = try Self.validateSection(
            name: "glyphCatalog", offset: hdr.glyphCatalogOffset, count: UInt64(hdr.glyphCatalogCount),
            stride: MemoryLayout<SlugGlyphMeta>.stride, alignment: MemoryLayout<SlugGlyphMeta>.alignment, fileSize: mapSize
        )
        let glySec = try Self.validateSection(
            name: "glyphInstances", offset: hdr.glyphInstancesOffset, count: hdr.glyphInstanceCount,
            stride: MemoryLayout<GlyphInstance>.stride, alignment: MemoryLayout<GlyphInstance>.alignment, fileSize: mapSize
        )
        let recSec = try Self.validateSection(
            name: "rectInstances", offset: hdr.rectInstancesOffset, count: hdr.rectInstanceCount,
            stride: MemoryLayout<RectInstance>.stride, alignment: MemoryLayout<RectInstance>.alignment, fileSize: mapSize
        )
        let linSec = try Self.validateSection(
            name: "lineRects", offset: hdr.lineRectsOffset, count: hdr.lineRectCount,
            stride: MemoryLayout<LineRect>.stride, alignment: MemoryLayout<LineRect>.alignment, fileSize: mapSize
        )
        let rasSec = try Self.validateSection(
            name: "rasterRegions", offset: hdr.rasterRegionsOffset, count: UInt64(hdr.rasterRegionCount),
            stride: MemoryLayout<RasterRegion>.stride, alignment: MemoryLayout<RasterRegion>.alignment, fileSize: mapSize
        )
        let cw = Int(hdr.curveTexWidth)
        let ch = Int(hdr.curveTexHeight)
        let bw = Int(hdr.bandTexWidth)
        let bh = Int(hdr.bandTexHeight)
        let curveSec = try Self.validateSection(
            name: "curveTex", offset: hdr.curveTexOffset, count: UInt64(cw) * UInt64(ch),
            stride: 16, alignment: 16, fileSize: mapSize
        )
        let bandSec = try Self.validateSection(
            name: "bandTex", offset: hdr.bandTexOffset, count: UInt64(bw) * UInt64(bh),
            stride: 4, alignment: 4, fileSize: mapSize
        )
        let strSec = try Self.validateSection(
            name: "strings", offset: hdr.stringsOffset, count: hdr.stringsLen,
            stride: 1, alignment: 1, fileSize: mapSize
        )
        let spanSec = try Self.validateSection(
            name: "pageTextSpans", offset: hdr.pageTextSpansOffset, count: UInt64(hdr.pageCount),
            stride: MemoryLayout<PageTextSpan>.stride, alignment: MemoryLayout<PageTextSpan>.alignment, fileSize: mapSize
        )
        let txtSec = try Self.validateSection(
            name: "pageText", offset: hdr.pageTextOffset, count: hdr.pageTextLen,
            stride: 1, alignment: 1, fileSize: mapSize
        )

        // Validate and decode chapter records & string subranges.
        let stringsBase = ptr.advanced(by: strSec.offset)
        func readString(_ off: UInt32, _ len: UInt32) throws -> String {
            let o = Int(off)
            let l = Int(len)
            guard o >= 0, l >= 0, o <= strSec.byteLen, l <= strSec.byteLen - o else {
                throw Self.fail(20, "String subrange out of bounds")
            }
            if l == 0 { return "" }
            let buf = UnsafeRawBufferPointer(start: stringsBase.advanced(by: o), count: l)
            return String(decoding: buf, as: UTF8.self)
        }

        let chCount = Int(hdr.chapterCount)
        let chPtr = ptr.advanced(by: chSec.offset).bindMemory(to: ChapterRecord.self, capacity: chCount)
        var loadedChapters: [ChapterItem] = []
        loadedChapters.reserveCapacity(chCount)
        for i in 0..<chCount {
            let c = chPtr[i]
            let fp = UInt64(c.firstPage)
            let pc = UInt64(c.pageCount)
            guard fp <= UInt64(hdr.pageCount), pc <= UInt64(hdr.pageCount) - fp else {
                throw Self.fail(21, "Chapter \(i) page range out of bounds")
            }
            loadedChapters.append(ChapterItem(
                id: i,
                partIndex: Int(c.partIndex),
                partTitle: try readString(c.partOffset, c.partLen),
                title: try readString(c.titleOffset, c.titleLen),
                firstPage: Int(c.firstPage),
                pageCount: Int(c.pageCount),
                worldX: c.worldX,
                worldY: c.worldY,
                worldW: c.worldW,
                worldH: c.worldH
            ))
        }
        self.chapters = loadedChapters

        // Validate every PageRecord draw range and chapter index, and precompute figure counts per chapter.
        let pageCount = Int(hdr.pageCount)
        let pagePtr = ptr.advanced(by: pgSec.offset).bindMemory(to: PageRecord.self, capacity: pageCount)
        self.pages = UnsafeBufferPointer(start: pagePtr, count: pageCount)
        var figCounts = Array(repeating: 0, count: chCount)
        for pi in 0..<pageCount {
            let p = pagePtr[pi]
            if chCount > 0 && Int(p.chapterIndex) >= chCount {
                throw Self.fail(22, "Page \(pi) chapterIndex out of bounds")
            }
            if chCount > 0 && (p.flags & PAGE_FLAG_HAS_RASTER) != 0 {
                figCounts[Int(p.chapterIndex)] += 1
            }
            guard p.glyphStart <= hdr.glyphInstanceCount,
                  UInt64(p.glyphCount) <= hdr.glyphInstanceCount - p.glyphStart else {
                throw Self.fail(23, "Page \(pi) glyph draw range out of bounds")
            }
            guard UInt64(p.rectStart) <= hdr.rectInstanceCount,
                  UInt64(p.rectCount) <= hdr.rectInstanceCount - UInt64(p.rectStart) else {
                throw Self.fail(24, "Page \(pi) rect draw range out of bounds")
            }
            guard UInt64(p.lineStart) <= hdr.lineRectCount,
                  UInt64(p.lineCount) <= hdr.lineRectCount - UInt64(p.lineStart) else {
                throw Self.fail(25, "Page \(pi) line draw range out of bounds")
            }
        }
        self.chapterFigureCounts = figCounts

        // Validate RasterRegions.
        var rrMap: [Int: [RasterRegion]] = [:]
        if hdr.rasterRegionCount > 0 {
            let rrPtr = ptr.advanced(by: rasSec.offset).bindMemory(to: RasterRegion.self, capacity: Int(hdr.rasterRegionCount))
            for i in 0..<Int(hdr.rasterRegionCount) {
                let r = rrPtr[i]
                guard Int(r.pageIndex) < pageCount else {
                    throw Self.fail(26, "RasterRegion \(i) pageIndex out of bounds")
                }
                rrMap[Int(r.pageIndex), default: []].append(r)
            }
        }
        self.rasterRegionsByPage = rrMap

        // Validate PageTextSpans.
        let spanPtr = ptr.advanced(by: spanSec.offset).bindMemory(to: PageTextSpan.self, capacity: pageCount)
        for i in 0..<pageCount {
            let sp = spanPtr[i]
            guard Int(sp.pageIndex) < pageCount,
                  sp.offset <= hdr.pageTextLen,
                  UInt64(sp.len) <= hdr.pageTextLen - sp.offset else {
                throw Self.fail(27, "PageTextSpan \(i) out of bounds")
            }
        }
        self.textSpans = UnsafeBufferPointer(start: spanPtr, count: pageCount)
        self.pageTextBytes = UnsafeRawBufferPointer(start: ptr.advanced(by: txtSec.offset), count: txtSec.byteLen)

        // Validate Slug GPU atlas invariants on the Swift reader side before GPU upload!
        let catCount = Int(hdr.glyphCatalogCount)
        let catPtr = ptr.advanced(by: catSec.offset).bindMemory(to: SlugGlyphMeta.self, capacity: catCount)
        let bandPtr = ptr.advanced(by: bandSec.offset).bindMemory(to: UInt16.self, capacity: bw * bh * 2)
        for gid in 0..<catCount {
            let g = catPtr[gid]
            if g.emBBox == .zero && g.glyphData == .zero { continue }
            guard g.emBBox.x.isFinite && g.emBBox.y.isFinite && g.emBBox.z.isFinite && g.emBBox.w.isFinite &&
                  g.bandTransform.x.isFinite && g.bandTransform.y.isFinite &&
                  g.bandTransform.z.isFinite && g.bandTransform.w.isFinite else {
                throw Self.fail(28, "SlugGlyphMeta \(gid) has non-finite values")
            }
            let gx = Int(g.glyphData.x)
            let gy = Int(g.glyphData.y)
            let numV = Int(g.glyphData.z) + 1
            let numH = Int(g.glyphData.w & 0x00FF) + 1
            guard gy < bh, gx + numH + numV <= bw else {
                throw Self.fail(29, "SlugGlyphMeta \(gid) header out of band texture bounds")
            }
            for bi in 0..<(numH + numV) {
                let hdrIdx = (gy * bw + gx + bi) * 2
                let count = Int(bandPtr[hdrIdx])
                let offset = Int(bandPtr[hdrIdx + 1])
                if count == 0 { continue }
                let rawX = gx + offset
                let ly = gy + (rawX >> 12)
                let lx = rawX & (bw - 1)
                guard ly < bh, lx + count <= bw else {
                    throw Self.fail(30, "SlugGlyphMeta \(gid) band list straddles row or OOB")
                }
                for ci in 0..<count {
                    let cIdx = (ly * bw + lx + ci) * 2
                    let cx = Int(bandPtr[cIdx])
                    let cy = Int(bandPtr[cIdx + 1])
                    guard cy < ch, cx + 1 < cw else {
                        throw Self.fail(31, "SlugGlyphMeta \(gid) curve reference OOB")
                    }
                }
            }
        }

        // Validate every GlyphInstance references a valid catalog entry.
        let glyCount = Int(hdr.glyphInstanceCount)
        if glyCount > 0 {
            guard catCount > 0 else {
                throw Self.fail(32, "Glyph instances present with empty glyph catalog")
            }
            let catLim = UInt32(catCount)
            let glyPtr = ptr.advanced(by: glySec.offset).bindMemory(to: GlyphInstance.self, capacity: glyCount)
            for i in 0..<glyCount {
                if glyPtr[i].glyphId >= catLim {
                    throw Self.fail(33, "GlyphInstance \(i) glyphId out of bounds")
                }
            }
        }

        // Zero-copy Metal buffers capturing `owner` strongly in the deallocator.
        let pageAlign = 16384
        func alignUp(_ n: Int) -> Int { max(pageAlign, (n + pageAlign - 1) & ~(pageAlign - 1)) }
        func mapBuffer(offset: Int, byteCount: Int) throws -> MTLBuffer {
            let alignedLen = alignUp(max(byteCount, 16))
            if (offset % pageAlign) == 0 && alignedLen <= mapSize - offset,
               let buf = device.makeBuffer(
                   bytesNoCopy: ptr.advanced(by: offset),
                   length: alignedLen,
                   options: .storageModeShared,
                   deallocator: { _, _ in _ = owner }
               ) {
                return buf
            }
            guard byteCount <= mapSize - offset,
                  let buf = device.makeBuffer(length: max(byteCount, 64), options: .storageModeShared) else {
                throw Self.fail(34, "MTLBuffer alloc/copy failed")
            }
            if byteCount > 0 {
                memcpy(buf.contents(), ptr.advanced(by: offset), byteCount)
            }
            return buf
        }

        self.glyphCatalogBuffer = try mapBuffer(offset: catSec.offset, byteCount: catSec.byteLen)
        self.glyphInstancesBuffer = try mapBuffer(offset: glySec.offset, byteCount: glySec.byteLen)
        self.rectInstancesBuffer = try mapBuffer(offset: recSec.offset, byteCount: recSec.byteLen)
        self.lineRectsBuffer = try mapBuffer(offset: linSec.offset, byteCount: linSec.byteLen)

        // Build validated line -> pageIndex lookup table (defaulting any unowned entry to page 0 safely).
        let totalLines = max(1, Int(hdr.lineRectCount))
        guard let lineIdsBuf = device.makeBuffer(length: totalLines * MemoryLayout<UInt32>.stride, options: .storageModeShared) else {
            throw Self.fail(35, "linePageIds alloc failed")
        }
        let idsOut = lineIdsBuf.contents().bindMemory(to: UInt32.self, capacity: totalLines)
        memset(idsOut, 0, totalLines * MemoryLayout<UInt32>.stride)
        for pi in 0..<pageCount {
            let p = pagePtr[pi]
            let start = Int(p.lineStart)
            let count = Int(p.lineCount)
            let idx = UInt32(pi)
            for li in start..<(start + count) {
                idsOut[li] = idx
            }
        }
        self.linePageIdsBuffer = lineIdsBuf

        // Upload Curve (RGBA32Float) and Band (RG16Uint) textures into private tiled GPU memory.
        let curveDesc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba32Float, width: cw, height: ch, mipmapped: false
        )
        curveDesc.storageMode = .private
        curveDesc.usage = [.shaderRead]
        guard let curveTex = device.makeTexture(descriptor: curveDesc) else {
            throw Self.fail(36, "curveTexture alloc failed")
        }

        let bandDesc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rg16Uint, width: bw, height: bh, mipmapped: false
        )
        bandDesc.storageMode = .private
        bandDesc.usage = [.shaderRead]
        guard let bandTex = device.makeTexture(descriptor: bandDesc) else {
            throw Self.fail(37, "bandTexture alloc failed")
        }

        let curveStage = try mapBuffer(offset: curveSec.offset, byteCount: curveSec.byteLen)
        let bandStage = try mapBuffer(offset: bandSec.offset, byteCount: bandSec.byteLen)

        guard let cmd = commandQueue.makeCommandBuffer(),
              let blit = cmd.makeBlitCommandEncoder() else {
            throw Self.fail(38, "Failed to create Metal blit encoder for Slug atlases")
        }
        blit.copy(
            from: curveStage, sourceOffset: 0,
            sourceBytesPerRow: cw * 16, sourceBytesPerImage: curveSec.byteLen,
            sourceSize: MTLSize(width: cw, height: ch, depth: 1),
            to: curveTex, destinationSlice: 0, destinationLevel: 0,
            destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0)
        )
        blit.copy(
            from: bandStage, sourceOffset: 0,
            sourceBytesPerRow: bw * 4, sourceBytesPerImage: bandSec.byteLen,
            sourceSize: MTLSize(width: bw, height: bh, depth: 1),
            to: bandTex, destinationSlice: 0, destinationLevel: 0,
            destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0)
        )
        blit.endEncoding()
        cmd.commit()
        cmd.waitUntilCompleted()
        guard cmd.status == .completed else {
            throw Self.fail(39, "Slug atlas blit failed: \(cmd.error?.localizedDescription ?? "unknown")")
        }

        self.curveTexture = curveTex
        self.bandTexture = bandTex
        self.loadTimeMs = (CFAbsoluteTimeGetCurrent() - t0) * 1000.0
    }

    func chapterFigureCount(_ chapterIndex: Int) -> Int {
        guard chapterIndex >= 0 && chapterIndex < chapterFigureCounts.count else { return 0 }
        return chapterFigureCounts[chapterIndex]
    }

    func chapter(forPage pageIndex: Int) -> ChapterItem? {
        guard !chapters.isEmpty, pageIndex >= 0, pageIndex < pages.count else { return nil }
        let ci = Int(pages[pageIndex].chapterIndex)
        guard ci >= 0, ci < chapters.count else { return nil }
        return chapters[ci]
    }

    func chapterPageRange(for chapterIndex: Int) -> Range<Int> {
        let total = pages.count
        guard total > 0 else { return 0..<0 }
        if chapterIndex >= 0 && chapterIndex < chapters.count {
            let ch = chapters[chapterIndex]
            let lo = max(0, min(ch.firstPage, total))
            let hi = max(lo, min(ch.firstPage + ch.pageCount, total))
            if hi > lo { return lo..<hi }
        }
        return 0..<total
    }

    /// Returns the full extracted UTF-8 text of `pageIndex` from the zero-copy mmap (thread-safe, read-only).
    func pageText(for pageIndex: Int) -> String {
        guard pageIndex >= 0, pageIndex < textSpans.count,
              let base = pageTextBytes.baseAddress else {
            return ""
        }
        let sp = textSpans[pageIndex]
        let len = Int(sp.len)
        guard len > 0 else { return "" }
        let slice = UnsafeRawBufferPointer(start: base.advanced(by: Int(sp.offset)), count: len)
        return String(decoding: slice, as: UTF8.self)
    }

    /// Extracts a concise human-readable heading or opening line from a page's text span,
    /// automatically skipping repeated running headers (e.g. `Book Title - Draft | 53`).
    func pagePreviewTitle(for pageIndex: Int) -> String {
        guard pageIndex >= 0, pageIndex < textSpans.count,
              let base = pageTextBytes.baseAddress else {
            return ""
        }
        let sp = textSpans[pageIndex]
        let len = Int(sp.len)
        guard len > 0 else { return "" }
        let sliceLen = min(len, 960)
        let raw = UnsafeRawBufferPointer(start: base.advanced(by: Int(sp.offset)), count: sliceLen)
        let text = String(decoding: raw, as: UTF8.self)
        let lines = text.split(whereSeparator: \.isNewline)
        let docSlug = url.deletingPathExtension().lastPathComponent
            .replacingOccurrences(of: "-", with: " ")
            .replacingOccurrences(of: "_", with: " ")
            .lowercased()
        let pageNumStr = "\(pageIndex + 1)"

        var fallback = ""
        for (idx, rawLine) in lines.enumerated() {
            let trimmed = rawLine
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .replacingOccurrences(of: "\t", with: " ")
            if trimmed.count < 4 { continue }
            // Skip bare page numbers or numeric-only running headers.
            if trimmed.allSatisfy({ $0.isNumber || $0 == "." || $0 == " " || $0 == "-" || $0 == "–" }) { continue }
            let lower = trimmed.lowercased()
            // Skip classic running headers on the first 1-2 lines (`Title | 53`, `54 | Title`, `Working Draft`).
            if idx <= 1 {
                let hasPipe = trimmed.contains("|")
                let hasDocTitle = !docSlug.isEmpty && docSlug.count >= 5 && lower.contains(docSlug)
                let endsOrStartsWithPageNum = trimmed.hasPrefix(pageNumStr + " ") || trimmed.hasSuffix(" " + pageNumStr)
                if hasPipe || (hasDocTitle && (endsOrStartsWithPageNum || lower.contains("draft"))) {
                    continue
                }
            }
            if fallback.isEmpty { fallback = trimmed }
            if trimmed.count >= 10 && trimmed.count <= 92 {
                return trimmed.count > 64 ? String(trimmed.prefix(63)) + "…" : trimmed
            }
        }
        if fallback.isEmpty { return "" }
        return fallback.count > 64 ? String(fallback.prefix(63)) + "…" : fallback
    }

    /// Fast case-insensitive ASCII/UTF-8 substring search across all pages (~15.7M chars).
    func search(_ query: String, limit: Int = 60) -> (hits: [SearchHit], elapsedMs: Double) {
        let t0 = CFAbsoluteTimeGetCurrent()
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard needle.count >= 2 else { return ([], 0) }
        let needleBytes = Array(needle.utf8)
        let nLen = needleBytes.count
        let firstLower = needleBytes[0]
        let firstUpper = (firstLower >= 97 && firstLower <= 122) ? firstLower - 32 : firstLower

        guard let base = pageTextBytes.baseAddress?.assumingMemoryBound(to: UInt8.self) else {
            return ([], 0)
        }

        var hits: [SearchHit] = []
        hits.reserveCapacity(min(limit, 64))

        for i in 0..<textSpans.count {
            let span = textSpans[i]
            let len = Int(span.len)
            if len < nLen { continue }
            let start = Int(span.offset)
            let end = start + len - nLen
            var pos = start
            var foundAt: Int = -1
            while pos <= end {
                let b = base[pos]
                if b == firstLower || b == firstUpper {
                    var ok = true
                    var k = 1
                    while k < nLen {
                        var cb = base[pos + k]
                        if cb >= 65 && cb <= 90 { cb += 32 }
                        if cb != needleBytes[k] {
                            ok = false
                            break
                        }
                        k += 1
                    }
                    if ok {
                        foundAt = pos
                        break
                    }
                }
                pos += 1
            }
            if foundAt >= 0 {
                let snipStart = max(start, foundAt - 42)
                let snipEnd = min(start + len, foundAt + nLen + 68)
                let slice = UnsafeRawBufferPointer(start: base.advanced(by: snipStart), count: snipEnd - snipStart)
                let rawSnip = String(decoding: slice, as: UTF8.self)
                    .replacingOccurrences(of: "\n", with: " ")
                    .trimmingCharacters(in: .whitespaces)
                let chIdx = Int(pages[Int(span.pageIndex)].chapterIndex)
                let chTitle = (chIdx < chapters.count) ? chapters[chIdx].title : ""
                hits.append(SearchHit(
                    id: hits.count,
                    pageIndex: Int(span.pageIndex),
                    chapterTitle: chTitle,
                    snippet: rawSnip
                ))
                if hits.count >= limit { break }
            }
        }
        return (hits, (CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
    }
}
