import Combine
import Foundation

// ---------------------------------------------------------------------------
// App Screen Mode & Library Data Model (Pure, Testable, Isolated from 12 Hz Telemetry)
// ---------------------------------------------------------------------------

enum AppScreenMode: Equatable {
    case library
    case reader
}

enum LibraryScope: Hashable {
    case all
    case inbox
    case workspace(String)

    var rawValue: String {
        switch self {
        case .all: return "all"
        case .inbox: return "inbox"
        case .workspace(let id): return "ws:\(id)"
        }
    }

    static func from(raw: String?, validWorkspaceIDs: Set<String>) -> LibraryScope {
        guard let raw = raw else { return .all }
        if raw == "all" { return .all }
        if raw == "inbox" { return .inbox }
        if raw.hasPrefix("ws:") {
            let id = String(raw.dropFirst(3))
            if validWorkspaceIDs.contains(id) {
                return .workspace(id)
            }
        }
        return .all
    }
}

enum LibraryFormatFilter: String, Equatable, CaseIterable {
    case any
    case pdf
    case epub

    var label: String {
        switch self {
        case .any: return "All formats"
        case .pdf: return "PDF"
        case .epub: return "EPUB"
        }
    }
}

enum LibraryStatusFilter: String, Equatable, CaseIterable {
    case any
    case notStarted
    case inProgress
    case finished
    case missing

    var label: String {
        switch self {
        case .any: return "Any status"
        case .notStarted: return "Not started"
        case .inProgress: return "In progress"
        case .finished: return "Finished"
        case .missing: return "Missing"
        }
    }
}

struct LibraryQuery: Equatable {
    static let maxActiveTags: Int = 8
    static let maxTextLength: Int = 256

    var scope: LibraryScope = .all
    var tagKeys: [String] = []
    var text: String = ""
    var format: LibraryFormatFilter = .any
    var status: LibraryStatusFilter = .any

    var hasActiveFilters: Bool {
        !tagKeys.isEmpty || format != .any || status != .any || !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}

struct TagCountItem: Identifiable, Equatable {
    let key: String
    let display: String
    let count: Int

    var id: String { key }
}

struct LibraryRow: Identifiable, Equatable {
    let id: String
    let doc: LibraryDocument
    let title: String
    let tags: [String]
    let tagKeys: [String]
    let workspaceIDs: [String]
    let workspaceNames: [String]
    let pageCount: Int?
    let pagesCompactText: String?
    let progressFraction: Double?
    let progressPercentText: String?
    let isStarted: Bool
    let isFinished: Bool
    let isAvailable: Bool
    let isIndexing: Bool
    let isPendingOpen: Bool
    let isMounted: Bool
    let isEpub: Bool
    let formatLabel: String
    let relativeDateText: String
    let fullDateText: String
    let cardMetaText: String
    let fileNameText: String
    let shortPathText: String
    let statusBarText: String
    let accessibilityLabel: String
    let coverRevisionKey: String
}

// ---------------------------------------------------------------------------
// Fast Deterministic Fuzzy Matcher (Cached Keys + #tag Parsing + OSA Typo Distance)
// ---------------------------------------------------------------------------

enum FuzzyMatcher {
    struct IndexedField {
        let rawNormalized: String
        let chars: [Character]
        let words: [[Character]]
        let wordStrings: [String]
        let initials: [Character]
        let weight: Double
    }

    struct DocumentIndex {
        let signature: String
        let fields: [IndexedField]
        let tagKeys: Set<String>
    }

    struct ParsedQuery {
        let inlineTagKeys: [String]
        let unresolvedInlineTag: Bool
        let textTokens: [[Character]]
        let textTokenStrings: [String]
    }

