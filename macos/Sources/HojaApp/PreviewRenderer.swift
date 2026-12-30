import AppKit
import Metal
import simd

/// Offscreen Metal GPU thumbnail engine for Contact Sheet hover previews and
/// visual chapter switcher miniatures. Uses the live `.hoja-board` Slug/LOD
/// buffers directly in GPU memory with zero disk thumbnails and zero format changes.
final class PreviewRenderer {
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue
    private let store: BoardStore
    private let rasterCache: RasterTileCache

    private let sheetPipeline: MTLRenderPipelineState
    private let linePipeline: MTLRenderPipelineState
    private let rectPipeline: MTLRenderPipelineState
    private let slugPipeline: MTLRenderPipelineState
    private let rasterPipeline: MTLRenderPipelineState

    // Serial GPU render queue (isolated from the 120 Hz CAMetalDisplayLink thread).
    private let renderQueue = DispatchQueue(label: "run.crafter.hoja.preview", qos: .userInitiated)

    // Reusable scratch buffers strictly touched on `renderQueue`.
    private let singleSheetBuffer: MTLBuffer
    private let chapterSheetsBuffer: MTLBuffer
    private let chapterPageRelBuffer: MTLBuffer

    private struct PageCacheKey: Hashable {
        let pageIndex: Int
        let darkMode: Bool
    }

    private struct ChapterCacheKey: Hashable {
        let chapterIndex: Int
        let darkMode: Bool
    }

    private struct CachedPageEntry {
        let image: NSImage
        let usedRaster: Bool
    }

    private let cacheLock = NSLock()
    private var pageCache: [PageCacheKey: CachedPageEntry] = [:]
    private var pageLru: [PageCacheKey] = []
    private var pageInFlight: Set<PageCacheKey> = []
    private var pageWaiters: [PageCacheKey: [(CachedPageEntry?) -> Void]] = [:]
    private var pageGeneration: [Int: UInt64] = [:]

    private var chapterCache: [ChapterCacheKey: NSImage] = [:]
    private var chapterLru: [ChapterCacheKey] = []
    private var chapterInFlight: Set<ChapterCacheKey> = []
    private var chapterWaiters: [ChapterCacheKey: [(NSImage?) -> Void]] = [:]

    private let maxPageCacheEntries = 48
    private let maxChapterCacheEntries = 96

    init?(
        device: MTLDevice,
        store: BoardStore,
        rasterCache: RasterTileCache,
        sheetPipeline: MTLRenderPipelineState,
        linePipeline: MTLRenderPipelineState,
        rectPipeline: MTLRenderPipelineState,
        slugPipeline: MTLRenderPipelineState,
        rasterPipeline: MTLRenderPipelineState
    ) {
        guard let queue = device.makeCommandQueue() else { return nil }
        let pageCount = max(1, store.pages.count)
        let maxChPages = max(1, min(pageCount, store.chapters.map(\.pageCount).max() ?? pageCount))

        guard let singleBuf = device.makeBuffer(length: MemoryLayout<PageSheetGPU>.stride, options: .storageModeShared),
              let chSheetsBuf = device.makeBuffer(length: maxChPages * MemoryLayout<PageSheetGPU>.stride, options: .storageModeShared),
              let relBuf = device.makeBuffer(length: pageCount * MemoryLayout<SIMD2<Float>>.stride, options: .storageModeShared) else {
            return nil
        }

        self.device = device
        self.commandQueue = queue
        self.store = store
        self.rasterCache = rasterCache
        self.sheetPipeline = sheetPipeline
        self.linePipeline = linePipeline
        self.rectPipeline = rectPipeline
        self.slugPipeline = slugPipeline
        self.rasterPipeline = rasterPipeline
        self.singleSheetBuffer = singleBuf
        self.chapterSheetsBuffer = chSheetsBuf
        self.chapterPageRelBuffer = relBuf
    }

    func cachedPageThumbnail(pageIndex: Int, darkMode: Bool) -> NSImage? {
        let key = PageCacheKey(pageIndex: pageIndex, darkMode: darkMode)
        cacheLock.lock()
        defer { cacheLock.unlock() }
        return pageCache[key]?.image
    }

    func cachedChapterThumbnail(chapterIndex: Int, darkMode: Bool) -> NSImage? {
        let key = ChapterCacheKey(chapterIndex: chapterIndex, darkMode: darkMode)
        cacheLock.lock()
        defer { cacheLock.unlock() }
        return chapterCache[key]
    }

    func requestPageThumbnail(pageIndex: Int, darkMode: Bool, completion: @escaping (NSImage?) -> Void) {
        requestPageEntry(pageIndex: pageIndex, darkMode: darkMode) { entry in
            completion(entry?.image)
        }
    }

