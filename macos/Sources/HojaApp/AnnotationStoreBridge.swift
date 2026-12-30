import CryptoKit
import Darwin
import Foundation
import SwiftUI
import simd

// ---------------------------------------------------------------------------
// Bidirectional Hoja Annotations v2 Bridge (100% compatible with `hoja annot`)
//
// Security & Concurrency Hardening:
//   - Verified non-symlink annotations directory (`lstat` before `chmod 0700`)
//   - Descriptor-based `O_NOFOLLOW | O_NONBLOCK` + `fstat` (`S_IFREG`) + 8 MiB bound
//   - Bounded `flock(LOCK_EX | LOCK_NB)` retry deadline (never wedges the UI)
//   - Off-main serial I/O queue for all file mutations + single committed snapshot
//   - Strict schema/version validation (rejects future v3+, invalid page/color, ID overflow)
//   - Safe two-lock promotion (human lock -> agent lock, matching Rust `apply`)
// ---------------------------------------------------------------------------

enum AnnotationStyle: String, Codable, CaseIterable, Equatable {
    case highlight
    case underline
}

enum AnnotationColor: String, Codable, CaseIterable, Identifiable, Equatable {
    case amber
    case mint
    case sky
    case rose

    var id: String { rawValue }

    var label: String {
        switch self {
        case .amber: return "Amber"
        case .mint: return "Mint"
        case .sky: return "Sky"
        case .rose: return "Rose"
        }
    }

    var swiftUIColor: Color {
        switch self {
        case .amber: return Color(red: 0.96, green: 0.72, blue: 0.16)
        case .mint: return Color(red: 0.27, green: 0.78, blue: 0.54)
        case .sky: return Color(red: 0.30, green: 0.65, blue: 0.96)
        case .rose: return Color(red: 0.92, green: 0.38, blue: 0.52)
        }
    }

    func gpuRGB(dark: Bool) -> SIMD3<Float> {
        if dark {
            switch self {
            case .amber: return SIMD3<Float>(0.96, 0.74, 0.22)
            case .mint:  return SIMD3<Float>(0.34, 0.84, 0.59)
            case .sky:   return SIMD3<Float>(0.38, 0.72, 0.98)
            case .rose:  return SIMD3<Float>(0.95, 0.44, 0.58)
            }
        } else {
            switch self {
            case .amber: return SIMD3<Float>(0.98, 0.78, 0.18)
            case .mint:  return SIMD3<Float>(0.32, 0.82, 0.56)
            case .sky:   return SIMD3<Float>(0.30, 0.68, 0.97)
            case .rose:  return SIMD3<Float>(0.94, 0.44, 0.56)
            }
        }
    }
}

struct AnnotationRecord: Codable, Identifiable, Equatable {
    var id: UInt64
    var page: Int
    var kind: String
    var style: String
    var author: String
    var color: String
    var rect: [Float]
    var rects: [[Float]]
    var quote: String
    var note: String
    var createdMs: UInt64
    var updatedMs: UInt64

    enum CodingKeys: String, CodingKey {
        case id, page, kind, style, author, color, rect, rects, quote, note
        case createdMs = "created_ms"
        case updatedMs = "updated_ms"
    }

    var parsedColor: AnnotationColor { AnnotationColor(rawValue: color.lowercased()) ?? .amber }
    var parsedStyle: AnnotationStyle { AnnotationStyle(rawValue: style.lowercased()) ?? .highlight }
    var isAgent: Bool { !author.isEmpty && author != "human" }
    var compositeID: String { "\(author.isEmpty ? "human" : author):\(id)" }

    var effectiveRects: [[Float]] {
        let valid = rects.filter { $0.count == 4 && $0[2] > $0[0] && $0[3] > $0[1] }
        if !valid.isEmpty { return valid }
        if rect.count == 4 && rect[2] > rect[0] && rect[3] > rect[1] { return [rect] }
        return []
    }

