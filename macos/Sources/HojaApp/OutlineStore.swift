import Darwin
import Foundation
import PDFKit

// ---------------------------------------------------------------------------
// Hierarchical PDF Outline Model & Safe Off-Main Extractor ("Index" Tab)
// Zero changes to `.hoja-board` v1: reads `/Outlines` off-main from an
// fd-verified mmap of the source PDF via PDFKit (no URL TOCTOU, iterative
// cycle/DoS-bounded walk, cancellable across rapid book switches, falling back
// to BoardStore chapters when no outline exists).
// ---------------------------------------------------------------------------

struct OutlineNode: Identifiable, Equatable {
    let id: String
    let title: String
    let pageIndex: Int?
    let effectivePageIndex: Int?
    let yFrac: Double?
    let depth: Int
    let isInitiallyOpen: Bool
    let children: [OutlineNode]

    var hasChildren: Bool { !children.isEmpty }

    /// Detects flat book Part dividers (e.g. "I. Foundations", "II. The Analyze Phase", "Part 1: ...")
    /// when a PDF's `/Outlines` emits them as depth-0 leaf siblings rather than wrapping chapters.
    var isPartDivider: Bool {
        guard depth == 0, !hasChildren else { return false }
        let t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return false }
        let lower = t.lowercased()
        if lower.hasPrefix("part ") || lower.hasPrefix("parte ") {
            return true
        }
        guard let dotRange = t.range(of: ". ") else { return false }
        let prefix = t[..<dotRange.lowerBound]
        guard !prefix.isEmpty, prefix.count <= 5 else { return false }
        return prefix.unicodeScalars.allSatisfy { sc in
            sc == "I" || sc == "V" || sc == "X"
        }
    }
}

struct FlattenedOutlineEntry: Identifiable, Equatable {
    let node: OutlineNode
    let ancestorIDs: [String]
    let isDirectMatch: Bool
    let isAutoExpandedForFilter: Bool

    var id: String { node.id }
}

enum OutlineSourceKind: Equatable {
    case none
    case pdfOutline
    case chaptersFallback
}

struct OutlineFilterResult {
    let entries: [FlattenedOutlineEntry]
    let matchCount: Int
}

private struct OutlineCachePayload {
    let roots: [OutlineNode]
    let sourceKind: OutlineSourceKind
    let totalNodeCount: Int
    let wasTruncated: Bool
}

private final class OutlineGenerationToken: @unchecked Sendable {
    private let lock = NSLock()
    private var current: UInt64 = 0

    func advance() -> UInt64 {
        lock.lock()
        current &+= 1
        let val = current
        lock.unlock()
        return val
    }

    func isCurrent(_ gen: UInt64) -> Bool {
        lock.lock()
        let match = (current == gen)
        lock.unlock()
        return match
    }
}

final class DocumentOutlineStore: ObservableObject {
    static let maxNodes: Int = 8_192
    static let maxDepth: Int = 16
    static let maxRawDepth: Int = 24
    static let maxVisitBudget: Int = 32_768
    static let maxCachedDocuments: Int = 32
    static let maxTitleLength: Int = 240
    static let maxRawTitleScalars: Int = 1_024
    static let maxPDFBytes: UInt64 = 256 * 1024 * 1024 // 256 MiB bounded snapshot cap (no mmap SIGBUS)

    @Published private(set) var roots: [OutlineNode] = []
    @Published private(set) var totalNodeCount: Int = 0
    @Published private(set) var isLoading: Bool = false
    @Published private(set) var sourceKind: OutlineSourceKind = .none
    @Published private(set) var documentID: String? = nil
    @Published private(set) var revision: UInt64 = 0
    @Published private(set) var wasTruncated: Bool = false
    @Published var expandedIDs: Set<String> = []
    @Published var wrapLongTitles: Bool = true

    // Concurrent queue + generation cancellation so a slow/malformed PDF never stalls later books.
    private let extractQueue = DispatchQueue(
        label: "run.crafter.hoja.outline",
        qos: .userInitiated,
        attributes: .concurrent
    )
    private let generationToken = OutlineGenerationToken()

    // Bounded in-memory cache of extracted outlines and per-document expansion state.
    private var cache: [String: OutlineCachePayload] = [:]
    private var cacheOrder: [String] = []
    private var savedExpandedByDocID: [String: Set<String>] = [:]

    // Precomputed lookup indices rebuilt whenever `roots` changes.
    // `navIndexByPage` is sorted ascending by `(pageIndex, preorderOrdinal)` for O(log N) active lookup.
    private var navIndexByPage: [(pageIndex: Int, ordinal: Int, id: String, title: String)] = []
    private var ancestorsByID: [String: [String]] = [:]
    private var nodeByID: [String: OutlineNode] = [:]
    private(set) var branchIDs: Set<String> = []

