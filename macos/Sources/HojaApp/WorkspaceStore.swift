import AppKit
import Darwin
import Foundation

// ---------------------------------------------------------------------------
// Persistent Workspace & Recent PDF Library Model (~/Library/Application Support/Hoja/workspaces.json)
// ---------------------------------------------------------------------------

struct DocumentReadingPose: Codable, Equatable {
    var camX: Double
    var camY: Double
    var zoom: Double
    var pageIndex: Int
    var viewLevelRaw: String
    var isSpreadMode: Bool
}

struct PersonalBookmark: Codable, Identifiable, Equatable {
    let id: String
    var title: String
    let pageIndex: Int
    let createdAt: Date
    var isCustomTitle: Bool? = nil
}

struct LibraryDocument: Codable, Identifiable, Equatable {
    let id: String
    var title: String
    var pdfPath: String?
    var boardPath: String?
    var sourcePath: String? = nil
    var sourceModTime: TimeInterval? = nil
    var sourceFileSize: UInt64? = nil
    var pdfModTime: TimeInterval?
    var pdfFileSize: UInt64?
    var pageCount: Int?
    var chapterCount: Int?
    var lastPage1: Int?
    var lastOpenedAt: Date
    var savedPose: DocumentReadingPose?
    var hiddenFromRecents: Bool? = nil
    var bookmarks: [PersonalBookmark]? = nil
    var tags: [String]? = nil

    var isHiddenFromRecents: Bool {
        hiddenFromRecents == true
    }

    var isEpubSource: Bool {
        sourcePath?.lowercased().hasSuffix(".epub") == true
    }

    var preferredURL: URL? {
        if let s = sourcePath, FileManager.default.fileExists(atPath: s) {
            return URL(fileURLWithPath: s)
        }
        if let p = pdfPath, FileManager.default.fileExists(atPath: p) {
            return URL(fileURLWithPath: p)
        }
        if let b = boardPath, FileManager.default.fileExists(atPath: b) {
            return URL(fileURLWithPath: b)
        }
        return nil
    }

    var isAvailable: Bool {
        preferredURL != nil
    }

    var progressFraction: Double? {
        guard let p = lastPage1, let total = pageCount, total > 1 else { return nil }
        return min(1.0, max(0.0, Double(p) / Double(total)))
    }

    var progressPercentText: String? {
        guard let frac = progressFraction else { return nil }
        let pct = Int((frac * 100.0).rounded())
        return "\(pct)%"
    }

    var subtitleText: String {
        subtitleText(isAvailable: isAvailable)
    }

    func subtitleText(isAvailable available: Bool) -> String {
        if !available {
            return "Missing file"
        }
        if let p = lastPage1, let total = pageCount, total > 0 {
            return "p. \(p) / \(total)"
        }
        if let total = pageCount, total > 0 {
            if let caps = chapterCount, caps > 0 {
                return "\(total) pp · \(caps) caps"
            }
            return "\(total) pp"
        }
        return isEpubSource ? "EPUB" : "PDF"
    }

    /// Returns true when the cached `.hoja-board` matches the current on-disk PDF or EPUB revision.
    func isCachedBoardFresh() -> Bool {
        guard let bPath = boardPath, FileManager.default.fileExists(atPath: bPath) else {
            return false
        }
        if let sPath = sourcePath, FileManager.default.fileExists(atPath: sPath) {
            guard let pPath = pdfPath, FileManager.default.fileExists(atPath: pPath),
                  let recordedMtime = sourceModTime, let recordedSize = sourceFileSize,
                  let meta = WorkspaceStore.fileRevision(atPath: sPath) else {
                return false
            }
            return abs(meta.mtime - recordedMtime) < 0.001 && meta.size == recordedSize
        }
        guard let pPath = pdfPath, FileManager.default.fileExists(atPath: pPath) else {
            // No source file on disk: allow fallback to cached board.
            return true
        }
        guard let recordedMtime = pdfModTime, let recordedSize = pdfFileSize else {
            return false
        }
        guard let meta = WorkspaceStore.fileRevision(atPath: pPath) else {
            return false
        }
        return abs(meta.mtime - recordedMtime) < 0.001 && meta.size == recordedSize
    }
}

struct WorkspaceGroup: Codable, Identifiable, Equatable {
    let id: String
    var name: String
    var icon: String
    var documentIDs: [String]
    var isCollapsed: Bool
}

enum LibraryViewMode: String, Codable, Equatable {
    case grid
    case list
}

enum LibrarySortField: String, Codable, Equatable, CaseIterable {
    case lastOpened
    case title
    case pages
    case progress

    var label: String {
        switch self {
        case .lastOpened: return "Recent"
        case .title: return "Title"
        case .pages: return "Pages"
        case .progress: return "Progress"
        }
    }
}

enum TagSortMode: String, Codable, Equatable {
    case count
    case alpha
}

struct LibraryPrefs: Codable, Equatable {
    var viewMode: LibraryViewMode = .grid
    var sortField: LibrarySortField = .lastOpened
    var sortAscending: Bool = false
    var tagSortMode: TagSortMode = .count
    var lastScopeRaw: String? = nil

    enum CodingKeys: String, CodingKey {
        case viewMode, sortField, sortAscending, tagSortMode, lastScopeRaw
    }

    init(
        viewMode: LibraryViewMode = .grid,
        sortField: LibrarySortField = .lastOpened,
        sortAscending: Bool = false,
        tagSortMode: TagSortMode = .count,
        lastScopeRaw: String? = nil
    ) {
        self.viewMode = viewMode
        self.sortField = sortField
        self.sortAscending = sortAscending
        self.tagSortMode = tagSortMode
        self.lastScopeRaw = lastScopeRaw
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let rawView = try c.decodeIfPresent(String.self, forKey: .viewMode)
        self.viewMode = rawView.flatMap(LibraryViewMode.init(rawValue:)) ?? .grid

        let rawSort = try c.decodeIfPresent(String.self, forKey: .sortField)
        self.sortField = rawSort.flatMap(LibrarySortField.init(rawValue:)) ?? .lastOpened

        self.sortAscending = try c.decodeIfPresent(Bool.self, forKey: .sortAscending) ?? false

        let rawTagSort = try c.decodeIfPresent(String.self, forKey: .tagSortMode)
        self.tagSortMode = rawTagSort.flatMap(TagSortMode.init(rawValue:)) ?? .count

        self.lastScopeRaw = try c.decodeIfPresent(String.self, forKey: .lastScopeRaw)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(viewMode.rawValue, forKey: .viewMode)
        try c.encode(sortField.rawValue, forKey: .sortField)
        try c.encode(sortAscending, forKey: .sortAscending)
        try c.encode(tagSortMode.rawValue, forKey: .tagSortMode)
        try c.encodeIfPresent(lastScopeRaw, forKey: .lastScopeRaw)
    }
}

enum WorkspacePlacement: Equatable {
    case explicit(String)
    case activeOrFirst
    case keepExistingOrNone
}

struct WorkspaceSidebarPrefs: Codable, Equatable {
    var isSidebarCollapsed: Bool = false
    var sidebarWidth: Double = 244.0
    var isRecentsCollapsed: Bool = false
    var library: LibraryPrefs? = nil
}

private struct WorkspacesDiskSnapshot: Codable {
    var version: Int = 1
    var workspaces: [WorkspaceGroup]
    var documents: [String: LibraryDocument]
    var activeWorkspaceID: String?
    var activeDocumentID: String?
    var prefs: WorkspaceSidebarPrefs
    var dismissedBoardPaths: [String]? = nil
}

final class WorkspaceStore: ObservableObject {
    static let schemaVersion: Int = 1
    static let minSidebarWidth: Double = 204.0
    static let maxSidebarWidth: Double = 360.0
    static let defaultSidebarWidth: Double = 244.0