    init(
        id: UInt64,
        page: Int,
        kind: String = "highlight",
        style: String = "highlight",
        author: String = "human",
        color: String = "amber",
        rect: [Float],
        rects: [[Float]] = [],
        quote: String,
        note: String,
        createdMs: UInt64,
        updatedMs: UInt64
    ) {
        self.id = id
        self.page = page
        self.kind = kind
        self.style = style
        self.author = author
        self.color = color
        self.rect = rect
        self.rects = rects
        self.quote = quote
        self.note = note
        self.createdMs = createdMs
        self.updatedMs = updatedMs
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(UInt64.self, forKey: .id)
        let rawPage = try c.decode(Int.self, forKey: .page)
        guard rawPage >= 0 && rawPage < Int(Int32.max) else {
            throw DecodingError.dataCorruptedError(forKey: .page, in: c, debugDescription: "page out of range")
        }
        page = rawPage
        let rawKind = try c.decode(String.self, forKey: .kind)
        guard rawKind == "highlight" || rawKind == "note" else {
            throw DecodingError.dataCorruptedError(forKey: .kind, in: c, debugDescription: "unsupported kind")
        }
        kind = rawKind
        let rawStyle = try c.decodeIfPresent(String.self, forKey: .style) ?? "highlight"
        guard AnnotationStyle(rawValue: rawStyle.lowercased()) != nil else {
            throw DecodingError.dataCorruptedError(forKey: .style, in: c, debugDescription: "unsupported style")
        }
        style = rawStyle.lowercased()
        author = try c.decodeIfPresent(String.self, forKey: .author) ?? "human"
        let rawColor = try c.decode(String.self, forKey: .color)
        guard AnnotationColor(rawValue: rawColor.lowercased()) != nil else {
            throw DecodingError.dataCorruptedError(forKey: .color, in: c, debugDescription: "unsupported color")
        }
        color = rawColor.lowercased()
        let rawRect = try c.decode([Float].self, forKey: .rect)
        guard rawRect.count == 4 && rawRect.allSatisfy({ $0.isFinite }) else {
            throw DecodingError.dataCorruptedError(forKey: .rect, in: c, debugDescription: "invalid rect")
        }
        rect = rawRect
        let rawRects = try c.decodeIfPresent([[Float]].self, forKey: .rects) ?? []
        guard rawRects.allSatisfy({ $0.count == 4 && $0.allSatisfy({ f in f.isFinite }) }) else {
            throw DecodingError.dataCorruptedError(forKey: .rects, in: c, debugDescription: "invalid rects")
        }
        rects = rawRects
        quote = try c.decodeIfPresent(String.self, forKey: .quote) ?? ""
        note = try c.decodeIfPresent(String.self, forKey: .note) ?? ""
        createdMs = try c.decodeIfPresent(UInt64.self, forKey: .createdMs) ?? 0
        updatedMs = try c.decodeIfPresent(UInt64.self, forKey: .updatedMs) ?? createdMs
    }
}

struct AnnotationStoreFile: Codable {
    var version: UInt32
    var title: String
    var pageCount: Int
    var nextId: UInt64
    var items: [AnnotationRecord]

    enum CodingKeys: String, CodingKey {
        case version, title
        case pageCount = "page_count"
        case nextId = "next_id"
        case items
    }

    init(version: UInt32 = 2, title: String, pageCount: Int, nextId: UInt64 = 1, items: [AnnotationRecord] = []) {
        self.version = version
        self.title = title
        self.pageCount = pageCount
        self.nextId = nextId
        self.items = items
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        version = try c.decode(UInt32.self, forKey: .version)
        guard version == 2 else {
            throw DecodingError.dataCorruptedError(forKey: .version, in: c, debugDescription: "unsupported annotation store version \(version)")
        }
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        pageCount = try c.decodeIfPresent(Int.self, forKey: .pageCount) ?? 0
        items = try c.decodeIfPresent([AnnotationRecord].self, forKey: .items) ?? []
        if let explicitNext = try c.decodeIfPresent(UInt64.self, forKey: .nextId) {
            nextId = explicitNext
        } else {
            let maxExisting = items.map(\.id).max() ?? 0
            nextId = maxExisting == UInt64.max ? UInt64.max : (maxExisting + 1)
        }
    }
}

/// Single immutable snapshot published AFTER state commits so observers (Metal Pass 4 + ticks) never see stale data.
struct AnnotationSnapshot: Equatable {
    let humanItems: [AnnotationRecord]
    let agentItems: [AnnotationRecord]
    let showAgentLayers: Bool

    var allVisibleItems: [AnnotationRecord] {
        let combined = showAgentLayers ? (humanItems + agentItems) : humanItems
        return combined.sorted { a, b in
            if a.page != b.page { return a.page < b.page }
            let ay = a.rect.count >= 2 ? a.rect[1] : 0
            let by = b.rect.count >= 2 ? b.rect[1] : 0
            if abs(ay - by) > 0.005 { return ay < by }
            return a.id < b.id
        }
    }