    static func normalize(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    static func buildField(_ raw: String, weight: Double) -> IndexedField? {
        let norm = normalize(raw).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !norm.isEmpty else { return nil }
        let chars = Array(norm)
        var words: [[Character]] = []
        var wordStrings: [String] = []
        var initials: [Character] = []
        var current: [Character] = []
        current.reserveCapacity(16)

        for ch in chars {
            if ch.isLetter || ch.isNumber {
                current.append(ch)
            } else if !current.isEmpty {
                words.append(current)
                wordStrings.append(String(current))
                initials.append(current[0])
                current.removeAll(keepingCapacity: true)
            }
        }
        if !current.isEmpty {
            words.append(current)
            wordStrings.append(String(current))
            initials.append(current[0])
        }

        return IndexedField(
            rawNormalized: norm,
            chars: chars,
            words: words,
            wordStrings: wordStrings,
            initials: initials,
            weight: weight
        )
    }

    static func makeDocumentIndex(
        doc: LibraryDocument,
        sanitizedTags: [String],
        workspaceNames: [String],
        signature: String
    ) -> DocumentIndex {
        var fields: [IndexedField] = []
        fields.reserveCapacity(2 + sanitizedTags.count + workspaceNames.count)
        if let tf = buildField(doc.title, weight: 1.0) {
            fields.append(tf)
        }
        for t in sanitizedTags {
            if let f = buildField(t, weight: 0.9) {
                fields.append(f)
            }
        }
        for ws in workspaceNames {
            if let f = buildField(ws, weight: 0.6) {
                fields.append(f)
            }
        }
        if let path = doc.sourcePath ?? doc.pdfPath ?? doc.boardPath {
            let stem = URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
            if let f = buildField(stem, weight: 0.5) {
                fields.append(f)
            }
        }
        let keys = Set(sanitizedTags.map { WorkspaceStore.tagKey($0) })
        return DocumentIndex(signature: signature, fields: fields, tagKeys: keys)
    }

    static func parseQuery(_ raw: String, knownTagKeys: [String]) -> ParsedQuery {
        let capped = String(raw.prefix(LibraryQuery.maxTextLength))
        let parts = capped.split(whereSeparator: { $0.isWhitespace }).prefix(8)
        var inlineTags: [String] = []
        var unresolved = false
        var textTokens: [[Character]] = []
        var textStrings: [String] = []

        for sub in parts {
            let tokenStr = String(sub.prefix(64))
            if tokenStr.hasPrefix("#") && tokenStr.count > 1 {
                let rawTag = String(tokenStr.dropFirst())
                let key = WorkspaceStore.tagKey(rawTag)
                if knownTagKeys.contains(key) {
                    if !inlineTags.contains(key) { inlineTags.append(key) }
                } else {
                    let prefixMatches = knownTagKeys.filter { $0.hasPrefix(key) }
                    if prefixMatches.count == 1, let only = prefixMatches.first {
                        if !inlineTags.contains(only) { inlineTags.append(only) }
                    } else if prefixMatches.isEmpty {
                        unresolved = true
                    } else {
                        // Ambiguous prefix: still require matching at least via text token or tag prefix.
                        let norm = normalize(rawTag)
                        if !norm.isEmpty {
                            textTokens.append(Array(norm))
                            textStrings.append(norm)
                        }
                    }
                }
            } else {
                let norm = normalize(tokenStr)
                if !norm.isEmpty {
                    textTokens.append(Array(norm))
                    textStrings.append(norm)
                }
            }
        }
        return ParsedQuery(
            inlineTagKeys: inlineTags,
            unresolvedInlineTag: unresolved,
            textTokens: textTokens,
            textTokenStrings: textStrings
        )
    }

    /// Returns nil if the document fails to match all tokens, or a strictly positive relevance score.
    static func score(document index: DocumentIndex, query: ParsedQuery) -> Double? {
        if query.unresolvedInlineTag { return nil }
        for tagKey in query.inlineTagKeys {
            if !index.tagKeys.contains(tagKey) { return nil }
        }
        if query.textTokens.isEmpty {
            return 1.0
        }

        var total: Double = 0.0
        for i in 0..<query.textTokens.count {
            let tokChars = query.textTokens[i]
            let tokStr = query.textTokenStrings[i]
            var bestWeighted: Double = 0.0
            for field in index.fields {
                if 120.0 * field.weight <= bestWeighted { continue }
                let minNeeded = bestWeighted / field.weight
                let s = scoreToken(tokChars, tokenString: tokStr, in: field, minScore: minNeeded)
                if s > 0 {
                    let weighted = s * field.weight
                    if weighted > bestWeighted {
                        bestWeighted = weighted
                    }
                }
            }
            guard bestWeighted > 0 else { return nil }
            total += bestWeighted
        }
        return total
    }

    static func scoreToken(_ token: [Character], tokenString: String, in field: IndexedField, minScore: Double = 0.0) -> Double {
        let len = token.count
        guard len > 0, !field.chars.isEmpty else { return 0 }

        // 1. Exact field match
        if field.rawNormalized == tokenString {
            return 120.0
        }
        if minScore >= 100.0 { return 0.0 }

        // 2. Word exact / prefix match
        var bestWordScore: Double = 0.0
        for (idx, wordStr) in field.wordStrings.enumerated() {
            if wordStr == tokenString {
                return 100.0
            }
            if wordStr.hasPrefix(tokenString) {
                let s: Double = (idx == 0) ? 90.0 : 85.0
                if s > bestWordScore { bestWordScore = s }
            }
        }
        if bestWordScore > 0 {
            return bestWordScore
        }
        if minScore >= 70.0 { return 0.0 }

        // 3. Substring match
        if let range = field.rawNormalized.range(of: tokenString) {
            let charOffset = field.rawNormalized.distance(from: field.rawNormalized.startIndex, to: range.lowerBound)
            return 70.0 - Double(min(charOffset, 20)) * 0.5
        }
        if minScore >= 65.0 { return 0.0 }

        // 4. Initials prefix (e.g. "sicp", "ddia")
        if len >= 2 && field.initials.count >= len {
            var match = true
            for i in 0..<len {
                if field.initials[i] != token[i] {
                    match = false
                    break
                }
            }
            if match {
                return 65.0
            }
        }
        if minScore >= 55.0 { return 0.0 }

        // 5. Bounded subsequence match
        if len >= 3, let subScore = subsequenceScore(token: token, in: field.chars) {
            return subScore
        }
        if minScore >= 45.0 { return 0.0 }

        // 6. Typo-tolerant OSA distance on individual words / word prefixes
        if len >= 4 {
            let maxDist = (len >= 8) ? 2 : 1
            var bestTypo: Double = 0.0
            for word in field.words {
                let wLen = word.count
                guard wLen >= max(3, len - maxDist) else { continue }
                let candidate: [Character]
                if wLen > len + 2 {
                    candidate = Array(word.prefix(len))
                } else if abs(wLen - len) <= 2 {
                    candidate = word
                } else {
                    continue
                }
                if let d = osaDistanceBounded(token, candidate, maxDistance: maxDist) {
                    let s = 45.0 - 12.0 * Double(d)
                    if s > bestTypo { bestTypo = s }
                }
            }
            if bestTypo > 0 {
                return bestTypo
            }
        }

        return 0.0
    }

    private static func subsequenceScore(token: [Character], in haystack: [Character]) -> Double? {
        let tLen = token.count
        let hLen = haystack.count
        guard tLen <= hLen else { return nil }

        var ti = 0
        var firstPos = -1
        var lastPos = -1
        var prevMatch = -2
        var boundaryHits = 0
        var consecutivePairs = 0
        var gaps = 0

        for hi in 0..<hLen {
            if haystack[hi] == token[ti] {
                if firstPos < 0 { firstPos = hi }
                if prevMatch >= 0 {
                    let gap = hi - prevMatch - 1
                    if gap == 0 {
                        consecutivePairs += 1
                    } else {
                        gaps += gap
                    }
                }
                if hi == 0 || !(haystack[hi - 1].isLetter || haystack[hi - 1].isNumber) {
                    boundaryHits += 1
                }
                prevMatch = hi
                lastPos = hi
                ti += 1
                if ti == tLen { break }
            }
        }
        guard ti == tLen, firstPos >= 0 else { return nil }
        let span = lastPos - firstPos + 1
        let maxSpan = max(4 * tLen, 12)
        guard span <= maxSpan else { return nil }

        let raw = 16 * tLen + 8 * boundaryHits + 6 * consecutivePairs - min(gaps, 20)
        return Double(min(55, max(1, raw)))
    }

    /// Optimal String Alignment (Damerau-Levenshtein) distance bounded to `maxDistance` (1 or 2).
    static func osaDistanceBounded(_ a: [Character], _ b: [Character], maxDistance: Int) -> Int? {
        let m = a.count
        let n = b.count
        if abs(m - n) > maxDistance { return nil }
        if m == 0 { return n <= maxDistance ? n : nil }
        if n == 0 { return m <= maxDistance ? m : nil }

        let inf = maxDistance + 1
        var prev2 = [Int](repeating: inf, count: n + 1)
        var prev1 = [Int](repeating: inf, count: n + 1)
        var curr = [Int](repeating: inf, count: n + 1)
        for j in 0...n { prev1[j] = j }

        for i in 1...m {
            curr[0] = i
            var rowMin = curr[0]
            for j in 1...n {
                let cost = (a[i - 1] == b[j - 1]) ? 0 : 1
                var val = min(
                    prev1[j] + 1,
                    min(curr[j - 1] + 1, prev1[j - 1] + cost)
                )
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    val = min(val, prev2[j - 2] + 1)
                }
                curr[j] = val
                if val < rowMin { rowMin = val }
            }
            if rowMin > maxDistance { return nil }
            swap(&prev2, &prev1)
            swap(&prev1, &curr)
        }
        return prev1[n] <= maxDistance ? prev1[n] : nil
    }

