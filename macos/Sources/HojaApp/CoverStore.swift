import AppKit
import CryptoKit
import Darwin
import Foundation
import ImageIO
import PDFKit

// ---------------------------------------------------------------------------
// High-Resolution Library Card Cover Cache (512 px, Byte-Budgeted LRU)
// Observed ONLY by LibraryHomeView so card loads never invalidate the reader sidebar.
// ---------------------------------------------------------------------------

final class CardCoverCache: ObservableObject {
    @Published private(set) var light: [String: NSImage] = [:]
    @Published private(set) var dark: [String: NSImage] = [:]
    /// Incremented only on LRU/trim eviction so still-visible cards re-request their cover if needed.
    @Published private(set) var evictionEpoch: UInt64 = 0

    private struct CacheKey: Hashable {
        let revKey: String
        let darkMode: Bool
    }

    private struct QueuedEntry {
        let revKey: String
        let docID: String
        let darkMode: Bool
        let image: NSImage
        let bytes: Int
    }

    private let maxBytes: Int
    private var entryBytes: [CacheKey: Int] = [:]
    private var lruOrder: [CacheKey] = []
    private var totalBytes: Int = 0
    private var activeRevisionByDocID: [String: String] = [:]
    var isCurrentRevisionProvider: ((_ revKey: String, _ docID: String) -> Bool)?

    private let queueLock = NSLock()
    private var pendingPublishes: [QueuedEntry] = []
    private var flushScheduled: Bool = false

    init(maxBytes: Int = 96 * 1024 * 1024) {
        self.maxBytes = maxBytes
    }

    func image(for revKey: String, darkMode: Bool) -> NSImage? {
        darkMode ? dark[revKey] : light[revKey]
    }

    func enqueuePublish(_ image: NSImage, revKey: String, docID: String, darkMode: Bool) {
        let bytes = Self.estimatedBytes(for: image)
        queueLock.lock()
        pendingPublishes.append(QueuedEntry(revKey: revKey, docID: docID, darkMode: darkMode, image: image, bytes: bytes))
        let shouldSchedule = !flushScheduled
        if shouldSchedule {
            flushScheduled = true
        }
        queueLock.unlock()

        if shouldSchedule {
            DispatchQueue.main.async { [weak self] in
                self?.flushPending()
            }
        }
    }