    var annotatedPages: Set<Int> {
        Set(allVisibleItems.map(\.page))
    }
}

struct ActiveTextSelection: Equatable {
    let pageIndex: Int
    let startChar: Int
    let endChar: Int
    let quote: String
    let rects: [[Float]]
    let unionRect: [Float]
}

@_silgen_name("flock")
private func posixFlock(_ fd: Int32, _ operation: Int32) -> Int32

private enum AnnotationIOError: LocalizedError {
    case invalidDirectory(String)
    case nonRegularFile(String)
    case fileTooLarge(String)
    case unsupportedVersion(UInt32)
    case idExhausted
    case lockTimeout(String)
    case notFound
    case conflict

    var errorDescription: String? {
        switch self {
        case .invalidDirectory(let p): return "Invalid annotations directory: \(p)"
        case .nonRegularFile(let p): return "Refusing to access non-regular file or symlink: \(p)"
        case .fileTooLarge(let p): return "Annotation file exceeds 8 MiB limit: \(p)"
        case .unsupportedVersion(let v): return "Annotation file uses newer schema v\(v); refusing to overwrite."
        case .idExhausted: return "Annotation ID counter exhausted."
        case .lockTimeout: return "Another process is editing annotations; try again."
        case .notFound: return "Annotation no longer exists on disk."
        case .conflict: return "Annotation changed externally; reloaded latest state."
        }
    }
}

final class DocumentAnnotationStore: ObservableObject {
    @Published private(set) var humanItems: [AnnotationRecord] = []
    @Published private(set) var agentItems: [AnnotationRecord] = []
    @Published var showAgentLayers: Bool = true {
        didSet { publishSnapshot() }
    }
    @Published var activeColor: AnnotationColor = .amber
    @Published private(set) var snapshot = AnnotationSnapshot(humanItems: [], agentItems: [], showAgentLayers: true)
    @Published var lastErrorMessage: String? = nil

    private(set) var docHash: String? = nil
    private(set) var docTitle: String = ""
    private(set) var docPageCount: Int = 0
    private(set) var canonicalPdfPath: String? = nil

    private let ioQueue = DispatchQueue(label: "run.crafter.hoja.annotationsIO", qos: .userInitiated)
    private var watchTimer: Timer?
    private var lastDirFingerprint: String = ""
    private var bindGeneration: UInt64 = 0
    private static let maxStoreBytes: Int = 8 * 1024 * 1024
    private static let lockTimeoutSec: Double = 0.45

    var allVisibleItems: [AnnotationRecord] { snapshot.allVisibleItems }
    var annotatedPages: Set<Int> { snapshot.annotatedPages }

    deinit {
        stopWatching()
    }

    private func publishSnapshot() {
        snapshot = AnnotationSnapshot(
            humanItems: humanItems,
            agentItems: agentItems,
            showAgentLayers: showAgentLayers
        )
    }

    static func annotationsDirectory() -> URL {
        if let override = ProcessInfo.processInfo.environment["HOJA_DATA_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true).appendingPathComponent("annotations", isDirectory: true)
        }
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support", isDirectory: true)
        let lower = appSupport.appendingPathComponent("hoja", isDirectory: true).appendingPathComponent("annotations", isDirectory: true)
        if FileManager.default.fileExists(atPath: lower.path) {
            return lower
        }
        return appSupport.appendingPathComponent("Hoja", isDirectory: true).appendingPathComponent("annotations", isDirectory: true)
    }

    static func canonicalPath(for url: URL) -> String {
        var buf = [CChar](repeating: 0, count: Int(PATH_MAX))
        if realpath(url.path, &buf) != nil {
            return String(cString: buf)
        }
        return url.standardizedFileURL.path
    }