    /// Requests page 0 for CoverStore, reporting `isFinal == true` only once any embedded raster
    /// figures on page 0 have completed PDFium upgrade (never persisting pre-raster placeholders).
    func requestCoverThumbnail(darkMode: Bool, completion: @escaping (_ image: NSImage?, _ isFinal: Bool) -> Void) {
        guard !store.pages.isEmpty else {
            completion(nil, false)
            return
        }
        let pageHasRaster = (store.pages[0].flags & PAGE_FLAG_HAS_RASTER) != 0
        requestPageEntry(pageIndex: 0, darkMode: darkMode) { entry in
            guard let entry = entry else {
                completion(nil, false)
                return
            }
            let isFinal = !pageHasRaster || entry.usedRaster
            completion(entry.image, isFinal)
        }
    }

    private func requestPageEntry(pageIndex: Int, darkMode: Bool, completion: @escaping (CachedPageEntry?) -> Void) {
        guard pageIndex >= 0 && pageIndex < store.pages.count else {
            completion(nil)
            return
        }
        let key = PageCacheKey(pageIndex: pageIndex, darkMode: darkMode)
        cacheLock.lock()
        if let entry = pageCache[key] {
            touchPageLRU(key)
            cacheLock.unlock()
            completion(entry)
            return
        }
        pageWaiters[key, default: []].append(completion)
        if pageInFlight.contains(key) {
            cacheLock.unlock()
            return
        }
        pageInFlight.insert(key)
        let capturedGen = pageGeneration[pageIndex] ?? 0
        cacheLock.unlock()

        renderQueue.async { [weak self] in
            guard let self = self else { return }
            let result = self.renderPageSync(pageIndex: pageIndex, darkMode: darkMode)

            self.cacheLock.lock()
            self.pageInFlight.remove(key)
            let isCurrentGen = (self.pageGeneration[pageIndex] ?? 0) == capturedGen
            if isCurrentGen, let res = result {
                self.pageCache[key] = res
                self.touchPageLRU(key)
            }
            let callbacks = self.pageWaiters.removeValue(forKey: key) ?? []
            self.cacheLock.unlock()

            DispatchQueue.main.async {
                for cb in callbacks {
                    cb(result)
                }
            }
        }
    }

    func requestChapterThumbnail(chapterIndex: Int, darkMode: Bool, completion: @escaping (NSImage?) -> Void) {
        guard chapterIndex >= 0 && chapterIndex < store.chapters.count else {
            completion(nil)
            return
        }
        let key = ChapterCacheKey(chapterIndex: chapterIndex, darkMode: darkMode)
        cacheLock.lock()
        if let img = chapterCache[key] {
            touchChapterLRU(key)
            cacheLock.unlock()
            completion(img)
            return
        }
        chapterWaiters[key, default: []].append(completion)
        if chapterInFlight.contains(key) {
            cacheLock.unlock()
            return
        }
        chapterInFlight.insert(key)
        cacheLock.unlock()

        renderQueue.async { [weak self] in
            guard let self = self else { return }
            let image = self.renderChapterSync(chapterIndex: chapterIndex, darkMode: darkMode)

            self.cacheLock.lock()
            self.chapterInFlight.remove(key)
            if let img = image {
                self.chapterCache[key] = img
                self.touchChapterLRU(key)
            }
            let callbacks = self.chapterWaiters.removeValue(forKey: key) ?? []
            self.cacheLock.unlock()

            DispatchQueue.main.async {
                for cb in callbacks {
                    cb(image)
                }
            }
        }
    }

    private func invalidatePageCache(pageIndex: Int) {
        cacheLock.lock()
        pageGeneration[pageIndex, default: 0] &+= 1
        for dark in [false, true] {
            let k = PageCacheKey(pageIndex: pageIndex, darkMode: dark)
            pageCache.removeValue(forKey: k)
            if let idx = pageLru.firstIndex(of: k) { pageLru.remove(at: idx) }
        }
        cacheLock.unlock()
    }

    private func touchPageLRU(_ key: PageCacheKey) {
        if let idx = pageLru.firstIndex(of: key) { pageLru.remove(at: idx) }
        pageLru.append(key)
        while pageLru.count > maxPageCacheEntries {
            let evict = pageLru.removeFirst()
            pageCache.removeValue(forKey: evict)
        }
    }

    private func touchChapterLRU(_ key: ChapterCacheKey) {
        if let idx = chapterLru.firstIndex(of: key) { chapterLru.remove(at: idx) }
        chapterLru.append(key)
        while chapterLru.count > maxChapterCacheEntries {
            let evict = chapterLru.removeFirst()
            chapterCache.removeValue(forKey: evict)
        }
    }