    static let workspaceIconChoices: [(symbol: String, label: String)] = [
        ("folder", "Folder"),
        ("books.vertical", "Books"),
        ("cpu", "Engineering"),
        ("sparkles", "AI / Research"),
        ("terminal", "Systems"),
        ("graduationcap", "Study"),
        ("doc.text", "Papers"),
        ("bookmark", "Reading List")
    ]

    @Published var workspaces: [WorkspaceGroup] = []
    @Published var documents: [String: LibraryDocument] = [:]
    @Published var activeWorkspaceID: String? = nil
    @Published var activeDocumentID: String? = nil
    @Published var prefs = WorkspaceSidebarPrefs()
    /// Effective session collapsed state (single source of truth, honors CLI overrides without clobbering prefs until toggled).
    @Published var isSidebarCollapsed: Bool = false
    @Published var filterQuery: String = ""
    @Published var isCreatingWorkspace: Bool = false
    @Published var focusFilterTrigger: Int = 0
    @Published var indexingDocumentIDs: Set<String> = []
    @Published var indexingStatusText: String? = nil
    /// Off-main cached file availability so SwiftUI sidebar rows never call `fileExists` during body evaluation.
    @Published private(set) var availableDocumentIDs: Set<String> = []

    var onSelectDocument: ((LibraryDocument, _ workspaceID: String?) -> Void)?
    var onRequestOpenPanel: ((_ targetWorkspaceID: String?) -> Void)?
    var onImportPDFURLs: ((_ urls: [URL], _ targetWorkspaceID: String?) -> Void)?
    var onSidebarCollapsedChanged: ((Bool, Bool) -> Void)?
    var onSidebarWidthChanged: ((Double) -> Void)?

    private let appSupportDir: URL
    private let boardsCacheDir: URL
    private let readOnlyPersistence: Bool
    /// Blocks disk writes if an existing workspaces.json was unreadable or had an unsupported schema version.
    private var persistenceBlocked: Bool = false
    private var dismissedBoardPaths: Set<String> = []
    private var saveWork: DispatchWorkItem?
    private let availabilityQueue = DispatchQueue(label: "run.crafter.hoja.availability", qos: .utility)

    private var storeURL: URL {
        appSupportDir.appendingPathComponent("workspaces.json")
    }

    init(
        readOnlyPersistence: Bool = false,
        initialSidebarCollapsedOverride: Bool? = nil,
        appSupportDir: URL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Hoja", isDirectory: true),
        boardsCacheDir: URL = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Caches/hoja/boards", isDirectory: true)
    ) {
        self.readOnlyPersistence = readOnlyPersistence
        self.appSupportDir = appSupportDir
        self.boardsCacheDir = boardsCacheDir
        loadFromDisk()
        discoverCachedBoardsIfNeeded()
        ensureDefaultWorkspace()
        self.availableDocumentIDs = Set(documents.keys)
        self.isSidebarCollapsed = initialSidebarCollapsedOverride ?? self.prefs.isSidebarCollapsed
        refreshAvailabilityAsync()
    }

    func isDocumentAvailable(_ doc: LibraryDocument) -> Bool {
        availableDocumentIDs.contains(doc.id)
    }

    func isDocumentInAnyWorkspace(_ docID: String) -> Bool {
        workspaces.contains { $0.documentIDs.contains(docID) }
    }

    func isBoardDismissed(_ boardPath: String) -> Bool {
        let std = URL(fileURLWithPath: boardPath).standardizedFileURL.path
        return dismissedBoardPaths.contains(std)
    }