    static func rankTagSuggestions(
        query: String,
        tags: [TagCountItem],
        excludingKeys: Set<String>
    ) -> [TagCountItem] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let candidates = tags.filter { !excludingKeys.contains($0.key) }
        if trimmed.isEmpty {
            return candidates.sorted { lhs, rhs in
                if lhs.count != rhs.count { return lhs.count > rhs.count }
                return lhs.display.localizedStandardCompare(rhs.display) == .orderedAscending
            }
        }
        let norm = normalize(trimmed.hasPrefix("#") ? String(trimmed.dropFirst()) : trimmed)
        guard !norm.isEmpty else { return candidates }
        let tokChars = Array(norm)
        var scored: [(item: TagCountItem, score: Double)] = []
        for item in candidates {
            guard let field = buildField(item.display, weight: 1.0) else { continue }
            let s = scoreToken(tokChars, tokenString: norm, in: field)
            if s > 0 {
                scored.append((item, s))
            }
        }
        return scored.sorted { lhs, rhs in
            if lhs.score != rhs.score { return lhs.score > rhs.score }
            if lhs.item.count != rhs.item.count { return lhs.item.count > rhs.item.count }
            return lhs.item.display.localizedStandardCompare(rhs.item.display) == .orderedAscending
        }.map(\.item)
    }
}

// ---------------------------------------------------------------------------
// Isolated Hover State (Only the 26 pt Status Bar Observes This)
// ---------------------------------------------------------------------------

final class LibraryHoverState: ObservableObject {
    @Published var hoveredRow: LibraryRow? = nil
}

// ---------------------------------------------------------------------------
// Library Home ViewModel (Active-Gated Recompute, Debounced Store Subscriptions)
// ---------------------------------------------------------------------------

final class LibraryModel: ObservableObject {
    @Published private(set) var rows: [LibraryRow] = []
    @Published private(set) var allDocumentCount: Int = 0
    @Published private(set) var inboxCount: Int = 0
    @Published private(set) var workspaceCounts: [String: Int] = [:]
    @Published private(set) var tagCounts: [TagCountItem] = []

    @Published var query = LibraryQuery()
    @Published var viewMode: LibraryViewMode = .grid
    @Published var sortField: LibrarySortField = .lastOpened
    @Published var sortAscending: Bool = false
    @Published var tagSortMode: TagSortMode = .count
    @Published var tagFilterQuery: String = ""

    @Published var selectedIDs: Set<String> = []
    @Published var cursorID: String? = nil
    @Published var columnCount: Int = 4
    @Published var pendingOpenDocID: String? = nil
    @Published var mountedDocumentID: String? = nil
    @Published var mountedDocumentPage1: Int = 1
    @Published var darkMode: Bool = false
    @Published var isSidebarCollapsed: Bool = false

    @Published var inspectorDocIDs: [String]? = nil
    @Published var renamingDocID: String? = nil
    @Published var confirmRemoveDocIDs: [String]? = nil
    @Published var toastMessage: String? = nil
    @Published var isCreatingWorkspace: Bool = false