    // Memoized visible-entries cache so page turns don't re-flatten the tree on every render.
    private var cachedVisibleKey: (revision: UInt64, expanded: Set<String>, query: String)? = nil
    private var cachedVisibleResult = OutlineFilterResult(entries: [], matchCount: 0)

    var areAllExpanded: Bool {
        !branchIDs.isEmpty && branchIDs.isSubset(of: expandedIDs)
    }

    var hasAnyExpanded: Bool {
        !expandedIDs.isEmpty
    }

    // -----------------------------------------------------------------------
    // Binding to Active Document (Main Thread)
    // -----------------------------------------------------------------------

    func bind(
        documentID: String,
        pdfURL: URL?,
        pageCount: Int,
        fallbackChapters: [ChapterItem],
        initialPageIndex: Int = 0,
        pageTextProvider: ((Int) -> String)? = nil
    ) {
        if let prevID = self.documentID, !self.roots.isEmpty {
            savedExpandedByDocID[prevID] = expandedIDs
        }

        let gen = generationToken.advance()
        self.documentID = documentID

        let safePageCount = max(0, pageCount)
        let rev = pdfURL.flatMap { WorkspaceStore.fileRevision(atPath: $0.standardizedFileURL.path) }
        let cacheKey = makeCacheKey(
            documentID: documentID,
            pdfURL: pdfURL,
            mtime: rev?.mtime,
            size: rev?.size,
            pageCount: safePageCount
        )

        if let cached = cache[cacheKey] {
            isLoading = false
            applyPayload(cached, forDocumentID: documentID, initialPageIndex: initialPageIndex)
            return
        }

        // Clear stale outline from previous book while extracting off-main.
        roots = []
        totalNodeCount = 0
        sourceKind = .none
        wasTruncated = false
        expandedIDs = []
        rebuildIndices()
        invalidateVisibleCache()
        isLoading = true

        let chaptersSnapshot = fallbackChapters
        let targetPDF = pdfURL?.standardizedFileURL
        let token = generationToken

        extractQueue.async { [weak self] in
            guard token.isCurrent(gen) else { return }
            let extracted = Self.extractOutline(
                pdfURL: targetPDF,
                pageCount: safePageCount,
                fallbackChapters: chaptersSnapshot,
                pageTextProvider: pageTextProvider,
                isCancelled: { !token.isCurrent(gen) }
            )
            guard token.isCurrent(gen) else { return }
            DispatchQueue.main.async {
                guard let self = self, token.isCurrent(gen) else { return }
                self.insertIntoCache(key: cacheKey, payload: extracted)
                self.isLoading = false
                self.applyPayload(extracted, forDocumentID: documentID, initialPageIndex: initialPageIndex)
            }
        }
    }

    func clear() {
        _ = generationToken.advance()
        documentID = nil
        roots = []
        totalNodeCount = 0
        sourceKind = .none
        wasTruncated = false
        expandedIDs = []
        isLoading = false
        revision &+= 1
        rebuildIndices()
        invalidateVisibleCache()
    }

    // -----------------------------------------------------------------------
    // Tree Expansion & Navigation Helpers
    // -----------------------------------------------------------------------

    func toggleExpand(_ nodeID: String) {
        guard branchIDs.contains(nodeID) else { return }
        if expandedIDs.contains(nodeID) {
            expandedIDs.remove(nodeID)
        } else {
            expandedIDs.insert(nodeID)
        }
        invalidateVisibleCache()
        persistExpandedSnapshot()
    }

    func expandAll() {
        guard expandedIDs != branchIDs else { return }
        expandedIDs = branchIDs
        invalidateVisibleCache()
        persistExpandedSnapshot()
    }

    func collapseAll() {
        guard !expandedIDs.isEmpty else { return }
        expandedIDs.removeAll()
        invalidateVisibleCache()
        persistExpandedSnapshot()
    }

    func expandAncestors(of nodeID: String) {
        guard let ancestors = ancestorsByID[nodeID], !ancestors.isEmpty else { return }
        var changed = false
        for aid in ancestors where branchIDs.contains(aid) {
            if expandedIDs.insert(aid).inserted {
                changed = true
            }
        }
        if changed {
            invalidateVisibleCache()
            persistExpandedSnapshot()
        }
    }

    func ancestors(of nodeID: String) -> [String] {
        ancestorsByID[nodeID] ?? []
    }

    func node(forID id: String) -> OutlineNode? {
        nodeByID[id]
    }