    // -----------------------------------------------------------------------
    // Offscreen Metal Renders (strictly on `renderQueue`)
    // -----------------------------------------------------------------------

    private func renderPageSync(pageIndex: Int, darkMode: Bool) -> CachedPageEntry? {
        let p = store.pages[pageIndex]
        let pw = max(Double(p.width), 1.0)
        let ph = max(Double(p.height), 1.0)
        let aspect = pw / ph

        let maxDim: Double = 440.0
        let texW: Int
        let texH: Int
        if aspect >= 1.0 {
            texW = Int(maxDim.rounded())
            texH = max(64, Int((maxDim / aspect).rounded()))
        } else {
            texH = Int(maxDim.rounded())
            texW = max(64, Int((maxDim * aspect).rounded()))
        }

        guard let rt = makeOffscreenTarget(width: texW, height: texH),
              let readBuf = device.makeBuffer(length: texW * texH * 4, options: .storageModeShared),
              let cmd = commandQueue.makeCommandBuffer() else {
            return nil
        }

        let z = min((Double(texW) - 4.0) / pw, (Double(texH) - 4.0) / ph)
        let zoomScale = SIMD2<Float>(Float(2.0 * z / Double(texW)), Float(-2.0 * z / Double(texH)))
        let pxPerUnit = Float(z)

        let paperCol: SIMD4<Float> = darkMode
            ? SIMD4<Float>(0.0155, 0.0155, 0.016, 1.0)
            : SIMD4<Float>(0.964, 0.956, 0.922, 1.0)
        let inkCol: SIMD4<Float> = darkMode
            ? SIMD4<Float>(0.68, 0.68, 0.67, 1.0)
            : SIMD4<Float>(0.012, 0.012, 0.011, 1.0)
        let gammaInv: Float = darkMode ? 1.0 : (1.0 / 1.45)

        let pageOffset = SIMD2<Float>(Float(-pw * 0.5), Float(-ph * 0.5))
        var uniforms = CameraUniforms(
            pageOffset: pageOffset,
            zoomScale: zoomScale,
            pxPerUnit: pxPerUnit,
            gammaInv: gammaInv,
            lineScaleY: 1.0,
            lineAlpha: darkMode ? 0.55 : 0.65,
            paperColor: paperCol,
            inkColor: inkCol,
            recolorMode: darkMode ? 1.0 : 0.0,
            lodStride: 1,
            focusFade: 1.0,
            einkGrain: 0.0,
            einkTintScale: SIMD4<Float>(1, 1, 1, 0),
            einkParams: SIMD4<Float>(0, 0, 1, 1)
        )

        let sheetOut = singleSheetBuffer.contents().bindMemory(to: PageSheetGPU.self, capacity: 1)
        sheetOut[0] = PageSheetGPU(
            relPos: pageOffset,
            size: SIMD2<Float>(p.width, p.height),
            flags: p.flags & ~PAGE_FLAG_CHAPTER_START,
            chapterIndex: p.chapterIndex,
            highlight: 0.0,
            dimAmount: 0.0
        )

        var rasterTex: MTLTexture? = nil
        if (p.flags & PAGE_FLAG_HAS_RASTER) != 0 {
            rasterTex = rasterCache.texture(
                for: pageIndex,
                pdfURL: store.sourcePdfURL,
                pageWidth: p.width,
                pageHeight: p.height,
                onReady: { [weak self] in
                    self?.invalidatePageCache(pageIndex: pageIndex)
                    NotificationCenter.default.post(
                        name: .hojaPreviewDidUpgrade,
                        object: nil,
                        userInfo: ["pageIndex": pageIndex]
                    )
                }
            )
        }

        let rpd = MTLRenderPassDescriptor()
        rpd.colorAttachments[0].texture = rt
        rpd.colorAttachments[0].clearColor = darkMode
            ? MTLClearColor(red: 0.0155, green: 0.0155, blue: 0.016, alpha: 1.0)
            : MTLClearColor(red: 0.964, green: 0.956, blue: 0.922, alpha: 1.0)
        rpd.colorAttachments[0].loadAction = .clear
        rpd.colorAttachments[0].storeAction = .store

        if let enc = cmd.makeRenderCommandEncoder(descriptor: rpd) {
            enc.setCullMode(.none)

            enc.setRenderPipelineState(sheetPipeline)
            enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
            enc.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
            enc.setVertexBuffer(singleSheetBuffer, offset: 0, index: 1)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: 1)

            if let tex = rasterTex {
                enc.setRenderPipelineState(rasterPipeline)
                enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                enc.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                enc.setFragmentTexture(tex, index: 0)
                struct RasterUniformsSwift {
                    var pageRect: SIMD4<Float>
                    var uvRect: SIMD4<Float>
                }
                var ru = RasterUniformsSwift(
                    pageRect: SIMD4<Float>(0, 0, p.width, p.height),
                    uvRect: SIMD4<Float>(0, 0, 1, 1)
                )
                enc.setVertexBytes(&ru, length: MemoryLayout<RasterUniformsSwift>.stride, index: 1)
                enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            } else {
                if p.rectCount > 0 {
                    enc.setRenderPipelineState(rectPipeline)
                    enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    let byteOff = Int(p.rectStart) * MemoryLayout<RectInstance>.stride
                    enc.setVertexBuffer(store.rectInstancesBuffer, offset: byteOff, index: 1)
                    enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: Int(p.rectCount))
                }
                if p.glyphCount > 0 {
                    enc.setRenderPipelineState(slugPipeline)
                    enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    enc.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    let byteOff = Int(p.glyphStart) * MemoryLayout<GlyphInstance>.stride
                    enc.setVertexBuffer(store.glyphInstancesBuffer, offset: byteOff, index: 1)
                    enc.setVertexBuffer(store.glyphCatalogBuffer, offset: 0, index: 2)
                    enc.setFragmentTexture(store.curveTexture, index: 0)
                    enc.setFragmentTexture(store.bandTexture, index: 1)
                    enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: Int(p.glyphCount))
                }
            }
            enc.endEncoding()
        }

        guard let img = blitAndDecode(cmd: cmd, texture: rt, buffer: readBuf, width: texW, height: texH) else {
            return nil
        }
        return CachedPageEntry(image: img, usedRaster: rasterTex != nil)
    }

    private func renderChapterSync(chapterIndex: Int, darkMode: Bool) -> NSImage? {
        guard chapterIndex >= 0 && chapterIndex < store.chapters.count else { return nil }
        let ch = store.chapters[chapterIndex]
        guard ch.pageCount > 0 else { return nil }
        let range = store.chapterPageRange(for: chapterIndex)
        guard !range.isEmpty, range.count <= (chapterSheetsBuffer.length / MemoryLayout<PageSheetGPU>.stride) else { return nil }

        let texW = 184
        let texH = 116
        guard let rt = makeOffscreenTarget(width: texW, height: texH),
              let readBuf = device.makeBuffer(length: texW * texH * 4, options: .storageModeShared),
              let cmd = commandQueue.makeCommandBuffer() else {
            return nil
        }

        // Compute tight bounding box across this chapter's actual page frames.
        let pages = store.pages
        var minX = Double.infinity
        var minY = Double.infinity
        var maxX = -Double.infinity
        var maxY = -Double.infinity
        var minLine = Int.max
        var maxLine = 0
        for pi in range {
            let p = pages[pi]
            minX = min(minX, p.worldX)
            minY = min(minY, p.worldY)
            maxX = max(maxX, p.worldX + Double(p.width))
            maxY = max(maxY, p.worldY + Double(p.height))
            if p.lineCount > 0 {
                minLine = min(minLine, Int(p.lineStart))
                maxLine = max(maxLine, Int(p.lineStart) + Int(p.lineCount))
            }
        }
        let bw = max(maxX - minX, max(ch.worldW, 612.0))
        let bh = max(maxY - minY, max(ch.worldH, 792.0))
        let camX = minX + bw * 0.5
        let camY = minY + bh * 0.5
        let z = min((Double(texW) * 0.88) / bw, (Double(texH) * 0.86) / bh)
        let zoomScale = SIMD2<Float>(Float(2.0 * z / Double(texW)), Float(-2.0 * z / Double(texH)))
        let pxPerUnit = Float(z)

        let totalPages = pages.count
        let relOut = chapterPageRelBuffer.contents().bindMemory(to: SIMD2<Float>.self, capacity: totalPages)
        let sentinel = SIMD2<Float>(1e20, 1e20)
        for i in 0..<totalPages {
            relOut[i] = sentinel
        }

        let count = range.count
        let sheetsOut = chapterSheetsBuffer.contents().bindMemory(to: PageSheetGPU.self, capacity: count)
        var sheetIdx = 0
        for pi in range {
            let p = pages[pi]
            let rel = SIMD2<Float>(Float(p.worldX - camX), Float(p.worldY - camY))
            relOut[pi] = rel
            sheetsOut[sheetIdx] = PageSheetGPU(
                relPos: rel,
                size: SIMD2<Float>(p.width, p.height),
                flags: p.flags,
                chapterIndex: p.chapterIndex,
                highlight: ((p.flags & PAGE_FLAG_HAS_RASTER) != 0) ? 0.55 : 0.0,
                dimAmount: 0.0
            )
            sheetIdx += 1
        }

        let paperCol: SIMD4<Float> = darkMode
            ? SIMD4<Float>(0.025, 0.025, 0.028, 1.0)
            : SIMD4<Float>(0.964, 0.956, 0.922, 1.0)
        let inkCol: SIMD4<Float> = darkMode
            ? SIMD4<Float>(0.68, 0.68, 0.67, 1.0)
            : SIMD4<Float>(0.04, 0.04, 0.04, 1.0)

        var uniforms = CameraUniforms(
            pageOffset: .zero,
            zoomScale: zoomScale,
            pxPerUnit: pxPerUnit,
            gammaInv: 1.0,
            lineScaleY: count > 24 ? 1.8 : 1.25,
            lineAlpha: darkMode ? 0.56 : 0.52,
            paperColor: paperCol,
            inkColor: inkCol,
            recolorMode: darkMode ? 1.0 : 0.0,
            lodStride: 1,
            focusFade: 1.0,
            einkGrain: 0.0,
            einkTintScale: SIMD4<Float>(1, 1, 1, 0),
            einkParams: SIMD4<Float>(0, 0, 1, 1)
        )

        let rpd = MTLRenderPassDescriptor()
        rpd.colorAttachments[0].texture = rt
        rpd.colorAttachments[0].clearColor = darkMode
            ? MTLClearColor(red: 0.012, green: 0.012, blue: 0.014, alpha: 1.0)
            : MTLClearColor(red: 0.78, green: 0.77, blue: 0.74, alpha: 1.0)
        rpd.colorAttachments[0].loadAction = .clear
        rpd.colorAttachments[0].storeAction = .store

        if let enc = cmd.makeRenderCommandEncoder(descriptor: rpd) {
            enc.setCullMode(.none)

            enc.setRenderPipelineState(sheetPipeline)
            enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
            enc.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
            enc.setVertexBuffer(chapterSheetsBuffer, offset: 0, index: 1)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: sheetIdx)

            let totalLines = Int(store.header.lineRectCount)
            if minLine < maxLine && minLine >= 0 && maxLine <= totalLines {
                let lineCount = maxLine - minLine
                enc.setRenderPipelineState(linePipeline)
                enc.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                enc.setVertexBuffer(store.lineRectsBuffer, offset: minLine * MemoryLayout<LineRect>.stride, index: 1)
                enc.setVertexBuffer(store.linePageIdsBuffer, offset: minLine * MemoryLayout<UInt32>.stride, index: 2)
                enc.setVertexBuffer(chapterPageRelBuffer, offset: 0, index: 3)
                enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: lineCount)
            }

            enc.endEncoding()
        }

        return blitAndDecode(cmd: cmd, texture: rt, buffer: readBuf, width: texW, height: texH)
    }

    private func makeOffscreenTarget(width: Int, height: Int) -> MTLTexture? {
        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .bgra8Unorm_srgb,
            width: width,
            height: height,
            mipmapped: false
        )
        desc.storageMode = .private
        desc.usage = [.renderTarget]
        return device.makeTexture(descriptor: desc)
    }

    private func blitAndDecode(
        cmd: MTLCommandBuffer,
        texture: MTLTexture,
        buffer: MTLBuffer,
        width: Int,
        height: Int
    ) -> NSImage? {
        let bpr = width * 4
        guard let blit = cmd.makeBlitCommandEncoder() else { return nil }
        blit.copy(
            from: texture,
            sourceSlice: 0,
            sourceLevel: 0,
            sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
            sourceSize: MTLSize(width: width, height: height, depth: 1),
            to: buffer,
            destinationOffset: 0,
            destinationBytesPerRow: bpr,
            destinationBytesPerImage: bpr * height
        )
        blit.endEncoding()
        cmd.commit()
        cmd.waitUntilCompleted()
        guard cmd.status == .completed else { return nil }

        let data = Data(bytes: buffer.contents(), count: bpr * height)
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo(
            rawValue: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
        )
        guard let cgImg = CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: bpr,
            space: colorSpace,
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        ) else { return nil }
        return NSImage(cgImage: cgImg, size: NSSize(width: width / 2, height: height / 2))
    }
}

extension Notification.Name {
    static let hojaPreviewDidUpgrade = Notification.Name("run.crafter.hoja.previewDidUpgrade")
}