    @Published var focusSearchTick: Int = 0
    @Published var focusNewWorkspaceTick: Int = 0
    @Published var scrollToDocID: String? = nil
    @Published private(set) var indexingStatusText: String? = nil
    @Published private(set) var isPersistenceReadOnly: Bool = false

    // Exact editor focus tracking for HojaAppDelegate.handleLibraryKey (non-Published: zero redraw cost).
    var isSearchFieldFocused: Bool = false
    var isInlineSidebarEditing: Bool = false

    let hoverState = LibraryHoverState()
    let workspaceStore: WorkspaceStore

    // Callbacks wired by HojaAppDelegate
    var onOpenDocument: ((String) -> Void)?
    var onResumeReading: (() -> Void)?
    var onToggleTheme: (() -> Void)?
    var onRequestAddDocuments: ((_ scope: LibraryScope, _ activeTagKeys: [String]) -> Void)?
    var onImportDroppedURLs: ((_ urls: [URL], _ targetWorkspaceID: String?, _ applyTagKeys: [String]) -> Void)?

    var isActive: Bool = false {
        didSet {
            if isActive && !oldValue {
                recomputeNow()
            } else if !isActive {
                hoverState.hoveredRow = nil
                inspectorDocIDs = nil
                renamingDocID = nil
            }
        }
    }

    private struct RowCacheKey: Equatable {
        let corpusVersion: UInt64
        let refMinute: Int64
        let isAvailable: Bool
        let isIndexing: Bool
        let isPendingOpen: Bool
        let isMounted: Bool
    }

    private var cancellables: Set<AnyCancellable> = []
    private var searchIndexCache: [String: FuzzyMatcher.DocumentIndex] = [:]
    private var rowCache: [String: (key: RowCacheKey, row: LibraryRow)] = [:]
    private var cachedCorpusVersion: UInt64 = 0
    private var liveCorpusVersion: UInt64 = 1
    private var cachedTagItems: [TagCountItem] = []
    private var cachedCanonicalMap: [String: String] = [:]
    private var cachedKnownTagKeys: [String] = []
    private var cachedWSIDsByDoc: [String: [String]] = [:]
    private var cachedWSNamesByDoc: [String: [String]] = [:]
    private var cachedWSCounts: [String: Int] = [:]
    private var cachedInboxCount: Int = 0
    private var cachedCleanTagsByDoc: [String: (tags: [String], keys: [String])] = [:]
    private var toastHideWork: DispatchWorkItem?
    private let homeDirPath: String

    private static let relativeDateFormatter: RelativeDateTimeFormatter = {
        let f = RelativeDateTimeFormatter()
        f.unitsStyle = .short
        return f
    }()