    func refreshAvailabilityAsync() {
        let snapshot: [(id: String, sourcePath: String?, pdfPath: String?, boardPath: String?)] = documents.values.map {
            ($0.id, $0.sourcePath, $0.pdfPath, $0.boardPath)
        }
        availabilityQueue.async { [weak self] in
            var results: [String: (avail: Bool, sourcePath: String?, pdfPath: String?, boardPath: String?)] = [:]
            results.reserveCapacity(snapshot.count)
            let fm = FileManager.default
            for item in snapshot {
                let ok: Bool
                if let s = item.sourcePath, fm.fileExists(atPath: s) {
                    ok = true
                } else if let p = item.pdfPath, fm.fileExists(atPath: p) {
                    ok = true
                } else if let b = item.boardPath, fm.fileExists(atPath: b) {
                    ok = true
                } else {
                    ok = false
                }
                results[item.id] = (ok, item.sourcePath, item.pdfPath, item.boardPath)
            }
            DispatchQueue.main.async {
                guard let self = self else { return }
                var next = self.availableDocumentIDs.intersection(Set(self.documents.keys))
                for (id, res) in results {
                    guard let live = self.documents[id],
                          live.sourcePath == res.sourcePath,
                          live.pdfPath == res.pdfPath,
                          live.boardPath == res.boardPath else {
                        continue
                    }
                    if res.avail {
                        next.insert(id)
                    } else {
                        next.remove(id)
                    }
                }
                if self.availableDocumentIDs != next {
                    self.availableDocumentIDs = next
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // File Validation, Revisions, Titles & Canonical Document ID
    // -----------------------------------------------------------------------

    static func isReadableRegularFile(_ url: URL) -> Bool {
        guard url.isFileURL else { return false }
        let std = url.standardizedFileURL
        guard let vals = try? std.resourceValues(forKeys: [.isRegularFileKey, .isReadableKey]),
              vals.isRegularFile == true,
              vals.isReadable == true else {
            return false
        }
        return true
    }

    static func fileRevision(atPath path: String) -> (mtime: TimeInterval, size: UInt64)? {
        let url = URL(fileURLWithPath: path)
        guard let vals = try? url.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey]),
              let mod = vals.contentModificationDate,
              let size = vals.fileSize, size >= 0 else {
            return nil
        }
        return (mod.timeIntervalSince1970, UInt64(size))
    }

    static func cleanDisplayTitle(from url: URL) -> String {
        let raw = url.deletingPathExtension().lastPathComponent
        guard !raw.isEmpty else { return "Untitled PDF" }
        var base = raw
        if url.pathExtension.lowercased() == "hoja-board", base.count > 17 {
            let suffix = base.suffix(16)
            let dashIdx = base.index(base.endIndex, offsetBy: -17)
            if base[dashIdx] == "-", suffix.allSatisfy({ $0.isHexDigit }) {
                base = String(base[..<dashIdx])
            }
        }
        let cleaned = base
            .replacingOccurrences(of: "-", with: " ")
            .replacingOccurrences(of: "_", with: " ")
        let minorWords: Set<String> = ["of", "the", "and", "to", "in", "on", "for", "a", "an", "with", "de", "la", "el", "en", "y", "para"]
        let words = cleaned.split(separator: " ")
        guard !words.isEmpty else { return raw }
        return words.enumerated().map { idx, token in
            let w = String(token)
            if w.count <= 5 && w == w.uppercased() && w.contains(where: \.isLetter) {
                return w
            }
            let lower = w.lowercased()
            if idx > 0 && minorWords.contains(lower) {
                return lower
            }
            return w.prefix(1).uppercased() + w.dropFirst()
        }.joined(separator: " ")
    }

    static func canonicalID(epubURL: URL? = nil, pdfURL: URL?, boardURL: URL?) -> String {
        if let epub = epubURL {
            return "epub:\(epub.standardizedFileURL.path)"
        }
        if let pdf = pdfURL {
            return "pdf:\(pdf.standardizedFileURL.path)"
        }
        if let board = boardURL {
            return "board:\(board.standardizedFileURL.path)"
        }
        return "doc:\(UUID().uuidString)"
    }

    // -----------------------------------------------------------------------
    // Queries
    // -----------------------------------------------------------------------

    var recentDocuments: [LibraryDocument] {
        visibleRecentDocuments(matching: filterQuery).shown
    }

    /// Returns recent documents that are NOT already visible in any expanded workspace,
    /// while always keeping unfiled documents (not belonging to any workspace) reachable.
    func visibleRecentDocuments(matching query: String, limit: Int = 15) -> (shown: [LibraryDocument], totalCount: Int) {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let isFiltering = !q.isEmpty

        var inAnyWorkspace = Set<String>()
        var shownInExpandedWorkspace = Set<String>()
        for ws in workspaces {
            inAnyWorkspace.formUnion(ws.documentIDs)
            if isFiltering || !ws.isCollapsed {
                for doc in documents(in: ws, matching: q) {
                    shownInExpandedWorkspace.insert(doc.id)
                }
            }
        }

        let sorted = documents.values.sorted { $0.lastOpenedAt > $1.lastOpenedAt }
        let filtered = sorted.filter { doc in
            let belongsToWorkspace = inAnyWorkspace.contains(doc.id)
            if doc.isHiddenFromRecents && belongsToWorkspace {
                return false
            }
            if belongsToWorkspace && shownInExpandedWorkspace.contains(doc.id) {
                return false
            }
            if !q.isEmpty {
                let hit = doc.title.localizedCaseInsensitiveContains(q)
                    || (doc.pdfPath?.localizedCaseInsensitiveContains(q) ?? false)
                    || (doc.tags?.contains(where: { $0.localizedCaseInsensitiveContains(q) }) ?? false)
                if !hit { return false }
            }
            return true
        }
        let effectiveLimit = isFiltering ? filtered.count : max(limit, 0)
        return (Array(filtered.prefix(effectiveLimit)), filtered.count)
    }

    func documents(in workspace: WorkspaceGroup, matching query: String) -> [LibraryDocument] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let wsMatches = !q.isEmpty && workspace.name.localizedCaseInsensitiveContains(q)
        return workspace.documentIDs.compactMap { id -> LibraryDocument? in
            guard let doc = documents[id] else { return nil }
            if q.isEmpty || wsMatches { return doc }
            if doc.title.localizedCaseInsensitiveContains(q) { return doc }
            if let p = doc.pdfPath, p.localizedCaseInsensitiveContains(q) { return doc }
            if let tags = doc.tags, tags.contains(where: { $0.localizedCaseInsensitiveContains(q) }) { return doc }
            return nil
        }
    }

    func filteredWorkspaces(matching query: String? = nil) -> [WorkspaceGroup] {
        let q = (query ?? filterQuery).trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty { return workspaces }
        return workspaces.filter { ws in
            ws.name.localizedCaseInsensitiveContains(q) || !documents(in: ws, matching: q).isEmpty
        }
    }

    func document(forID id: String) -> LibraryDocument? {
        documents[id]
    }

    func findExistingDocument(epubURL: URL? = nil, pdfURL: URL?, boardURL: URL?) -> LibraryDocument? {
        let stdEpub = epubURL?.standardizedFileURL.path
        let stdPdf = pdfURL?.standardizedFileURL.path
        let stdBoard = boardURL?.standardizedFileURL.path
        if let e = stdEpub {
            if let direct = documents["epub:\(e)"] { return direct }
            if let match = documents.values.first(where: { $0.sourcePath == e }) { return match }
        }
        if let p = stdPdf {
            if let direct = documents["pdf:\(p)"] { return direct }
            if let match = documents.values.first(where: { $0.pdfPath == p }) { return match }
        }
        if let b = stdBoard {
            let hasExplicitSource = (stdEpub != nil || stdPdf != nil)
            if hasExplicitSource {
                // Only adopt an unbound board-only record; never steal a record bound to a different source PDF/EPUB.
                if let direct = documents["board:\(b)"], direct.pdfPath == nil, direct.sourcePath == nil {
                    return direct
                }
                if let match = documents.values.first(where: { $0.boardPath == b && $0.pdfPath == nil && $0.sourcePath == nil }) {
                    return match
                }
            } else {
                if let direct = documents["board:\(b)"] { return direct }
                if let match = documents.values.first(where: { $0.boardPath == b }) { return match }
            }
        }
        return nil
    }

    // -----------------------------------------------------------------------
    // Document Registration, Indexing Metadata & Pose Persistence
    // -----------------------------------------------------------------------

    @discardableResult
    func registerDocument(
        boardURL: URL?,
        pdfURL: URL?,
        epubURL: URL? = nil,
        epubRevision: (mtime: TimeInterval, size: UInt64)? = nil,
        customTitle: String? = nil,
        pageCount: Int? = nil,
        chapterCount: Int? = nil,
        targetWorkspaceID: String? = nil,
        placement: WorkspacePlacement? = nil,
        makeActive: Bool = true
    ) -> LibraryDocument {
        let stdEpub = epubURL?.standardizedFileURL
        let stdPdf = pdfURL?.standardizedFileURL
        let stdBoard = boardURL?.standardizedFileURL
        let now = Date()
        let pdfRev = stdPdf.flatMap { Self.fileRevision(atPath: $0.path) }
        let epubRev = epubRevision ?? stdEpub.flatMap { Self.fileRevision(atPath: $0.path) }

        let docID: String
        var doc: LibraryDocument
        if let existing = findExistingDocument(epubURL: stdEpub, pdfURL: stdPdf, boardURL: stdBoard) {
            docID = existing.id
            doc = existing
            if let e = stdEpub {
                let defaultEpubTitle = Self.cleanDisplayTitle(from: e)
                doc.sourcePath = e.path
                if let rev = epubRev, stdBoard != nil {
                    doc.sourceModTime = rev.mtime
                    doc.sourceFileSize = rev.size
                }
                if let ct = customTitle?.trimmingCharacters(in: .whitespacesAndNewlines),
                   !ct.isEmpty,
                   doc.title == defaultEpubTitle {
                    doc.title = ct
                }
            }
            if let p = stdPdf { doc.pdfPath = p.path }
            if let b = stdBoard {
                doc.boardPath = b.path
                dismissedBoardPaths.remove(b.path)
                if let rev = pdfRev {
                    doc.pdfModTime = rev.mtime
                    doc.pdfFileSize = rev.size
                }
            }
            if let pc = pageCount, pc > 0 { doc.pageCount = pc }
            if let cc = chapterCount { doc.chapterCount = cc }
            if makeActive {
                doc.lastOpenedAt = now
                doc.hiddenFromRecents = nil
            }
        } else {
            docID = Self.canonicalID(epubURL: stdEpub, pdfURL: stdPdf, boardURL: stdBoard)
            if let b = stdBoard {
                dismissedBoardPaths.remove(b.path)
            }
            let titleSource = stdEpub ?? stdPdf ?? stdBoard ?? URL(fileURLWithPath: "Untitled")
            let initialTitle: String
            if let ct = customTitle?.trimmingCharacters(in: .whitespacesAndNewlines), !ct.isEmpty {
                initialTitle = ct
            } else {
                initialTitle = Self.cleanDisplayTitle(from: titleSource)
            }
            doc = LibraryDocument(
                id: docID,
                title: initialTitle,
                pdfPath: stdPdf?.path,
                boardPath: stdBoard?.path,
                sourcePath: stdEpub?.path,
                sourceModTime: stdBoard != nil ? epubRev?.mtime : nil,
                sourceFileSize: stdBoard != nil ? epubRev?.size : nil,
                pdfModTime: stdBoard != nil ? pdfRev?.mtime : nil,
                pdfFileSize: stdBoard != nil ? pdfRev?.size : nil,
                pageCount: pageCount,
                chapterCount: chapterCount,
                lastPage1: nil,
                lastOpenedAt: now,
                savedPose: nil
            )
        }

        documents[docID] = doc
        availableDocumentIDs.insert(docID)

        // Deduplicate any earlier unbound board-only auto-discovered entry once its source PDF is known,
        // preserving any personal bookmarks, tags, or saved reading pose stored on the board-only record.
        if stdPdf != nil, let bPath = stdBoard?.path {
            let orphanBoardID = "board:\(bPath)"
            if orphanBoardID != docID,
               let orphanDoc = documents[orphanBoardID],
               orphanDoc.pdfPath == nil,
               orphanDoc.sourcePath == nil {
                if let orphanBookmarks = orphanDoc.bookmarks, !orphanBookmarks.isEmpty {
                    doc.bookmarks = Self.mergeBookmarks(primary: doc.bookmarks, secondary: orphanBookmarks)
                }
                if let orphanTags = orphanDoc.tags, !orphanTags.isEmpty {
                    doc.tags = Self.mergeTags(primary: doc.tags, secondary: orphanTags)
                }
                if doc.savedPose == nil, let orphanPose = orphanDoc.savedPose {
                    doc.savedPose = orphanPose
                }
                if doc.lastPage1 == nil, let orphanPage = orphanDoc.lastPage1 {
                    doc.lastPage1 = orphanPage
                }
                documents[docID] = doc
                documents.removeValue(forKey: orphanBoardID)
                for i in workspaces.indices {
                    if let pos = workspaces[i].documentIDs.firstIndex(of: orphanBoardID) {
                        if workspaces[i].documentIDs.contains(docID) {
                            workspaces[i].documentIDs.remove(at: pos)
                        } else {
                            workspaces[i].documentIDs[pos] = docID
                        }
                    }
                }
            }
        }

        let effectivePlacement: WorkspacePlacement
        if let p = placement {
            effectivePlacement = p
        } else if let explicit = targetWorkspaceID {
            effectivePlacement = .explicit(explicit)
        } else {
            effectivePlacement = .activeOrFirst
        }

        let resolvedWorkspaceID: String?
        switch effectivePlacement {
        case .explicit(let explicit):
            if workspaces.contains(where: { $0.id == explicit }) {
                resolvedWorkspaceID = explicit
            } else if let alreadyIn = workspaces.first(where: { $0.documentIDs.contains(docID) }) {
                resolvedWorkspaceID = alreadyIn.id
            } else {
                resolvedWorkspaceID = workspaces.first?.id
            }
        case .activeOrFirst:
            if let alreadyIn = workspaces.first(where: { $0.documentIDs.contains(docID) }) {
                resolvedWorkspaceID = alreadyIn.id
            } else if let active = activeWorkspaceID, workspaces.contains(where: { $0.id == active }) {
                resolvedWorkspaceID = active
            } else {
                resolvedWorkspaceID = workspaces.first?.id
            }
        case .keepExistingOrNone:
            resolvedWorkspaceID = workspaces.first(where: { $0.documentIDs.contains(docID) })?.id
        }

        if let wsID = resolvedWorkspaceID,
           let idx = workspaces.firstIndex(where: { $0.id == wsID }) {
            if !workspaces[idx].documentIDs.contains(docID) {
                workspaces[idx].documentIDs.append(docID)
            }
            if makeActive {
                workspaces[idx].isCollapsed = false
                activeWorkspaceID = wsID
            }
        }

        if makeActive {
            activeDocumentID = docID
        }

        scheduleSave()
        return doc
    }

    /// Updates cached board metadata for an existing, still-live document without altering workspace membership.
    func attachBuiltBoard(
        forDocumentID docID: String,
        boardURL: URL,
        pdfURL: URL,
        epubURL: URL? = nil,
        epubRevision: (mtime: TimeInterval, size: UInt64)? = nil,
        resolvedTitle: String? = nil
    ) {
        guard var doc = documents[docID] else { return }
        doc.pdfPath = pdfURL.standardizedFileURL.path
        doc.boardPath = boardURL.standardizedFileURL.path
        if let rev = Self.fileRevision(atPath: pdfURL.standardizedFileURL.path) {
            doc.pdfModTime = rev.mtime
            doc.pdfFileSize = rev.size
        }
        if let e = epubURL?.standardizedFileURL {
            doc.sourcePath = e.path
            if let rev = epubRevision ?? Self.fileRevision(atPath: e.path) {
                doc.sourceModTime = rev.mtime
                doc.sourceFileSize = rev.size
            }
            if let rt = resolvedTitle?.trimmingCharacters(in: .whitespacesAndNewlines),
               !rt.isEmpty,
               doc.title == Self.cleanDisplayTitle(from: e) {
                doc.title = rt
            }
        }
        if let counts = Self.peekBoardHeaderCounts(at: boardURL) {
            doc.pageCount = counts.pages
            doc.chapterCount = counts.chapters
        }
        documents[docID] = doc
        availableDocumentIDs.insert(docID)
        scheduleSave()
    }

    func beginIndexing(docID: String, statusText: String?) {
        indexingDocumentIDs.insert(docID)
        if let text = statusText {
            indexingStatusText = text
        }
    }

    func finishIndexing(docID: String) {
        indexingDocumentIDs.remove(docID)
        if indexingDocumentIDs.isEmpty {
            indexingStatusText = nil
        }
    }

    /// Saves camera pose specifically for `documentID` (always bound to the renderer's own document).
    func updateDocumentPose(forDocumentID docID: String, pose: DocumentReadingPose, currentPage1: Int) {
        guard !readOnlyPersistence, var doc = documents[docID] else { return }
        if doc.savedPose == pose && doc.lastPage1 == currentPage1 { return }
        doc.savedPose = pose
        doc.lastPage1 = currentPage1
        documents[docID] = doc
        scheduleSave(delay: 0.45)
    }

    func selectDocument(_ doc: LibraryDocument, inWorkspace workspaceID: String? = nil) {
        if let wsID = workspaceID, workspaces.contains(where: { $0.id == wsID }) {
            activeWorkspaceID = wsID
        }
        onSelectDocument?(doc, workspaceID)
    }

    func stepDocumentInActiveWorkspace(delta: Int) {
        guard let wsID = activeWorkspaceID ?? workspaces.first?.id,
              let ws = workspaces.first(where: { $0.id == wsID }),
              !ws.documentIDs.isEmpty else { return }
        let ids = ws.documentIDs
        let curIdx = activeDocumentID.flatMap { ids.firstIndex(of: $0) } ?? 0
        let nextIdx = (curIdx + delta + ids.count) % ids.count
        let nextID = ids[nextIdx]
        if nextID != activeDocumentID, let doc = documents[nextID] {
            selectDocument(doc, inWorkspace: wsID)
        }
    }

    // -----------------------------------------------------------------------
    // Workspace CRUD & Drag/Drop Ordering
    // -----------------------------------------------------------------------

    @discardableResult
    func createWorkspace(name: String, icon: String = "folder") -> WorkspaceGroup? {
        guard !isPersistenceReadOnly else { return nil }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let finalName = trimmed.isEmpty ? "Workspace \(workspaces.count + 1)" : trimmed
        let group = WorkspaceGroup(
            id: UUID().uuidString,
            name: finalName,
            icon: icon,
            documentIDs: [],
            isCollapsed: false
        )
        workspaces.append(group)
        activeWorkspaceID = group.id
        scheduleSave()
        return group
    }

    func renameWorkspace(id: String, to newName: String) {
        guard !isPersistenceReadOnly else { return }
        let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let idx = workspaces.firstIndex(where: { $0.id == id }) else { return }
        workspaces[idx].name = trimmed
        scheduleSave()
    }

    func setWorkspaceIcon(id: String, icon: String) {
        guard !isPersistenceReadOnly, let idx = workspaces.firstIndex(where: { $0.id == id }) else { return }
        workspaces[idx].icon = icon
        scheduleSave()
    }

    func deleteWorkspace(id: String) {
        guard !isPersistenceReadOnly else { return }
        workspaces.removeAll { $0.id == id }
        if activeWorkspaceID == id {
            activeWorkspaceID = workspaces.first?.id
        }
        ensureDefaultWorkspace()
        scheduleSave()
    }

    func toggleWorkspaceCollapsed(id: String) {
        guard let idx = workspaces.firstIndex(where: { $0.id == id }) else { return }
        workspaces[idx].isCollapsed.toggle()
        scheduleSave()
    }

    func collapseOtherWorkspaces(except keepID: String) {
        for i in workspaces.indices {
            workspaces[i].isCollapsed = (workspaces[i].id != keepID)
        }
        scheduleSave()
    }

    func addDocument(id docID: String, toWorkspace targetID: String, beforeDocID: String? = nil) {
        guard !isPersistenceReadOnly,
              documents[docID] != nil,
              let idx = workspaces.firstIndex(where: { $0.id == targetID }) else { return }
        if beforeDocID == docID { return }
        workspaces[idx].documentIDs.removeAll { $0 == docID }
        if let anchor = beforeDocID, let pos = workspaces[idx].documentIDs.firstIndex(of: anchor) {
            workspaces[idx].documentIDs.insert(docID, at: pos)
        } else {
            workspaces[idx].documentIDs.append(docID)
        }
        workspaces[idx].isCollapsed = false
        scheduleSave()
    }

    func moveDocument(id docID: String, fromWorkspace sourceID: String?, toWorkspace targetID: String, beforeDocID: String? = nil) {
        // Validate both document and destination BEFORE mutating the source workspace.
        guard !isPersistenceReadOnly,
              documents[docID] != nil,
              workspaces.contains(where: { $0.id == targetID }) else { return }
        if sourceID == targetID && beforeDocID == docID { return }
        if let src = sourceID, src != targetID, let sIdx = workspaces.firstIndex(where: { $0.id == src }) {
            workspaces[sIdx].documentIDs.removeAll { $0 == docID }
        }
        addDocument(id: docID, toWorkspace: targetID, beforeDocID: beforeDocID)
    }

    func removeDocument(id docID: String, fromWorkspace wsID: String) {
        guard !isPersistenceReadOnly, let idx = workspaces.firstIndex(where: { $0.id == wsID }) else { return }
        workspaces[idx].documentIDs.removeAll { $0 == docID }
        scheduleSave()
    }

    // -----------------------------------------------------------------------
    // Personal Page Bookmarks (Non-Destructive, Stored in workspaces.json)
    // -----------------------------------------------------------------------

    static let maxBookmarksPerDocument: Int = 256
    static let maxBookmarkPageIndex: Int = 1_000_000
    static let maxBookmarkTitleScalars: Int = 160
    static let maxBookmarkTitleUTF8Bytes: Int = 512
    static let maxSnapshotFileBytes: UInt64 = 16 * 1024 * 1024

    var isPersistenceReadOnly: Bool {
        readOnlyPersistence || persistenceBlocked
    }

    static func sanitizeBookmarkTitle(_ raw: String, fallbackPageIndex: Int) -> String {
        let safePage1 = (fallbackPageIndex >= 0 && fallbackPageIndex < Int.max) ? fallbackPageIndex + 1 : 1
        var out: [UnicodeScalar] = []
        var utf8Bytes = 0
        var prevSpace = true
        var scanned = 0
        for sc in raw.unicodeScalars {
            scanned += 1
            if scanned > 1_024 { break }
            if CharacterSet.controlCharacters.contains(sc) || CharacterSet.whitespacesAndNewlines.contains(sc) {
                if !prevSpace {
                    if utf8Bytes + 1 > maxBookmarkTitleUTF8Bytes || out.count >= maxBookmarkTitleScalars { break }
                    out.append(" ")
                    utf8Bytes += 1
                    prevSpace = true
                }
            } else {
                let sz = sc.utf8.count
                if utf8Bytes + sz > maxBookmarkTitleUTF8Bytes || out.count >= maxBookmarkTitleScalars { break }
                out.append(sc)
                utf8Bytes += sz
                prevSpace = false
            }
        }
        while out.last == " " {
            out.removeLast()
        }
        let cleaned = String(String.UnicodeScalarView(out))
        return cleaned.isEmpty ? "Page \(safePage1)" : cleaned
    }

    static func mergeBookmarks(
        primary: [PersonalBookmark]?,
        secondary: [PersonalBookmark]?
    ) -> [PersonalBookmark]? {
        let p = primary ?? []
        let s = secondary ?? []
        if p.isEmpty && s.isEmpty { return nil }
        if p.isEmpty { return s }
        if s.isEmpty { return p }

        var byPage: [Int: PersonalBookmark] = [:]
        var order: [Int] = []
        for bm in p {
            if byPage[bm.pageIndex] == nil {
                order.append(bm.pageIndex)
                byPage[bm.pageIndex] = bm
            }
        }
        for bm in s {
            if let existing = byPage[bm.pageIndex] {
                let existingCustom = existing.isCustomTitle == true
                let incomingCustom = bm.isCustomTitle == true
                let existingDefault = "Page \(bm.pageIndex < Int.max ? bm.pageIndex + 1 : Int.max)"
                if (!existingCustom && incomingCustom) || (!existingCustom && existing.title == existingDefault && bm.title != existingDefault) {
                    byPage[bm.pageIndex] = bm
                }
            } else {
                order.append(bm.pageIndex)
                byPage[bm.pageIndex] = bm
            }
        }
        let merged = order.compactMap { byPage[$0] }.sorted { lhs, rhs in
            if lhs.pageIndex != rhs.pageIndex { return lhs.pageIndex < rhs.pageIndex }
            return lhs.createdAt < rhs.createdAt
        }
        return merged.isEmpty ? nil : merged
    }

    func bookmarks(forDocumentID docID: String) -> [PersonalBookmark] {
        guard let list = documents[docID]?.bookmarks, !list.isEmpty else { return [] }
        var seenIDs = Set<String>()
        let maxReadable = Self.maxBookmarksPerDocument * 2
        var valid: [PersonalBookmark] = []
        valid.reserveCapacity(min(list.count, maxReadable))
        for raw in list {
            guard raw.pageIndex >= 0, raw.pageIndex <= Self.maxBookmarkPageIndex else { continue }
            guard !raw.id.isEmpty, seenIDs.insert(raw.id).inserted else { continue }
            var clean = raw
            clean.title = Self.sanitizeBookmarkTitle(raw.title, fallbackPageIndex: raw.pageIndex)
            valid.append(clean)
            if valid.count >= maxReadable { break }
        }
        return valid.sorted { lhs, rhs in
            if lhs.pageIndex != rhs.pageIndex { return lhs.pageIndex < rhs.pageIndex }
            return lhs.createdAt < rhs.createdAt
        }
    }

    func isPageBookmarked(_ pageIndex: Int, inDocumentID docID: String) -> Bool {
        guard pageIndex >= 0, pageIndex <= Self.maxBookmarkPageIndex else { return false }
        return bookmarks(forDocumentID: docID).contains { $0.pageIndex == pageIndex }
    }

    @discardableResult
    func toggleBookmark(pageIndex: Int, defaultTitle: String, inDocumentID docID: String) -> Bool {
        guard !isPersistenceReadOnly,
              pageIndex >= 0,
              pageIndex <= Self.maxBookmarkPageIndex,
              var doc = documents[docID] else { return false }
        var list = doc.bookmarks ?? []
        if list.contains(where: { $0.pageIndex == pageIndex }) {
            list.removeAll { $0.pageIndex == pageIndex }
            doc.bookmarks = list.isEmpty ? nil : list
            documents[docID] = doc
            scheduleSave()
            return false
        }
        guard list.count < Self.maxBookmarksPerDocument else { return false }
        let title = Self.sanitizeBookmarkTitle(defaultTitle, fallbackPageIndex: pageIndex)
        list.append(
            PersonalBookmark(
                id: UUID().uuidString,
                title: title,
                pageIndex: pageIndex,
                createdAt: Date()
            )
        )
        doc.bookmarks = list
        documents[docID] = doc
        scheduleSave()
        return true
    }

    func renameBookmark(id bookmarkID: String, to newTitle: String, inDocumentID docID: String) {
        guard !isPersistenceReadOnly,
              var doc = documents[docID],
              var list = doc.bookmarks,
              let idx = list.firstIndex(where: { $0.id == bookmarkID }) else { return }
        let trimmed = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        list[idx].title = Self.sanitizeBookmarkTitle(trimmed, fallbackPageIndex: list[idx].pageIndex)
        list[idx].isCustomTitle = true
        doc.bookmarks = list
        documents[docID] = doc
        scheduleSave()
    }

    func removeBookmark(id bookmarkID: String, inDocumentID docID: String) {
        guard !isPersistenceReadOnly,
              var doc = documents[docID],
              var list = doc.bookmarks else { return }
        list.removeAll { $0.id == bookmarkID }
        doc.bookmarks = list.isEmpty ? nil : list
        documents[docID] = doc
        scheduleSave()
    }

    // -----------------------------------------------------------------------
    // Document Tags (Non-Destructive, Stored in workspaces.json)
    // -----------------------------------------------------------------------

    static let maxTagsPerDocument: Int = 32
    static let maxTagCharacters: Int = 32
    static let maxTagUTF8Bytes: Int = 96
    static let maxDistinctTags: Int = 1_000

    static func tagKey(_ tag: String) -> String {
        tag.folding(options: [.caseInsensitive, .widthInsensitive], locale: nil)
    }

    private static func isDisallowedTagScalar(_ sc: UnicodeScalar) -> Bool {
        let v = sc.value
        // C0/C1 control characters (excluding whitespace handled separately)
        if v <= 0x1F || (v >= 0x7F && v <= 0x9F) { return true }
        // Bidi overrides/isolates, BOM, and invisible directional marks
        if v == 0x061C || v == 0x200E || v == 0x200F
            || (v >= 0x202A && v <= 0x202E)
            || (v >= 0x2066 && v <= 0x2069)
            || v == 0xFEFF {
            return true
        }
        return false
    }

    static func normalizeTag(_ raw: String) -> String? {
        let nfc = raw.precomposedStringWithCanonicalMapping
        var cleaned = ""
        cleaned.reserveCapacity(min(nfc.utf8.count, 128))
        var scannedChars = 0
        var prevSpace = true
        for ch in nfc {
            scannedChars += 1
            if scannedChars > 256 { break }
            if ch == "," || ch.isWhitespace || ch.isNewline {
                if !prevSpace {
                    cleaned.append(" ")
                    prevSpace = true
                }
                continue
            }
            var keptScalars = String.UnicodeScalarView()
            var sawSeparator = false
            for sc in ch.unicodeScalars {
                if sc == "," || CharacterSet.whitespacesAndNewlines.contains(sc) {
                    sawSeparator = true
                } else if isDisallowedTagScalar(sc) {
                    continue
                } else {
                    keptScalars.append(sc)
                }
            }
            if !keptScalars.isEmpty {
                cleaned.append(String(keptScalars))
                prevSpace = false
            } else if sawSeparator && !prevSpace {
                cleaned.append(" ")
                prevSpace = true
            }
        }
        while cleaned.hasPrefix("#") || cleaned.first?.isWhitespace == true {
            cleaned.removeFirst()
        }
        cleaned = cleaned.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return nil }

        var out = ""
        var charCount = 0
        var byteCount = 0
        for ch in cleaned {
            let sz = ch.utf8.count
            if charCount >= maxTagCharacters || byteCount + sz > maxTagUTF8Bytes {
                break
            }
            out.append(ch)
            charCount += 1
            byteCount += sz
        }
        let final = out.trimmingCharacters(in: .whitespacesAndNewlines)
        return final.isEmpty ? nil : final
    }