    /// O(log N) lookup of the most specific outline node covering `pageIndex` (0-based).
    /// When `preferredID` points to a node whose `effectivePageIndex == pageIndex`
    /// (for instance, when the user explicitly clicked a Part header sharing a starting
    /// page with Chapter 1), that clicked node stays highlighted while on that page.
    func activeNodeID(forPage pageIndex: Int, preferredID: String? = nil) -> String? {
        guard pageIndex >= 0, !navIndexByPage.isEmpty else { return nil }
        if let pref = preferredID,
           let node = nodeByID[pref],
           node.effectivePageIndex == pageIndex {
            return pref
        }
        // Binary search for the rightmost entry with `entry.pageIndex <= pageIndex`.
        // Entries sharing the same pageIndex are ordered by ascending preorder ordinal,
        // so the rightmost entry at that page is the deepest/latest heading on that page.
        var lo = 0
        var hi = navIndexByPage.count
        while lo < hi {
            let mid = lo + (hi - lo) / 2
            if navIndexByPage[mid].pageIndex <= pageIndex {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        guard lo > 0 else { return nil }
        return navIndexByPage[lo - 1].id
    }

    func activeAncestorSet(forActiveID activeID: String?) -> Set<String> {
        guard let id = activeID, let list = ancestorsByID[id] else { return [] }
        return Set(list)
    }

    /// Suggested human-friendly bookmark title for the given 0-based page.
    func bestTitleForPage(_ pageIndex: Int) -> String {
        if let id = activeNodeID(forPage: pageIndex),
           let node = nodeByID[id],
           !node.title.isEmpty {
            return node.title
        }
        let safePage1 = pageIndex < Int.max ? pageIndex + 1 : Int.max
        return "Page \(safePage1)"
    }

    // -----------------------------------------------------------------------
    // Flattened Visible Rows (Memoized for 120 FPS Scrolling / Page Turns)
    // -----------------------------------------------------------------------

    func visibleEntries(filterQuery: String) -> OutlineFilterResult {
        let trimmed = filterQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        if let key = cachedVisibleKey,
           key.revision == revision,
           key.query == trimmed,
           ( !trimmed.isEmpty || key.expanded == expandedIDs ) {
            return cachedVisibleResult
        }

        let result: OutlineFilterResult
        if trimmed.isEmpty {
            var out: [FlattenedOutlineEntry] = []
            out.reserveCapacity(min(totalNodeCount, 256))
            appendExpanded(nodes: roots, ancestors: [], into: &out)
            result = OutlineFilterResult(entries: out, matchCount: 0)
        } else {
            var out: [FlattenedOutlineEntry] = []
            var matches = 0
            _ = appendFiltered(nodes: roots, ancestors: [], query: trimmed, into: &out, matchCount: &matches)
            result = OutlineFilterResult(entries: out, matchCount: matches)
        }

        cachedVisibleKey = (revision: revision, expanded: trimmed.isEmpty ? expandedIDs : [], query: trimmed)
        cachedVisibleResult = result
        return result
    }

    private func invalidateVisibleCache() {
        cachedVisibleKey = nil
    }

    private func appendExpanded(
        nodes: [OutlineNode],
        ancestors: [String],
        into out: inout [FlattenedOutlineEntry]
    ) {
        for node in nodes {
            out.append(
                FlattenedOutlineEntry(
                    node: node,
                    ancestorIDs: ancestors,
                    isDirectMatch: false,
                    isAutoExpandedForFilter: false
                )
            )
            if node.hasChildren && expandedIDs.contains(node.id) {
                var nextAnc = ancestors
                nextAnc.append(node.id)
                appendExpanded(nodes: node.children, ancestors: nextAnc, into: &out)
            }
        }
    }

    @discardableResult
    private func appendFiltered(
        nodes: [OutlineNode],
        ancestors: [String],
        query: String,
        into out: inout [FlattenedOutlineEntry],
        matchCount: inout Int
    ) -> Bool {
        var anyHit = false
        for node in nodes {
            let directHit = Self.matches(title: node.title, pageIndex: node.effectivePageIndex, query: query)
            var childOut: [FlattenedOutlineEntry] = []
            var childAnc = ancestors
            childAnc.append(node.id)
            let descendantHit = appendFiltered(
                nodes: node.children,
                ancestors: childAnc,
                query: query,
                into: &childOut,
                matchCount: &matchCount
            )
            if directHit {
                matchCount += 1
            }
            if directHit || descendantHit {
                anyHit = true
                out.append(
                    FlattenedOutlineEntry(
                        node: node,
                        ancestorIDs: ancestors,
                        isDirectMatch: directHit,
                        isAutoExpandedForFilter: descendantHit && node.hasChildren
                    )
                )
                if descendantHit {
                    out.append(contentsOf: childOut)
                }
            }
        }
        return anyHit
    }

    static func matches(title: String, pageIndex: Int?, query: String) -> Bool {
        if title.range(of: query, options: [.caseInsensitive, .diacriticInsensitive]) != nil {
            return true
        }
        if let p = pageIndex, p >= 0, p < Int.max {
            let pageStr = "\(p + 1)"
            let lowerQ = query.lowercased()
            if query == pageStr || lowerQ == "p.\(pageStr)" || lowerQ == "p \(pageStr)" || lowerQ == "p. \(pageStr)" {
                return true
            }
        }
        return false
    }

    // -----------------------------------------------------------------------
    // Internal Cache & Index Maintenance
    // -----------------------------------------------------------------------

    private func makeCacheKey(
        documentID: String,
        pdfURL: URL?,
        mtime: TimeInterval?,
        size: UInt64?,
        pageCount: Int
    ) -> String {
        let pathPart = pdfURL?.standardizedFileURL.path ?? ""
        let revPart = "\(mtime ?? -1):\(size ?? 0)"
        return "\(documentID)|\(pathPart)|\(revPart)|\(pageCount)"
    }

    private func insertIntoCache(key: String, payload: OutlineCachePayload) {
        if cache[key] == nil {
            cacheOrder.append(key)
        }
        cache[key] = payload
        while cacheOrder.count > Self.maxCachedDocuments {
            let oldest = cacheOrder.removeFirst()
            cache.removeValue(forKey: oldest)
        }
    }

    private func applyPayload(_ payload: OutlineCachePayload, forDocumentID docID: String, initialPageIndex: Int) {
        roots = payload.roots
        totalNodeCount = payload.totalNodeCount
        sourceKind = payload.sourceKind
        wasTruncated = payload.wasTruncated
        rebuildIndices()

        if let saved = savedExpandedByDocID[docID] {
            expandedIDs = saved.intersection(branchIDs)
        } else {
            expandedIDs = computeInitialExpandedIDs(initialPageIndex: initialPageIndex)
        }
        if let activeID = activeNodeID(forPage: initialPageIndex) {
            expandAncestors(of: activeID)
        }
        revision &+= 1
        invalidateVisibleCache()
        persistExpandedSnapshot()
    }

    private func persistExpandedSnapshot() {
        guard let docID = documentID else { return }
        savedExpandedByDocID[docID] = expandedIDs
        if savedExpandedByDocID.count > Self.maxCachedDocuments * 2 {
            for key in savedExpandedByDocID.keys where key != docID {
                savedExpandedByDocID.removeValue(forKey: key)
                if savedExpandedByDocID.count <= Self.maxCachedDocuments { break }
            }
        }
    }

    private func rebuildIndices() {
        navIndexByPage.removeAll(keepingCapacity: true)
        ancestorsByID.removeAll(keepingCapacity: true)
        nodeByID.removeAll(keepingCapacity: true)
        branchIDs.removeAll(keepingCapacity: true)

        var ordinal = 0
        func walk(_ nodes: [OutlineNode], ancestors: [String]) {
            for node in nodes {
                nodeByID[node.id] = node
                ancestorsByID[node.id] = ancestors
                if node.hasChildren {
                    branchIDs.insert(node.id)
                }
                if let p = node.effectivePageIndex {
                    navIndexByPage.append((pageIndex: p, ordinal: ordinal, id: node.id, title: node.title))
                    ordinal += 1
                }
                if !node.children.isEmpty {
                    var next = ancestors
                    next.append(node.id)
                    walk(node.children, ancestors: next)
                }
            }
        }
        walk(roots, ancestors: [])
        navIndexByPage.sort { lhs, rhs in
            if lhs.pageIndex != rhs.pageIndex { return lhs.pageIndex < rhs.pageIndex }
            return lhs.ordinal < rhs.ordinal
        }
    }

    private func computeInitialExpandedIDs(initialPageIndex: Int) -> Set<String> {
        var result: Set<String> = []
        let topBranches = roots.filter { $0.hasChildren }
        guard !topBranches.isEmpty else { return result }

        // Symmetrical expansion policy:
        // - Part -> Chapter books (e.g. 4 Parts with <= 45 total depth-1 chapters): open all Parts.
        // - Flat-chapter books where every chapter has many subsections (> 45 depth-1 rows):
        //   keep top-level chapters collapsed except the active page's chapter so the index opens clean & scannable.
        let openHintBranches = topBranches.filter { $0.isInitiallyOpen }
        let openHintChildren = openHintBranches.reduce(0) { $0 + $1.children.count }
        let allTopChildren = topBranches.reduce(0) { $0 + $1.children.count }

        if !openHintBranches.isEmpty && openHintChildren <= 45 {
            for root in openHintBranches {
                result.insert(root.id)
            }
        } else if openHintBranches.isEmpty && allTopChildren <= 45 {
            for root in topBranches {
                result.insert(root.id)
            }
        }

        // Always expand the branch containing the current reading page.
        if let activeID = activeNodeID(forPage: initialPageIndex) {
            if let ancestors = ancestorsByID[activeID] {
                for aid in ancestors where branchIDs.contains(aid) {
                    result.insert(aid)
                }
            }
            if branchIDs.contains(activeID),
               let activeNode = nodeByID[activeID],
               activeNode.depth == 0,
               activeNode.children.count <= 24 {
                result.insert(activeID)
            }
        }
        return result
    }

    // -----------------------------------------------------------------------
    // Single-Open TOCTOU-Free Verified PDF Mapping + Iterative Outline Walk
    // -----------------------------------------------------------------------

    /// Opens the PDF once with `O_RDONLY | O_NONBLOCK`, verifies `S_IFREG` and size cap via `fstat`,
    /// reads a bounded immutable snapshot into memory, and constructs `PDFDocument(data:)`.
    /// Prevents FIFO hangs, URL TOCTOU races, and `SIGBUS` if the source file is truncated in place.
    private static func openVerifiedPDFDocument(at url: URL, isCancelled: () -> Bool) -> PDFDocument? {
        let fd = Darwin.open(url.path, O_RDONLY | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        defer { Darwin.close(fd) }

        var st = stat()
        guard fstat(fd, &st) == 0 else { return nil }
        let isRegular = (st.st_mode & S_IFMT) == S_IFREG
        guard isRegular, st.st_size > 0, UInt64(st.st_size) <= maxPDFBytes else {
            return nil
        }

        let expectedSize = Int(st.st_size)
        var data = Data()
        data.reserveCapacity(expectedSize)
        var buf = [UInt8](repeating: 0, count: 1024 * 1024)
        while data.count < Int(maxPDFBytes) {
            if isCancelled() { return nil }
            let n = buf.withUnsafeMutableBytes { raw -> ssize_t in
                Darwin.read(fd, raw.baseAddress, raw.count)
            }
            if n > 0 {
                let remaining = Int(maxPDFBytes) - data.count
                let take = min(n, remaining)
                data.append(contentsOf: buf[0..<take])
                if n > remaining {
                    return nil // File grew past cap during read.
                }
            } else if n == 0 {
                break
            } else if errno == EINTR {
                continue
            } else {
                return nil
            }
        }
        guard !data.isEmpty, !isCancelled() else { return nil }
        return PDFDocument(data: data)
    }

    private final class MutableOutlineBuilder {
        let id: String
        let title: String
        let pageIndex: Int?
        let yFrac: Double?
        let depth: Int
        let isInitiallyOpen: Bool
        var children: [MutableOutlineBuilder] = []

        init(id: String, title: String, pageIndex: Int?, yFrac: Double?, depth: Int, isInitiallyOpen: Bool) {
            self.id = id
            self.title = title
            self.pageIndex = pageIndex
            self.yFrac = yFrac
            self.depth = depth
            self.isInitiallyOpen = isInitiallyOpen
        }

        func freeze(count: inout Int) -> OutlineNode? {
            var frozenChildren: [OutlineNode] = []
            if !children.isEmpty {
                frozenChildren.reserveCapacity(children.count)
                for c in children {
                    if let fc = c.freeze(count: &count) {
                        frozenChildren.append(fc)
                    }
                }
            }
            let effectivePage = pageIndex ?? frozenChildren.compactMap(\.effectivePageIndex).first
            if effectivePage == nil && frozenChildren.isEmpty {
                return nil
            }
            count += 1
            return OutlineNode(
                id: id,
                title: title,
                pageIndex: pageIndex,
                effectivePageIndex: effectivePage,
                yFrac: yFrac,
                depth: depth,
                isInitiallyOpen: isInitiallyOpen,
                children: frozenChildren
            )
        }
    }

    private struct WalkFrame {
        let parent: PDFOutline
        let builderParent: MutableOutlineBuilder? // nil => top-level roots
        let logicalDepth: Int
        let rawDepth: Int
        let totalChildren: Int
        var nextChildIndex: Int
    }

    fileprivate static func extractOutline(
        pdfURL: URL?,
        pageCount: Int,
        fallbackChapters: [ChapterItem],
        pageTextProvider: ((Int) -> String)? = nil,
        isCancelled: () -> Bool = { false }
    ) -> OutlineCachePayload {
        if let url = pdfURL, !isCancelled() {
            if let doc = openVerifiedPDFDocument(at: url, isCancelled: isCancelled),
               !isCancelled(),
               let outlineRoot = doc.outlineRoot,
               outlineRoot.numberOfChildren > 0 {
                let effectivePages = pageCount > 0 ? pageCount : doc.pageCount
                let walked = walkPDFOutlineIteratively(
                    outlineRoot: outlineRoot,
                    doc: doc,
                    pageCount: effectivePages,
                    pageTextProvider: pageTextProvider,
                    isCancelled: isCancelled
                )
                if !walked.roots.isEmpty {
                    return walked
                }
            }
        }

        if isCancelled() {
            return OutlineCachePayload(roots: [], sourceKind: .none, totalNodeCount: 0, wasTruncated: false)
        }

        let fallback = buildFallbackOutline(from: fallbackChapters, pageCount: pageCount)
        if !fallback.roots.isEmpty {
            return fallback
        }
        return OutlineCachePayload(roots: [], sourceKind: .none, totalNodeCount: 0, wasTruncated: false)
    }

    /// Strict iterative DFS with non-refundable edge-visit, raw-depth, and emitted-node budgets.
    /// When `pageTextProvider` is provided, conservatively auto-heals off-by-one widow/orphan
    /// PDF destinations (where the heading moved to the top of page `N+1` while `/Dest` stayed on `N`).
    private static func walkPDFOutlineIteratively(
        outlineRoot: PDFOutline,
        doc: PDFDocument,
        pageCount: Int,
        pageTextProvider: ((Int) -> String)?,
        isCancelled: () -> Bool
    ) -> OutlineCachePayload {
        var visited = Set<ObjectIdentifier>()
        visited.insert(ObjectIdentifier(outlineRoot))
        var normPageCache: [Int: String] = [:]

        func normalizedPageText(_ pageIdx: Int) -> String {
            if let cached = normPageCache[pageIdx] { return cached }
            guard let provider = pageTextProvider, pageIdx >= 0, pageIdx < pageCount else {
                normPageCache[pageIdx] = ""
                return ""
            }
            let norm = normalizeForTextMatch(provider(pageIdx))
            normPageCache[pageIdx] = norm
            return norm
        }

        var rootBuilders: [MutableOutlineBuilder] = []
        var stack: [WalkFrame] = [
            WalkFrame(
                parent: outlineRoot,
                builderParent: nil,
                logicalDepth: 0,
                rawDepth: 0,
                totalChildren: outlineRoot.numberOfChildren,
                nextChildIndex: 0
            )
        ]

        var visitCount = 0
        var emittedBudgetUsed = 0
        var nextID = 0
        var truncated = false

        while !stack.isEmpty {
            if (visitCount & 63) == 0 && isCancelled() {
                return OutlineCachePayload(roots: [], sourceKind: .none, totalNodeCount: 0, wasTruncated: false)
            }

            let topIdx = stack.count - 1
            if stack[topIdx].nextChildIndex >= stack[topIdx].totalChildren {
                stack.removeLast()
                continue
            }

            if visitCount >= maxVisitBudget || emittedBudgetUsed >= maxNodes {
                truncated = true
                break
            }

            let childIdx = stack[topIdx].nextChildIndex
            stack[topIdx].nextChildIndex += 1
            visitCount += 1

            let frame = stack[topIdx]
            guard let child = frame.parent.child(at: childIdx) else { continue }
            let oid = ObjectIdentifier(child)
            if visited.contains(oid) {
                continue // Defeat cyclic /Outlines graphs.
            }
            visited.insert(oid)

            let cleanedTitle = sanitizeTitle(child.label)
            let childCount = child.numberOfChildren

            if cleanedTitle.isEmpty {
                // Anonymous wrapper: lift children while still incrementing rawDepth to defeat unbounded nesting.
                if childCount > 0 && frame.rawDepth + 1 < maxRawDepth {
                    stack.append(
                        WalkFrame(
                            parent: child,
                            builderParent: frame.builderParent,
                            logicalDepth: frame.logicalDepth,
                            rawDepth: frame.rawDepth + 1,
                            totalChildren: childCount,
                            nextChildIndex: 0
                        )
                    )
                } else if childCount > 0 {
                    truncated = true
                }
                continue
            }

            var destInfo = resolveDestination(for: child, in: doc, pageCount: pageCount)
            if pageTextProvider != nil,
               let pIdx = destInfo.pageIndex,
               pIdx >= 0,
               pIdx + 1 < pageCount {
                let healed = healOffByOneDestination(
                    title: cleanedTitle,
                    pageIndex: pIdx,
                    normalizedPageText: normalizedPageText
                )
                if healed != pIdx {
                    destInfo = (healed, nil)
                }
            }
            let nodeID = "n\(nextID)"
            nextID += 1
            emittedBudgetUsed += 1

            let builder = MutableOutlineBuilder(
                id: nodeID,
                title: cleanedTitle,
                pageIndex: destInfo.pageIndex,
                yFrac: destInfo.yFrac,
                depth: frame.logicalDepth,
                isInitiallyOpen: child.isOpen
            )
            if let parentBuilder = frame.builderParent {
                parentBuilder.children.append(builder)
            } else {
                rootBuilders.append(builder)
            }

            if childCount > 0 {
                if frame.logicalDepth + 1 < maxDepth && frame.rawDepth + 1 < maxRawDepth {
                    stack.append(
                        WalkFrame(
                            parent: child,
                            builderParent: builder,
                            logicalDepth: frame.logicalDepth + 1,
                            rawDepth: frame.rawDepth + 1,
                            totalChildren: childCount,
                            nextChildIndex: 0
                        )
                    )
                } else {
                    truncated = true
                }
            }
        }

        if isCancelled() {
            return OutlineCachePayload(roots: [], sourceKind: .none, totalNodeCount: 0, wasTruncated: false)
        }

        var finalCount = 0
        var frozenRoots: [OutlineNode] = []
        frozenRoots.reserveCapacity(rootBuilders.count)
        for rb in rootBuilders {
            if let frozen = rb.freeze(count: &finalCount) {
                frozenRoots.append(frozen)
            }
        }

        return OutlineCachePayload(
            roots: frozenRoots,
            sourceKind: frozenRoots.isEmpty ? .none : .pdfOutline,
            totalNodeCount: finalCount,
            wasTruncated: truncated
        )
    }

    private static func healOffByOneDestination(
        title: String,
        pageIndex: Int,
        normalizedPageText: (Int) -> String
    ) -> Int {
        let full = normalizeForTextMatch(title)
        guard full.count >= 6 else { return pageIndex }
        var queries: [String] = [full]
        if let stripped = stripLeadingOutlinePrefix(full), stripped != full, stripped.count >= 6 {
            queries.append(stripped)
        }

        let curText = normalizedPageText(pageIndex)
        guard !curText.isEmpty else { return pageIndex }
        for q in queries {
            if findWordBoundedRange(of: q, in: curText) != nil {
                return pageIndex
            }
        }

        let nextText = normalizedPageText(pageIndex + 1)
        guard !nextText.isEmpty else { return pageIndex }
        let upperBoundChars = max(160, (nextText.count * 65) / 100)
        for q in queries {
            if let r = findWordBoundedRange(of: q, in: nextText) {
                let offset = nextText.distance(from: nextText.startIndex, to: r.lowerBound)
                if offset <= upperBoundChars {
                    return pageIndex + 1
                }
            }
        }
        return pageIndex
    }

    private static func findWordBoundedRange(of needle: String, in haystack: String) -> Range<String.Index>? {
        var searchStart = haystack.startIndex
        while searchStart < haystack.endIndex,
              let r = haystack.range(of: needle, range: searchStart..<haystack.endIndex),
              r.upperBound > searchStart {
            let leftOK = (r.lowerBound == haystack.startIndex)
                || (haystack[haystack.index(before: r.lowerBound)] == " ")
            let rightOK = (r.upperBound == haystack.endIndex)
                || (haystack[r.upperBound] == " ")
            if leftOK && rightOK {
                return r
            }
            searchStart = r.upperBound
        }
        return nil
    }

    private static func normalizeForTextMatch(_ raw: String) -> String {
        let folded = raw
            .precomposedStringWithCompatibilityMapping
            .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
        var out: [Character] = []
        out.reserveCapacity(min(folded.count, 4096))
        var prevSpace = true
        for ch in folded {
            if ch.isLetter || ch.isNumber {
                out.append(ch)
                prevSpace = false
            } else if !prevSpace {
                out.append(" ")
                prevSpace = true
            }
        }
        while out.last == " " { out.removeLast() }
        return String(out)
    }

    private static func stripLeadingOutlinePrefix(_ normalized: String) -> String? {
        let tokens = normalized.split(separator: " ")
        guard tokens.count >= 2 else { return nil }
        var idx = 0
        if tokens[idx] == "chapter" || tokens[idx] == "capitulo" || tokens[idx] == "part" || tokens[idx] == "parte" || tokens[idx] == "section" {
            idx += 1
        }
        var consumedNumber = false
        while idx < tokens.count && tokens[idx].allSatisfy({ $0.isNumber }) {
            idx += 1
            consumedNumber = true
        }
        if !consumedNumber && idx == 0 {
            let first = tokens[0]
            if first.count <= 4 && first.allSatisfy({ $0 == "i" || $0 == "v" || $0 == "x" }) {
                idx = 1
            }
        }
        guard idx > 0 && idx < tokens.count else { return nil }
        return tokens[idx...].joined(separator: " ")
    }

    private static func resolveDestination(
        for outline: PDFOutline,
        in doc: PDFDocument,
        pageCount: Int
    ) -> (pageIndex: Int?, yFrac: Double?) {
        let dest: PDFDestination?
        if let direct = outline.destination {
            dest = direct
        } else if let goTo = outline.action as? PDFActionGoTo {
            dest = goTo.destination
        } else {
            dest = nil
        }

        guard let d = dest, let page = d.page else {
            return (nil, nil)
        }
        let idx = doc.index(for: page)
        guard idx != NSNotFound, idx >= 0, (pageCount <= 0 || idx < pageCount) else {
            return (nil, nil)
        }

        let pt = d.point
        var yFrac: Double? = nil
        let unspecified = CGFloat(kPDFDestinationUnspecifiedValue)
        if page.rotation == 0 && pt.y.isFinite && pt.y != unspecified && abs(pt.y) < 1_000_000 {
            let crop = page.bounds(for: .cropBox)
            if crop.height > 1.0 && pt.y >= crop.minY - 12.0 && pt.y <= crop.maxY + 12.0 {
                let rawTop = Double((crop.maxY - pt.y) / crop.height)
                if rawTop.isFinite {
                    yFrac = min(1.0, max(0.0, rawTop))
                }
            }
        }
        return (idx, yFrac)
    }

    static func sanitizeTitle(_ raw: String?) -> String {
        guard let raw = raw, !raw.isEmpty else { return "" }
        var scalars: [UnicodeScalar] = []
        scalars.reserveCapacity(min(raw.unicodeScalars.count, maxTitleLength))
        var prevSpace = true
        var scanned = 0
        for sc in raw.unicodeScalars {
            scanned += 1
            if scanned > maxRawTitleScalars { break }
            if CharacterSet.controlCharacters.contains(sc) || CharacterSet.whitespacesAndNewlines.contains(sc) {
                if !prevSpace {
                    scalars.append(" ")
                    prevSpace = true
                }
            } else {
                scalars.append(sc)
                prevSpace = false
            }
            if scalars.count >= maxTitleLength { break }
        }
        while scalars.last == " " {
            scalars.removeLast()
        }
        return String(String.UnicodeScalarView(scalars))
    }

    fileprivate static func buildFallbackOutline(
        from chapters: [ChapterItem],
        pageCount: Int
    ) -> OutlineCachePayload {
        guard chapters.count >= 2 else {
            return OutlineCachePayload(roots: [], sourceKind: .none, totalNodeCount: 0, wasTruncated: false)
        }

        let hasParts = chapters.contains { !$0.partTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        var total = 0
        var truncated = false

        if !hasParts {
            var roots: [OutlineNode] = []
            for (idx, ch) in chapters.enumerated() {
                if total >= maxNodes {
                    truncated = true
                    break
                }
                let title = sanitizeTitle(ch.title)
                guard !title.isEmpty else { continue }
                let page = pageCount > 0 ? max(0, min(ch.firstPage, pageCount - 1)) : max(0, ch.firstPage)
                roots.append(
                    OutlineNode(
                        id: "fb\(idx)",
                        title: title,
                        pageIndex: page,
                        effectivePageIndex: page,
                        yFrac: nil,
                        depth: 0,
                        isInitiallyOpen: false,
                        children: []
                    )
                )
                total += 1
            }
            return OutlineCachePayload(
                roots: roots,
                sourceKind: roots.isEmpty ? .none : .chaptersFallback,
                totalNodeCount: total,
                wasTruncated: truncated
            )
        }

        var roots: [OutlineNode] = []
        var i = 0
        while i < chapters.count {
            if total >= maxNodes {
                truncated = true
                break
            }
            let partLabel = sanitizeTitle(chapters[i].partTitle)
            if partLabel.isEmpty {
                let ch = chapters[i]
                let title = sanitizeTitle(ch.title)
                if !title.isEmpty {
                    let page = pageCount > 0 ? max(0, min(ch.firstPage, pageCount - 1)) : max(0, ch.firstPage)
                    roots.append(
                        OutlineNode(
                            id: "fb\(roots.count)",
                            title: title,
                            pageIndex: page,
                            effectivePageIndex: page,
                            yFrac: nil,
                            depth: 0,
                            isInitiallyOpen: false,
                            children: []
                        )
                    )
                    total += 1
                }
                i += 1
                continue
            }

            let partKey = chapters[i].partIndex
            let partNodeID = "fb\(roots.count)"
            var children: [OutlineNode] = []
            // Reserve 1 slot for the Part container itself.
            while i < chapters.count && chapters[i].partIndex == partKey && sanitizeTitle(chapters[i].partTitle) == partLabel {
                if total + 1 + children.count >= maxNodes {
                    truncated = true
                    break
                }
                let ch = chapters[i]
                let title = sanitizeTitle(ch.title)
                if !title.isEmpty {
                    let page = pageCount > 0 ? max(0, min(ch.firstPage, pageCount - 1)) : max(0, ch.firstPage)
                    children.append(
                        OutlineNode(
                            id: "\(partNodeID).\(children.count)",
                            title: title,
                            pageIndex: page,
                            effectivePageIndex: page,
                            yFrac: nil,
                            depth: 1,
                            isInitiallyOpen: false,
                            children: []
                        )
                    )
                }
                i += 1
            }

            if !children.isEmpty {
                let firstPage = children.first?.effectivePageIndex
                roots.append(
                    OutlineNode(
                        id: partNodeID,
                        title: partLabel,
                        pageIndex: firstPage,
                        effectivePageIndex: firstPage,
                        yFrac: nil,
                        depth: 0,
                        isInitiallyOpen: true,
                        children: children
                    )
                )
                total += 1 + children.count
            }
            if truncated { break }
        }
        return OutlineCachePayload(
            roots: roots,
            sourceKind: roots.isEmpty ? .none : .chaptersFallback,
            totalNodeCount: total,
            wasTruncated: truncated
        )
    }
}