    static func docHashHex(forCanonicalPath path: String) -> String {
        let digest = SHA256.hash(data: Data(path.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    static func isValidAgentLayerName(_ name: String) -> Bool {
        guard !name.isEmpty, name.count <= 32, name != "human", name != "agent" else { return false }
        let bytes = Array(name.utf8)
        guard let first = bytes.first,
              (first >= 97 && first <= 122) || (first >= 48 && first <= 57) else { return false }
        for b in bytes {
            let ok = (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b == 45 || b == 95
            if !ok { return false }
        }
        return true
    }

    func bind(pdfURL: URL?, title: String, pageCount: Int) {
        stopWatching()
        bindGeneration &+= 1
        lastErrorMessage = nil
        docTitle = title
        docPageCount = pageCount

        guard let pdfURL = pdfURL else {
            canonicalPdfPath = nil
            docHash = nil
            humanItems = []
            agentItems = []
            lastDirFingerprint = ""
            publishSnapshot()
            return
        }

        let canon = Self.canonicalPath(for: pdfURL)
        canonicalPdfPath = canon
        docHash = Self.docHashHex(forCanonicalPath: canon)
        lastDirFingerprint = ""
        reloadFromDiskAsync()
        startWatching()
    }

    func stopWatching() {
        watchTimer?.invalidate()
        watchTimer = nil
    }

    private func startWatching() {
        watchTimer = Timer.scheduledTimer(withTimeInterval: 1.25, repeats: true) { [weak self] _ in
            self?.pollForExternalChanges()
        }
    }

    private func pollForExternalChanges() {
        guard let hash = docHash else { return }
        let gen = bindGeneration
        ioQueue.async { [weak self] in
            guard let self = self else { return }
            let fp = Self.computeFingerprint(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                if fp != self.lastDirFingerprint {
                    self.lastDirFingerprint = fp
                    self.reloadFromDiskAsync()
                }
            }
        }
    }

    private static func verifyDirectoryIsReal(_ dir: URL, createIfMissing: Bool) throws {
        var st = stat()
        if lstat(dir.path, &st) == 0 {
            if (st.st_mode & S_IFMT) != S_IFDIR {
                throw AnnotationIOError.invalidDirectory(dir.path)
            }
        } else if createIfMissing {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            guard lstat(dir.path, &st) == 0, (st.st_mode & S_IFMT) == S_IFDIR else {
                throw AnnotationIOError.invalidDirectory(dir.path)
            }
        } else {
            return
        }
        _ = Darwin.chmod(dir.path, 0o700)
    }

    /// Descriptor-based no-follow bounded read: rejects symlinks, FIFOs, devices, and files > 8 MiB.
    private static func readRegularFileBounded(at url: URL) throws -> Data? {
        let fd = Darwin.open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0 {
            if errno == ENOENT { return nil }
            if errno == ELOOP { throw AnnotationIOError.nonRegularFile(url.path) }
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Failed to open \(url.lastPathComponent)"])
        }
        defer { _ = Darwin.close(fd) }

        var st = stat()
        guard fstat(fd, &st) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "fstat failed"])
        }
        guard (st.st_mode & S_IFMT) == S_IFREG else {
            throw AnnotationIOError.nonRegularFile(url.path)
        }
        if st.st_size > Int64(maxStoreBytes) {
            throw AnnotationIOError.fileTooLarge(url.path)
        }

        var data = Data()
        data.reserveCapacity(min(Int(st.st_size), 64 * 1024))
        var buf = [UInt8](repeating: 0, count: 16384)
        while true {
            let n = Darwin.read(fd, &buf, buf.count)
            if n > 0 {
                if data.count + n > maxStoreBytes {
                    throw AnnotationIOError.fileTooLarge(url.path)
                }
                data.append(buf, count: n)
            } else if n == 0 {
                break
            } else if errno == EINTR {
                continue
            } else {
                throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "read failed"])
            }
        }
        return data
    }

    private static func computeFingerprint(hash: String) -> String {
        let dir = annotationsDirectory()
        var st = stat()
        guard lstat(dir.path, &st) == 0, (st.st_mode & S_IFMT) == S_IFDIR else { return "" }
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: dir.path) else { return "" }
        let prefix = hash
        var parts: [String] = []
        for name in names.sorted() where name.hasPrefix(prefix) && name.hasSuffix(".json") {
            let path = dir.appendingPathComponent(name).path
            var fst = stat()
            if lstat(path, &fst) == 0 && (fst.st_mode & S_IFMT) == S_IFREG {
                parts.append("\(name):\(fst.st_mtimespec.tv_sec).\(fst.st_mtimespec.tv_nsec):\(fst.st_size)")
            }
        }
        return parts.joined(separator: "|")
    }

    func reloadFromDiskAsync() {
        guard let hash = docHash else { return }
        let gen = bindGeneration
        ioQueue.async { [weak self] in
            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                self.publishSnapshot()
            }
        }
    }

    private static func loadAllLayers(hash: String) -> ([AnnotationRecord], [AnnotationRecord], String) {
        let dir = annotationsDirectory()
        var st = stat()
        guard lstat(dir.path, &st) == 0, (st.st_mode & S_IFMT) == S_IFDIR else {
            return ([], [], "")
        }
        let fp = computeFingerprint(hash: hash)

        var loadedHuman: [AnnotationRecord] = []
        let humanURL = dir.appendingPathComponent("\(hash).json")
        if let store = try? decodeStoreIfPresent(at: humanURL) {
            loadedHuman = store.items.map { item in
                var copy = item
                copy.author = "human"
                return copy
            }
        }

        var loadedAgents: [AnnotationRecord] = []
        if let names = try? FileManager.default.contentsOfDirectory(atPath: dir.path) {
            for name in names.sorted() {
                guard name.hasPrefix("\(hash)."), name.hasSuffix(".json") else { continue }
                let stem = String(name.dropLast(5))
                if stem.contains(".corrupt-") { continue }
                let layer = String(stem.dropFirst(hash.count + 1))
                guard isValidAgentLayerName(layer) else { continue }
                let url = dir.appendingPathComponent(name)
                if let store = try? decodeStoreIfPresent(at: url) {
                    for var item in store.items {
                        item.author = layer
                        loadedAgents.append(item)
                    }
                }
            }
        }
        return (loadedHuman, loadedAgents, fp)
    }

    private static func decodeStoreIfPresent(at url: URL) throws -> AnnotationStoreFile? {
        guard let data = try readRegularFileBounded(at: url) else { return nil }
        return try JSONDecoder().decode(AnnotationStoreFile.self, from: data)
    }

    // MARK: - Bounded Lock Acquisition + Atomic 0600 Write

    private static func withBoundedExclusiveLock<T>(lockURL: URL, body: () throws -> T) throws -> T {
        let fd = Darwin.open(lockURL.path, O_CREAT | O_RDWR | O_NOFOLLOW, 0o600)
        guard fd >= 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Failed to open lock \(lockURL.lastPathComponent)"])
        }
        _ = Darwin.fchmod(fd, 0o600)
        defer {
            _ = posixFlock(fd, LOCK_UN)
            _ = Darwin.close(fd)
        }
        let deadline = CFAbsoluteTimeGetCurrent() + lockTimeoutSec
        while posixFlock(fd, LOCK_EX | LOCK_NB) != 0 {
            if errno == EINTR { continue }
            if errno == EWOULDBLOCK || errno == EAGAIN {
                if CFAbsoluteTimeGetCurrent() >= deadline {
                    throw AnnotationIOError.lockTimeout(lockURL.lastPathComponent)
                }
                usleep(12_000)
                continue
            }
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "flock failed"])
        }
        return try body()
    }

    private static func atomicWriteStore(_ store: AnnotationStoreFile, to targetURL: URL, in dir: URL) throws {
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        let encoded = try enc.encode(store)

        let tmpName = ".\(targetURL.lastPathComponent).tmp.\(getpid()).\(UInt32.random(in: 0...UInt32.max))"
        let tmpURL = dir.appendingPathComponent(tmpName)
        let tmpFD = Darwin.open(tmpURL.path, O_CREAT | O_EXCL | O_WRONLY | O_NOFOLLOW, 0o600)
        guard tmpFD >= 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Failed to create temp file"])
        }
        _ = Darwin.fchmod(tmpFD, 0o600)

        var writeOK = false
        defer {
            _ = Darwin.close(tmpFD)
            if !writeOK { _ = Darwin.unlink(tmpURL.path) }
        }
        try encoded.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var off = 0
            while off < encoded.count {
                let n = Darwin.write(tmpFD, base.advanced(by: off), encoded.count - off)
                if n < 0 {
                    if errno == EINTR { continue }
                    throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Write failed"])
                }
                off += n
            }
        }
        _ = Darwin.fsync(tmpFD)
        guard Darwin.rename(tmpURL.path, targetURL.path) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Atomic rename failed"])
        }
        writeOK = true
    }

    private static func allocateNextID(in store: inout AnnotationStoreFile) throws -> UInt64 {
        let maxExisting = store.items.map(\.id).max() ?? 0
        if maxExisting == UInt64.max {
            throw AnnotationIOError.idExhausted
        }
        let assigned = max(store.nextId, maxExisting + 1)
        if assigned == UInt64.max {
            throw AnnotationIOError.idExhausted
        }
        store.nextId = assigned + 1
        return assigned
    }

    private static func transactLayerSync<T>(
        hash: String,
        layer: String,
        title: String,
        pageCount: Int,
        mutate: (inout AnnotationStoreFile) throws -> T
    ) throws -> T {
        let dir = annotationsDirectory()
        try verifyDirectoryIsReal(dir, createIfMissing: true)
        let isHuman = (layer == "human")
        let targetURL = isHuman
            ? dir.appendingPathComponent("\(hash).json")
            : dir.appendingPathComponent("\(hash).\(layer).json")
        let lockURL = isHuman
            ? dir.appendingPathComponent("\(hash).lock")
            : dir.appendingPathComponent("\(hash).\(layer).lock")

        return try withBoundedExclusiveLock(lockURL: lockURL) {
            var store: AnnotationStoreFile
            if let existing = try decodeStoreIfPresent(at: targetURL) {
                store = existing
            } else {
                store = AnnotationStoreFile(version: 2, title: title, pageCount: pageCount)
            }
            if store.title.isEmpty && !title.isEmpty { store.title = title }
            if store.pageCount == 0 && pageCount > 0 { store.pageCount = pageCount }

            let result = try mutate(&store)
            try atomicWriteStore(store, to: targetURL, in: dir)
            return result
        }
    }

    // MARK: - Public Async-Safe Mutations (Off-Main I/O, Published on Main)

    func addMark(
        page: Int,
        style: AnnotationStyle,
        color: AnnotationColor,
        rects: [[Float]],
        unionRect: [Float],
        quote: String,
        note: String = "",
        completion: ((Result<AnnotationRecord, Error>) -> Void)? = nil
    ) {
        guard let hash = docHash, page >= 0, page < Int(Int32.max) else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let gen = bindGeneration
        let title = docTitle
        let pageCount = docPageCount
        let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)

        ioQueue.async { [weak self] in
            let outcome: Result<AnnotationRecord, Error>
            do {
                let created = try Self.transactLayerSync(hash: hash, layer: "human", title: title, pageCount: pageCount) { store in
                    let assigned = try Self.allocateNextID(in: &store)
                    let rec = AnnotationRecord(
                        id: assigned,
                        page: page,
                        kind: "highlight",
                        style: style.rawValue,
                        author: "human",
                        color: color.rawValue,
                        rect: unionRect,
                        rects: rects,
                        quote: quote,
                        note: note,
                        createdMs: nowMs,
                        updatedMs: nowMs
                    )
                    store.items.append(rec)
                    return rec
                }
                outcome = .success(created)
            } catch {
                outcome = .failure(error)
            }

            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                switch outcome {
                case .success:
                    self.lastErrorMessage = nil
                case .failure(let err):
                    self.lastErrorMessage = err.localizedDescription
                }
                self.publishSnapshot()
                completion?(outcome)
            }
        }
    }

    func updateMark(
        id: UInt64,
        color: AnnotationColor? = nil,
        style: AnnotationStyle? = nil,
        note: String? = nil,
        completion: ((Result<AnnotationRecord, Error>) -> Void)? = nil
    ) {
        guard let hash = docHash else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let gen = bindGeneration
        let title = docTitle
        let pageCount = docPageCount
        let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)

        ioQueue.async { [weak self] in
            let outcome: Result<AnnotationRecord, Error>
            do {
                let updated = try Self.transactLayerSync(hash: hash, layer: "human", title: title, pageCount: pageCount) { store -> AnnotationRecord in
                    guard let idx = store.items.firstIndex(where: { $0.id == id }) else {
                        throw AnnotationIOError.notFound
                    }
                    if let c = color { store.items[idx].color = c.rawValue }
                    if let s = style { store.items[idx].style = s.rawValue }
                    if let n = note { store.items[idx].note = n }
                    store.items[idx].updatedMs = nowMs
                    var res = store.items[idx]
                    res.author = "human"
                    return res
                }
                outcome = .success(updated)
            } catch {
                outcome = .failure(error)
            }

            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                switch outcome {
                case .success:
                    self.lastErrorMessage = nil
                case .failure(let err):
                    self.lastErrorMessage = err.localizedDescription
                }
                self.publishSnapshot()
                completion?(outcome)
            }
        }
    }

    /// Non-destructively appends a dictionary definition to an existing human mark inside the locked transaction.
    /// Preserves any existing on-disk note (and optional unsaved inspector draft if on-disk note hasn't diverged).
    func appendDefinitionToMark(
        id: UInt64,
        definition: String,
        unsavedDraft: String? = nil,
        expectedBaselineNote: String? = nil,
        completion: ((Result<AnnotationRecord, Error>) -> Void)? = nil
    ) {
        guard let hash = docHash else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let cleanDef = definition.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanDef.isEmpty else {
            completion?(.failure(NSError(domain: "HojaApp", code: 201, userInfo: [NSLocalizedDescriptionKey: "Empty definition"])))
            return
        }
        let gen = bindGeneration
        let title = docTitle
        let pageCount = docPageCount
        let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)

        ioQueue.async { [weak self] in
            let outcome: Result<AnnotationRecord, Error>
            do {
                let updated = try Self.transactLayerSync(hash: hash, layer: "human", title: title, pageCount: pageCount) { store -> AnnotationRecord in
                    guard let idx = store.items.firstIndex(where: { $0.id == id }) else {
                        throw AnnotationIOError.notFound
                    }
                    let onDisk = store.items[idx].note.trimmingCharacters(in: .whitespacesAndNewlines)
                    let base: String
                    if let draft = unsavedDraft?.trimmingCharacters(in: .whitespacesAndNewlines),
                       !draft.isEmpty {
                        let baseline = expectedBaselineNote?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                        if onDisk != baseline && onDisk != draft {
                            throw NSError(
                                domain: "HojaApp",
                                code: 209,
                                userInfo: [NSLocalizedDescriptionKey: "Note changed on disk; draft preserved"]
                            )
                        }
                        base = draft
                    } else {
                        base = onDisk
                    }
                    if base.isEmpty {
                        store.items[idx].note = cleanDef
                    } else if base.localizedCaseInsensitiveContains(cleanDef) {
                        store.items[idx].note = base
                    } else {
                        store.items[idx].note = "\(base)\n\(cleanDef)"
                    }
                    store.items[idx].updatedMs = nowMs
                    var res = store.items[idx]
                    res.author = "human"
                    return res
                }
                outcome = .success(updated)
            } catch {
                outcome = .failure(error)
            }

            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                switch outcome {
                case .success:
                    self.lastErrorMessage = nil
                case .failure(let err):
                    self.lastErrorMessage = err.localizedDescription
                }
                self.publishSnapshot()
                completion?(outcome)
            }
        }
    }

    func deleteMark(
        record: AnnotationRecord,
        completion: ((Result<Void, Error>) -> Void)? = nil
    ) {
        guard let hash = docHash else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let layer = record.isAgent ? record.author : "human"
        guard layer == "human" || Self.isValidAgentLayerName(layer) else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let gen = bindGeneration
        let title = docTitle
        let pageCount = docPageCount

        ioQueue.async { [weak self] in
            let outcome: Result<Void, Error>
            do {
                try Self.transactLayerSync(hash: hash, layer: layer, title: title, pageCount: pageCount) { store in
                    let before = store.items.count
                    store.items.removeAll { $0.id == record.id }
                    if store.items.count == before {
                        throw AnnotationIOError.notFound
                    }
                }
                outcome = .success(())
            } catch {
                outcome = .failure(error)
            }

            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                switch outcome {
                case .success:
                    self.lastErrorMessage = nil
                case .failure(let err):
                    self.lastErrorMessage = err.localizedDescription
                }
                self.publishSnapshot()
                completion?(outcome)
            }
        }
    }

    /// Safe two-lock agent -> human promotion (human lock THEN agent lock, matching Rust `apply`),
    /// validating both stores (`version == 2`), checking source revision matches the inspected record,
    /// and preserving `kind`.
    func promoteAgentAnnotation(
        _ record: AnnotationRecord,
        completion: ((Result<AnnotationRecord, Error>) -> Void)? = nil
    ) {
        guard let hash = docHash, record.isAgent, Self.isValidAgentLayerName(record.author) else {
            completion?(.failure(AnnotationIOError.notFound))
            return
        }
        let agentLayer = record.author
        let gen = bindGeneration
        let title = docTitle
        let pageCount = docPageCount
        let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)

        ioQueue.async { [weak self] in
            let outcome: Result<AnnotationRecord, Error>
            do {
                let dir = Self.annotationsDirectory()
                try Self.verifyDirectoryIsReal(dir, createIfMissing: true)

                let humanURL = dir.appendingPathComponent("\(hash).json")
                let humanLock = dir.appendingPathComponent("\(hash).lock")
                let agentURL = dir.appendingPathComponent("\(hash).\(agentLayer).json")
                let agentLock = dir.appendingPathComponent("\(hash).\(agentLayer).lock")

                let promoted = try Self.withBoundedExclusiveLock(lockURL: humanLock) {
                    try Self.withBoundedExclusiveLock(lockURL: agentLock) { () -> AnnotationRecord in
                        guard var agentStore = try Self.decodeStoreIfPresent(at: agentURL),
                              let srcIdx = agentStore.items.firstIndex(where: { $0.id == record.id }) else {
                            throw AnnotationIOError.notFound
                        }
                        let src = agentStore.items[srcIdx]
                        // Verify the source record hasn't mutated out from under the user.
                        guard src.page == record.page,
                              src.quote == record.quote,
                              src.note == record.note,
                              src.color == record.color,
                              src.style == record.style else {
                            throw AnnotationIOError.conflict
                        }

                        var humanStore = try Self.decodeStoreIfPresent(at: humanURL)
                            ?? AnnotationStoreFile(version: 2, title: title, pageCount: pageCount)
                        if humanStore.title.isEmpty && !title.isEmpty { humanStore.title = title }
                        if humanStore.pageCount == 0 && pageCount > 0 { humanStore.pageCount = pageCount }

                        let assigned = try Self.allocateNextID(in: &humanStore)
                        let copied = AnnotationRecord(
                            id: assigned,
                            page: src.page,
                            kind: src.kind,
                            style: src.style,
                            author: "human",
                            color: src.color,
                            rect: src.rect,
                            rects: src.rects,
                            quote: src.quote,
                            note: src.note,
                            createdMs: src.createdMs == 0 ? nowMs : src.createdMs,
                            updatedMs: nowMs
                        )
                        humanStore.items.append(copied)
                        agentStore.items.remove(at: srcIdx)

                        // Write human first (never lose the mark), then update agent store.
                        try Self.atomicWriteStore(humanStore, to: humanURL, in: dir)
                        try Self.atomicWriteStore(agentStore, to: agentURL, in: dir)
                        return copied
                    }
                }
                outcome = .success(promoted)
            } catch {
                outcome = .failure(error)
            }

            let (human, agents, fp) = Self.loadAllLayers(hash: hash)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.bindGeneration == gen else { return }
                self.lastDirFingerprint = fp
                self.humanItems = human
                self.agentItems = agents
                switch outcome {
                case .success:
                    self.lastErrorMessage = nil
                case .failure(let err):
                    self.lastErrorMessage = err.localizedDescription
                }
                self.publishSnapshot()
                completion?(outcome)
            }
        }
    }

    func hitTestAnnotation(page: Int, normPoint pt: CGPoint) -> AnnotationRecord? {
        let px = Float(pt.x)
        let py = Float(pt.y)
        let pad: Float = 0.004
        for rec in allVisibleItems.reversed() where rec.page == page {
            for r in rec.effectiveRects {
                if px >= r[0] - pad && px <= r[2] + pad &&
                   py >= r[1] - pad && py <= r[3] + pad {
                    return rec
                }
            }
        }
        return nil
    }

    func exportMarkdown() -> String {
        let items = allVisibleItems
        var lines: [String] = []
        lines.append("# \(docTitle.isEmpty ? "Notes & Highlights" : docTitle)")
        lines.append("")
        if items.isEmpty {
            lines.append("_No highlights yet._")
            return lines.joined(separator: "\n")
        }
        for item in items {
            let tag = item.isAgent ? " · `\(item.author)`" : ""
            if !item.quote.isEmpty && !item.note.isEmpty {
                lines.append("- **\"\(item.quote)\"** (p. \(item.page + 1), \(item.color)\(tag)) - \(item.note)")
            } else if !item.quote.isEmpty {
                lines.append("- **\"\(item.quote)\"** (p. \(item.page + 1), \(item.color)\(tag))")
            } else if !item.note.isEmpty {
                lines.append("- \(item.note) (p. \(item.page + 1), \(item.color)\(tag))")
            }
        }
        return lines.joined(separator: "\n") + "\n"
    }
}