    static func sanitizeTags(_ raw: [String]?, canonicalMap: [String: String] = [:]) -> [String]? {
        guard let raw = raw, !raw.isEmpty else { return nil }
        var seenKeys = Set<String>()
        var out: [String] = []
        out.reserveCapacity(min(raw.count, maxTagsPerDocument))
        for item in raw {
            guard let normalized = normalizeTag(item) else { continue }
            let key = tagKey(normalized)
            guard !key.isEmpty, seenKeys.insert(key).inserted else { continue }
            out.append(canonicalMap[key] ?? normalized)
            if out.count >= maxTagsPerDocument { break }
        }
        return out.isEmpty ? nil : out
    }

    static func mergeTags(primary: [String]?, secondary: [String]?) -> [String]? {
        let p = primary ?? []
        let s = secondary ?? []
        if p.isEmpty && s.isEmpty { return nil }
        return sanitizeTags(p + s)
    }

    func canonicalTagSpellings() -> [String: String] {
        var map: [String: String] = [:]
        let orderedDocs = documents.values.sorted { $0.id < $1.id }
        for doc in orderedDocs {
            guard let tags = doc.tags else { continue }
            for raw in tags {
                guard let norm = Self.normalizeTag(raw) else { continue }
                let key = Self.tagKey(norm)
                if map[key] == nil {
                    map[key] = norm
                }
            }
        }
        return map
    }