    private static let mediumDateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .none
        return f
    }()

    init(workspaceStore: WorkspaceStore, coverRevisionProvider: ((LibraryDocument) -> String)? = nil) {
        self.workspaceStore = workspaceStore
        self.coverRevisionProvider = coverRevisionProvider
        self.homeDirPath = FileManager.default.homeDirectoryForCurrentUser.path
        self.isPersistenceReadOnly = workspaceStore.isPersistenceReadOnly

        if let saved = workspaceStore.prefs.library {
            self.viewMode = saved.viewMode
            self.sortField = saved.sortField
            self.sortAscending = saved.sortAscending
            self.tagSortMode = saved.tagSortMode
            let validWS = Set(workspaceStore.workspaces.map(\.id))
            self.query.scope = LibraryScope.from(raw: saved.lastScopeRaw, validWorkspaceIDs: validWS)
        }

        let corpusSignals = Publishers.Merge(
            workspaceStore.$documents.map { _ in () }.eraseToAnyPublisher(),
            workspaceStore.$workspaces.map { _ in () }.eraseToAnyPublisher()
        )
        corpusSignals
            .sink { [weak self] _ in
                self?.liveCorpusVersion &+= 1
            }
            .store(in: &cancellables)

        let storeSignals = Publishers.MergeMany(
            workspaceStore.$documents.map { _ in () }.eraseToAnyPublisher(),
            workspaceStore.$workspaces.map { _ in () }.eraseToAnyPublisher(),
            workspaceStore.$availableDocumentIDs.map { _ in () }.eraseToAnyPublisher(),
            workspaceStore.$indexingDocumentIDs.map { _ in () }.eraseToAnyPublisher()
        )
        storeSignals
            .debounce(for: .milliseconds(60), scheduler: RunLoop.main)
            .sink { [weak self] _ in
                guard let self = self, self.isActive else { return }
                self.recomputeNow()
            }
            .store(in: &cancellables)

        workspaceStore.$indexingStatusText
            .removeDuplicates()
            .sink { [weak self] text in
                self?.indexingStatusText = text
            }
            .store(in: &cancellables)
    }

    private let coverRevisionProvider: ((LibraryDocument) -> String)?

    var isSearchActive: Bool {
        !query.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var sortedSidebarTags: [TagCountItem] {
        let filter = tagFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        let filtered: [TagCountItem]
        if filter.isEmpty {
            filtered = tagCounts
        } else {
            filtered = FuzzyMatcher.rankTagSuggestions(query: filter, tags: tagCounts, excludingKeys: [])
        }
        guard filter.isEmpty else { return filtered }
        switch tagSortMode {
        case .count:
            return filtered.sorted { lhs, rhs in
                if lhs.count != rhs.count { return lhs.count > rhs.count }
                return lhs.display.localizedStandardCompare(rhs.display) == .orderedAscending
            }
        case .alpha:
            return filtered.sorted {
                $0.display.localizedStandardCompare($1.display) == .orderedAscending
            }
        }
    }

    var scopeTitle: String {
        switch query.scope {
        case .all:
            return "All documents"
        case .inbox:
            return "Inbox"
        case .workspace(let wsID):
            return workspaceStore.workspaces.first(where: { $0.id == wsID })?.name ?? "All documents"
        }
    }

    var resumeTargetDocument: LibraryDocument? {
        if let mountedID = mountedDocumentID, let doc = workspaceStore.documents[mountedID] {
            return doc
        }
        if let activeID = workspaceStore.activeDocumentID, let doc = workspaceStore.documents[activeID] {
            return doc
        }
        return nil
    }

    func displayName(forTagKey key: String) -> String {
        tagCounts.first(where: { $0.key == key })?.display ?? key
    }

    // -----------------------------------------------------------------------
    // Query & View Mutations
    // -----------------------------------------------------------------------

    func setScope(_ scope: LibraryScope) {
        if query.scope != scope {
            query.scope = scope
            workspaceStore.updateLibraryPrefs { $0.lastScopeRaw = scope.rawValue }
            recomputeNow()
        }
    }

    func selectTag(key: String, additive: Bool) {
        if additive {
            if let idx = query.tagKeys.firstIndex(of: key) {
                query.tagKeys.remove(at: idx)
            } else if query.tagKeys.count < LibraryQuery.maxActiveTags {
                query.tagKeys.append(key)
            }
        } else {
            if query.tagKeys == [key] {
                query.tagKeys = []
            } else {
                query.tagKeys = [key]
            }
        }
        recomputeNow()
    }

    func removeTagFilter(key: String) {
        query.tagKeys.removeAll { $0 == key }
        recomputeNow()
    }

    func setSearchText(_ text: String) {
        let capped = String(text.prefix(LibraryQuery.maxTextLength))
        if query.text != capped {
            query.text = capped
            recomputeNow()
        }
    }

    func setFormatFilter(_ format: LibraryFormatFilter) {
        if query.format != format {
            query.format = format
            recomputeNow()
        }
    }

    func setStatusFilter(_ status: LibraryStatusFilter) {
        if query.status != status {
            query.status = status
            recomputeNow()
        }
    }

    func resetFilters() {
        query.tagKeys = []
        query.text = ""
        query.format = .any
        query.status = .any
        recomputeNow()
    }

    func setViewMode(_ mode: LibraryViewMode) {
        guard viewMode != mode else { return }
        viewMode = mode
        workspaceStore.updateLibraryPrefs { $0.viewMode = mode }
    }

    func setSortField(_ field: LibrarySortField) {
        if sortField == field {
            sortAscending.toggle()
        } else {
            sortField = field
            sortAscending = (field == .title)
        }
        workspaceStore.updateLibraryPrefs {
            $0.sortField = sortField
            $0.sortAscending = sortAscending
        }
        recomputeNow()
    }

    func toggleSortDirection() {
        sortAscending.toggle()
        workspaceStore.updateLibraryPrefs { $0.sortAscending = sortAscending }
        recomputeNow()
    }

    func toggleTagSortMode() {
        tagSortMode = (tagSortMode == .count) ? .alpha : .count
        workspaceStore.updateLibraryPrefs { $0.tagSortMode = tagSortMode }
    }

    // -----------------------------------------------------------------------
    // Selection, Cursor Navigation & Inspector
    // -----------------------------------------------------------------------

    func handleCardClick(docID: String, commandHeld: Bool, shiftHeld: Bool) {
        if commandHeld {
            if selectedIDs.contains(docID) {
                selectedIDs.remove(docID)
            } else {
                selectedIDs.insert(docID)
            }
            cursorID = docID
            return
        }
        if shiftHeld, let anchorID = cursorID,
           let aIdx = rows.firstIndex(where: { $0.id == anchorID }),
           let bIdx = rows.firstIndex(where: { $0.id == docID }) {
            let lo = min(aIdx, bIdx)
            let hi = max(aIdx, bIdx)
            selectedIDs = Set(rows[lo...hi].map(\.id))
            cursorID = docID
            return
        }
        selectedIDs = [docID]
        cursorID = docID
        onOpenDocument?(docID)
    }

    func selectSingle(_ docID: String) {
        selectedIDs = [docID]
        cursorID = docID
    }

    func selectAllVisible() {
        selectedIDs = Set(rows.map(\.id))
        if cursorID == nil {
            cursorID = rows.first?.id
        }
    }

    func clearSelection() {
        selectedIDs.removeAll()
        cursorID = nil
    }

    func moveSelection(delta: Int) {
        guard !rows.isEmpty else { return }
        let curIdx: Int
        if let cid = cursorID, let idx = rows.firstIndex(where: { $0.id == cid }) {
            curIdx = idx
        } else {
            let initial = delta >= 0 ? 0 : rows.count - 1
            let id = rows[initial].id
            cursorID = id
            selectedIDs = [id]
            scrollToDocID = id
            return
        }
        let nextIdx = max(0, min(rows.count - 1, curIdx + delta))
        let nextID = rows[nextIdx].id
        cursorID = nextID
        selectedIDs = [nextID]
        scrollToDocID = nextID
    }

    func openSelectedOrFirst() {
        if let cid = cursorID, rows.contains(where: { $0.id == cid }) {
            onOpenDocument?(cid)
            return
        }
        if let firstSel = rows.first(where: { selectedIDs.contains($0.id) }) {
            onOpenDocument?(firstSel.id)
            return
        }
        if let first = rows.first {
            cursorID = first.id
            selectedIDs = [first.id]
            onOpenDocument?(first.id)
        }
    }

    func toggleInspectorForSelection() {
        if inspectorDocIDs != nil {
            inspectorDocIDs = nil
            return
        }
        let orderedSelected = rows.map(\.id).filter { selectedIDs.contains($0) }
        if !orderedSelected.isEmpty {
            inspectorDocIDs = orderedSelected
        } else if let cid = cursorID, rows.contains(where: { $0.id == cid }) {
            selectedIDs = [cid]
            inspectorDocIDs = [cid]
        } else if let first = rows.first {
            cursorID = first.id
            selectedIDs = [first.id]
            inspectorDocIDs = [first.id]
        }
    }

    func openInspector(for docIDs: [String]) {
        let valid = docIDs.filter { workspaceStore.documents[$0] != nil }
        guard !valid.isEmpty else { return }
        inspectorDocIDs = valid
        if valid.count == 1, let only = valid.first {
            scrollToDocID = only
        }
    }

    func closeInspector() {
        inspectorDocIDs = nil
    }

    func requestRemoveSelected() {
        guard !isPersistenceReadOnly else { return }
        let targets = rows.map(\.id).filter { selectedIDs.contains($0) }
        if !targets.isEmpty {
            confirmRemoveDocIDs = targets
        } else if let cid = cursorID, workspaceStore.documents[cid] != nil {
            confirmRemoveDocIDs = [cid]
        }
    }

    func showToast(_ message: String, duration: TimeInterval = 2.6) {
        toastHideWork?.cancel()
        toastMessage = message
        let work = DispatchWorkItem { [weak self] in
            self?.toastMessage = nil
        }
        toastHideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }

    // -----------------------------------------------------------------------
    // Deterministic Recomputation Pipeline
    // -----------------------------------------------------------------------

    func recomputeNow(referenceDate: Date = Date()) {
        isPersistenceReadOnly = workspaceStore.isPersistenceReadOnly
        let docs = workspaceStore.documents
        let workspaces = workspaceStore.workspaces

        // Validate scope if a workspace was deleted.
        if case .workspace(let wsID) = query.scope,
           !workspaces.contains(where: { $0.id == wsID }) {
            query.scope = .all
        }

        // Rebuild workspace/tag corpus index only when documents or workspaces actually changed.
        if cachedCorpusVersion != liveCorpusVersion {
            var wsIDsByDoc: [String: [String]] = [:]
            var wsNamesByDoc: [String: [String]] = [:]
            var wsCounts: [String: Int] = [:]
            var inAnyWorkspace = Set<String>()

            for ws in workspaces {
                var count = 0
                for docID in ws.documentIDs {
                    guard docs[docID] != nil else { continue }
                    count += 1
                    inAnyWorkspace.insert(docID)
                    wsIDsByDoc[docID, default: []].append(ws.id)
                    wsNamesByDoc[docID, default: []].append(ws.name)
                }
                wsCounts[ws.id] = count
            }

            let rawTagCounts = workspaceStore.allTagCounts()
            let canonicalMap = Dictionary(uniqueKeysWithValues: rawTagCounts.map { ($0.key, $0.display) })
            let tagItems = rawTagCounts.map { TagCountItem(key: $0.key, display: $0.display, count: $0.count) }
            let knownTagKeys = rawTagCounts.map(\.key)

            var cleanTagsByDoc: [String: (tags: [String], keys: [String])] = [:]
            cleanTagsByDoc.reserveCapacity(docs.count)
            for doc in docs.values {
                let clean = WorkspaceStore.sanitizeTags(doc.tags, canonicalMap: canonicalMap) ?? []
                let keys = clean.map { WorkspaceStore.tagKey($0) }
                cleanTagsByDoc[doc.id] = (clean, keys)
            }

            cachedWSIDsByDoc = wsIDsByDoc
            cachedWSNamesByDoc = wsNamesByDoc
            cachedWSCounts = wsCounts
            cachedInboxCount = docs.keys.filter { !inAnyWorkspace.contains($0) }.count
            cachedCanonicalMap = canonicalMap
            cachedTagItems = tagItems
            cachedKnownTagKeys = knownTagKeys
            cachedCleanTagsByDoc = cleanTagsByDoc
            cachedCorpusVersion = liveCorpusVersion
            searchIndexCache.removeAll(keepingCapacity: true)
            if rowCache.count > docs.count + 64 {
                let docKeySet = Set(docs.keys)
                rowCache = rowCache.filter { docKeySet.contains($0.key) }
            }
        }

        let wsIDsByDoc = cachedWSIDsByDoc
        let wsNamesByDoc = cachedWSNamesByDoc
        let wsCounts = cachedWSCounts
        let tagItems = cachedTagItems
        let knownTagKeys = cachedKnownTagKeys

        // Drop stale tag filters if a tag was deleted.
        let knownKeySet = Set(knownTagKeys)
        if !query.tagKeys.isEmpty {
            let pruned = query.tagKeys.filter { knownKeySet.contains($0) }
            if pruned != query.tagKeys {
                query.tagKeys = pruned
            }
        }

        let trimmedText = query.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parsedSearch = trimmedText.isEmpty
            ? nil
            : FuzzyMatcher.parseQuery(trimmedText, knownTagKeys: knownTagKeys)

        var candidateRows: [LibraryRow] = []
        var candidateOrder: [(idx: Int, score: Double)] = []
        candidateRows.reserveCapacity(docs.count)
        candidateOrder.reserveCapacity(docs.count)

        let activeScope = query.scope
        let activeTagKeys = query.tagKeys
        let activeFormat = query.format
        let activeStatus = query.status
        let indexingSet = workspaceStore.indexingDocumentIDs
        let refMinute = Int64(referenceDate.timeIntervalSince1970 / 60.0)

        for doc in docs.values {
            let docWSIDs = wsIDsByDoc[doc.id] ?? []
            let docWSNames = wsNamesByDoc[doc.id] ?? []

            // 1. Scope filter
            switch activeScope {
            case .all:
                break
            case .inbox:
                if !docWSIDs.isEmpty { continue }
            case .workspace(let targetWS):
                if !docWSIDs.contains(targetWS) { continue }
            }

            // 2. Sanitized tags & tag AND filter
            let tagInfo = cachedCleanTagsByDoc[doc.id] ?? ([], [])
            let cleanTags = tagInfo.tags
            let cleanTagKeys = tagInfo.keys
            if !activeTagKeys.isEmpty {
                let keySet = Set(cleanTagKeys)
                var allMatched = true
                for k in activeTagKeys {
                    if !keySet.contains(k) {
                        allMatched = false
                        break
                    }
                }
                if !allMatched { continue }
            }

            // 3. Format filter (string-only, zero FileManager)
            let isEpub = doc.isEpubSource
            switch activeFormat {
            case .any: break
            case .pdf: if isEpub { continue }
            case .epub: if !isEpub { continue }
            }

            // 4. Status filter
            let isAvailable = workspaceStore.isDocumentAvailable(doc)
            let isStarted = (doc.lastPage1 ?? 0) > 1 || doc.savedPose != nil
            let progress = doc.progressFraction
            let isFinished = (progress ?? 0.0) >= 0.98
            switch activeStatus {
            case .any: break
            case .notStarted: if isStarted { continue }
            case .inProgress: if !isStarted || isFinished { continue }
            case .finished: if !isFinished { continue }
            case .missing: if isAvailable { continue }
            }

            // 5. Fuzzy search score
            var matchScore: Double = 0.0
            if let parsed = parsedSearch {
                let idx: FuzzyMatcher.DocumentIndex
                if let cached = searchIndexCache[doc.id] {
                    idx = cached
                } else {
                    idx = FuzzyMatcher.makeDocumentIndex(
                        doc: doc,
                        sanitizedTags: cleanTags,
                        workspaceNames: docWSNames,
                        signature: ""
                    )
                    searchIndexCache[doc.id] = idx
                }
                guard let s = FuzzyMatcher.score(document: idx, query: parsed) else { continue }
                matchScore = s
            }

            let isIndexing = indexingSet.contains(doc.id)
            let isPending = (pendingOpenDocID == doc.id)
            let isMounted = (mountedDocumentID == doc.id)
            let rowKey = RowCacheKey(
                corpusVersion: cachedCorpusVersion,
                refMinute: refMinute,
                isAvailable: isAvailable,
                isIndexing: isIndexing,
                isPendingOpen: isPending,
                isMounted: isMounted
            )
            let row: LibraryRow
            if let cached = rowCache[doc.id], cached.key == rowKey {
                row = cached.row
            } else {
                let built = buildRow(
                    doc: doc,
                    cleanTags: cleanTags,
                    cleanTagKeys: cleanTagKeys,
                    wsIDs: docWSIDs,
                    wsNames: docWSNames,
                    isAvailable: isAvailable,
                    isStarted: isStarted,
                    isFinished: isFinished,
                    isIndexing: isIndexing,
                    referenceDate: referenceDate
                )
                rowCache[doc.id] = (rowKey, built)
                row = built
            }
            let rowIdx = candidateRows.count
            candidateRows.append(row)
            candidateOrder.append((rowIdx, matchScore))
        }

        // 6. Deterministic sort on lightweight (idx, score) pairs (zero ARC churn during O(N log N) swaps).
        let useRelevance = parsedSearch != nil
        let field = sortField
        let asc = sortAscending
        candidateOrder.sort { lhs, rhs in
            if useRelevance && lhs.score != rhs.score {
                return lhs.score > rhs.score
            }
            let cmp = Self.compare(in: candidateRows, lhs.idx, rhs.idx, field: field, ascending: asc)
            if cmp != .orderedSame {
                return cmp == .orderedAscending
            }
            if candidateRows[lhs.idx].doc.lastOpenedAt != candidateRows[rhs.idx].doc.lastOpenedAt {
                return candidateRows[lhs.idx].doc.lastOpenedAt > candidateRows[rhs.idx].doc.lastOpenedAt
            }
            return candidateRows[lhs.idx].id < candidateRows[rhs.idx].id
        }

        let newRows = candidateOrder.map { candidateRows[$0.idx] }
        let newVisibleIDs = Set(newRows.map(\.id))

        self.allDocumentCount = docs.count
        self.inboxCount = cachedInboxCount
        self.workspaceCounts = wsCounts
        self.tagCounts = tagItems
        self.rows = newRows

        // Keep selection & inspector consistent with surviving documents.
        let prunedSel = selectedIDs.intersection(newVisibleIDs)
        if prunedSel != selectedIDs {
            selectedIDs = prunedSel
        }
        if let cid = cursorID, !newVisibleIDs.contains(cid) {
            cursorID = newRows.first?.id
        }
        if let insp = inspectorDocIDs {
            let validInsp = insp.filter { docs[$0] != nil }
            inspectorDocIDs = validInsp.isEmpty ? nil : validInsp
        }
    }

    private static func compare(
        in rows: [LibraryRow],
        _ li: Int,
        _ ri: Int,
        field: LibrarySortField,
        ascending: Bool
    ) -> ComparisonResult {
        switch field {
        case .lastOpened:
            let ld = rows[li].doc.lastOpenedAt
            let rd = rows[ri].doc.lastOpenedAt
            if ld == rd { return .orderedSame }
            let ordered = ld < rd
            return (ascending ? ordered : !ordered) ? .orderedAscending : .orderedDescending

        case .title:
            let cmp = rows[li].title.localizedStandardCompare(rows[ri].title)
            if cmp == .orderedSame { return .orderedSame }
            if ascending { return cmp }
            return cmp == .orderedAscending ? .orderedDescending : .orderedAscending

        case .pages:
            switch (rows[li].pageCount, rows[ri].pageCount) {
            case (nil, nil): return .orderedSame
            case (nil, .some): return .orderedDescending // nil always sorts last
            case (.some, nil): return .orderedAscending
            case (.some(let a), .some(let b)):
                if a == b { return .orderedSame }
                let ordered = a < b
                return (ascending ? ordered : !ordered) ? .orderedAscending : .orderedDescending
            }

        case .progress:
            let lp = (rows[li].isStarted ? rows[li].progressFraction : nil).map { Int(($0 * 10_000.0).rounded()) }
            let rp = (rows[ri].isStarted ? rows[ri].progressFraction : nil).map { Int(($0 * 10_000.0).rounded()) }
            switch (lp, rp) {
            case (nil, nil): return .orderedSame
            case (nil, .some): return .orderedDescending // nil always sorts last
            case (.some, nil): return .orderedAscending
            case (.some(let a), .some(let b)):
                if a == b { return .orderedSame }
                let ordered = a < b
                return (ascending ? ordered : !ordered) ? .orderedAscending : .orderedDescending
            }
        }
    }

    private func buildRow(
        doc: LibraryDocument,
        cleanTags: [String],
        cleanTagKeys: [String],
        wsIDs: [String],
        wsNames: [String],
        isAvailable: Bool,
        isStarted: Bool,
        isFinished: Bool,
        isIndexing: Bool,
        referenceDate: Date
    ) -> LibraryRow {
        let formatLabel = doc.isEpubSource ? "EPUB" : "PDF"
        let relDate = Self.relativeDateFormatter.localizedString(for: doc.lastOpenedAt, relativeTo: referenceDate)
        let fullDate = Self.mediumDateFormatter.string(from: doc.lastOpenedAt)
        let pagesCompact = doc.pageCount.flatMap { $0 > 0 ? "\($0)" : nil }
        let progFrac = isStarted ? doc.progressFraction : nil
        let progPct = progFrac.map { "\(Int(($0 * 100.0).rounded()))%" }

        let cardMeta: String
        if !isAvailable {
            cardMeta = "Missing file"
        } else if isStarted, let pct = progPct {
            cardMeta = "\(pct) · \(relDate)"
        } else if !isStarted {
            cardMeta = "Not started · \(relDate)"
        } else {
            cardMeta = relDate
        }

        let rawPath = doc.sourcePath ?? doc.pdfPath ?? doc.boardPath ?? ""
        let fileName = rawPath.isEmpty ? doc.title : URL(fileURLWithPath: rawPath).lastPathComponent
        let shortPath: String
        if !homeDirPath.isEmpty && rawPath.hasPrefix(homeDirPath) {
            shortPath = "~" + rawPath.dropFirst(homeDirPath.count)
        } else {
            shortPath = rawPath
        }

        var statusParts: [String] = [fileName]
        if let pc = doc.pageCount, pc > 0 {
            statusParts.append("\(pc) pp")
        }
        statusParts.append(formatLabel)
        if !shortPath.isEmpty {
            statusParts.append(shortPath)
        }
        let statusBarText = statusParts.joined(separator: " · ")

        var a11yParts: [String] = [doc.title]
        if let pc = doc.pageCount, pc > 0 {
            a11yParts.append("\(pc) pages")
        }
        if let pct = progPct {
            a11yParts.append("\(pct) read")
        } else {
            a11yParts.append("Not started")
        }
        if !cleanTags.isEmpty {
            a11yParts.append("tags \(cleanTags.joined(separator: ", "))")
        }
        if !isAvailable {
            a11yParts.append("missing file")
        }

        let revKey = coverRevisionProvider?(doc) ?? "\(doc.id)|\(doc.pdfModTime ?? 0)|\(doc.pdfFileSize ?? 0)"

        return LibraryRow(
            id: doc.id,
            doc: doc,
            title: doc.title,
            tags: cleanTags,
            tagKeys: cleanTagKeys,
            workspaceIDs: wsIDs,
            workspaceNames: wsNames,
            pageCount: doc.pageCount,
            pagesCompactText: pagesCompact,
            progressFraction: progFrac,
            progressPercentText: progPct,
            isStarted: isStarted,
            isFinished: isFinished,
            isAvailable: isAvailable,
            isIndexing: isIndexing,
            isPendingOpen: pendingOpenDocID == doc.id,
            isMounted: mountedDocumentID == doc.id,
            isEpub: doc.isEpubSource,
            formatLabel: formatLabel,
            relativeDateText: relDate,
            fullDateText: fullDate,
            cardMetaText: cardMeta,
            fileNameText: fileName,
            shortPathText: shortPath,
            statusBarText: statusBarText,
            accessibilityLabel: a11yParts.joined(separator: ", "),
            coverRevisionKey: revKey
        )
    }
}
