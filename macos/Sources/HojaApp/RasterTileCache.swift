import Foundation
import Metal

/// Bounded async LRU cache rendering PDFium raster pages via `hoja-board raster`
/// for pages that require Hybrid PDFium/OKLab compositing.
final class RasterTileCache {
    private let device: MTLDevice
    private let helperPath: String
    private let maxEntries = 24
    private let maxConcurrentJobs = 2
    private let maxRasterDim = 4096

    private let lock = NSLock()
    private var textures: [Int: MTLTexture] = [:]
    private var lruOrder: [Int] = []
    private var inFlight: Set<Int> = []
    private var waiters: [Int: [() -> Void]] = [:]
    private var failedUntil: [Int: Double] = [:]

    private let jobSlots: DispatchSemaphore
    private let queue = DispatchQueue(label: "run.crafter.hoja.raster", qos: .userInitiated, attributes: .concurrent)

    init(device: MTLDevice, helperPath: String) {
        self.device = device
        self.helperPath = helperPath
        self.jobSlots = DispatchSemaphore(value: maxConcurrentJobs)
    }

    func texture(for pageIndex: Int, pdfURL: URL?, pageWidth: Float, pageHeight: Float, onReady: @escaping () -> Void) -> MTLTexture? {
        let now = CFAbsoluteTimeGetCurrent()
        lock.lock()
        if let tex = textures[pageIndex] {
            if let idx = lruOrder.firstIndex(of: pageIndex) {
                lruOrder.remove(at: idx)
            }
            lruOrder.append(pageIndex)
            lock.unlock()
            return tex
        }
        if let retryAfter = failedUntil[pageIndex], now < retryAfter {
            lock.unlock()
            return nil
        }
        if inFlight.contains(pageIndex) {
            waiters[pageIndex, default: []].append(onReady)
            lock.unlock()
            return nil
        }
        guard let pdfURL = pdfURL, inFlight.count < maxConcurrentJobs * 2 else {
            lock.unlock()
            return nil
        }
        inFlight.insert(pageIndex)
        waiters[pageIndex, default: []].append(onReady)
        lock.unlock()

        queue.async { [weak self] in
            guard let self = self else { return }
            self.jobSlots.wait()
            defer { self.jobSlots.signal() }

            let targetW = 2000
            let tmp = FileManager.default.temporaryDirectory
                .appendingPathComponent("hoja-raster-\(pageIndex)-\(UUID().uuidString).rgba")
            defer { try? FileManager.default.removeItem(at: tmp) }

            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: self.helperPath)
            proc.arguments = ["raster", pdfURL.path, "\(pageIndex)", "--width", "\(targetW)", "-o", tmp.path]
            let outPipe = Pipe()
            proc.standardOutput = outPipe
            proc.standardError = FileHandle.nullDevice

            do {
                try proc.run()
                // Enforce a 10-second wall-clock deadline so wedged PDFium jobs never pile up.
                let killTimer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
                killTimer.schedule(deadline: .now() + 10.0)
                killTimer.setEventHandler {
                    if proc.isRunning { proc.terminate() }
                }
                killTimer.resume()
                // Drain stdout BEFORE waitUntilExit to prevent any pipe buffer deadlock.
                let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
                proc.waitUntilExit()
                killTimer.cancel()

                guard proc.terminationStatus == 0,
                      let data = try? Data(contentsOf: tmp),
                      !data.isEmpty else {
                    self.markFailed(pageIndex)
                    return
                }
                let outStr = String(data: outData, encoding: .utf8) ?? ""
                guard let arrow = outStr.range(of: "-> ") else {
                    self.markFailed(pageIndex)
                    return
                }
                let dims = outStr[arrow.upperBound...].split(separator: " ").first?.split(separator: "x") ?? []
                guard dims.count == 2,
                      let w = Int(dims[0]), let h = Int(dims[1]),
                      w >= 1, w <= self.maxRasterDim,
                      h >= 1, h <= self.maxRasterDim else {
                    self.markFailed(pageIndex)
                    return
                }
                let (px, ov1) = w.multipliedReportingOverflow(by: h)
                let (expectedBytes, ov2) = px.multipliedReportingOverflow(by: 4)
                guard !ov1, !ov2, data.count == expectedBytes else {
                    self.markFailed(pageIndex)
                    return
                }

                let desc = MTLTextureDescriptor.texture2DDescriptor(
                    pixelFormat: .rgba8Unorm_srgb, width: w, height: h, mipmapped: false
                )
                desc.storageMode = .shared
                desc.usage = [.shaderRead]
                if let tex = self.device.makeTexture(descriptor: desc) {
                    data.withUnsafeBytes { raw in
                        if let base = raw.baseAddress {
                            tex.replace(
                                region: MTLRegionMake2D(0, 0, w, h),
                                mipmapLevel: 0,
                                withBytes: base,
                                bytesPerRow: w * 4
                            )
                        }
                    }
                    let callbacks = self.store(tex, for: pageIndex)
                    DispatchQueue.main.async {
                        for cb in callbacks {
                            cb()
                        }
                    }
                    return
                }
            } catch {}
            self.markFailed(pageIndex)
        }
        return nil
    }

    private func markFailed(_ pageIndex: Int) {
        lock.lock()
        inFlight.remove(pageIndex)
        waiters.removeValue(forKey: pageIndex)
        failedUntil[pageIndex] = CFAbsoluteTimeGetCurrent() + 30.0
        lock.unlock()
    }

    private func store(_ tex: MTLTexture, for pageIndex: Int) -> [() -> Void] {
        lock.lock()
        inFlight.remove(pageIndex)
        failedUntil.removeValue(forKey: pageIndex)
        textures[pageIndex] = tex
        lruOrder.append(pageIndex)
        while lruOrder.count > maxEntries {
            let evict = lruOrder.removeFirst()
            textures.removeValue(forKey: evict)
        }
        let callbacks = waiters.removeValue(forKey: pageIndex) ?? []
        lock.unlock()
        return callbacks
    }
}