    func sanitizedTags(for doc: LibraryDocument, canonicalMap: [String: String]? = nil) -> [String] {
        let map = canonicalMap ?? [:]
        return Self.sanitizeTags(doc.tags, canonicalMap: map) ?? []
    }

    func allTagCounts() -> [(key: String, display: String, count: Int)] {
        var displayByKey: [String: String] = [:]
        var countsByKey: [String: Int] = [:]
        let orderedDocs = documents.values.sorted { $0.id < $1.id }
        for doc in orderedDocs {
            guard let clean = Self.sanitizeTags(doc.tags) else { continue }
            for tag in clean {
                let key = Self.tagKey(tag)
                if displayByKey[key] == nil {
                    displayByKey[key] = tag
                }
                countsByKey[key, default: 0] += 1
            }
        }
        return countsByKey.map { key, count in
            (key: key, display: displayByKey[key] ?? key, count: count)
        }
    }

    @discardableResult
    func addTag(_ raw: String, toDocumentIDs docIDs: [String]) -> String? {
        let res = addTags([raw], toDocumentIDs: docIDs)
        return res.added.first
    }

    /// Bulk-applies up to 64 raw tag tokens in a single canonical pass and single disk save.
    @discardableResult
    func addTags(_ rawTags: [String], toDocumentIDs docIDs: [String]) -> (added: [String], skippedCount: Int) {
        guard !isPersistenceReadOnly, !rawTags.isEmpty, !docIDs.isEmpty else {
            return ([], 0)
        }
        let canonicalMap = canonicalTagSpellings()
        var distinctKeys = Set(canonicalMap.keys)

        // Normalize and deduplicate incoming tokens once.
        var candidateTags: [(key: String, spelling: String)] = []
        var seenIncoming = Set<String>()
        var skipped = 0
        for raw in rawTags.prefix(64) {
            guard let normalized = Self.normalizeTag(raw) else { continue }
            let key = Self.tagKey(normalized)
            guard !key.isEmpty, seenIncoming.insert(key).inserted else { continue }
            if !distinctKeys.contains(key) {
                if distinctKeys.count >= Self.maxDistinctTags {
                    skipped += 1
                    continue
                }
                distinctKeys.insert(key)
            }
            candidateTags.append((key: key, spelling: canonicalMap[key] ?? normalized))
        }
        if rawTags.count > 64 {
            skipped += rawTags.count - 64
        }
        guard !candidateTags.isEmpty else { return ([], skipped) }

        var changed = false
        var actuallyApplied = Set<String>()
        var anyDocCapped = false
        for id in docIDs {
            guard var doc = documents[id] else { continue }
            var current = Self.sanitizeTags(doc.tags, canonicalMap: canonicalMap) ?? []
            var existingKeys = Set(current.map { Self.tagKey($0) })
            var docChanged = false
            for cand in candidateTags {
                if existingKeys.contains(cand.key) {
                    actuallyApplied.insert(cand.key)
                    continue
                }
                if current.count >= Self.maxTagsPerDocument {
                    anyDocCapped = true
                    continue
                }
                current.append(cand.spelling)
                existingKeys.insert(cand.key)
                actuallyApplied.insert(cand.key)
                docChanged = true
            }
            if docChanged {
                doc.tags = current
                documents[id] = doc
                changed = true
            }
        }
        if anyDocCapped {
            skipped += candidateTags.filter { !actuallyApplied.contains($0.key) }.count
        }
        if changed {
            scheduleSave()
        }
        let appliedSpellings = candidateTags.filter { actuallyApplied.contains($0.key) }.map(\.spelling)
        return (appliedSpellings, skipped)
    }