    func evictRevision(_ revKey: String) {
        let work = {
            self.removeEntry(CacheKey(revKey: revKey, darkMode: false))
            self.removeEntry(CacheKey(revKey: revKey, darkMode: true))
        }
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    func trim(toBytes limit: Int) {
        let work = {
            let clamped = max(0, limit)
            var didEvict = false
            while self.totalBytes > clamped, !self.lruOrder.isEmpty {
                let oldest = self.lruOrder.removeFirst()
                if let b = self.entryBytes.removeValue(forKey: oldest) {
                    self.totalBytes = max(0, self.totalBytes - b)
                }
                if oldest.darkMode {
                    self.dark.removeValue(forKey: oldest.revKey)
                } else {
                    self.light.removeValue(forKey: oldest.revKey)
                }
                didEvict = true
            }
            if didEvict {
                self.evictionEpoch &+= 1
            }
        }
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    private func flushPending() {
        queueLock.lock()
        let batch = pendingPublishes
        pendingPublishes.removeAll(keepingCapacity: true)
        flushScheduled = false
        queueLock.unlock()

        guard !batch.isEmpty else { return }

        var nextLight = light
        var nextDark = dark

        for item in batch {
            if let check = isCurrentRevisionProvider, !check(item.revKey, item.docID) {
                continue
            }
            if let oldRev = activeRevisionByDocID[item.docID], oldRev != item.revKey {
                let oldL = CacheKey(revKey: oldRev, darkMode: false)
                let oldD = CacheKey(revKey: oldRev, darkMode: true)
                if let b = entryBytes.removeValue(forKey: oldL) {
                    totalBytes = max(0, totalBytes - b)
                    lruOrder.removeAll { $0 == oldL }
                    nextLight.removeValue(forKey: oldRev)
                }
                if let b = entryBytes.removeValue(forKey: oldD) {
                    totalBytes = max(0, totalBytes - b)
                    lruOrder.removeAll { $0 == oldD }
                    nextDark.removeValue(forKey: oldRev)
                }
            }
            activeRevisionByDocID[item.docID] = item.revKey

            let key = CacheKey(revKey: item.revKey, darkMode: item.darkMode)
            if let prev = entryBytes[key] {
                totalBytes = max(0, totalBytes - prev)
                lruOrder.removeAll { $0 == key }
            }
            entryBytes[key] = item.bytes
            totalBytes += item.bytes
            lruOrder.append(key)

            if item.darkMode {
                nextDark[item.revKey] = item.image
            } else {
                nextLight[item.revKey] = item.image
            }
        }

        var didEvict = false
        while totalBytes > maxBytes, !lruOrder.isEmpty {
            let oldest = lruOrder.removeFirst()
            if let b = entryBytes.removeValue(forKey: oldest) {
                totalBytes = max(0, totalBytes - b)
            }
            if oldest.darkMode {
                nextDark.removeValue(forKey: oldest.revKey)
            } else {
                nextLight.removeValue(forKey: oldest.revKey)
            }
            didEvict = true
        }

        light = nextLight
        dark = nextDark
        if didEvict {
            evictionEpoch &+= 1
        }
    }

    private func removeEntry(_ key: CacheKey) {
        if let b = entryBytes.removeValue(forKey: key) {
            totalBytes = max(0, totalBytes - b)
            lruOrder.removeAll { $0 == key }
        }
        if key.darkMode {
            dark.removeValue(forKey: key.revKey)
        } else {
            light.removeValue(forKey: key.revKey)
        }
    }

    private static func estimatedBytes(for image: NSImage) -> Int {
        if let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
            return max(4096, cg.width * cg.height * 4)
        }
        let w = max(1, Int((image.size.width * 2.0).rounded()))
        let h = max(1, Int((image.size.height * 2.0).rounded()))
        return max(4096, w * h * 4)
    }
}

// ---------------------------------------------------------------------------
// Disk-Backed Book Cover Thumbnail Store (~/Library/Caches/hoja/covers/)
// Two tiers sharing one hardened dirfd/openat/ImageIO path:
//   - thumb (192 px): sidebar rows ("<rev>-light.png" / "-dark.png")
//   - card  (512 px): Library Home cards ("<rev>-card-v2-light.png" / "-dark.png")
// ---------------------------------------------------------------------------

final class CoverStore: ObservableObject {
    enum CoverTier {
        case thumb
        case card
    }

    @Published private(set) var lightCovers: [String: NSImage] = [:]
    @Published private(set) var darkCovers: [String: NSImage] = [:]
    let cards = CardCoverCache()

    private struct CardJob {
        let flightKey: String
        let revKey: String
        let docID: String
        let pdfPath: String?
        let darkMode: Bool
    }

    private let cacheDir: URL
    private let coverQueue = DispatchQueue(label: "run.crafter.hoja.covers", qos: .utility)
    private let cardWorkerQueue = DispatchQueue(
        label: "run.crafter.hoja.covers.cards",
        qos: .userInitiated,
        attributes: .concurrent
    )
    private let lock = NSLock()
    private var inFlightKeys: Set<String> = []
    private var completeCoverKeys: Set<String> = []
    private var lightLRU: [String] = []
    private var darkLRU: [String] = []
    private var activeRevisionByDocID: [String: String] = [:]

    // LIFO card render scheduler state (protected by `lock`).
    private var pendingCardJobs: [String: CardJob] = [:]
    private var pendingCardOrder: [String] = []
    private var activeCardWorkers: Int = 0
    private var cardInterestTokens: [String: Set<UUID>] = [:]
    private var unavailableCardKeys: Set<String> = []