    func removeTag(key: String, fromDocumentIDs docIDs: [String]) {
        guard !isPersistenceReadOnly, !key.isEmpty else { return }
        let canonicalMap = canonicalTagSpellings()
        var changed = false
        for id in docIDs {
            guard var doc = documents[id],
                  let current = Self.sanitizeTags(doc.tags, canonicalMap: canonicalMap) else { continue }
            let next = current.filter { Self.tagKey($0) != key }
            if next.count != current.count {
                doc.tags = next.isEmpty ? nil : next
                documents[id] = doc
                changed = true
            }
        }
        if changed {
            scheduleSave()
        }
    }

    func setTags(_ rawTags: [String], forDocumentID docID: String) {
        guard !isPersistenceReadOnly, var doc = documents[docID] else { return }
        let canonicalMap = canonicalTagSpellings()
        let cleaned = Self.sanitizeTags(rawTags, canonicalMap: canonicalMap)
        if let cleaned = cleaned {
            var newKeysCount = 0
            for t in cleaned {
                let k = Self.tagKey(t)
                if canonicalMap[k] == nil {
                    newKeysCount += 1
                }
            }
            if canonicalMap.count + newKeysCount > Self.maxDistinctTags {
                return
            }
        }
        if doc.tags != cleaned {
            doc.tags = cleaned
            documents[docID] = doc
            scheduleSave()
        }
    }

    func renameTag(fromKey oldKey: String, to rawNewName: String) {
        guard !isPersistenceReadOnly,
              !oldKey.isEmpty,
              let normalized = Self.normalizeTag(rawNewName) else { return }
        let newKey = Self.tagKey(normalized)
        let canonicalMap = canonicalTagSpellings()
        let targetSpelling = (newKey != oldKey ? canonicalMap[newKey] : nil) ?? normalized
        var changed = false
        for id in Array(documents.keys) {
            guard var doc = documents[id],
                  let current = Self.sanitizeTags(doc.tags, canonicalMap: canonicalMap) else { continue }
            guard current.contains(where: { Self.tagKey($0) == oldKey }) else { continue }
            var seen = Set<String>()
            var rebuilt: [String] = []
            for t in current {
                let k = Self.tagKey(t)
                let candidate = (k == oldKey || k == newKey) ? targetSpelling : t
                let ck = Self.tagKey(candidate)
                if seen.insert(ck).inserted {
                    rebuilt.append(candidate)
                }
            }
            let finalTags = rebuilt.isEmpty ? nil : rebuilt
            if doc.tags != finalTags {
                doc.tags = finalTags
                documents[id] = doc
                changed = true
            }
        }
        if changed {
            scheduleSave()
        }
    }

    func deleteTag(key: String) {
        guard !isPersistenceReadOnly, !key.isEmpty else { return }
        removeTag(key: key, fromDocumentIDs: Array(documents.keys))
    }

    func updateLibraryPrefs(_ mutate: (inout LibraryPrefs) -> Void) {
        guard !isPersistenceReadOnly else { return }
        var current = prefs.library ?? LibraryPrefs()
        mutate(&current)
        if prefs.library != current {
            prefs.library = current
            scheduleSave(delay: 0.25)
        }
    }

    func hideFromRecents(id docID: String) {
        guard !isPersistenceReadOnly, var doc = documents[docID] else { return }
        if !isDocumentInAnyWorkspace(docID) {
            removeDocumentFromLibrary(id: docID)
            return
        }
        doc.hiddenFromRecents = true
        documents[docID] = doc
        scheduleSave()
    }

    func removeDocumentFromLibrary(id docID: String) {
        guard !isPersistenceReadOnly else { return }
        if let boardPath = documents[docID]?.boardPath {
            dismissedBoardPaths.insert(URL(fileURLWithPath: boardPath).standardizedFileURL.path)
        }
        for i in workspaces.indices {
            workspaces[i].documentIDs.removeAll { $0 == docID }
        }
        documents.removeValue(forKey: docID)
        availableDocumentIDs.remove(docID)
        if activeDocumentID == docID {
            activeDocumentID = nil
        }
        scheduleSave()
    }

    func renameDocument(id docID: String, to newTitle: String) {
        guard !isPersistenceReadOnly else { return }
        let trimmed = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, var doc = documents[docID] else { return }
        doc.title = trimmed
        documents[docID] = doc
        scheduleSave()
    }

    func setSidebarCollapsed(_ collapsed: Bool, animated: Bool = true, persistPref: Bool = true) {
        isSidebarCollapsed = collapsed
        if persistPref && prefs.isSidebarCollapsed != collapsed {
            prefs.isSidebarCollapsed = collapsed
            scheduleSave()
        }
        onSidebarCollapsedChanged?(collapsed, animated)
    }

    func toggleSidebar(animated: Bool = true) {
        setSidebarCollapsed(!isSidebarCollapsed, animated: animated, persistPref: true)
    }

    func setSidebarWidth(_ width: Double, notify: Bool = false) {
        let clamped = min(max(width, Self.minSidebarWidth), Self.maxSidebarWidth)
        prefs.sidebarWidth = clamped
        if notify {
            onSidebarWidthChanged?(clamped)
        }
        scheduleSave(delay: 0.25)
    }

    func toggleRecentsCollapsed() {
        prefs.isRecentsCollapsed.toggle()
        scheduleSave()
    }

    // -----------------------------------------------------------------------
    // Disk Persistence (0600 Atomic Write, Non-Destructive Error Recovery)
    // -----------------------------------------------------------------------

    private func ensureDefaultWorkspace() {
        if workspaces.isEmpty {
            let defaultWS = WorkspaceGroup(
                id: "default-reading-desk",
                name: "Reading Desk",
                icon: "books.vertical",
                documentIDs: documents.values.sorted { $0.lastOpenedAt > $1.lastOpenedAt }.map(\.id),
                isCollapsed: false
            )
            workspaces = [defaultWS]
            activeWorkspaceID = defaultWS.id
        } else if activeWorkspaceID == nil || !workspaces.contains(where: { $0.id == activeWorkspaceID }) {
            activeWorkspaceID = workspaces.first?.id
        }
    }