    private let maxMemoryEntries = 120
    private static let maxCardWorkers = 2
    private static let maxPendingCardJobs = 512
    private static let maxDiskFileBytes: Int64 = 2 * 1024 * 1024
    private static let maxDecodedPixelDim: Int = 1024
    private static let maxRenderPixelDim: CGFloat = 192.0
    private static let cardRenderPixelDim: CGFloat = 512.0

    init(
        cacheDir: URL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Caches/hoja/covers", isDirectory: true)
    ) {
        self.cacheDir = cacheDir
        self.cards.isCurrentRevisionProvider = { [weak self] revKey, docID in
            self?.isCurrentRevision(revKey, forDocID: docID) ?? false
        }
    }

    func coverImage(for doc: LibraryDocument, darkMode: Bool) -> NSImage? {
        let key = revisionKey(for: doc)
        if darkMode {
            return darkCovers[key]
        }
        return lightCovers[key]
    }

    func cardCoverImage(for doc: LibraryDocument, darkMode: Bool) -> NSImage? {
        let key = revisionKey(for: doc)
        return cards.image(for: key, darkMode: darkMode)
    }

    func revisionKey(for doc: LibraryDocument) -> String {
        let mtimeInt = doc.pdfModTime.map { Int64(($0 * 1000.0).rounded()) } ?? 0
        let sizeVal = doc.pdfFileSize ?? 0
        let raw = "\(doc.id)|\(mtimeInt)|\(sizeVal)"
        let digest = SHA256.hash(data: Data(raw.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    // -----------------------------------------------------------------------
    // Sidebar Thumb Tier (192 px)
    // -----------------------------------------------------------------------

    /// Ensures a cover thumbnail is loaded (from memory, disk cache, or background PDFKit fallback).
    func ensureCover(for doc: LibraryDocument, darkMode: Bool) {
        let revKey = revisionKey(for: doc)
        registerLiveRevision(revKey, forDocID: doc.id)
        if darkMode {
            if darkCovers[revKey] != nil { return }
        } else {
            if lightCovers[revKey] != nil { return }
        }

        let flightKey = Self.flightKey(revKey: revKey, tier: .thumb, darkMode: darkMode)
        lock.lock()
        if inFlightKeys.contains(flightKey) {
            lock.unlock()
            return
        }
        inFlightKeys.insert(flightKey)
        lock.unlock()

        let filename = fileName(revKey: revKey, tier: .thumb, darkMode: darkMode)
        let pdfPath = doc.pdfPath
        let docID = doc.id

        coverQueue.async { [weak self] in
            guard let self = self else { return }
            defer {
                self.lock.lock()
                self.inFlightKeys.remove(flightKey)
                self.lock.unlock()
            }

            if let cached = self.loadImageSafely(filename: filename) {
                self.markComplete(flightKey)
                self.publishCover(cached, revKey: revKey, docID: docID, darkMode: darkMode)
                return
            }

            guard let path = pdfPath else { return }
            let pdfURL = URL(fileURLWithPath: path)
            let rendered: NSImage? = autoreleasepool {
                guard WorkspaceStore.isReadableRegularFile(pdfURL) else { return nil }
                return Self.renderPDFKitCover(pdfURL: pdfURL, darkMode: darkMode, maxDim: Self.maxRenderPixelDim)
            }
            guard let img = rendered else { return }

            self.persistImageAtomically(img, filename: filename)
            self.markComplete(flightKey)
            self.publishCover(img, revKey: revKey, docID: docID, darkMode: darkMode)
        }
    }

    // -----------------------------------------------------------------------
    // Library Home High-Res Card Tier (512 px, LIFO 2-Worker Scheduler)
    // -----------------------------------------------------------------------

    func requestCardCover(for doc: LibraryDocument, darkMode: Bool, token: UUID) {
        let revKey = revisionKey(for: doc)
        registerLiveRevision(revKey, forDocID: doc.id)
        if cards.image(for: revKey, darkMode: darkMode) != nil {
            lock.lock()
            cardInterestTokens[doc.id, default: []].insert(token)
            lock.unlock()
            return
        }
        let fKey = Self.flightKey(revKey: revKey, tier: .card, darkMode: darkMode)

        lock.lock()
        cardInterestTokens[doc.id, default: []].insert(token)
        if unavailableCardKeys.contains(fKey) || inFlightKeys.contains(fKey) {
            lock.unlock()
            return
        }
        let job = CardJob(
            flightKey: fKey,
            revKey: revKey,
            docID: doc.id,
            pdfPath: doc.pdfPath,
            darkMode: darkMode
        )
        if pendingCardJobs[fKey] != nil {
            pendingCardOrder.removeAll { $0 == fKey }
        }
        pendingCardJobs[fKey] = job
        pendingCardOrder.append(fKey)
        while pendingCardOrder.count > Self.maxPendingCardJobs {
            let evicted = pendingCardOrder.removeFirst()
            pendingCardJobs.removeValue(forKey: evicted)
        }
        pumpCardWorkersLocked()
        lock.unlock()
    }

    func releaseCardCover(docID: String, token: UUID) {
        lock.lock()
        if var set = cardInterestTokens[docID] {
            set.remove(token)
            if set.isEmpty {
                cardInterestTokens.removeValue(forKey: docID)
            } else {
                cardInterestTokens[docID] = set
            }
        }
        lock.unlock()
    }

    func trimCardCache(toBytes limit: Int = 24 * 1024 * 1024) {
        cards.trim(toBytes: limit)
    }

    private func pumpCardWorkersLocked() {
        while activeCardWorkers < Self.maxCardWorkers, let nextKey = pendingCardOrder.popLast() {
            guard let job = pendingCardJobs.removeValue(forKey: nextKey) else { continue }
            guard cardInterestTokens[job.docID]?.isEmpty == false,
                  activeRevisionByDocID[job.docID] == job.revKey else {
                continue
            }
            if inFlightKeys.contains(job.flightKey) {
                continue
            }
            inFlightKeys.insert(job.flightKey)
            activeCardWorkers += 1
            cardWorkerQueue.async { [weak self] in
                self?.runCardJob(job)
            }
        }
    }

    private func runCardJob(_ job: CardJob) {
        defer {
            lock.lock()
            inFlightKeys.remove(job.flightKey)
            activeCardWorkers = max(0, activeCardWorkers - 1)
            pumpCardWorkersLocked()
            lock.unlock()
        }

        lock.lock()
        let stillWanted = (cardInterestTokens[job.docID]?.isEmpty == false)
            && (activeRevisionByDocID[job.docID] == job.revKey)
        lock.unlock()
        guard stillWanted else { return }

        let filename = fileName(revKey: job.revKey, tier: .card, darkMode: job.darkMode)
        if let cached = loadImageSafely(filename: filename) {
            markComplete(job.flightKey)
            publishCardCover(cached, revKey: job.revKey, docID: job.docID, darkMode: job.darkMode)
            return
        }

        guard let path = job.pdfPath else {
            lock.lock()
            unavailableCardKeys.insert(job.flightKey)
            lock.unlock()
            return
        }

        let pdfURL = URL(fileURLWithPath: path)
        let rendered: NSImage? = autoreleasepool {
            guard WorkspaceStore.isReadableRegularFile(pdfURL) else { return nil }
            return Self.renderPDFKitCover(pdfURL: pdfURL, darkMode: job.darkMode, maxDim: Self.cardRenderPixelDim)
        }
        guard let img = rendered else {
            lock.lock()
            unavailableCardKeys.insert(job.flightKey)
            lock.unlock()
            return
        }

        persistImageAtomically(img, filename: filename)
        markComplete(job.flightKey)
        publishCardCover(img, revKey: job.revKey, docID: job.docID, darkMode: job.darkMode)
    }

    // -----------------------------------------------------------------------
    // Live Metal PreviewRenderer Upgrade (Sidebar Thumb + Board-Only Card Fallback)
    // -----------------------------------------------------------------------

    /// Upgrades both Light and Dark covers for the active document using the live Metal PreviewRenderer.
    /// Persists to disk ONLY once `isFinal == true` (after `.hojaPreviewDidUpgrade` for raster covers),
    /// and never replaces an already-complete cover with a provisional pre-raster render.
    func upgradeFromPreviewRenderer(
        doc: LibraryDocument,
        previewRenderer: PreviewRenderer?,
        darkMode: Bool
    ) {
        guard let pr = previewRenderer else {
            ensureCover(for: doc, darkMode: darkMode)
            return
        }
        let revKey = revisionKey(for: doc)
        registerLiveRevision(revKey, forDocID: doc.id)
        let docID = doc.id
        let thumbFlightKey = Self.flightKey(revKey: revKey, tier: .thumb, darkMode: darkMode)
        let thumbFilename = fileName(revKey: revKey, tier: .thumb, darkMode: darkMode)
        let cardFlightKey = Self.flightKey(revKey: revKey, tier: .card, darkMode: darkMode)
        let cardFilename = fileName(revKey: revKey, tier: .card, darkMode: darkMode)
        let hasPDF = doc.pdfPath != nil

        pr.requestCoverThumbnail(darkMode: darkMode) { [weak self] image, isFinal in
            guard let self = self, let rawImg = image else { return }
            self.coverQueue.async {
                if !(!isFinal && self.isComplete(thumbFlightKey)) {
                    let compact = Self.downscaleIfNeeded(rawImg, maxPixelDim: Self.maxRenderPixelDim) ?? rawImg
                    if isFinal {
                        self.persistImageAtomically(compact, filename: thumbFilename)
                        self.markComplete(thumbFlightKey)
                    }
                    self.publishCover(compact, revKey: revKey, docID: docID, darkMode: darkMode)
                }

                // Populate high-res card cover from Metal when no 512 px PDFKit cover is complete
                // (especially essential for board-only documents where pdfPath == nil).
                if !self.isComplete(cardFlightKey) && (!hasPDF || isFinal) {
                    let cardImg = Self.downscaleIfNeeded(rawImg, maxPixelDim: Self.cardRenderPixelDim) ?? rawImg
                    self.lock.lock()
                    self.unavailableCardKeys.remove(cardFlightKey)
                    self.lock.unlock()
                    if isFinal {
                        self.persistImageAtomically(cardImg, filename: cardFilename)
                        self.markComplete(cardFlightKey)
                    }
                    self.publishCardCover(cardImg, revKey: revKey, docID: docID, darkMode: darkMode)
                }
            }
        }
    }

    private static func flightKey(revKey: String, tier: CoverTier, darkMode: Bool) -> String {
        let t = (tier == .card) ? "c" : "t"
        return "\(revKey)|\(t)|\(darkMode ? "d" : "l")"
    }

    private func markComplete(_ flightKey: String) {
        lock.lock()
        completeCoverKeys.insert(flightKey)
        unavailableCardKeys.remove(flightKey)
        lock.unlock()
    }

    private func isComplete(_ flightKey: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return completeCoverKeys.contains(flightKey)
    }

    private func fileName(revKey: String, tier: CoverTier, darkMode: Bool) -> String {
        switch tier {
        case .thumb:
            return "\(revKey)-\(darkMode ? "dark" : "light").png"
        case .card:
            return "\(revKey)-card-v2-\(darkMode ? "dark" : "light").png"
        }
    }

    /// Records live document revision authority at request time so an older async job finishing late
    /// can never evict or overwrite a newer cover.
    private func registerLiveRevision(_ revKey: String, forDocID docID: String) {
        lock.lock()
        let old = activeRevisionByDocID[docID]
        if old == revKey {
            lock.unlock()
            return
        }
        activeRevisionByDocID[docID] = revKey
        if let old = old {
            unavailableCardKeys.remove(Self.flightKey(revKey: old, tier: .card, darkMode: false))
            unavailableCardKeys.remove(Self.flightKey(revKey: old, tier: .card, darkMode: true))
        }
        lock.unlock()

        if let old = old {
            evictThumbRevision(old)
            cards.evictRevision(old)
        }
    }

    private func isCurrentRevision(_ revKey: String, forDocID docID: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        let current = activeRevisionByDocID[docID]
        return current == nil || current == revKey
    }

    private func publishCardCover(_ image: NSImage, revKey: String, docID: String, darkMode: Bool) {
        guard isCurrentRevision(revKey, forDocID: docID) else { return }
        cards.enqueuePublish(image, revKey: revKey, docID: docID, darkMode: darkMode)
    }

    private func evictThumbRevision(_ oldRev: String) {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            self.lightCovers.removeValue(forKey: oldRev)
            self.darkCovers.removeValue(forKey: oldRev)
            self.lightLRU.removeAll { $0 == oldRev }
            self.darkLRU.removeAll { $0 == oldRev }
        }
    }

    private func publishCover(_ image: NSImage, revKey: String, docID: String, darkMode: Bool) {
        guard isCurrentRevision(revKey, forDocID: docID) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            guard self.isCurrentRevision(revKey, forDocID: docID) else { return }

            if darkMode {
                self.darkCovers[revKey] = image
                self.darkLRU.removeAll { $0 == revKey }
                self.darkLRU.append(revKey)
                while self.darkLRU.count > self.maxMemoryEntries {
                    let evict = self.darkLRU.removeFirst()
                    self.darkCovers.removeValue(forKey: evict)
                }
            } else {
                self.lightCovers[revKey] = image
                self.lightLRU.removeAll { $0 == revKey }
                self.lightLRU.append(revKey)
                while self.lightLRU.count > self.maxMemoryEntries {
                    let evict = self.lightLRU.removeFirst()
                    self.lightCovers.removeValue(forKey: evict)
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Secure Private Disk I/O (dirfd O_DIRECTORY|O_NOFOLLOW + openat + ImageIO bounds)
    // -----------------------------------------------------------------------

    private func openVerifiedCacheDirFD(createIfMissing: Bool) -> Int32 {
        if createIfMissing {
            var st = stat()
            if Darwin.lstat(cacheDir.path, &st) != 0 {
                try? FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)
            }
        }
        let dirFD = Darwin.open(cacheDir.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW)
        guard dirFD >= 0 else { return -1 }
        var st = stat()
        guard Darwin.fstat(dirFD, &st) == 0,
              (st.st_mode & S_IFMT) == S_IFDIR,
              st.st_uid == Darwin.getuid() else {
            _ = Darwin.close(dirFD)
            return -1
        }
        if createIfMissing {
            _ = Darwin.fchmod(dirFD, 0o700)
        }
        return dirFD
    }

    private func persistImageAtomically(_ image: NSImage, filename: String) {
        let dirFD = openVerifiedCacheDirFD(createIfMissing: true)
        guard dirFD >= 0 else { return }
        defer { _ = Darwin.close(dirFD) }
        guard let pngData = Self.encodePNG(image) else { return }

        let tmpName = ".\(filename).tmp-\(UUID().uuidString)"
        let fd = Darwin.openat(dirFD, tmpName, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { return }
        _ = Darwin.fchmod(fd, 0o600)

        var writeErr: Int32 = 0
        pngData.withUnsafeBytes { rawBuf in
            guard let base = rawBuf.baseAddress else { return }
            var remaining = rawBuf.count
            var offset = 0
            while remaining > 0 {
                let n = Darwin.write(fd, base.advanced(by: offset), remaining)
                if n < 0 {
                    if errno == EINTR { continue }
                    writeErr = errno
                    break
                }
                offset += n
                remaining -= n
            }
        }
        let closeErr = Darwin.close(fd)
        if writeErr != 0 || closeErr != 0 {
            _ = Darwin.unlinkat(dirFD, tmpName, 0)
            return
        }
        if Darwin.renameat(dirFD, tmpName, dirFD, filename) != 0 {
            _ = Darwin.unlinkat(dirFD, tmpName, 0)
        }
    }

    private func loadImageSafely(filename: String) -> NSImage? {
        let dirFD = openVerifiedCacheDirFD(createIfMissing: false)
        guard dirFD >= 0 else { return nil }
        defer { _ = Darwin.close(dirFD) }

        let fd = Darwin.openat(dirFD, filename, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        defer { _ = Darwin.close(fd) }

        var st = stat()
        guard Darwin.fstat(fd, &st) == 0,
              (st.st_mode & S_IFMT) == S_IFREG,
              st.st_size > 0,
              st.st_size <= Self.maxDiskFileBytes else {
            return nil
        }

        let total = Int(st.st_size)
        var data = Data(count: total)
        let ok: Bool = data.withUnsafeMutableBytes { rawBuf in
            guard let base = rawBuf.baseAddress else { return false }
            var readTotal = 0
            while readTotal < total {
                let n = Darwin.read(fd, base.advanced(by: readTotal), total - readTotal)
                if n < 0 {
                    if errno == EINTR { continue }
                    return false
                }
                if n == 0 { break }
                readTotal += n
            }
            return readTotal == total
        }
        guard ok else { return nil }

        // Validate format and pixel dimensions via ImageIO BEFORE decoding to defeat decompression bombs.
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int,
              let h = props[kCGImagePropertyPixelHeight] as? Int,
              w >= 1, w <= Self.maxDecodedPixelDim,
              h >= 1, h <= Self.maxDecodedPixelDim,
              let cgImg = CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary) else {
            return nil
        }
        return NSImage(cgImage: cgImg, size: NSSize(width: Double(w) * 0.5, height: Double(h) * 0.5))
    }

    // -----------------------------------------------------------------------
    // Background PDFKit Cover Fallback + OKLab Dark Recolor
    // -----------------------------------------------------------------------

    private static func renderPDFKitCover(pdfURL: URL, darkMode: Bool, maxDim: CGFloat) -> NSImage? {
        guard let doc = PDFDocument(url: pdfURL),
              !doc.isLocked,
              let page = doc.page(at: 0) else {
            return nil
        }
        let bounds = page.bounds(for: .cropBox)
        let bw = max(bounds.width, 1.0)
        let bh = max(bounds.height, 1.0)
        let aspect = bw / bh
        let pixelW: Int
        let pixelH: Int
        if aspect >= 1.0 {
            pixelW = max(32, Int(maxDim.rounded()))
            pixelH = max(24, Int((maxDim / aspect).rounded()))
        } else {
            pixelH = max(32, Int(maxDim.rounded()))
            pixelW = max(24, Int((maxDim * aspect).rounded()))
        }

        guard let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(
                data: nil,
                width: pixelW,
                height: pixelH,
                bitsPerComponent: 8,
                bytesPerRow: pixelW * 4,
                space: colorSpace,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
              ) else {
            return nil
        }

        // Warm paper base matching Hoja light sheet.
        ctx.setFillColor(red: 0.984, green: 0.980, blue: 0.965, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: 0, width: pixelW, height: pixelH))
        ctx.interpolationQuality = .high

        ctx.saveGState()
        let scale = min(CGFloat(pixelW) / bw, CGFloat(pixelH) / bh)
        let drawW = bw * scale
        let drawH = bh * scale
        ctx.translateBy(x: (CGFloat(pixelW) - drawW) * 0.5, y: (CGFloat(pixelH) - drawH) * 0.5)
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: -bounds.origin.x, y: -bounds.origin.y)
        page.draw(with: .cropBox, to: ctx)
        ctx.restoreGState()

        if darkMode, let rawData = ctx.data {
            applyOKLabDarkRecolor(
                rgba: rawData.assumingMemoryBound(to: UInt8.self),
                pixelCount: pixelW * pixelH
            )
        }

        guard let cgImg = ctx.makeImage() else { return nil }
        return NSImage(cgImage: cgImg, size: NSSize(width: Double(pixelW) * 0.5, height: Double(pixelH) * 0.5))
    }

    /// Matches `theme_recolor` in `SlugShaders.swift` (OKLab lightness transfer, L_bg=0.215, L_ink=0.885).
    private static func applyOKLabDarkRecolor(rgba: UnsafeMutablePointer<UInt8>, pixelCount: Int) {
        @inline(__always) func srgbToLin(_ c: Float) -> Float {
            c <= 0.04045 ? (c / 12.92) : powf((c + 0.055) / 1.055, 2.4)
        }
        @inline(__always) func linToSrgb(_ c: Float) -> UInt8 {
            let clamped = min(max(c, 0.0), 1.0)
            let s = clamped <= 0.0031308 ? (clamped * 12.92) : (1.055 * powf(clamped, 1.0 / 2.4) - 0.055)
            return UInt8(min(max((s * 255.0).rounded(), 0.0), 255.0))
        }

        for i in 0..<pixelCount {
            let off = i * 4
            let r = srgbToLin(Float(rgba[off]) / 255.0)
            let g = srgbToLin(Float(rgba[off + 1]) / 255.0)
            let b = srgbToLin(Float(rgba[off + 2]) / 255.0)

            let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
            let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
            let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b

            let l_ = cbrtf(max(l, 0.0))
            let m_ = cbrtf(max(m, 0.0))
            let s_ = cbrtf(max(s, 0.0))

            let labL = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_
            let labA = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_
            let labB = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_

            let t = min(max(labL, 0.0), 1.0)
            let newL = 0.885 * (1.0 - t) + 0.215 * t
            let chroma = hypotf(labA, labB)
            let boost: Float = chroma > 0.02 ? 1.08 : 1.0
            let na = labA * boost
            let nb = labB * boost

            let ol_ = newL + 0.3963377774 * na + 0.2158037573 * nb
            let om_ = newL - 0.1055613458 * na - 0.0638541728 * nb
            let os_ = newL - 0.0894841775 * na - 1.2914855480 * nb

            let ol = ol_ * ol_ * ol_
            let om = om_ * om_ * om_
            let os = os_ * os_ * os_

            let nr = +4.0767416621 * ol - 3.3077115913 * om + 0.2309699292 * os
            let ng = -1.2684380046 * ol + 2.6097574011 * om - 0.3413193965 * os
            let nbOut = -0.0041960863 * ol - 0.7034186147 * om + 1.7076147010 * os

            rgba[off] = linToSrgb(nr)
            rgba[off + 1] = linToSrgb(ng)
            rgba[off + 2] = linToSrgb(nbOut)
        }
    }

    private static func downscaleIfNeeded(_ image: NSImage, maxPixelDim: CGFloat) -> NSImage? {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
        let w = CGFloat(cg.width)
        let h = CGFloat(cg.height)
        guard max(w, h) > maxPixelDim else {
            return NSImage(cgImage: cg, size: NSSize(width: w * 0.5, height: h * 0.5))
        }
        let scale = maxPixelDim / max(w, h)
        let dstW = max(24, Int((w * scale).rounded()))
        let dstH = max(24, Int((h * scale).rounded()))
        guard let cs = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(
                data: nil,
                width: dstW,
                height: dstH,
                bitsPerComponent: 8,
                bytesPerRow: dstW * 4,
                space: cs,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
              ) else {
            return nil
        }
        ctx.interpolationQuality = .high
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: dstW, height: dstH))
        guard let scaled = ctx.makeImage() else { return nil }
        return NSImage(cgImage: scaled, size: NSSize(width: Double(dstW) * 0.5, height: Double(dstH) * 0.5))
    }

    private static func encodePNG(_ image: NSImage) -> Data? {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
        let rep = NSBitmapImageRep(cgImage: cg)
        return rep.representation(using: .png, properties: [:])
    }
}