    private func loadFromDisk() {
        let fd = Darwin.open(storeURL.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0 {
            if errno == ENOENT {
                return
            }
            // Dangling symlinks (ELOOP), permissions (EACCES), or non-regular targets stay read-only.
            persistenceBlocked = true
            fputs("[HOJA] warning: refusing to read non-regular or inaccessible workspaces.json (errno=\(errno)); preserving original read-only\n", stderr)
            return
        }
        defer { Darwin.close(fd) }
        do {
            var st = stat()
            guard fstat(fd, &st) == 0,
                  (st.st_mode & S_IFMT) == S_IFREG,
                  st.st_size >= 0,
                  UInt64(st.st_size) <= Self.maxSnapshotFileBytes else {
                persistenceBlocked = true
                fputs("[HOJA] warning: workspaces.json failed regular/size validation; preserving original read-only\n", stderr)
                return
            }
            let fh = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
            let data = try fh.readToEnd() ?? Data()
            let decoder = JSONDecoder()
            decoder.dateDecodingStrategy = .iso8601
            let snap = try decoder.decode(WorkspacesDiskSnapshot.self, from: data)
            guard snap.version == Self.schemaVersion else {
                persistenceBlocked = true
                fputs("[HOJA] warning: unsupported workspaces.json version \(snap.version); preserving file read-only\n", stderr)
                return
            }
            self.workspaces = snap.workspaces
            self.documents = snap.documents
            self.activeWorkspaceID = snap.activeWorkspaceID
            self.activeDocumentID = snap.activeDocumentID
            self.dismissedBoardPaths = Set(snap.dismissedBoardPaths ?? [])
            var p = snap.prefs
            p.sidebarWidth = min(max(p.sidebarWidth, Self.minSidebarWidth), Self.maxSidebarWidth)
            self.prefs = p
        } catch {
            persistenceBlocked = true
            fputs("[HOJA] warning: failed reading workspaces.json (\(error.localizedDescription)); preserving original file read-only\n", stderr)
        }
    }

    private func discoverCachedBoardsIfNeeded() {
        guard !persistenceBlocked else { return }
        guard let files = try? FileManager.default.contentsOfDirectory(
            at: boardsCacheDir,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: .skipsHiddenFiles
        ) else { return }

        let boards = files.filter {
            $0.pathExtension.lowercased() == "hoja-board"
                && !$0.lastPathComponent.hasPrefix("epub-")
        }
        var addedAny = false
        for boardURL in boards {
            let stdBoardPath = boardURL.standardizedFileURL.path
            if dismissedBoardPaths.contains(stdBoardPath) {
                continue
            }
            guard let counts = Self.peekBoardHeaderCounts(at: boardURL) else {
                continue
            }
            let candidatePdf = boardURL.deletingPathExtension().appendingPathExtension("pdf")
            let pdfURL = Self.isReadableRegularFile(candidatePdf) ? candidatePdf : nil
            if findExistingDocument(pdfURL: pdfURL, boardURL: boardURL) != nil {
                continue
            }
            let modDate = (try? boardURL.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            let pdfRev = pdfURL.flatMap { Self.fileRevision(atPath: $0.standardizedFileURL.path) }
            let docID = Self.canonicalID(pdfURL: pdfURL, boardURL: boardURL)
            let doc = LibraryDocument(
                id: docID,
                title: Self.cleanDisplayTitle(from: pdfURL ?? boardURL),
                pdfPath: pdfURL?.standardizedFileURL.path,
                boardPath: boardURL.standardizedFileURL.path,
                pdfModTime: pdfRev?.mtime,
                pdfFileSize: pdfRev?.size,
                pageCount: counts.pages,
                chapterCount: counts.chapters,
                lastPage1: nil,
                lastOpenedAt: modDate,
                savedPose: nil
            )
            documents[docID] = doc
            if !workspaces.isEmpty && !workspaces[0].documentIDs.contains(docID) {
                workspaces[0].documentIDs.append(docID)
            }
            addedAny = true
        }
        if addedAny {
            scheduleSave()
        }
    }

    static func peekBoardHeaderCounts(at boardURL: URL) -> (pages: Int, chapters: Int)? {
        let fd = Darwin.open(boardURL.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        defer { _ = Darwin.close(fd) }
        var st = stat()
        let need = MemoryLayout<BoardHeader>.stride
        guard Darwin.fstat(fd, &st) == 0,
              (st.st_mode & S_IFMT) == S_IFREG,
              st.st_size >= need else {
            return nil
        }
        var data = Data(count: need)
        let ok: Bool = data.withUnsafeMutableBytes { rawBuf in
            guard let base = rawBuf.baseAddress else { return false }
            var total = 0
            while total < need {
                let n = Darwin.read(fd, base.advanced(by: total), need - total)
                if n < 0 {
                    if errno == EINTR { continue }
                    return false
                }
                if n == 0 { break }
                total += n
            }
            return total == need
        }
        guard ok else { return nil }
        let hdr = data.withUnsafeBytes { $0.load(as: BoardHeader.self) }
        let magicOk = withUnsafeBytes(of: hdr.magic) { a in
            withUnsafeBytes(of: HOJA_BOARD_MAGIC) { b in a.elementsEqual(b) }
        }
        guard magicOk, hdr.version == HOJA_BOARD_VERSION, hdr.pageCount > 0 else { return nil }
        return (Int(hdr.pageCount), Int(hdr.chapterCount))
    }

    static func writePrivateAtomically(_ data: Data, to destinationURL: URL, directoryURL: URL) throws {
        try FileManager.default.createDirectory(at: directoryURL, withIntermediateDirectories: true)
        _ = Darwin.chmod(directoryURL.path, 0o700)

        let tmpURL = directoryURL.appendingPathComponent(".\(destinationURL.lastPathComponent).tmp-\(UUID().uuidString)")
        let fd = Darwin.open(tmpURL.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard fd >= 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "open failed for \(tmpURL.path)"])
        }
        _ = Darwin.fchmod(fd, 0o600)
        var writeErr: Int32 = 0
        data.withUnsafeBytes { rawBuf in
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
        let closeStatus = Darwin.close(fd)
        if writeErr != 0 || closeStatus != 0 {
            _ = Darwin.unlink(tmpURL.path)
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(writeErr != 0 ? writeErr : errno), userInfo: [NSLocalizedDescriptionKey: "write failed for \(tmpURL.path)"])
        }
        if Darwin.rename(tmpURL.path, destinationURL.path) != 0 {
            let err = errno
            _ = Darwin.unlink(tmpURL.path)
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(err), userInfo: [NSLocalizedDescriptionKey: "rename failed for \(destinationURL.path)"])
        }
    }

    func flushSaveNow() {
        saveWork?.cancel()
        saveWork = nil
        writeToDisk()
    }

    private func scheduleSave(delay: TimeInterval = 0.12) {
        guard !readOnlyPersistence, !persistenceBlocked else { return }
        saveWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.writeToDisk()
        }
        saveWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    private func writeToDisk() {
        guard !readOnlyPersistence, !persistenceBlocked else { return }
        do {
            let snap = WorkspacesDiskSnapshot(
                version: Self.schemaVersion,
                workspaces: workspaces,
                documents: documents,
                activeWorkspaceID: activeWorkspaceID,
                activeDocumentID: activeDocumentID,
                prefs: prefs,
                dismissedBoardPaths: dismissedBoardPaths.isEmpty ? nil : Array(dismissedBoardPaths).sorted()
            )
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            encoder.dateEncodingStrategy = .iso8601
            let data = try encoder.encode(snap)
            guard UInt64(data.count) <= Self.maxSnapshotFileBytes else {
                fputs("[HOJA] warning: refusing to write oversized workspaces.json (\(data.count) bytes > \(Self.maxSnapshotFileBytes)); retaining previous snapshot\n", stderr)
                return
            }
            try Self.writePrivateAtomically(data, to: storeURL, directoryURL: appSupportDir)
        } catch {
            fputs("[HOJA] warning: failed saving workspaces.json: \(error)\n", stderr)
        }
    }
}
