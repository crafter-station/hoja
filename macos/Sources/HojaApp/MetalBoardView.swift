import AppKit
import Combine
import Metal
import QuartzCore
import SwiftUI
import simd
import Darwin

struct FrameTelemetry {
    var fps: Double = 0
    var cpuEncodeMs: Double = 0
    var gpuExecMs: Double = 0
    var visiblePages: Int = 0
    var tier2Pages: Int = 0
    var visibleSlugGlyphs: Int = 0
    var visibleRules: Int = 0
    var visibleLines: Int = 0
    var drawCalls: Int = 0
    var zoomPercent: Double = 100
    var currentChapter: String = ""
    var currentPage: Int = 1
    var lodLabel: String = "Slug GPU"
    var darkMode: Bool = false
    var readingTheme: ReadingTheme = .paperLight
    var ambientLux: Double = 0
    var ambientCCT: Double = 0
    var targetWhiteNits: Double = 0
    var panelWhiteNits: Double = 0
    var ambientWhiteRatio: Double = 1.0
    var trueToneEnabled: Bool = false
    var einkRegime: String = ""
    var rssMiB: Double = 0
    var loadTimeMs: Double = 0
}

struct BenchStageResult: Codable {
    let stage: String
    let frames: Int
    let avgFps: Double
    let gpuCeilingFps: Double
    let p50FrameMs: Double
    let p95FrameMs: Double
    let p99FrameMs: Double
    let p50CpuMs: Double
    let p95CpuMs: Double
    let p50GpuMs: Double
    let p95GpuMs: Double
    let p99GpuMs: Double
    let visiblePages: Int
    let tier2Pages: Int
    let visibleGlyphs: Int
    let zoomPercent: Double
    let screenshot: String
}

enum SpatialViewLevel: Equatable {
    case wholeBook
    case chapterSheet
    case reading
}

enum SpotlightEntry: Identifiable {
    case jumpPage(Int)
    case chapter(ChapterItem)
    case passage(SearchHit)

    var id: String {
        switch self {
        case .jumpPage(let p): return "jump-\(p)"
        case .chapter(let c): return "ch-\(c.id)"
        case .passage(let h): return "hit-\(h.id)"
        }
    }
}

enum SidebarTab: String, Equatable {
    case workspaces
    case index
    case notes
}

final class BoardViewModel: ObservableObject {
    @Published var telemetry = FrameTelemetry()
    @Published var showHud = false // Dev mode only (toggle with D or --perf)
    @Published var showChapterPicker = false
    @Published var showSearch = false
    @Published var showZoomMenu = false
    @Published var showEInkLab = false
    @Published var einkLabCardSize: CGSize = CGSize(width: 312, height: 470)
    @Published var darkMode = false
    @Published var readingTheme: ReadingTheme = .paperLight
    @Published var lastEInkTheme: ReadingTheme = .einkCarta
    @Published var lastNonEInkTheme: ReadingTheme = .paperLight
    @Published var einkSettings: EInkSettings = EInkSettings.loadFromDefaults()
    @Published var ambientSnapshot: AmbientSnapshot = AmbientSnapshot()
    @Published var einkState: EInkRenderState = PaperReflectanceModel.evaluate(
        theme: .paperLight,
        settings: EInkSettings.loadFromDefaults(),
        ambient: AmbientSnapshot()
    )
    weak var ambientBridge: AmbientLightBridge?
    var suppressThemePersistence: Bool = false
    var isReaderActiveForHardware: Bool = false
    @Published var viewLevel: SpatialViewLevel = .wholeBook
    @Published var isSpreadMode = false
    @Published var canGoBack = false
    @Published var canGoForward = false
    @Published var isChromeVisible = true
    @Published var isBottomChromeVisible = true
    @Published var isZoomPillVisible = false
    @Published var searchQuery = ""
    @Published var chapterFilterQuery = ""
    @Published var searchHits: [SearchHit] = []
    @Published var chapterHits: [ChapterItem] = []
    @Published var activeSearchHitPages: Set<Int> = []
    @Published var visitedPages: Set<Int> = []
    @Published var searchSelectedIndex: Int = 0
    @Published var searchElapsedMs: Double = 0
    @Published var highlightedPage: Int = -1
    @Published var previewUpgradeTick: Int = 0
    @Published var benchStatus: String? = nil
    @Published var isSidebarCollapsed: Bool = false
    @Published var sidebarReservedWidth: CGFloat = 0
    @Published var customDisplayTitle: String? = nil

    // Text selection & Skim-inspired annotations state
    let annotationStore = DocumentAnnotationStore()
    @Published var activeSelection: ActiveTextSelection? = nil
    @Published var inspectedAnnotation: AnnotationRecord? = nil
    @Published var shouldFocusNoteEditor: Bool = false
    @Published var quickHighlightMode: Bool = false
    @Published var sidebarTab: SidebarTab = .workspaces
    @Published var selectionScreenAnchor: CGPoint? = nil
    @Published var selectionBottomAnchor: CGPoint? = nil
    @Published var inspectedScreenAnchor: CGPoint? = nil
    @Published var annotatedPages: Set<Int> = []

    // Local-first bilingual dictionary state
    @Published var activeDictionaryResult: DictionaryLookupResult? = nil
    @Published var activeDictionaryTab: DictionaryTabKind = .enToEs
    @Published var displayedDictionaryTabs: [DictionaryTabKind] = []
    @Published var dictionarySessionID: UUID = UUID()
    @Published var isDictionaryLoading: Bool = false
    @Published var showDictionaryPopover: Bool = false
    @Published var dictionaryAnnotationRecord: AnnotationRecord? = nil
    @Published var inspectorNoteDrafts: [String: (draft: String, baseline: String, revision: UInt64)] = [:]
    private var nextDraftRevision: UInt64 = 0
    @Published var dictionaryTopAnchor: CGPoint? = nil

    func setInspectorNoteDraft(for compositeID: String, draft: String, baseline: String) -> UInt64 {
        nextDraftRevision &+= 1
        let rev = nextDraftRevision
        let existingBaseline = inspectorNoteDrafts[compositeID]?.baseline ?? baseline
        inspectorNoteDrafts[compositeID] = (draft: draft, baseline: existingBaseline, revision: rev)
        return rev
    }

    func clearInspectorNoteDraftIfMatching(for compositeID: String, revision: UInt64?) {
        guard let cur = inspectorNoteDrafts[compositeID] else { return }
        if revision == nil || cur.revision == revision {
            inspectorNoteDrafts.removeValue(forKey: compositeID)
        }
    }
    @Published var dictionaryBottomAnchor: CGPoint? = nil
    private var dictionaryLookupGeneration: Int = 0
    private var pageLanguageCache: [Int: DocumentLanguageHint] = [:]

    var dictionaryTargetQuote: String {
        if let rec = dictionaryAnnotationRecord {
            return rec.quote
        }
        return activeSelection?.quote ?? ""
    }

    var effectiveDictionaryTopAnchor: CGPoint? {
        if dictionaryAnnotationRecord != nil {
            return dictionaryTopAnchor ?? inspectedScreenAnchor
        }
        return selectionScreenAnchor
    }

    var effectiveDictionaryBottomAnchor: CGPoint? {
        if dictionaryAnnotationRecord != nil {
            return dictionaryBottomAnchor ?? inspectedScreenAnchor
        }
        return selectionBottomAnchor ?? selectionScreenAnchor
    }

    var isOverview: Bool {
        viewLevel != .reading
    }

    weak var renderer: BoardMetalRenderer?
    var store: BoardStore?
    var previewRenderer: PreviewRenderer? { renderer?.previewRenderer }

    private var zoomHideWork: DispatchWorkItem?
    private var chromeHideWork: DispatchWorkItem?
    private var bottomHideWork: DispatchWorkItem?
    private var previewObserver: NSObjectProtocol?
    private var annotCancellables: Set<AnyCancellable> = []

    init() {
        previewObserver = NotificationCenter.default.addObserver(
            forName: .hojaPreviewDidUpgrade,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.previewUpgradeTick &+= 1
        }
        annotationStore.$snapshot
            .sink { [weak self] snap in
                guard let self = self else { return }
                self.annotatedPages = snap.annotatedPages
                self.renderer?.syncAnnotationsSnapshot(snap.allVisibleItems)
            }
            .store(in: &annotCancellables)
    }

    deinit {
        if let obs = previewObserver {
            NotificationCenter.default.removeObserver(obs)
        }
    }

    var currentPageIndex0: Int {
        guard let store = store, store.pages.count > 0 else { return 0 }
        return max(0, min(telemetry.currentPage - 1, store.pages.count - 1))
    }

    var currentChapterItem: ChapterItem? {
        store?.chapter(forPage: currentPageIndex0)
    }

    var currentChapterIndex: Int {
        currentChapterItem?.id ?? -1
    }

    var filteredChapters: [ChapterItem] {
        guard let store = store else { return [] }
        let q = chapterFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty { return store.chapters }
        return store.chapters.filter {
            $0.title.localizedCaseInsensitiveContains(q) || $0.partTitle.localizedCaseInsensitiveContains(q)
        }
    }

    var displayTitle: String {
        if let custom = customDisplayTitle, !custom.isEmpty {
            return custom
        }
        guard let url = store?.sourcePdfURL ?? store?.url else {
            return "Hoja"
        }
        return WorkspaceStore.cleanDisplayTitle(from: url)
    }

    var parsedJumpPage: Int? {
        guard let store = store else { return nil }
        let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let numStr: String
        if trimmed.hasPrefix("p ") {
            numStr = String(trimmed.dropFirst(2)).trimmingCharacters(in: .whitespaces)
        } else if trimmed.hasPrefix("p.") {
            numStr = String(trimmed.dropFirst(2)).trimmingCharacters(in: .whitespaces)
        } else {
            numStr = trimmed
        }
        guard let n = Int(numStr), n >= 1, n <= Int(store.header.pageCount) else { return nil }
        return n - 1
    }

    var visibleChapterHits: [ChapterItem] {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty {
            return Array((store?.chapters ?? []).prefix(24))
        }
        return Array(chapterHits.prefix(8))
    }

    var spotlightItems: [SpotlightEntry] {
        var items: [SpotlightEntry] = []
        if let p = parsedJumpPage {
            items.append(.jumpPage(p))
        }
        for ch in visibleChapterHits {
            items.append(.chapter(ch))
        }
        for hit in searchHits {
            items.append(.passage(hit))
        }
        return items
    }

    func runSearch() {
        guard let store = store else { return }
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        searchSelectedIndex = 0
        if q.isEmpty {
            chapterHits = []
            searchHits = []
            searchElapsedMs = 0
            activeSearchHitPages = []
            renderer?.activeSearchHitPages = []
            return
        }
        chapterHits = store.chapters.filter {
            $0.title.localizedCaseInsensitiveContains(q) || $0.partTitle.localizedCaseInsensitiveContains(q)
        }
        if q.count >= 2 {
            let res = store.search(q, limit: 80)
            self.searchHits = res.hits
            self.searchElapsedMs = res.elapsedMs
            let hitPages = Set(res.hits.map(\.pageIndex))
            self.activeSearchHitPages = hitPages
            self.renderer?.activeSearchHitPages = hitPages
        } else {
            self.searchHits = []
            self.searchElapsedMs = 0
            self.activeSearchHitPages = []
            self.renderer?.activeSearchHitPages = []
        }
    }

    func clearSearchHighlights() {
        activeSearchHitPages = []
        renderer?.activeSearchHitPages = []
    }

    func moveSearchSelection(delta: Int) {
        let count = spotlightItems.count
        guard count > 0 else { searchSelectedIndex = 0; return }
        searchSelectedIndex = (searchSelectedIndex + delta + count) % count
    }

    func commitSearchEntry(_ entry: SpotlightEntry) {
        switch entry {
        case .jumpPage(let p):
            jumpToPage(p)
        case .chapter(let ch):
            fitChapter(ch.id)
        case .passage(let hit):
            jumpToPage(hit.pageIndex)
        }
        showSearch = false
        searchSelectedIndex = 0
    }

    func commitTopSearchResult() {
        let items = spotlightItems
        guard !items.isEmpty else { return }
        let idx = max(0, min(searchSelectedIndex, items.count - 1))
        commitSearchEntry(items[idx])
    }

    func pulseZoomPill() {
        if !isZoomPillVisible {
            withAnimation(.easeOut(duration: 0.14)) { isZoomPillVisible = true }
        }
        revealBottomChrome(autoHide: true)
        zoomHideWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            withAnimation(.easeInOut(duration: 0.35)) {
                self?.isZoomPillVisible = false
            }
        }
        zoomHideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.8, execute: work)
    }

    func notifyReadingScroll() {
        guard !isOverview, !showSearch, !showChapterPicker, !showZoomMenu, !showEInkLab else { return }
        chromeHideWork?.cancel()
        bottomHideWork?.cancel()
        if isChromeVisible {
            withAnimation(.easeOut(duration: 0.25)) { isChromeVisible = false }
        }
        if isBottomChromeVisible {
            withAnimation(.easeOut(duration: 0.25)) { isBottomChromeVisible = false }
        }
    }

    func revealChrome(autoHide: Bool = false) {
        chromeHideWork?.cancel()
        if !isChromeVisible {
            withAnimation(.easeOut(duration: 0.16)) { isChromeVisible = true }
        }
        if autoHide && !isOverview && !showSearch && !showChapterPicker && !showZoomMenu && !showEInkLab {
            let work = DispatchWorkItem { [weak self] in
                guard let self = self, !self.isOverview, !self.showSearch, !self.showChapterPicker, !self.showZoomMenu, !self.showEInkLab else { return }
                withAnimation(.easeInOut(duration: 0.35)) { self.isChromeVisible = false }
            }
            chromeHideWork = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.4, execute: work)
        }
    }

    func revealBottomChrome(autoHide: Bool = false) {
        bottomHideWork?.cancel()
        if !isBottomChromeVisible {
            withAnimation(.easeOut(duration: 0.16)) { isBottomChromeVisible = true }
        }
        if autoHide && !isOverview && !showSearch && !showChapterPicker && !showZoomMenu && !showEInkLab {
            let work = DispatchWorkItem { [weak self] in
                guard let self = self, !self.isOverview, !self.showSearch, !self.showChapterPicker, !self.showZoomMenu, !self.showEInkLab else { return }
                withAnimation(.easeInOut(duration: 0.35)) { self.isBottomChromeVisible = false }
            }
            bottomHideWork = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.4, execute: work)
        }
    }

    func setReadingTheme(_ theme: ReadingTheme, persist: Bool = true) {
        readingTheme = theme
        darkMode = theme.isDarkChrome
        if theme.isEInk {
            lastEInkTheme = theme
            if persist && !suppressThemePersistence {
                UserDefaults.standard.set(theme.rawValue, forKey: EInkSettings.lastEInkThemeDefaultsKey)
            }
        } else {
            lastNonEInkTheme = theme
        }
        if persist && !suppressThemePersistence {
            UserDefaults.standard.set(theme.rawValue, forKey: EInkSettings.themeDefaultsKey)
        }
        renderer?.readingTheme = theme
        renderer?.darkMode = theme.isDarkChrome
        recomputeEInkState(reconcileHardware: true)
    }

    func toggleTheme() {
        setReadingTheme(readingTheme.nextTheme)
    }

    func toggleEInkMode() {
        if readingTheme.isEInk {
            setReadingTheme(lastNonEInkTheme)
        } else {
            setReadingTheme(lastEInkTheme)
        }
    }

    func toggleEInkLab() {
        showSearch = false
        showChapterPicker = false
        showZoomMenu = false
        showEInkLab.toggle()
        if showEInkLab {
            revealChrome(autoHide: false)
        }
    }

    func updateEInkSettings(_ mutate: (inout EInkSettings) -> Void) {
        var next = einkSettings
        mutate(&next)
        next = next.sanitized()
        einkSettings = next
        if !suppressThemePersistence {
            next.saveToDefaults()
        }
        if !readingTheme.isEInk {
            setReadingTheme(lastEInkTheme)
        } else {
            renderer?.einkSettings = next
            recomputeEInkState(reconcileHardware: true)
        }
    }

    func setSyncHardwareBacklight(_ enabled: Bool) {
        if enabled {
            ambientBridge?.resetManualNudgePause()
        }
        updateEInkSettings { $0.syncHardwareBacklight = enabled }
        if !enabled {
            ambientBridge?.restoreHardwareBrightnessIfNeeded()
        }
    }

    func resetEInkSettings() {
        ambientBridge?.restoreHardwareBrightnessIfNeeded()
        let fresh = EInkSettings()
        einkSettings = fresh
        if !suppressThemePersistence {
            fresh.saveToDefaults()
        }
        renderer?.einkSettings = fresh
        recomputeEInkState(reconcileHardware: true)
    }

    func applyAmbientSnapshot(_ snap: AmbientSnapshot, isReaderActive: Bool) {
        ambientSnapshot = snap
        recomputeEInkState(reconcileHardware: isReaderActive)
    }

    func recomputeEInkState(reconcileHardware: Bool) {
        let st = PaperReflectanceModel.evaluate(
            theme: readingTheme,
            settings: einkSettings,
            ambient: ambientSnapshot
        )
        einkState = st
        renderer?.einkSettings = einkSettings
        if reconcileHardware {
            let wantHW = isReaderActiveForHardware && !suppressThemePersistence && readingTheme.isEInk && einkSettings.syncHardwareBacklight && einkSettings.adaptiveReflectance
            ambientBridge?.reconcileHardwareBrightness(
                desiredLinear: st.desiredHardwareLinearBrightness,
                active: wantHW
            )
        }
    }

    func toggleChapterContactSheet() {
        showZoomMenu = false
        clearSelection()
        closeDictionaryPopover()
        renderer?.toggleChapterContactSheet()
        pulseZoomPill()
    }

    func toggleWholeBook() {
        showZoomMenu = false
        clearSelection()
        closeDictionaryPopover()
        renderer?.toggleOverview()
        pulseZoomPill()
    }

    func toggleOverview() {
        toggleWholeBook()
    }

    func fitWholeBoard() {
        showZoomMenu = false
        clearSelection()
        closeDictionaryPopover()
        renderer?.fitWholeBoard(animated: true)
        pulseZoomPill()
    }

    func fitChapter(_ chapterIndex: Int? = nil) {
        showZoomMenu = false
        showChapterPicker = false
        showEInkLab = false
        clearSelection()
        closeDictionaryPopover()
        let idx = chapterIndex ?? max(0, currentChapterIndex)
        renderer?.pushHistory()
        renderer?.fitChapter(idx, animated: true)
        pulseZoomPill()
    }

    func fitCurrentPage() {
        showZoomMenu = false
        isSpreadMode = false
        renderer?.setSpreadMode(false)
        renderer?.fitCurrentPage(animated: true)
        pulseZoomPill()
    }

    func setSinglePageMode() {
        showZoomMenu = false
        isSpreadMode = false
        renderer?.setSpreadMode(false)
        renderer?.fitCurrentPage(animated: true)
        pulseZoomPill()
    }

    func setSpreadMode() {
        showZoomMenu = false
        isSpreadMode = true
        renderer?.setSpreadMode(true)
        renderer?.fitCurrentPage(animated: true)
        pulseZoomPill()
    }

    func toggleSpreadMode() {
        if isSpreadMode {
            setSinglePageMode()
        } else {
            setSpreadMode()
        }
    }

    func setZoomPreset(_ targetZoom: Double) {
        showZoomMenu = false
        guard let r = renderer else { return }
        let clamped = max(0.002, min(35.0, targetZoom))
        r.setCamera(x: r.camX, y: r.camY, zoom: clamped, animated: true, duration: 0.26)
        r.syncViewLevel(forZoom: clamped)
        pulseZoomPill()
    }

    func setPreviewHoverPage(_ pageIndex: Int?) {
        renderer?.previewHighlightPage = pageIndex ?? -1
    }

    func nextPage() {
        clearSelection()
        dismissInspector()
        renderer?.stepPage(delta: 1)
    }

    func prevPage() {
        clearSelection()
        dismissInspector()
        renderer?.stepPage(delta: -1)
    }

    func nextChapter() {
        clearSelection()
        dismissInspector()
        renderer?.stepChapter(delta: 1)
    }

    func prevChapter() {
        clearSelection()
        dismissInspector()
        renderer?.stepChapter(delta: -1)
    }

    func scrollReading(down: Bool, pageStep: Bool) {
        renderer?.scrollReading(down: down, pageStep: pageStep)
    }

    func goBack() {
        clearSelection()
        dismissInspector()
        renderer?.goBack()
    }

    func goForward() {
        clearSelection()
        dismissInspector()
        renderer?.goForward()
    }

    func beginScrub() {
        clearSelection()
        dismissInspector()
        renderer?.beginScrub()
    }

    func scrubToPage(_ pageIndex: Int) {
        renderer?.scrubToPage(pageIndex)
    }

    func jumpToChapter(_ ch: ChapterItem, openContactSheet: Bool = true) {
        clearSelection()
        dismissInspector()
        showChapterPicker = false
        showZoomMenu = false
        showEInkLab = false
        if openContactSheet {
            fitChapter(ch.id)
        } else {
            highlightedPage = ch.firstPage
            visitedPages.insert(ch.firstPage)
            renderer?.pushHistory()
            renderer?.highlightedPage = ch.firstPage
            renderer?.focusPageForReading(ch.firstPage, animated: true)
            pulseZoomPill()
        }
    }

    func jumpToPage(_ pageIndex: Int, zoom: Double? = nil) {
        clearSelection()
        dismissInspector()
        showZoomMenu = false
        highlightedPage = pageIndex
        visitedPages.insert(pageIndex)
        renderer?.pushHistory()
        renderer?.highlightedPage = pageIndex
        if let z = zoom {
            renderer?.focusPage(pageIndex, targetZoom: z, animated: true)
        } else {
            renderer?.focusPageForReading(pageIndex, animated: true)
        }
        pulseZoomPill()
    }

    func jumpToOutlinePage(_ pageIndex: Int, yFrac: Double? = nil, headingTitle: String? = nil) {
        guard let store = store, !store.pages.isEmpty else { return }
        let clamped = max(0, min(pageIndex, store.pages.count - 1))
        clearSelection()
        dismissInspector()
        showZoomMenu = false
        highlightedPage = clamped
        visitedPages.insert(clamped)
        renderer?.pushHistory()
        renderer?.highlightedPage = clamped
        let preserveZoom = (viewLevel == .reading)
        let alreadyOnPage = (viewLevel == .reading) && (renderer?.currentCenterPage == clamped)
        renderer?.focusOutlineTarget(clamped, yFrac: yFrac, preserveReadingZoom: preserveZoom, animated: true)
        renderer?.triggerHeadingPulse(
            pageIndex: clamped,
            title: headingTitle,
            hintYFrac: yFrac,
            delay: alreadyOnPage ? 0.0 : 0.14
        )
        pulseZoomPill()
    }

    func jumpToChowHomology(macro: Bool) {
        guard let renderer = renderer else { return }
        let targetPage = renderer.chowEquationPage
        highlightedPage = targetPage
        visitedPages.insert(targetPage)
        renderer.highlightedPage = targetPage
        if macro {
            renderer.focusPage(targetPage, yFrac: 0.568, targetZoom: 17.5, animated: true)
        } else {
            renderer.focusPageForReading(targetPage, animated: true)
        }
        pulseZoomPill()
    }

    func closeOverlays() {
        if showSearch { showSearch = false }
        if showChapterPicker { showChapterPicker = false }
        if showZoomMenu { showZoomMenu = false }
        if showEInkLab { showEInkLab = false }
        if showDictionaryPopover { closeDictionaryPopover() }
    }

    func clearSelection() {
        renderer?.canvasView?.invalidatePendingTextGestures()
        activeSelection = nil
        selectionScreenAnchor = nil
        selectionBottomAnchor = nil
        renderer?.syncSelectionSnapshot(nil)
        if dictionaryAnnotationRecord == nil {
            dictionaryLookupGeneration &+= 1
            dictionarySessionID = UUID()
            activeDictionaryResult = nil
            isDictionaryLoading = false
            showDictionaryPopover = false
        }
    }

    func dismissInspector() {
        inspectedAnnotation = nil
        inspectedScreenAnchor = nil
        shouldFocusNoteEditor = false
        renderer?.syncInspectedSnapshot(nil)
    }

    func resetDocumentDictionaryState() {
        renderer?.canvasView?.invalidatePendingTextGestures()
        dictionaryLookupGeneration &+= 1
        dictionarySessionID = UUID()
        pageLanguageCache.removeAll()
        inspectorNoteDrafts.removeAll()
        activeDictionaryResult = nil
        activeDictionaryTab = .enToEs
        displayedDictionaryTabs = []
        isDictionaryLoading = false
        showDictionaryPopover = false
        dictionaryAnnotationRecord = nil
        dictionaryTopAnchor = nil
        dictionaryBottomAnchor = nil
        renderer?.syncDictionaryRecordSnapshot(nil)
    }

    private func languageHint(forPage pageIndex: Int, layer: PageTextLayer?) -> DocumentLanguageHint {
        if let cached = pageLanguageCache[pageIndex] {
            return cached
        }
        guard let layer = layer, !layer.isEmpty else {
            return .english
        }
        let hint = LocalDictionaryService.detectLanguageHint(sampleText: layer.textSample(maxChars: 340))
        pageLanguageCache[pageIndex] = hint
        return hint
    }

    func prefetchDictionaryForSelection(
        _ sel: ActiveTextSelection,
        pageLayer: PageTextLayer?,
        openPopoverImmediately: Bool = false
    ) {
        dictionaryAnnotationRecord = nil
        dictionaryTopAnchor = nil
        dictionaryBottomAnchor = nil
        renderer?.syncDictionaryRecordSnapshot(nil)
        dictionaryLookupGeneration &+= 1
        let gen = dictionaryLookupGeneration

        guard LocalDictionaryService.isEligibleSelection(sel.quote) else {
            activeDictionaryResult = nil
            displayedDictionaryTabs = []
            isDictionaryLoading = false
            showDictionaryPopover = false
            return
        }

        let hint = languageHint(forPage: sel.pageIndex, layer: pageLayer)
        activeDictionaryResult = nil
        displayedDictionaryTabs = []
        isDictionaryLoading = true
        if openPopoverImmediately {
            showSearch = false
            showChapterPicker = false
            showZoomMenu = false
            showEInkLab = false
            dismissInspector()
            dictionarySessionID = UUID()
            showDictionaryPopover = true
        } else {
            showDictionaryPopover = false
        }

        LocalDictionaryService.shared.lookup(rawSelection: sel.quote, languageHint: hint) { [weak self] res in
            guard let self = self, self.dictionaryLookupGeneration == gen else { return }
            self.isDictionaryLoading = false
            self.activeDictionaryResult = res
            self.displayedDictionaryTabs = res?.orderedTabs ?? []
            if let primary = res?.primaryTab {
                self.activeDictionaryTab = primary
            }
        }
    }

    func openDictionaryForSelection() {
        guard let sel = activeSelection, LocalDictionaryService.isEligibleSelection(sel.quote) else { return }
        showSearch = false
        showChapterPicker = false
        showZoomMenu = false
        showEInkLab = false
        dismissInspector()
        dictionaryAnnotationRecord = nil
        renderer?.syncDictionaryRecordSnapshot(nil)
        dictionarySessionID = UUID()
        displayedDictionaryTabs = activeDictionaryResult?.orderedTabs ?? []
        if let primary = activeDictionaryResult?.primaryTab {
            activeDictionaryTab = primary
        }
        showDictionaryPopover = true

        if activeDictionaryResult == nil && !isDictionaryLoading {
            let layer = renderer?.textCache.cachedPage(sel.pageIndex)
            prefetchDictionaryForSelection(sel, pageLayer: layer, openPopoverImmediately: true)
        }
    }

    func openDictionary(forAnnotation record: AnnotationRecord) {
        guard LocalDictionaryService.isEligibleSelection(record.quote) else { return }
        clearSelection()
        showSearch = false
        showChapterPicker = false
        showZoomMenu = false
        showEInkLab = false
        dismissInspector()

        dictionaryAnnotationRecord = record
        renderer?.syncDictionaryRecordSnapshot(record)
        if record.rect.count == 4, let r = renderer {
            let midX = CGFloat((record.rect[0] + record.rect[2]) * 0.5)
            let topY = CGFloat(record.rect[1])
            let botY = CGFloat(record.rect[3])
            dictionaryTopAnchor = r.overlayPoint(forPage: record.page, normPoint: CGPoint(x: midX, y: topY), viewSize: r.viewportSize)
            dictionaryBottomAnchor = r.overlayPoint(forPage: record.page, normPoint: CGPoint(x: midX, y: botY), viewSize: r.viewportSize)
        }

        dictionaryLookupGeneration &+= 1
        dictionarySessionID = UUID()
        let gen = dictionaryLookupGeneration
        let hint = languageHint(forPage: record.page, layer: renderer?.textCache.cachedPage(record.page))
        activeDictionaryResult = nil
        displayedDictionaryTabs = []
        isDictionaryLoading = true
        showDictionaryPopover = true

        LocalDictionaryService.shared.lookup(rawSelection: record.quote, languageHint: hint) { [weak self] res in
            guard let self = self, self.dictionaryLookupGeneration == gen else { return }
            self.isDictionaryLoading = false
            self.activeDictionaryResult = res
            self.displayedDictionaryTabs = res?.orderedTabs ?? []
            if let primary = res?.primaryTab {
                self.activeDictionaryTab = primary
            }
        }
    }

    func cycleDictionaryTab(delta: Int = 1) {
        let tabs = displayedDictionaryTabs.isEmpty ? (activeDictionaryResult?.orderedTabs ?? []) : displayedDictionaryTabs
        guard tabs.count > 1 else { return }
        let idx = tabs.firstIndex(of: activeDictionaryTab) ?? 0
        let next = (idx + delta + tabs.count) % tabs.count
        activeDictionaryTab = tabs[next]
    }

    func retryDictionaryLookupAfterRefresh() {
        let quote = dictionaryTargetQuote
        guard LocalDictionaryService.isEligibleSelection(quote) else { return }
        let pageIdx = dictionaryAnnotationRecord?.page ?? activeSelection?.pageIndex ?? currentPageIndex0
        let hint = languageHint(forPage: pageIdx, layer: renderer?.textCache.cachedPage(pageIdx))
        dictionaryLookupGeneration &+= 1
        let gen = dictionaryLookupGeneration
        isDictionaryLoading = true
        LocalDictionaryService.shared.refreshDictionaries(forceClearCache: true) { [weak self] in
            guard let self = self, self.dictionaryLookupGeneration == gen else { return }
            LocalDictionaryService.shared.lookup(rawSelection: quote, languageHint: hint, bypassCache: true) { [weak self] res in
                guard let self = self, self.dictionaryLookupGeneration == gen else { return }
                self.isDictionaryLoading = false
                self.activeDictionaryResult = res
                self.displayedDictionaryTabs = res?.orderedTabs ?? []
                if let primary = res?.primaryTab {
                    self.activeDictionaryTab = primary
                }
            }
        }
    }

    func closeDictionaryPopover() {
        renderer?.canvasView?.invalidatePendingTextGestures()
        showDictionaryPopover = false
        dictionarySessionID = UUID()
        if let rec = dictionaryAnnotationRecord {
            let hasUnsavedDraft = inspectorNoteDrafts[rec.compositeID] != nil
            dictionaryLookupGeneration &+= 1
            dictionaryAnnotationRecord = nil
            dictionaryTopAnchor = nil
            dictionaryBottomAnchor = nil
            activeDictionaryResult = nil
            displayedDictionaryTabs = []
            isDictionaryLoading = false
            renderer?.syncDictionaryRecordSnapshot(nil)
            // If user had an unsaved note draft in the inspector before looking up the word, restore the inspector!
            if hasUnsavedDraft,
               let liveRec = annotationStore.allVisibleItems.first(where: { $0.compositeID == rec.compositeID }) {
                inspectedAnnotation = liveRec
                renderer?.syncInspectedSnapshot(liveRec)
                if liveRec.rect.count == 4, let r = renderer {
                    let midX = CGFloat((liveRec.rect[0] + liveRec.rect[2]) * 0.5)
                    let botY = CGFloat(liveRec.rect[3])
                    inspectedScreenAnchor = r.overlayPoint(forPage: liveRec.page, normPoint: CGPoint(x: midX, y: botY), viewSize: r.viewportSize)
                }
            }
        }
    }

    func saveDictionaryDefinitionToNotes(
        sessionID: UUID,
        noteText: String,
        completion: @escaping (Result<Void, Error>) -> Void
    ) {
        let clean = noteText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else {
            completion(.failure(NSError(domain: "HojaApp", code: 201, userInfo: [NSLocalizedDescriptionKey: "Empty definition"])))
            return
        }
        if let rec = dictionaryAnnotationRecord, !rec.isAgent {
            let pendingDraft = inspectorNoteDrafts[rec.compositeID]
            let savedRevision = pendingDraft?.revision
            annotationStore.appendDefinitionToMark(
                id: rec.id,
                definition: clean,
                unsavedDraft: pendingDraft?.draft,
                expectedBaselineNote: pendingDraft?.baseline ?? rec.note
            ) { [weak self] res in
                switch res {
                case .success(let updated):
                    if let self = self {
                        if let rev = savedRevision {
                            self.clearInspectorNoteDraftIfMatching(for: rec.compositeID, revision: rev)
                        }
                        if self.dictionarySessionID == sessionID {
                            self.dictionaryAnnotationRecord = updated
                        }
                    }
                    completion(.success(()))
                case .failure(let err):
                    completion(.failure(err))
                }
            }
            return
        }
        guard let sel = activeSelection else {
            completion(.failure(NSError(domain: "HojaApp", code: 202, userInfo: [NSLocalizedDescriptionKey: "No active selection"])))
            return
        }
        let color = annotationStore.activeColor
        annotationStore.addMark(
            page: sel.pageIndex,
            style: .highlight,
            color: color,
            rects: sel.rects,
            unionRect: sel.unionRect,
            quote: sel.quote,
            note: clean
        ) { [weak self] res in
            switch res {
            case .success:
                // Only clear selection if it is STILL the same session & selection (never nuke a newer selection!).
                if let self = self,
                   self.dictionarySessionID == sessionID,
                   self.activeSelection == sel {
                    self.activeSelection = nil
                    self.selectionScreenAnchor = nil
                    self.selectionBottomAnchor = nil
                    self.renderer?.syncSelectionSnapshot(nil)
                }
                completion(.success(()))
            case .failure(let err):
                completion(.failure(err))
            }
        }
    }

    func toggleQuickHighlightMode() {
        quickHighlightMode.toggle()
        revealChrome(autoHide: !quickHighlightMode && !isOverview)
    }

    func copyActiveSelection() {
        let text: String?
        if let sel = activeSelection, !sel.quote.isEmpty {
            text = sel.quote
        } else if let insp = inspectedAnnotation, !insp.quote.isEmpty {
            text = insp.quote
        } else {
            text = nil
        }
        guard let str = text else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(str, forType: .string)
    }

    func commitSelectionHighlight(color: AnnotationColor, style: AnnotationStyle, openNoteEditor: Bool) {
        guard let sel = activeSelection else { return }
        annotationStore.activeColor = color
        clearSelection()
        annotationStore.addMark(
            page: sel.pageIndex,
            style: style,
            color: color,
            rects: sel.rects,
            unionRect: sel.unionRect,
            quote: sel.quote,
            note: ""
        ) { [weak self] res in
            guard let self = self else { return }
            if openNoteEditor, !self.showDictionaryPopover, case .success(let rec) = res {
                self.shouldFocusNoteEditor = true
                self.inspectedAnnotation = rec
                self.renderer?.syncInspectedSnapshot(rec)
                if rec.rect.count == 4, let r = self.renderer {
                    let midX = CGFloat((rec.rect[0] + rec.rect[2]) * 0.5)
                    let botY = CGFloat(rec.rect[3])
                    self.inspectedScreenAnchor = r.overlayPoint(forPage: rec.page, normPoint: CGPoint(x: midX, y: botY), viewSize: r.viewportSize)
                }
            }
        }
    }

    func refreshInspectedAnnotation() {
        guard let cur = inspectedAnnotation else { return }
        let updated = annotationStore.allVisibleItems.first { $0.compositeID == cur.compositeID }
        inspectedAnnotation = updated
        renderer?.syncInspectedSnapshot(updated)
    }

    func jumpToAnnotation(_ record: AnnotationRecord) {
        clearSelection()
        closeOverlays()
        shouldFocusNoteEditor = false
        inspectedAnnotation = record
        renderer?.syncInspectedSnapshot(record)
        let yFrac = record.rect.count >= 4 ? Double((record.rect[1] + record.rect[3]) * 0.5).clamped(to: 0.15...0.85) : 0.48
        renderer?.pushHistory()
        renderer?.focusPageForReading(record.page, yFrac: yFrac, animated: true)
        pulseZoomPill()
    }

    func startInteractiveBench() {
        showHud = true
        renderer?.startBenchmark(exitOnComplete: false, outDir: "/tmp/hoja-stacks/bench")
    }
}

final class BoardMetalRenderer: NSObject, CAMetalDisplayLinkDelegate {
    let device: MTLDevice
    let commandQueue: MTLCommandQueue
    let store: BoardStore
    let rasterCache: RasterTileCache
    let textCache: PageTextCache
    weak var viewModel: BoardViewModel?
    weak var canvasView: InteractiveBoardMetalView?

    private let deskPipeline: MTLRenderPipelineState
    private let sheetPipeline: MTLRenderPipelineState
    private let linePipeline: MTLRenderPipelineState
    private let rectPipeline: MTLRenderPipelineState
    private let slugPipeline: MTLRenderPipelineState
    private let rasterPipeline: MTLRenderPipelineState
    private let annotPipeline: MTLRenderPipelineState
    let previewRenderer: PreviewRenderer?

    // Triple-buffered dynamic per-frame GPU buffers (zero CPU/GPU stalls).
    private let inflightSemaphore = DispatchSemaphore(value: 3)
    private var frameSlot = 0
    private var sheetBuffers: [MTLBuffer] = []
    private var pageRelBuffers: [MTLBuffer] = []
    private var annotBuffers: [MTLBuffer] = []
    private let maxAnnotQuadsPerFrame = 4096

    private struct HeadingPulseSnap {
        let pageIndex: Int
        let rects: [[Float]]
        let startTime: CFTimeInterval
        let isFallbackBand: Bool

        static let fadeIn: CFTimeInterval = 0.14
        static let hold: CFTimeInterval = 0.54
        static let fadeOut: CFTimeInterval = 0.57
        static let totalDuration: CFTimeInterval = fadeIn + hold + fadeOut

        func envelope(at now: CFTimeInterval) -> Float {
            let dt = now - startTime
            if dt <= 0 || dt >= Self.totalDuration { return 0 }
            if dt < Self.fadeIn {
                let u = Float(dt / Self.fadeIn)
                return 1.0 - (1.0 - u) * (1.0 - u)
            }
            if dt < Self.fadeIn + Self.hold {
                return 1.0
            }
            let u = Float((dt - (Self.fadeIn + Self.hold)) / Self.fadeOut)
            let s = u * u * (3.0 - 2.0 * u)
            return max(0.0, 1.0 - s)
        }
    }

    // Thread-safe snapshots read on the 120 Hz Metal display-link thread.
    private let annotLock = NSLock()
    private var annotItemsByPage: [Int: [AnnotationRecord]] = [:]
    private var liveSelectionSnap: ActiveTextSelection? = nil
    private var headingPulseSnap: HeadingPulseSnap? = nil
    private var headingPulseGeneration: UInt64 = 0
    private var inspectedCompositeIDSnap: String? = nil
    private var inspectedRecordSnap: AnnotationRecord? = nil
    private var dictionaryRecordSnap: AnnotationRecord? = nil
    private var lastPrefetchedPage: Int = -1

    // Double-precision world camera (center of unobstructed reading desk in world pt).
    var camX: Double = 0
    var camY: Double = 0
    var zoom: Double = 0.02
    /// Left visual inset (pt) reserved for the floating paper sidebar sheet (0 when collapsed).
    var contentLeftInset: Double = 0.0
    var viewportSize: CGSize { canvasView?.bounds.size ?? CGSize(width: 1440, height: 900) }

    func clampedLeftInset(forViewWidth vw: Double) -> Double {
        guard !benchActive else { return 0.0 }
        return min(max(0.0, contentLeftInset), max(0.0, vw * 0.55))
    }

    var effectiveViewportWidth: Double {
        let vw = Double(viewportSize.width)
        return max(vw - clampedLeftInset(forViewWidth: vw), 220.0)
    }

    var contentCenterViewPoint: CGPoint {
        let sz = viewportSize
        let inset = clampedLeftInset(forViewWidth: Double(sz.width))
        return CGPoint(x: (sz.width + CGFloat(inset)) * 0.5, y: sz.height * 0.5)
    }

    func worldPoint(atViewPoint viewPoint: CGPoint, viewSize: CGSize) -> (x: Double, y: Double) {
        let inset = clampedLeftInset(forViewWidth: Double(viewSize.width))
        let sx = Double(viewPoint.x) - (Double(viewSize.width) + inset) * 0.5
        let sy = Double(viewPoint.y) - Double(viewSize.height) * 0.5
        return (camX + sx / zoom, camY + sy / zoom)
    }

    func zoomAroundCenter(factor: Double) {
        let sz = viewportSize
        zoomAround(viewPoint: contentCenterViewPoint, factor: factor, viewSize: sz)
    }
    private var lastReadingPose: (x: Double, y: Double, zoom: Double, page: Int)?
    private(set) var currentCenterPage: Int = 0
    private var navTargetPage: Int = 0
    private var spreadMode: Bool = false
    private var animArcDip: Double = 0.0
    var viewLevel: SpatialViewLevel = .wholeBook

    private struct CameraPose {
        let x: Double
        let y: Double
        let zoom: Double
        let page: Int
    }
    private var backStack: [CameraPose] = []
    private var forwardStack: [CameraPose] = []

    // Smooth animation / inertial velocity.
    private var velX: Double = 0
    private var velY: Double = 0
    private var animStartTime: Double = 0
    private var animDuration: Double = 0
    private var animFrom: (Double, Double, Double) = (0, 0, 1)
    private var animTo: (Double, Double, Double) = (0, 0, 1)
    private var isAnimating = false

    static let livePixelFormat: MTLPixelFormat = .rgba16Float

    var darkMode: Bool = false
    var readingTheme: ReadingTheme = .paperLight
    var einkSettings: EInkSettings = EInkSettings()
    weak var ambientBridge: AmbientLightBridge?
    var highlightedPage: Int = -1
    var previewHighlightPage: Int = -1
    var activeSearchHitPages: Set<Int> = []

    // Real frame & GPU timing telemetry.
    private var lastFrameTime: Double = 0
    private let timingLock = NSLock()
    private var lastHudPublish: Double = 0
    private var smoothedFps: Double = 120.0
    private var latestGpuMs: Double = 0.0

    // Automated benchmark state.
    private var benchActive = false
    private var benchExitOnComplete = false
    private var benchOutDir = "/tmp/hoja-stacks/bench"
    private var benchStageIdx = 0
    private var benchFrameInStage = 0
    private var benchStageFrameMs: [Double] = []
    private var benchStageCpuMs: [Double] = []
    private var benchStageGpuMs: [Double] = []
    private var benchResults: [BenchStageResult] = []
    private var pendingScreenshotPath: String? = nil
    private let screenshotGroup = DispatchGroup()

    lazy var chowEquationPage: Int = {
        if let ch42 = store.chapters.first(where: { $0.title.localizedCaseInsensitiveContains("Chow Homology") }) {
            let start = ch42.firstPage
            let end = min(start + ch42.pageCount, store.pages.count)
            if start + 2 < end {
                for pi in (start + 2)..<end {
                    let sp = store.textSpans[pi]
                    if sp.len > 1200, let base = store.pageTextBytes.baseAddress {
                        let raw = UnsafeRawBufferPointer(start: base.advanced(by: Int(sp.offset)), count: Int(sp.len))
                        let txt = String(decoding: raw, as: UTF8.self)
                        if txt.contains("0GU3") || (txt.contains("Chern") && txt.contains("div(")) {
                            return pi
                        }
                    }
                }
            }
            return min(start + min(10, max(0, ch42.pageCount - 1)), max(0, store.pages.count - 1))
        }
        if let ch1 = store.chapters.first(where: { $0.title.localizedCaseInsensitiveContains("Chapter 1") }) {
            return min(ch1.firstPage, max(0, store.pages.count - 1))
        }
        return min(1, max(0, store.pages.count - 1))
    }()

    init(
        device: MTLDevice,
        commandQueue: MTLCommandQueue,
        store: BoardStore,
        helperPath: String,
        viewModel: BoardViewModel
    ) throws {
        self.device = device
        self.commandQueue = commandQueue
        self.store = store
        self.rasterCache = RasterTileCache(device: device, helperPath: helperPath)
        self.textCache = PageTextCache(pdfURL: store.sourcePdfURL, helperPath: helperPath)
        self.viewModel = viewModel

        // Compile MSL with safe math so Slug's zero/NaN guards are strictly respected.
        let opts = MTLCompileOptions()
        if #available(macOS 15.0, *) {
            opts.mathMode = .safe
        } else {
            opts.fastMathEnabled = false
        }
        let library = try device.makeLibrary(source: SlugShaderSource.metalSource, options: opts)

        func makePipe(vs: String, fs: String, blend: Bool, pixelFormat: MTLPixelFormat) throws -> MTLRenderPipelineState {
            let desc = MTLRenderPipelineDescriptor()
            desc.vertexFunction = library.makeFunction(name: vs)
            desc.fragmentFunction = library.makeFunction(name: fs)
            desc.colorAttachments[0].pixelFormat = pixelFormat
            if blend {
                let ca = desc.colorAttachments[0]!
                ca.isBlendingEnabled = true
                ca.rgbBlendOperation = .add
                ca.alphaBlendOperation = .add
                ca.sourceRGBBlendFactor = .one
                ca.destinationRGBBlendFactor = .oneMinusSourceAlpha
                ca.sourceAlphaBlendFactor = .one
                ca.destinationAlphaBlendFactor = .oneMinusSourceAlpha
            }
            return try device.makeRenderPipelineState(descriptor: desc)
        }

        let liveFmt = Self.livePixelFormat
        self.deskPipeline = try makePipe(vs: "desk_grid_vs", fs: "desk_grid_fs", blend: true, pixelFormat: liveFmt)
        self.sheetPipeline = try makePipe(vs: "page_sheet_vs", fs: "page_sheet_fs", blend: true, pixelFormat: liveFmt)
        self.linePipeline = try makePipe(vs: "line_lod_vs", fs: "line_lod_fs", blend: true, pixelFormat: liveFmt)
        self.rectPipeline = try makePipe(vs: "rect_vs", fs: "rect_fs", blend: true, pixelFormat: liveFmt)
        self.slugPipeline = try makePipe(vs: "slug_vs", fs: "slug_fs", blend: true, pixelFormat: liveFmt)
        self.rasterPipeline = try makePipe(vs: "raster_vs", fs: "raster_fs", blend: true, pixelFormat: liveFmt)
        self.annotPipeline = try makePipe(vs: "annot_vs", fs: "annot_fs", blend: true, pixelFormat: liveFmt)

        // PreviewRenderer renders into .bgra8Unorm_srgb offscreen thumbnails; build matching pipelines from the same library.
        let prevSheet = try makePipe(vs: "page_sheet_vs", fs: "page_sheet_fs", blend: true, pixelFormat: .bgra8Unorm_srgb)
        let prevLine = try makePipe(vs: "line_lod_vs", fs: "line_lod_fs", blend: true, pixelFormat: .bgra8Unorm_srgb)
        let prevRect = try makePipe(vs: "rect_vs", fs: "rect_fs", blend: true, pixelFormat: .bgra8Unorm_srgb)
        let prevSlug = try makePipe(vs: "slug_vs", fs: "slug_fs", blend: true, pixelFormat: .bgra8Unorm_srgb)
        let prevRaster = try makePipe(vs: "raster_vs", fs: "raster_fs", blend: true, pixelFormat: .bgra8Unorm_srgb)
        self.previewRenderer = PreviewRenderer(
            device: device,
            store: store,
            rasterCache: self.rasterCache,
            sheetPipeline: prevSheet,
            linePipeline: prevLine,
            rectPipeline: prevRect,
            slugPipeline: prevSlug,
            rasterPipeline: prevRaster
        )

        let pageCount = max(1, store.pages.count)
        for _ in 0..<3 {
            guard let sb = device.makeBuffer(length: pageCount * MemoryLayout<PageSheetGPU>.stride, options: .storageModeShared),
                  let rb = device.makeBuffer(length: pageCount * MemoryLayout<SIMD2<Float>>.stride, options: .storageModeShared),
                  let ab = device.makeBuffer(length: maxAnnotQuadsPerFrame * MemoryLayout<AnnotQuadGPU>.stride, options: .storageModeShared) else {
                throw NSError(domain: "HojaMetal", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to allocate frame buffers"])
            }
            sheetBuffers.append(sb)
            pageRelBuffers.append(rb)
            annotBuffers.append(ab)
        }

        super.init()
        fitWholeBoard(animated: false)
        syncAnnotationsSnapshot()
    }

    func syncAnnotationsSnapshot(_ explicitItems: [AnnotationRecord]? = nil) {
        let items = explicitItems ?? viewModel?.annotationStore.allVisibleItems ?? []
        var grouped: [Int: [AnnotationRecord]] = [:]
        for item in items {
            grouped[item.page, default: []].append(item)
        }
        annotLock.lock()
        annotItemsByPage = grouped
        annotLock.unlock()
    }

    func syncSelectionSnapshot(_ sel: ActiveTextSelection?) {
        annotLock.lock()
        liveSelectionSnap = sel
        if sel != nil {
            headingPulseSnap = nil
        }
        annotLock.unlock()
    }

    func triggerHeadingPulse(pageIndex: Int, title: String?, hintYFrac: Double?, delay: CFTimeInterval) {
        headingPulseGeneration &+= 1
        let gen = headingPulseGeneration
        annotLock.lock()
        headingPulseSnap = nil
        annotLock.unlock()

        let trimmedTitle = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let targetStart = CACurrentMediaTime() + max(0.0, delay)

        let publishFallback: () -> Void = { [weak self] in
            guard let self = self, self.headingPulseGeneration == gen else { return }
            guard let y = hintYFrac, y.isFinite, y >= 0.02, y <= 0.96 else { return }
            let yf = Float(y)
            let band: [[Float]] = [[0.08, max(0, yf - 0.012), 0.92, min(1, yf + 0.022)]]
            self.annotLock.lock()
            self.headingPulseSnap = HeadingPulseSnap(
                pageIndex: pageIndex,
                rects: band,
                startTime: max(CACurrentMediaTime(), targetStart),
                isFallbackBand: true
            )
            self.annotLock.unlock()
        }

        guard !trimmedTitle.isEmpty else {
            publishFallback()
            return
        }

        textCache.requestPage(pageIndex) { [weak self] layer in
            guard let self = self, self.headingPulseGeneration == gen else { return }
            if let layer = layer,
               let rects = layer.matchHeadingRects(forTitle: trimmedTitle, hintYFrac: hintYFrac),
               !rects.isEmpty {
                self.annotLock.lock()
                self.headingPulseSnap = HeadingPulseSnap(
                    pageIndex: pageIndex,
                    rects: rects,
                    startTime: max(CACurrentMediaTime(), targetStart),
                    isFallbackBand: false
                )
                self.annotLock.unlock()
            } else {
                publishFallback()
            }
        }
    }

    func syncInspectedSnapshot(_ rec: AnnotationRecord?) {
        annotLock.lock()
        inspectedRecordSnap = rec
        inspectedCompositeIDSnap = rec?.compositeID
        annotLock.unlock()
    }

    func syncDictionaryRecordSnapshot(_ rec: AnnotationRecord?) {
        annotLock.lock()
        dictionaryRecordSnap = rec
        annotLock.unlock()
    }

    func pageNormPoint(atViewPoint viewPoint: CGPoint, viewSize: CGSize) -> (pageIndex: Int, normPoint: CGPoint)? {
        let (wx, wy) = worldPoint(atViewPoint: viewPoint, viewSize: viewSize)
        let pages = store.pages
        for i in 0..<pages.count {
            let p = pages[i]
            let pw = Double(p.width)
            let ph = Double(p.height)
            if wx >= p.worldX && wx <= p.worldX + pw &&
               wy >= p.worldY && wy <= p.worldY + ph {
                let nx = (wx - p.worldX) / max(pw, 1.0)
                let ny = (wy - p.worldY) / max(ph, 1.0)
                return (i, CGPoint(x: nx, y: ny))
            }
        }
        return nil
    }

    func screenPoint(forPage pageIndex: Int, normPoint: CGPoint, viewSize: CGSize) -> CGPoint? {
        guard pageIndex >= 0 && pageIndex < store.pages.count else { return nil }
        let p = store.pages[pageIndex]
        let wx = p.worldX + Double(normPoint.x) * Double(p.width)
        let wy = p.worldY + Double(normPoint.y) * Double(p.height)
        let inset = clampedLeftInset(forViewWidth: Double(viewSize.width))
        let sx = (wx - camX) * zoom + (Double(viewSize.width) + inset) * 0.5
        let sy = (wy - camY) * zoom + Double(viewSize.height) * 0.5
        return CGPoint(x: sx, y: sy)
    }

    /// Screen point expressed in `overlaysHost` local coordinates (origin X = leftInset).
    func overlayPoint(forPage pageIndex: Int, normPoint: CGPoint, viewSize: CGSize) -> CGPoint? {
        guard let pt = screenPoint(forPage: pageIndex, normPoint: normPoint, viewSize: viewSize) else { return nil }
        let inset = clampedLeftInset(forViewWidth: Double(viewSize.width))
        return CGPoint(x: pt.x - CGFloat(inset), y: pt.y)
    }

    func wholeBoardFitZoom() -> Double {
        let w = max(store.header.worldMaxX - store.header.worldMinX, 612.0)
        let h = max(store.header.worldMaxY - store.header.worldMinY, 792.0)
        let sz = viewportSize
        let vw = max(effectiveViewportWidth, 100.0)
        let vh = max(Double(sz.height), 100.0)
        return min((vw * 0.90) / w, (vh * 0.80) / h).clamped(to: 0.002...2.0)
    }

    func chapterBounds(for chapterIndex: Int) -> (minX: Double, minY: Double, w: Double, h: Double)? {
        let range = store.chapterPageRange(for: chapterIndex)
        guard !range.isEmpty else { return nil }
        var minX = Double.infinity
        var minY = Double.infinity
        var maxX = -Double.infinity
        var maxY = -Double.infinity
        for pi in range {
            let p = store.pages[pi]
            minX = min(minX, p.worldX)
            minY = min(minY, p.worldY)
            maxX = max(maxX, p.worldX + Double(p.width))
            maxY = max(maxY, p.worldY + Double(p.height))
        }
        let w = max(maxX - minX, 612.0)
        let h = max(maxY - minY, 792.0)
        return (minX, minY, w, h)
    }

    func chapterFitZoom(for chapterIndex: Int) -> Double {
        guard let b = chapterBounds(for: chapterIndex) else { return wholeBoardFitZoom() }
        let sz = viewportSize
        let vw = max(effectiveViewportWidth, 200.0)
        let vh = max(Double(sz.height), 200.0)
        let z = min((vw * 0.86) / b.w, (vh * 0.74) / b.h)
        let firstPage = (chapterIndex >= 0 && chapterIndex < store.chapters.count)
            ? store.chapters[chapterIndex].firstPage
            : 0
        let maxZ = readingZoom(for: firstPage) * 0.92
        return min(z, maxZ).clamped(to: 0.004...1.6)
    }

    func classifyViewLevel(forZoom z: Double, page: Int) -> SpatialViewLevel {
        let fitBook = wholeBoardFitZoom()
        if z <= fitBook * 1.55 {
            return .wholeBook
        }
        if !store.chapters.isEmpty && page >= 0 && page < store.pages.count {
            let chIdx = Int(store.pages[page].chapterIndex)
            let fitCh = chapterFitZoom(for: chIdx)
            let readZ = readingZoom(for: page)
            if readZ > fitCh * 1.28 && z <= fitCh * 1.38 {
                return .chapterSheet
            }
        }
        return .reading
    }

    func syncViewLevel(forZoom z: Double, page: Int? = nil) {
        let p = page ?? currentCenterPage
        let lvl = classifyViewLevel(forZoom: z, page: p)
        viewLevel = lvl
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = lvl
            if lvl != .reading {
                self.viewModel?.revealChrome(autoHide: false)
                self.viewModel?.revealBottomChrome(autoHide: false)
            }
        }
    }

    func setSpreadMode(_ enabled: Bool) {
        spreadMode = enabled
    }

    private func publishHistoryState() {
        let b = !backStack.isEmpty
        let f = !forwardStack.isEmpty
        DispatchQueue.main.async {
            self.viewModel?.canGoBack = b
            self.viewModel?.canGoForward = f
        }
    }

    func pushHistory() {
        let pose = CameraPose(x: camX, y: camY, zoom: zoom, page: currentCenterPage)
        if let last = backStack.last,
           abs(last.x - pose.x) < 10 && abs(last.y - pose.y) < 10 && abs(last.zoom - pose.zoom) < 0.02 {
            return
        }
        backStack.append(pose)
        if backStack.count > 64 { backStack.removeFirst() }
        forwardStack.removeAll()
        publishHistoryState()
    }

    func goBack() {
        guard let target = backStack.popLast() else { return }
        forwardStack.append(CameraPose(x: camX, y: camY, zoom: zoom, page: currentCenterPage))
        navTargetPage = target.page
        let lvl = classifyViewLevel(forZoom: target.zoom, page: target.page)
        viewLevel = lvl
        highlightedPage = (lvl != .reading) ? target.page : -1
        setCamera(x: target.x, y: target.y, zoom: target.zoom, animated: true, duration: 0.40)
        publishHistoryState()
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = lvl
            self.viewModel?.pulseZoomPill()
            if lvl != .reading {
                self.viewModel?.revealChrome(autoHide: false)
                self.viewModel?.revealBottomChrome(autoHide: false)
            }
        }
    }

    func goForward() {
        guard let target = forwardStack.popLast() else { return }
        backStack.append(CameraPose(x: camX, y: camY, zoom: zoom, page: currentCenterPage))
        navTargetPage = target.page
        let lvl = classifyViewLevel(forZoom: target.zoom, page: target.page)
        viewLevel = lvl
        highlightedPage = (lvl != .reading) ? target.page : -1
        setCamera(x: target.x, y: target.y, zoom: target.zoom, animated: true, duration: 0.40)
        publishHistoryState()
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = lvl
            self.viewModel?.pulseZoomPill()
            if lvl != .reading {
                self.viewModel?.revealChrome(autoHide: false)
                self.viewModel?.revealBottomChrome(autoHide: false)
            }
        }
    }

    private func sameRow(_ a: Int, _ b: Int) -> Bool {
        guard a >= 0, b >= 0, a < store.pages.count, b < store.pages.count else { return false }
        return abs(store.pages[a].worldY - store.pages[b].worldY) < 12.0
    }

    func readingZoom(for pageIndex: Int) -> Double {
        guard pageIndex >= 0 && pageIndex < store.pages.count else { return 1.15 }
        let p = store.pages[pageIndex]
        let sz = viewportSize
        let vw = max(effectiveViewportWidth, 300.0)
        let vh = max(Double(sz.height), 300.0)
        if spreadMode && sameRow(pageIndex, pageIndex + 1) {
            let p2 = store.pages[pageIndex + 1]
            let spreadW = (p2.worldX + Double(p2.width)) - p.worldX
            let spreadH = max(Double(p.height), Double(p2.height))
            let zH = (vh * 0.88) / max(spreadH, 1.0)
            let zW = (vw * 0.90) / max(spreadW, 1.0)
            return min(zH, zW).clamped(to: 0.45...1.8)
        }
        let zH = (vh * 0.90) / max(Double(p.height), 1.0)
        let widthFrac = vw < 620.0 ? 0.88 : 0.68
        let zW = (vw * widthFrac) / max(Double(p.width), 1.0)
        return min(zH, zW).clamped(to: 0.35...2.2)
    }

    private func readingTargetCenter(for pageIndex: Int, yFrac: Double) -> (Double, Double) {
        let p = store.pages[pageIndex]
        if spreadMode && sameRow(pageIndex, pageIndex + 1) {
            let p2 = store.pages[pageIndex + 1]
            let cx = 0.5 * (p.worldX + p2.worldX + Double(p2.width))
            let cy = p.worldY + Double(max(p.height, p2.height)) * yFrac
            return (cx, cy)
        }
        return (p.worldX + Double(p.width) * 0.50, p.worldY + Double(p.height) * yFrac)
    }

    func fitWholeBoard(animated: Bool) {
        let fitZ = wholeBoardFitZoom()
        if viewLevel == .reading || zoom > fitZ * 2.2 {
            lastReadingPose = (camX, camY, zoom, currentCenterPage)
        }
        viewLevel = .wholeBook
        highlightedPage = currentCenterPage
        let w = max(store.header.worldMaxX - store.header.worldMinX, 612.0)
        let h = max(store.header.worldMaxY - store.header.worldMinY, 792.0)
        let cx = store.header.worldMinX + w * 0.5
        let cy = store.header.worldMinY + h * 0.5
        setCamera(x: cx, y: cy, zoom: fitZ, animated: animated, duration: 0.46)
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = .wholeBook
            self.viewModel?.revealChrome(autoHide: false)
            self.viewModel?.revealBottomChrome(autoHide: false)
        }
    }

    func fitChapter(_ chapterIndex: Int, animated: Bool) {
        guard !store.chapters.isEmpty else {
            fitWholeBoard(animated: animated)
            return
        }
        let clampedCh = max(0, min(chapterIndex, store.chapters.count - 1))
        let ch = store.chapters[clampedCh]
        guard let b = chapterBounds(for: clampedCh) else {
            fitWholeBoard(animated: animated)
            return
        }
        if viewLevel == .reading {
            lastReadingPose = (camX, camY, zoom, currentCenterPage)
        }
        let fitZ = chapterFitZoom(for: clampedCh)
        let curInCh = (currentCenterPage >= ch.firstPage && currentCenterPage < ch.firstPage + ch.pageCount)
            ? currentCenterPage
            : ch.firstPage
        navTargetPage = curInCh
        highlightedPage = curInCh
        viewLevel = .chapterSheet
        let cx = b.minX + b.w * 0.5
        let cy = b.minY + b.h * 0.5
        setCamera(x: cx, y: cy, zoom: fitZ, animated: animated, duration: 0.42)
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = .chapterSheet
            self.viewModel?.revealChrome(autoHide: false)
            self.viewModel?.revealBottomChrome(autoHide: false)
        }
    }

    func toggleChapterContactSheet() {
        guard !store.chapters.isEmpty else {
            toggleOverview()
            return
        }
        switch viewLevel {
        case .reading:
            let chIdx = Int(store.pages[currentCenterPage].chapterIndex)
            fitChapter(chIdx, animated: true)
        case .chapterSheet:
            let targetPage: Int
            if let saved = lastReadingPose,
               saved.page >= 0, saved.page < store.pages.count,
               Int(store.pages[saved.page].chapterIndex) == Int(store.pages[navTargetPage].chapterIndex) {
                viewLevel = .reading
                highlightedPage = -1
                setCamera(x: saved.x, y: saved.y, zoom: saved.zoom, animated: true, duration: 0.38)
                DispatchQueue.main.async {
                    self.viewModel?.viewLevel = .reading
                    self.viewModel?.revealChrome(autoHide: true)
                    self.viewModel?.revealBottomChrome(autoHide: true)
                }
                return
            } else {
                targetPage = navTargetPage
            }
            focusPageForReading(targetPage, animated: true)
        case .wholeBook:
            let chIdx = Int(store.pages[currentCenterPage].chapterIndex)
            fitChapter(chIdx, animated: true)
        }
    }

    func toggleOverview() {
        let fitZ = wholeBoardFitZoom()
        if viewLevel == .wholeBook || zoom <= fitZ * 1.55 {
            highlightedPage = -1
            if let saved = lastReadingPose {
                let lvl = classifyViewLevel(forZoom: saved.zoom, page: saved.page)
                viewLevel = lvl
                setCamera(x: saved.x, y: saved.y, zoom: saved.zoom, animated: true, duration: 0.44)
                DispatchQueue.main.async {
                    self.viewModel?.viewLevel = lvl
                    self.viewModel?.revealChrome(autoHide: lvl == .reading)
                    self.viewModel?.revealBottomChrome(autoHide: lvl == .reading)
                }
            } else {
                focusPageForReading(chowEquationPage, animated: true)
            }
        } else {
            fitWholeBoard(animated: true)
        }
    }

    func focusPageForReading(_ pageIndex: Int, yFrac: Double = 0.48, keepZoom: Bool = false, animated: Bool) {
        let clamped = max(0, min(pageIndex, store.pages.count - 1))
        navTargetPage = clamped
        if !animated {
            currentCenterPage = clamped
        }
        highlightedPage = -1
        viewLevel = .reading
        let targetZ = keepZoom ? max(zoom, readingZoom(for: clamped)) : readingZoom(for: clamped)
        let (cx, cy) = readingTargetCenter(for: clamped, yFrac: yFrac)
        let dist = hypot(cx - camX, cy - camY)
        let dur: Double = dist < 1600 ? 0.28 : (dist < 14000 ? 0.40 : 0.50)
        setCamera(x: cx, y: cy, zoom: targetZ, animated: animated, duration: dur)
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = .reading
            self.viewModel?.visitedPages.insert(clamped)
            self.viewModel?.revealChrome(autoHide: true)
            self.viewModel?.revealBottomChrome(autoHide: true)
        }
    }

    func focusOutlineTarget(_ pageIndex: Int, yFrac: Double?, preserveReadingZoom: Bool, animated: Bool) {
        guard !store.pages.isEmpty else { return }
        let clamped = max(0, min(pageIndex, store.pages.count - 1))
        let targetZ = preserveReadingZoom ? max(zoom, readingZoom(for: clamped)) : readingZoom(for: clamped)
        let p = store.pages[clamped]
        let pageH = max(Double(p.height), 1.0)
        let halfViewH = (Double(viewportSize.height) * 0.5) / max(targetZ, 1e-6)

        // Compute horizontal center (honoring 2-page spread) independently from vertical destination geometry.
        let (cx, _) = readingTargetCenter(for: clamped, yFrac: 0.48)
        let cy: Double
        if pageH <= halfViewH * 1.92 {
            // Whole page fits cleanly in viewport: center vertically on the destination page.
            cy = p.worldY + pageH * 0.48
        } else {
            let margin = 28.0 / max(targetZ, 1e-6)
            let minCamY = p.worldY + halfViewH - margin
            let maxCamY = p.worldY + pageH - halfViewH + margin
            if let destY = yFrac, destY.isFinite {
                let clampedDestY = destY.clamped(to: 0.0...1.0)
                let destWorldY = p.worldY + clampedDestY * pageH
                // Place the destination heading in the upper reading zone while guaranteeing it stays onscreen.
                let desiredCamY = destWorldY + halfViewH * 0.55
                let pageClamped = (minCamY <= maxCamY) ? desiredCamY.clamped(to: minCamY...maxCamY) : (p.worldY + pageH * 0.5)
                let visibleLo = destWorldY - halfViewH + margin
                let visibleHi = destWorldY + halfViewH - margin
                cy = (visibleLo <= visibleHi) ? pageClamped.clamped(to: visibleLo...visibleHi) : destWorldY
            } else {
                // Land right at the top margin of the destination page without cutting off line 1.
                cy = (minCamY <= maxCamY) ? minCamY : (p.worldY + pageH * 0.5)
            }
        }

        navTargetPage = clamped
        highlightedPage = -1
        viewLevel = .reading
        let dist = hypot(cx - camX, cy - camY)
        let dur: Double = dist < 1600 ? 0.28 : (dist < 14000 ? 0.40 : 0.50)
        setCamera(x: cx, y: cy, zoom: targetZ, animated: animated, duration: dur)
        DispatchQueue.main.async {
            guard self.viewModel?.renderer === self else { return }
            self.viewModel?.viewLevel = .reading
            self.viewModel?.visitedPages.insert(clamped)
            self.viewModel?.revealChrome(autoHide: true)
            self.viewModel?.revealBottomChrome(autoHide: true)
        }
    }

    func fitCurrentPage(animated: Bool) {
        focusPageForReading(currentCenterPage, yFrac: 0.48, keepZoom: false, animated: animated)
    }

    func stepPage(delta: Int) {
        let count = store.pages.count
        guard count > 0 else { return }
        let basePage = isAnimating ? navTargetPage : currentCenterPage
        let step: Int
        if spreadMode {
            if delta > 0 {
                step = sameRow(basePage, basePage + 1) ? 2 : 1
            } else {
                step = (basePage >= 2 && sameRow(basePage - 2, basePage - 1)) ? -2 : -1
            }
        } else {
            step = delta
        }
        let target = max(0, min(basePage + step, count - 1))
        if target == basePage && zoom > wholeBoardFitZoom() * 1.8 { return }

        // Preserve user's comfortable reading zoom if already zoomed in; align cleanly to page top/center.
        let inReading = viewLevel == .reading
        let targetZ = inReading ? zoom : readingZoom(for: target)
        let p = store.pages[target]
        let halfViewH = (Double(viewportSize.height) * 0.5) / targetZ
        let yFrac: Double
        if Double(p.height) <= halfViewH * 1.92 {
            yFrac = 0.48 // full page fits cleanly in viewport
        } else {
            // Zoomed in past page height: land right at the top margin of the next page (or bottom if going back).
            let topMarginY = p.worldY + halfViewH - 28.0 / targetZ
            yFrac = ((topMarginY - p.worldY) / max(Double(p.height), 1.0)).clamped(to: 0.15...0.50)
        }
        navTargetPage = target
        highlightedPage = -1
        viewLevel = .reading
        let (cx, cy) = readingTargetCenter(for: target, yFrac: yFrac)
        let dist = hypot(cx - camX, cy - camY)
        let dur: Double = dist < 1600 ? 0.26 : (dist < 14000 ? 0.38 : 0.48)
        setCamera(x: cx, y: cy, zoom: targetZ, animated: true, duration: dur)
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = .reading
            self.viewModel?.visitedPages.insert(target)
            self.viewModel?.notifyReadingScroll()
        }
    }

    func stepChapter(delta: Int) {
        guard !store.chapters.isEmpty else { return }
        let basePage = isAnimating ? navTargetPage : currentCenterPage
        let curCh = Int(store.pages[basePage].chapterIndex)
        let nextCh = max(0, min(curCh + delta, store.chapters.count - 1))
        guard nextCh != curCh else { return }
        pushHistory()
        if viewLevel == .chapterSheet {
            fitChapter(nextCh, animated: true)
        } else {
            focusPageForReading(store.chapters[nextCh].firstPage, animated: true)
        }
    }

    func scrollReading(down: Bool, pageStep: Bool) {
        let basePage = isAnimating ? navTargetPage : currentCenterPage
        guard basePage >= 0 && basePage < store.pages.count else { return }
        if zoom <= wholeBoardFitZoom() * 1.8 {
            focusPageForReading(basePage, animated: true)
            return
        }
        let p = store.pages[basePage]
        let curY = isAnimating ? animTo.1 : camY
        let curX = isAnimating ? animTo.0 : camX
        let curZ = isAnimating ? animTo.2 : zoom
        let vhWorld = Double(viewportSize.height) / curZ
        let halfH = vhWorld * 0.5
        let pageTop = p.worldY
        let pageBottom = p.worldY + Double(p.height)

        if down {
            if curY + halfH >= pageBottom - 18.0 {
                stepPage(delta: 1)
                return
            }
            let stepY = vhWorld * (pageStep ? 0.78 : 0.30)
            let nextY = min(curY + stepY, max(pageTop + halfH, pageBottom - halfH + 12.0))
            setCamera(x: curX, y: nextY, zoom: curZ, animated: true, duration: pageStep ? 0.24 : 0.16)
        } else {
            if curY - halfH <= pageTop + 18.0 {
                let prevIdx = max(0, basePage - 1)
                if prevIdx != basePage {
                    let prevP = store.pages[prevIdx]
                    let yFrac: Double
                    if Double(prevP.height) <= halfH * 1.92 {
                        yFrac = 0.48
                    } else {
                        let botY = prevP.worldY + Double(prevP.height) - halfH + 24.0 / curZ
                        yFrac = ((botY - prevP.worldY) / max(Double(prevP.height), 1.0)).clamped(to: 0.48...0.85)
                    }
                    navTargetPage = prevIdx
                    let (cx, cy) = readingTargetCenter(for: prevIdx, yFrac: yFrac)
                    setCamera(x: cx, y: cy, zoom: curZ, animated: true, duration: 0.28)
                }
                return
            }
            let stepY = vhWorld * (pageStep ? 0.78 : 0.30)
            let nextY = max(curY - stepY, min(pageBottom - halfH, pageTop + halfH - 12.0))
            setCamera(x: curX, y: nextY, zoom: curZ, animated: true, duration: pageStep ? 0.24 : 0.16)
        }
        DispatchQueue.main.async {
            self.viewModel?.notifyReadingScroll()
        }
    }

    func beginScrub() {
        pushHistory()
    }

    func scrubToPage(_ pageIndex: Int) {
        let clamped = max(0, min(pageIndex, store.pages.count - 1))
        navTargetPage = clamped
        highlightedPage = -1
        viewLevel = .reading
        let targetZ = (zoom <= wholeBoardFitZoom() * 2.0 || zoom < readingZoom(for: clamped) * 0.72)
            ? readingZoom(for: clamped)
            : zoom
        let (cx, cy) = readingTargetCenter(for: clamped, yFrac: 0.48)
        setCamera(x: cx, y: cy, zoom: targetZ, animated: true, duration: 0.14)
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = .reading
            self.viewModel?.visitedPages.insert(clamped)
        }
    }

    func hitTestPage(viewPoint: CGPoint, viewSize: CGSize) -> Int? {
        let (wx, wy) = worldPoint(atViewPoint: viewPoint, viewSize: viewSize)
        let pages = store.pages
        for i in 0..<pages.count {
            let p = pages[i]
            if wx >= p.worldX && wx <= p.worldX + Double(p.width) &&
               wy >= p.worldY && wy <= p.worldY + Double(p.height) {
                return i
            }
        }
        return nil
    }

    func focusPage(_ pageIndex: Int, yFrac: Double = 0.44, targetZoom: Double, animated: Bool) {
        guard pageIndex >= 0 && pageIndex < store.pages.count else { return }
        let p = store.pages[pageIndex]
        let cx = p.worldX + Double(p.width) * 0.50
        let cy = p.worldY + Double(p.height) * yFrac
        setCamera(x: cx, y: cy, zoom: targetZoom.clamped(to: 0.002...35.0), animated: animated)
    }

    func setCamera(x: Double, y: Double, zoom z: Double, animated: Bool, duration: Double = 0.45) {
        velX = 0
        velY = 0
        if !animated {
            isAnimating = false
            animArcDip = 0
            camX = x
            camY = y
            zoom = z
            return
        }
        animFrom = (camX, camY, zoom)
        animTo = (x, y, z)
        animStartTime = CFAbsoluteTimeGetCurrent()
        animDuration = duration
        // Subtle zoom-out flight arc ONLY on long cross-book jumps while zoomed in (zero wobble on adjacent turns).
        let dist = hypot(x - camX, y - camY)
        let minZ = min(zoom, z)
        if dist > 4500.0 && minZ > wholeBoardFitZoom() * 3.0 {
            animArcDip = min(0.75, log(dist / 3500.0) * 0.24)
        } else {
            animArcDip = 0.0
        }
        isAnimating = true
    }

    func panByScreenDelta(dx: Double, dy: Double) {
        isAnimating = false
        camX -= dx / zoom
        camY -= dy / zoom
    }

    func applyInertia(vx: Double, vy: Double) {
        isAnimating = false
        velX = vx
        velY = vy
    }

    func captureReadingPose() -> DocumentReadingPose {
        let rawLevel: String
        switch viewLevel {
        case .wholeBook: rawLevel = "wholeBook"
        case .chapterSheet: rawLevel = "chapterSheet"
        case .reading: rawLevel = "reading"
        }
        return DocumentReadingPose(
            camX: camX,
            camY: camY,
            zoom: zoom,
            pageIndex: currentCenterPage,
            viewLevelRaw: rawLevel,
            isSpreadMode: spreadMode
        )
    }

    func restoreReadingPose(_ pose: DocumentReadingPose) {
        let clampedPage = max(0, min(pose.pageIndex, max(0, store.pages.count - 1)))
        let clampedZoom = pose.zoom.clamped(to: 0.002...35.0)
        spreadMode = pose.isSpreadMode
        currentCenterPage = clampedPage
        navTargetPage = clampedPage
        let lvl: SpatialViewLevel
        switch pose.viewLevelRaw {
        case "wholeBook": lvl = .wholeBook
        case "chapterSheet": lvl = .chapterSheet
        case "reading": lvl = .reading
        default: lvl = classifyViewLevel(forZoom: clampedZoom, page: clampedPage)
        }
        viewLevel = lvl
        highlightedPage = (lvl == .reading) ? -1 : clampedPage
        setCamera(x: pose.camX, y: pose.camY, zoom: clampedZoom, animated: false)
        DispatchQueue.main.async {
            self.viewModel?.isSpreadMode = pose.isSpreadMode
            self.viewModel?.viewLevel = lvl
            self.viewModel?.revealChrome(autoHide: lvl == .reading)
            self.viewModel?.revealBottomChrome(autoHide: lvl == .reading)
        }
    }

    func zoomAround(viewPoint: CGPoint, factor: Double, viewSize: CGSize) {
        isAnimating = false
        let oldZoom = zoom
        let newZoom = (oldZoom * factor).clamped(to: 0.002...35.0)
        let inset = clampedLeftInset(forViewWidth: Double(viewSize.width))
        let sx = Double(viewPoint.x) - (Double(viewSize.width) + inset) * 0.5
        let sy = Double(viewPoint.y) - Double(viewSize.height) * 0.5
        let worldX = camX + sx / oldZoom
        let worldY = camY + sy / oldZoom
        zoom = newZoom
        camX = worldX - sx / newZoom
        camY = worldY - sy / newZoom
        let lvl = classifyViewLevel(forZoom: newZoom, page: currentCenterPage)
        viewLevel = lvl
        DispatchQueue.main.async {
            self.viewModel?.viewLevel = lvl
            self.viewModel?.pulseZoomPill()
            if lvl != .reading {
                self.viewModel?.revealChrome(autoHide: false)
                self.viewModel?.revealBottomChrome(autoHide: false)
            }
        }
    }

    // -----------------------------------------------------------------------
    // Automated 5-stage 120 FPS Benchmark Sweep (with Retina PNG proof capture)
    // -----------------------------------------------------------------------

    private struct BenchStageSpec {
        let name: String
        let frames: Int
        let screenshotFrame: Int
        let fileName: String
        let dark: Bool
    }

    private let benchStages: [BenchStageSpec] = [
        BenchStageSpec(name: "1_full_board_7692_pages", frames: 150, screenshotFrame: 75, fileName: "01-overview-7692-pages.png", dark: false),
        BenchStageSpec(name: "2_mid_zoom_multi_chapter", frames: 150, screenshotFrame: 75, fileName: "02-mid-zoom-chapters.png", dark: false),
        BenchStageSpec(name: "3_ch42_reading_125pct", frames: 150, screenshotFrame: 75, fileName: "03-ch42-reading-125pct.png", dark: false),
        BenchStageSpec(name: "4_ch42_macro_1750pct_slug", frames: 150, screenshotFrame: 75, fileName: "04-ch42-macro-1750pct-light.png", dark: false),
        BenchStageSpec(name: "5_oklab_dark_1750pct_slug", frames: 150, screenshotFrame: 75, fileName: "05-ch42-macro-1750pct-dark.png", dark: true),
    ]

    func startBenchmark(exitOnComplete: Bool, outDir: String) {
        try? FileManager.default.createDirectory(atPath: outDir, withIntermediateDirectories: true)
        benchActive = true
        benchExitOnComplete = exitOnComplete
        benchOutDir = outDir
        benchStageIdx = 0
        benchFrameInStage = 0
        benchStageFrameMs.removeAll()
        benchStageCpuMs.removeAll()
        benchStageGpuMs.removeAll()
        benchResults.removeAll()
        isAnimating = false
        velX = 0
        velY = 0
        DispatchQueue.main.async {
            self.viewModel?.benchStatus = "Running 5-stage 120 FPS ProMotion benchmark…"
        }
    }

    private func advanceBenchmarkCamera(viewSize: CGSize) {
        guard benchActive, benchStageIdx < benchStages.count else { return }
        let spec = benchStages[benchStageIdx]
        let t = Double(benchFrameInStage) / Double(max(1, spec.frames - 1))

        let w = max(store.header.worldMaxX - store.header.worldMinX, 612.0)
        let h = max(store.header.worldMaxY - store.header.worldMinY, 792.0)
        let fitZ = min((Double(viewSize.width) * 0.92) / w, (Double(viewSize.height) * 0.88) / h).clamped(to: 0.002...2.0)

        let pIdx = chowEquationPage
        let p = store.pages[pIdx]
        let px = p.worldX + Double(p.width) * 0.50
        let pyRead = p.worldY + Double(p.height) * 0.48
        // Aim directly at display equation Remark 42.19.2: ⨁ K_1^M(κ(x)) →^∂ ⨁ K_0^M(κ(x)) → CH_k(X) → 0
        let pyEq = p.worldY + Double(p.height) * 0.568

        switch benchStageIdx {
        case 0:
            let angle = t * Double.pi * 2.0
            zoom = fitZ * (1.0 + 0.08 * sin(angle))
            camX = store.header.worldMinX + w * 0.5 + cos(angle) * w * 0.02
            camY = store.header.worldMinY + h * 0.5 + sin(angle) * h * 0.02
        case 1:
            zoom = 0.16 + 0.03 * sin(t * Double.pi)
            camX = px + (t - 0.5) * 3200.0
            camY = pyRead + (t - 0.5) * 1400.0
        case 2:
            zoom = 1.25
            camX = px + (t - 0.5) * 900.0
            camY = pyRead + sin(t * Double.pi * 2.0) * 140.0
        case 3:
            zoom = 17.5
            camX = px + (t - 0.5) * 55.0
            camY = pyEq + (t - 0.5) * 14.0
        case 4:
            zoom = 17.5
            camX = px + (t - 0.5) * 55.0
            camY = pyEq + (t - 0.5) * 14.0
        default:
            break
        }

        if benchFrameInStage == spec.screenshotFrame {
            pendingScreenshotPath = "\(benchOutDir)/\(spec.fileName)"
        }
    }

    private func recordBenchmarkFrame(
        frameMs: Double,
        cpuMs: Double,
        gpuMs: Double,
        visPages: Int,
        t2Pages: Int,
        visGlyphs: Int
    ) {
        guard benchActive, benchStageIdx < benchStages.count else { return }
        if benchFrameInStage >= 15 {
            benchStageFrameMs.append(frameMs)
            benchStageCpuMs.append(cpuMs)
            benchStageGpuMs.append(gpuMs)
        }
        benchFrameInStage += 1
        let spec = benchStages[benchStageIdx]
        if benchFrameInStage >= spec.frames {
            func pct(_ arr: [Double], _ p: Double) -> Double {
                guard !arr.isEmpty else { return 0 }
                let s = arr.sorted()
                let idx = min(s.count - 1, Int((Double(s.count - 1) * p).rounded()))
                return s[idx]
            }
            let avgFrame = benchStageFrameMs.isEmpty ? 8.33 : (benchStageFrameMs.reduce(0, +) / Double(benchStageFrameMs.count))
            let p50Gpu = pct(benchStageGpuMs, 0.50)
            let p50Cpu = pct(benchStageCpuMs, 0.50)
            let res = BenchStageResult(
                stage: spec.name,
                frames: benchStageFrameMs.count,
                avgFps: 1000.0 / max(avgFrame, 0.01),
                gpuCeilingFps: 1000.0 / max(max(p50Gpu, p50Cpu), 0.01),
                p50FrameMs: pct(benchStageFrameMs, 0.50),
                p95FrameMs: pct(benchStageFrameMs, 0.95),
                p99FrameMs: pct(benchStageFrameMs, 0.99),
                p50CpuMs: p50Cpu,
                p95CpuMs: pct(benchStageCpuMs, 0.95),
                p50GpuMs: p50Gpu,
                p95GpuMs: pct(benchStageGpuMs, 0.95),
                p99GpuMs: pct(benchStageGpuMs, 0.99),
                visiblePages: visPages,
                tier2Pages: t2Pages,
                visibleGlyphs: visGlyphs,
                zoomPercent: zoom * 100.0,
                screenshot: "\(benchOutDir)/\(spec.fileName)"
            )
            benchResults.append(res)
            print(String(
                format: "[BENCH] %-28s | %6.1f FPS (GPU ceiling %5.0f FPS) | frame p50=%.2fms p95=%.2fms | cpu p50=%.2fms | GPU p50=%.2fms p95=%.2fms p99=%.2fms | pages=%d (slug=%d) glyphs=%d zoom=%.0f%%",
                (res.stage as NSString).utf8String!,
                res.avgFps, res.gpuCeilingFps,
                res.p50FrameMs, res.p95FrameMs,
                res.p50CpuMs, res.p50GpuMs, res.p95GpuMs, res.p99GpuMs,
                res.visiblePages, res.tier2Pages, res.visibleGlyphs, res.zoomPercent
            ))
            fflush(stdout)

            benchStageIdx += 1
            benchFrameInStage = 0
            benchStageFrameMs.removeAll()
            benchStageCpuMs.removeAll()
            benchStageGpuMs.removeAll()

            if benchStageIdx >= benchStages.count {
                benchActive = false
                let encoder = JSONEncoder()
                encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
                if let json = try? encoder.encode(benchResults) {
                    let jsonPath = "\(benchOutDir)/bench-results.json"
                    try? json.write(to: URL(fileURLWithPath: jsonPath))
                    print("[BENCH] Wrote \(jsonPath)")
                    fflush(stdout)
                }
                DispatchQueue.main.async {
                    self.viewModel?.benchStatus = "Benchmark complete (5/5 stages saved)"
                }
                if benchExitOnComplete {
                    screenshotGroup.notify(queue: .main) {
                        NSApplication.shared.terminate(nil)
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // CAMetalDisplayLinkDelegate (Native 120 Hz ProMotion!)
    // -----------------------------------------------------------------------

    func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
        guard let view = canvasView else { return }
        let drawable = update.drawable
        renderFrame(drawable: drawable, viewBounds: view.bounds.size)
    }

    func renderFrame(drawable: CAMetalDrawable, viewBounds: CGSize) {
        let now = CFAbsoluteTimeGetCurrent()
        let dt = lastFrameTime > 0 ? min(now - lastFrameTime, 0.1) : (1.0 / 120.0)
        let rawFrameMs = lastFrameTime > 0 ? (now - lastFrameTime) * 1000.0 : 8.333
        lastFrameTime = now

        if benchActive {
            advanceBenchmarkCamera(viewSize: viewBounds)
        } else if isAnimating {
            let p = ((now - animStartTime) / max(animDuration, 0.001)).clamped(to: 0.0...1.0)
            let ease = 1.0 - pow(1.0 - p, 3.0)
            camX = animFrom.0 + (animTo.0 - animFrom.0) * ease
            camY = animFrom.1 + (animTo.1 - animFrom.1) * ease
            let logZ0 = log(max(animFrom.2, 1e-4))
            let logZ1 = log(max(animTo.2, 1e-4))
            let arc = animArcDip * sin(p * Double.pi)
            zoom = exp(logZ0 + (logZ1 - logZ0) * ease - arc)
            if p >= 1.0 { isAnimating = false; animArcDip = 0 }
        } else if abs(velX) > 0.05 || abs(velY) > 0.05 {
            camX -= velX * dt / zoom
            camY -= velY * dt / zoom
            let decay = pow(0.0015, dt)
            velX *= decay
            velY *= decay
        }

        _ = inflightSemaphore.wait(timeout: .distantFuture)
        // Measure ONLY pure CPU scene culling + Metal command encoding time!
        let cpuStart = CFAbsoluteTimeGetCurrent()

        guard let commandBuffer = commandQueue.makeCommandBuffer() else {
            inflightSemaphore.signal()
            return
        }

        let slot = frameSlot
        frameSlot = (frameSlot + 1) % 3

        let viewW = max(Double(viewBounds.width), 1.0)
        let viewH = max(Double(viewBounds.height), 1.0)
        let leftInset = clampedLeftInset(forViewWidth: viewW)
        let renderCamX = camX - (leftInset * 0.5) / zoom
        let drawableW = Double(drawable.texture.width)
        let backingScale = drawableW / viewW
        let pxPerUnit = Float(zoom * backingScale)
        let zoomScale = SIMD2<Float>(Float(2.0 * zoom / viewW), Float(-2.0 * zoom / viewH))

        let halfWorldW = (viewW * 0.5) / zoom
        let halfWorldH = (viewH * 0.5) / zoom
        let vMinX = renderCamX - halfWorldW
        let vMaxX = renderCamX + halfWorldW
        let vMinY = camY - halfWorldH
        let vMaxY = camY + halfWorldH

        let activeTheme: ReadingTheme
        if benchActive, benchStageIdx < benchStages.count {
            let spec = benchStages[benchStageIdx]
            activeTheme = spec.dark ? .silverDark : (readingTheme.isEInk ? readingTheme : .paperLight)
        } else {
            activeTheme = readingTheme
        }
        let ambSnap = ambientBridge?.latestSnapshot() ?? AmbientSnapshot()
        let renderState = PaperReflectanceModel.evaluate(
            theme: activeTheme,
            settings: einkSettings,
            ambient: ambSnap
        )

        let rpd = MTLRenderPassDescriptor()
        rpd.colorAttachments[0].texture = drawable.texture
        rpd.colorAttachments[0].clearColor = MTLClearColor(
            red: Double(renderState.deskClearColor.x),
            green: Double(renderState.deskClearColor.y),
            blue: Double(renderState.deskClearColor.z),
            alpha: 1.0
        )
        rpd.colorAttachments[0].loadAction = .clear
        rpd.colorAttachments[0].storeAction = .store

        let sheetOut = sheetBuffers[slot].contents().bindMemory(to: PageSheetGPU.self, capacity: store.pages.count)
        let pageRelOut = pageRelBuffers[slot].contents().bindMemory(to: SIMD2<Float>.self, capacity: store.pages.count)

        let sentinel = SIMD2<Float>(1e20, 1e20)
        var visibleCount = 0
        var visiblePageIds: [Int] = []
        visiblePageIds.reserveCapacity(128)
        var tier2Indices: [Int] = []
        tier2Indices.reserveCapacity(128)
        var lodPageCount = 0
        var tier2GlyphTotal = 0
        var tier2RuleTotal = 0
        var centerPageIndex = 0
        var centerDistSq = Double.infinity

        let slugThresholdPx: Float = 120.0
        var maxLodPagePxH: Float = 0

        let pages = store.pages
        let totalPages = pages.count
        let showSearchRings = !activeSearchHitPages.isEmpty && viewLevel != .reading
        for i in 0..<totalPages {
            let p = pages[i]
            let px0 = p.worldX
            let py0 = p.worldY
            let px1 = px0 + Double(p.width)
            let py1 = py0 + Double(p.height)

            if px1 < vMinX || px0 > vMaxX || py1 < vMinY || py0 > vMaxY {
                pageRelOut[i] = sentinel
                continue
            }

            let sheetHighlight: Float
            if i == previewHighlightPage {
                sheetHighlight = 0.55
            } else if i == highlightedPage {
                sheetHighlight = 1.0
            } else if showSearchRings && activeSearchHitPages.contains(i) {
                sheetHighlight = 0.90
            } else {
                sheetHighlight = 0.0
            }

            let rel = SIMD2<Float>(Float(px0 - renderCamX), Float(py0 - camY))
            sheetOut[visibleCount] = PageSheetGPU(
                relPos: rel,
                size: SIMD2<Float>(p.width, p.height),
                flags: p.flags,
                chapterIndex: p.chapterIndex,
                highlight: sheetHighlight,
                dimAmount: 0.0
            )
            visiblePageIds.append(i)
            visibleCount += 1

            let cx = px0 + Double(p.width) * 0.5 - camX
            let cy = py0 + Double(p.height) * 0.5 - camY
            let d2 = cx * cx + cy * cy
            if d2 < centerDistSq {
                centerDistSq = d2
                centerPageIndex = i
            }

            let pagePxH = p.height * pxPerUnit
            if pagePxH >= slugThresholdPx {
                pageRelOut[i] = sentinel
                tier2Indices.append(i)
                tier2GlyphTotal += Int(p.glyphCount)
                tier2RuleTotal += Int(p.rectCount)
            } else {
                pageRelOut[i] = rel
                lodPageCount += 1
                if pagePxH > maxLodPagePxH { maxLodPagePxH = pagePxH }
            }
        }

        // Smooth Focus Dimming:
        // - In Reading mode: gently dim adjacent neighbor pages around active page / 2-page spread.
        // - In Chapter Contact Sheet mode: gently dim pages from OTHER chapters so the active chapter pops cleanly.
        let reportedPageIndex: Int
        if viewLevel == .chapterSheet,
           highlightedPage >= 0 && highlightedPage < totalPages,
           Int(pages[highlightedPage].chapterIndex) == Int(pages[centerPageIndex].chapterIndex) {
            reportedPageIndex = highlightedPage
        } else {
            reportedPageIndex = centerPageIndex
        }

        let activePagePxH = (centerPageIndex < totalPages) ? (pages[centerPageIndex].height * pxPerUnit) : 0
        let readingFocusFactor: Float = (!benchActive && viewLevel == .reading && activePagePxH > 520.0)
            ? min(1.0, max(0.0, (activePagePxH - 520.0) / 240.0))
            : 0.0
        let focusedChapterIdx: Int = (!benchActive && viewLevel == .chapterSheet && !store.chapters.isEmpty)
            ? Int(pages[reportedPageIndex].chapterIndex)
            : -1
        let hasPerPageDim = (readingFocusFactor > 0.001) || (focusedChapterIdx >= 0)
        let focusPageA = centerPageIndex
        let focusPageB = (spreadMode && sameRow(centerPageIndex, centerPageIndex + 1)) ? (centerPageIndex + 1) : -1

        func pageDimFactor(_ pi: Int) -> Float {
            if readingFocusFactor > 0.001 {
                return (pi == focusPageA || pi == focusPageB) ? 0.0 : readingFocusFactor
            }
            if focusedChapterIdx >= 0 {
                return (Int(pages[pi].chapterIndex) == focusedChapterIdx) ? 0.0 : 0.62
            }
            return 0.0
        }

        if hasPerPageDim {
            for vi in 0..<visibleCount {
                sheetOut[vi].dimAmount = pageDimFactor(visiblePageIds[vi])
            }
        }

        let paperCol = renderState.paperColor
        let inkCol = renderState.inkColor
        let gammaInv = renderState.gammaInv

        let lodStride: UInt32
        let lineScaleY: Float
        let lineAlpha: Float
        if maxLodPagePxH < 18.0 {
            lodStride = 4
            lineScaleY = 2.4
            lineAlpha = activeTheme.isDarkChrome ? 0.34 : 0.38
        } else if maxLodPagePxH < 48.0 {
            lodStride = 2
            lineScaleY = 1.45
            lineAlpha = activeTheme.isDarkChrome ? 0.42 : 0.48
        } else {
            lodStride = 1
            lineScaleY = 1.0
            lineAlpha = activeTheme.isDarkChrome ? 0.52 : 0.60
        }

        var uniforms = CameraUniforms(
            pageOffset: .zero,
            zoomScale: zoomScale,
            pxPerUnit: pxPerUnit,
            gammaInv: gammaInv,
            lineScaleY: lineScaleY,
            lineAlpha: lineAlpha,
            paperColor: paperCol,
            inkColor: inkCol,
            recolorMode: renderState.recolorMode,
            lodStride: lodStride,
            focusFade: 1.0,
            einkGrain: renderState.einkGrain,
            einkTintScale: renderState.einkTintScale,
            einkParams: renderState.einkParams
        )

        // Precompute dual-octave dot-grid spacing once on CPU (eliminates per-pixel log2/exp2).
        let targetWorld = 34.0 / max(Double(pxPerUnit), 1e-4)
        let log4 = log2(max(targetWorld, 1e-4)) * 0.5
        let octave = floor(log4)
        let gridFrac = Float(log4 - octave)
        let gridStep0 = Float(exp2(octave * 2.0))
        let gridStep1 = gridStep0 * 4.0
        func smooth01(_ e0: Float, _ e1: Float, _ x: Float) -> Float {
            let t = max(0, min(1, (x - e0) / (e1 - e0)))
            return t * t * (3 - 2 * t)
        }
        var deskUniforms = DeskUniforms(
            camPos: SIMD2<Float>(Float(renderCamX), Float(camY)),
            halfViewWorld: SIMD2<Float>(Float(halfWorldW), Float(halfWorldH)),
            pxPerUnit: pxPerUnit,
            recolorMode: renderState.recolorMode,
            gridOpacity: activeTheme.isEInk ? 0.24 : (activeTheme.isDarkChrome ? 0.22 : 0.34),
            step0: gridStep0,
            step1: gridStep1,
            fade0: 1.0 - smooth01(0.15, 0.92, gridFrac),
            fade1: smooth01(0.08, 0.85, gridFrac),
            pad: 0,
            deskTintScale: renderState.deskTintScale
        )

        var drawCalls = 0
        var drawnLines = 0

        if let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: rpd) {
            encoder.setCullMode(.none)

            // Pass 0: Subtle scale-adaptive dot-grid desk surface.
            encoder.setRenderPipelineState(deskPipeline)
            encoder.setVertexBytes(&deskUniforms, length: MemoryLayout<DeskUniforms>.stride, index: 0)
            encoder.setFragmentBytes(&deskUniforms, length: MemoryLayout<DeskUniforms>.stride, index: 0)
            encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            drawCalls += 1

            if visibleCount > 0 {
                encoder.setRenderPipelineState(sheetPipeline)
                encoder.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                encoder.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                encoder.setVertexBuffer(sheetBuffers[slot], offset: 0, index: 1)
                encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: visibleCount)
                drawCalls += 1
            }

            let totalLines = Int(store.header.lineRectCount)
            if lodPageCount > 0 && totalLines > 0 {
                let instances = (totalLines + Int(lodStride) - 1) / Int(lodStride)
                drawnLines = instances
                encoder.setRenderPipelineState(linePipeline)
                encoder.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                encoder.setVertexBuffer(store.lineRectsBuffer, offset: 0, index: 1)
                encoder.setVertexBuffer(store.linePageIdsBuffer, offset: 0, index: 2)
                encoder.setVertexBuffer(pageRelBuffers[slot], offset: 0, index: 3)
                encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: instances)
                drawCalls += 1
            }

            // Pass 2.5: Hybrid PDFium/OKLab full-page raster fallback for pages containing embedded raster images.
            // When the PDFium texture is ready, draw the faithfully composited/clipped page once and skip
            // Pass 3A/3B vector overlay on that page so opaque images and PDF clip paths keep exact paint order.
            var rasterRenderedPages: Set<Int> = []
            if !tier2Indices.isEmpty && !store.rasterRegionsByPage.isEmpty {
                encoder.setRenderPipelineState(rasterPipeline)
                for pi in tier2Indices {
                    let p = pages[pi]
                    guard (p.flags & PAGE_FLAG_HAS_RASTER) != 0 else { continue }
                    if let tex = rasterCache.texture(
                        for: pi,
                        pdfURL: store.sourcePdfURL,
                        pageWidth: p.width,
                        pageHeight: p.height,
                        onReady: {}
                    ) {
                        var pu = uniforms
                        pu.pageOffset = SIMD2<Float>(Float(p.worldX - renderCamX), Float(p.worldY - camY))
                        pu.focusFade = 1.0 - pageDimFactor(pi) * 0.58
                        encoder.setVertexBytes(&pu, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                        encoder.setFragmentBytes(&pu, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                        encoder.setFragmentTexture(tex, index: 0)
                        struct RasterUniformsSwift {
                            var pageRect: SIMD4<Float>
                            var uvRect: SIMD4<Float>
                        }
                        var ru = RasterUniformsSwift(
                            pageRect: SIMD4<Float>(0, 0, p.width, p.height),
                            uvRect: SIMD4<Float>(0, 0, 1, 1)
                        )
                        encoder.setVertexBytes(&ru, length: MemoryLayout<RasterUniformsSwift>.stride, index: 1)
                        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
                        drawCalls += 1
                        rasterRenderedPages.insert(pi)
                    }
                }
            }

            if !tier2Indices.isEmpty && tier2RuleTotal > 0 {
                encoder.setRenderPipelineState(rectPipeline)
                for pi in tier2Indices {
                    if rasterRenderedPages.contains(pi) { continue }
                    let p = pages[pi]
                    if p.rectCount == 0 { continue }
                    var pu = uniforms
                    pu.pageOffset = SIMD2<Float>(Float(p.worldX - renderCamX), Float(p.worldY - camY))
                    pu.focusFade = 1.0 - pageDimFactor(pi) * 0.58
                    encoder.setVertexBytes(&pu, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    let byteOff = Int(p.rectStart) * MemoryLayout<RectInstance>.stride
                    encoder.setVertexBuffer(store.rectInstancesBuffer, offset: byteOff, index: 1)
                    encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: Int(p.rectCount))
                    drawCalls += 1
                }
            }

            // Pass 3a: Build annotation quads and draw vector-page highlights/selection UNDER Slug glyphs
            // so ink stays 100% razor-sharp on Warm Paper Light & Silver Point Dark!
            var overlayOffset = 0
            var overlayCount = 0
            if !benchActive && visibleCount > 0 {
                let pulseNow = CACurrentMediaTime()
                annotLock.lock()
                let byPageSnap = annotItemsByPage
                let selSnap = liveSelectionSnap
                let inspID = inspectedCompositeIDSnap
                var pulseSnap = headingPulseSnap
                if let ps = pulseSnap, pulseNow >= ps.startTime + HeadingPulseSnap.totalDuration {
                    headingPulseSnap = nil
                    pulseSnap = nil
                }
                annotLock.unlock()

                let pulseAlphaEnv: Float = pulseSnap.map { $0.envelope(at: pulseNow) } ?? 0.0
                if !byPageSnap.isEmpty || selSnap != nil || (pulseSnap != nil && pulseAlphaEnv > 0.002) {
                    let annotOut = annotBuffers[slot].contents().bindMemory(to: AnnotQuadGPU.self, capacity: maxAnnotQuadsPerFrame)
                    var underlayQuads: [AnnotQuadGPU] = []
                    var overlayQuads: [AnnotQuadGPU] = []

                    for vi in 0..<visibleCount {
                        let pi = visiblePageIds[vi]
                        let p = pages[pi]
                        let isRasterPage = rasterRenderedPages.contains(pi)
                        let relX = Float(p.worldX - renderCamX)
                        let relY = Float(p.worldY - camY)
                        let pw = p.width
                        let ph = p.height
                        let fade: Float = hasPerPageDim ? (1.0 - pageDimFactor(pi) * 0.52) : 1.0

                        if let list = byPageSnap[pi] {
                            for rec in list {
                                let rects = rec.effectiveRects
                                let rgb = rec.parsedColor.gpuRGB(dark: darkMode)
                                let isUnderline = rec.parsedStyle == .underline
                                let gpuStyle: UInt32 = isUnderline ? (rec.isAgent ? 2 : 1) : 0
                                let baseAlpha: Float = isUnderline
                                    ? (darkMode ? 0.92 : 0.90)
                                    : (isRasterPage ? (darkMode ? 0.30 : 0.28) : (darkMode ? 0.36 : 0.44))
                                let isInspected = (inspID == rec.compositeID)
                                let hasNote = !rec.note.isEmpty
                                for (rIdx, r) in rects.enumerated() {
                                    let qx = relX + r[0] * pw
                                    let qy = relY + r[1] * ph
                                    let qw = max((r[2] - r[0]) * pw, 0.5)
                                    let qh = max((r[3] - r[1]) * ph, 0.5)
                                    var flags: UInt32 = 0
                                    if hasNote && rIdx == 0 { flags |= 1 }
                                    if isInspected { flags |= 2 }
                                    let quad = AnnotQuadGPU(
                                        relRect: SIMD4<Float>(qx, qy, qw, qh),
                                        color: SIMD4<Float>(rgb.x, rgb.y, rgb.z, baseAlpha * fade),
                                        style: gpuStyle,
                                        flags: flags,
                                        pad0: 0,
                                        pad1: 0
                                    )
                                    if isUnderline || isRasterPage {
                                        overlayQuads.append(quad)
                                    } else {
                                        underlayQuads.append(quad)
                                    }
                                }
                            }
                        }

                        if let pulse = pulseSnap, pulseAlphaEnv > 0.002, pulse.pageIndex == pi {
                            let pulseRGB = darkMode
                                ? SIMD3<Float>(0.96, 0.45, 0.16)
                                : SIMD3<Float>(0.96, 0.48, 0.16)
                            let peakAlpha: Float = pulse.isFallbackBand
                                ? (darkMode ? 0.11 : 0.09)
                                : (isRasterPage ? 0.18 : (darkMode ? 0.24 : 0.21))
                            let finalAlpha = peakAlpha * pulseAlphaEnv * fade
                            for r in pulse.rects {
                                let qx = relX + r[0] * pw
                                let qy = relY + r[1] * ph
                                let qw = max((r[2] - r[0]) * pw, 0.5)
                                let qh = max((r[3] - r[1]) * ph, 0.5)
                                let quad = AnnotQuadGPU(
                                    relRect: SIMD4<Float>(qx, qy, qw, qh),
                                    color: SIMD4<Float>(pulseRGB.x, pulseRGB.y, pulseRGB.z, finalAlpha),
                                    style: 0,
                                    flags: 0,
                                    pad0: 0,
                                    pad1: 0
                                )
                                if isRasterPage {
                                    overlayQuads.append(quad)
                                } else {
                                    underlayQuads.append(quad)
                                }
                            }
                        }

                        if let sel = selSnap, sel.pageIndex == pi {
                            let selRGB = darkMode
                                ? SIMD3<Float>(0.24, 0.56, 0.98)
                                : SIMD3<Float>(0.22, 0.58, 0.98)
                            let selAlpha: Float = isRasterPage ? 0.26 : (darkMode ? 0.38 : 0.34)
                            for r in sel.rects {
                                let qx = relX + r[0] * pw
                                let qy = relY + r[1] * ph
                                let qw = max((r[2] - r[0]) * pw, 0.5)
                                let qh = max((r[3] - r[1]) * ph, 0.5)
                                let quad = AnnotQuadGPU(
                                    relRect: SIMD4<Float>(qx, qy, qw, qh),
                                    color: SIMD4<Float>(selRGB.x, selRGB.y, selRGB.z, selAlpha),
                                    style: 3,
                                    flags: 0,
                                    pad0: 0,
                                    pad1: 0
                                )
                                if isRasterPage {
                                    overlayQuads.append(quad)
                                } else {
                                    underlayQuads.append(quad)
                                }
                            }
                        }
                    }

                    let underlayCount = min(underlayQuads.count, maxAnnotQuadsPerFrame)
                    for i in 0..<underlayCount {
                        annotOut[i] = underlayQuads[i]
                    }
                    overlayOffset = underlayCount
                    let remaining = max(0, maxAnnotQuadsPerFrame - underlayCount)
                    overlayCount = min(overlayQuads.count, remaining)
                    for i in 0..<overlayCount {
                        annotOut[overlayOffset + i] = overlayQuads[i]
                    }

                    if underlayCount > 0 {
                        encoder.setRenderPipelineState(annotPipeline)
                        encoder.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                        encoder.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                        encoder.setVertexBuffer(annotBuffers[slot], offset: 0, index: 1)
                        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: underlayCount)
                        drawCalls += 1
                    }
                }
            }

            if !tier2Indices.isEmpty && tier2GlyphTotal > 0 {
                encoder.setRenderPipelineState(slugPipeline)
                encoder.setVertexBuffer(store.glyphCatalogBuffer, offset: 0, index: 2)
                encoder.setFragmentTexture(store.curveTexture, index: 0)
                encoder.setFragmentTexture(store.bandTexture, index: 1)
                if !hasPerPageDim {
                    encoder.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                }

                for pi in tier2Indices {
                    if rasterRenderedPages.contains(pi) { continue }
                    let p = pages[pi]
                    if p.glyphCount == 0 { continue }
                    var pu = uniforms
                    pu.pageOffset = SIMD2<Float>(Float(p.worldX - renderCamX), Float(p.worldY - camY))
                    pu.focusFade = 1.0 - pageDimFactor(pi) * 0.58
                    encoder.setVertexBytes(&pu, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    if hasPerPageDim {
                        encoder.setFragmentBytes(&pu, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                    }
                    let byteOff = Int(p.glyphStart) * MemoryLayout<GlyphInstance>.stride
                    encoder.setVertexBuffer(store.glyphInstancesBuffer, offset: byteOff, index: 1)
                    encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: Int(p.glyphCount))
                    drawCalls += 1
                }
            }

            // Pass 4: Crisp Solid/Dotted Underlines + Raster-Page Highlights OVER glyphs.
            if overlayCount > 0 {
                encoder.setRenderPipelineState(annotPipeline)
                encoder.setVertexBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                encoder.setFragmentBytes(&uniforms, length: MemoryLayout<CameraUniforms>.stride, index: 0)
                encoder.setVertexBuffer(
                    annotBuffers[slot],
                    offset: overlayOffset * MemoryLayout<AnnotQuadGPU>.stride,
                    index: 1
                )
                encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: overlayCount)
                drawCalls += 1
            }

            encoder.endEncoding()
        }

        var captureBuf: MTLBuffer? = nil
        var captureW = 0
        var captureH = 0
        var captureFmt: MTLPixelFormat = .bgra8Unorm_srgb
        let capturePath = pendingScreenshotPath
        pendingScreenshotPath = nil
        if capturePath != nil {
            let tex = drawable.texture
            captureW = tex.width
            captureH = tex.height
            captureFmt = tex.pixelFormat
            let bpp = (captureFmt == .rgba16Float) ? 8 : 4
            let bpr = captureW * bpp
            if let buf = device.makeBuffer(length: bpr * captureH, options: .storageModeShared),
               let blit = commandBuffer.makeBlitCommandEncoder() {
                blit.copy(
                    from: tex,
                    sourceSlice: 0,
                    sourceLevel: 0,
                    sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                    sourceSize: MTLSize(width: captureW, height: captureH, depth: 1),
                    to: buf,
                    destinationOffset: 0,
                    destinationBytesPerRow: bpr,
                    destinationBytesPerImage: bpr * captureH
                )
                blit.endEncoding()
                captureBuf = buf
            }
        }

        let cpuMs = (CFAbsoluteTimeGetCurrent() - cpuStart) * 1000.0
        let capturedVisPages = visibleCount
        let capturedT2Pages = tier2Indices.count
        let capturedGlyphs = tier2GlyphTotal
        let isBenchFrame = benchActive

        let sem = self.inflightSemaphore
        let sg = self.screenshotGroup
        if capturePath != nil && captureBuf != nil {
            sg.enter()
        }
        commandBuffer.addCompletedHandler { [weak self] cb in
            // Always release the in-flight permit immediately before any PNG I/O or UI dispatch.
            sem.signal()
            let gpuMs = (cb.gpuEndTime > cb.gpuStartTime) ? (cb.gpuEndTime - cb.gpuStartTime) * 1000.0 : 0.0
            if let path = capturePath, let buf = captureBuf {
                DispatchQueue.global(qos: .utility).async {
                    Self.writeDrawableToPNG(buffer: buf, width: captureW, height: captureH, pixelFormat: captureFmt, path: path)
                    sg.leave()
                }
            }
            if let self = self {
                self.timingLock.lock()
                self.latestGpuMs = gpuMs
                self.timingLock.unlock()
                if isBenchFrame {
                    DispatchQueue.main.async {
                        self.recordBenchmarkFrame(
                            frameMs: rawFrameMs,
                            cpuMs: cpuMs,
                            gpuMs: gpuMs,
                            visPages: capturedVisPages,
                            t2Pages: capturedT2Pages,
                            visGlyphs: capturedGlyphs
                        )
                    }
                }
            }
        }

        commandBuffer.present(drawable)
        commandBuffer.commit()

        let instFps = 1000.0 / max(rawFrameMs, 0.5)
        smoothedFps = smoothedFps * 0.90 + instFps * 0.10
        currentCenterPage = reportedPageIndex

        // Warm PDFium character boxes for the active reading page so selection & I-beam cursor feel instant (<5ms).
        if !benchActive && viewLevel == .reading && reportedPageIndex != lastPrefetchedPage {
            lastPrefetchedPage = reportedPageIndex
            textCache.prefetch(pageIndex: reportedPageIndex)
            if spreadMode && reportedPageIndex + 1 < pages.count {
                textCache.prefetch(pageIndex: reportedPageIndex + 1)
            }
        }

        // Keep floating selection toolbar, dictionary card & annotation inspector anchored smoothly to page coordinates on pan/zoom.
        if !benchActive {
            annotLock.lock()
            let selA = liveSelectionSnap
            let inspA = inspectedRecordSnap
            let dictA = dictionaryRecordSnap
            annotLock.unlock()

            let selTopAnchor: CGPoint? = selA.flatMap { sel in
                let midX = CGFloat((sel.unionRect[0] + sel.unionRect[2]) * 0.5)
                let topY = CGFloat(sel.unionRect[1])
                return overlayPoint(forPage: sel.pageIndex, normPoint: CGPoint(x: midX, y: topY), viewSize: viewBounds)
            }
            let selBotAnchor: CGPoint? = selA.flatMap { sel in
                let midX = CGFloat((sel.unionRect[0] + sel.unionRect[2]) * 0.5)
                let botY = CGFloat(sel.unionRect[3])
                return overlayPoint(forPage: sel.pageIndex, normPoint: CGPoint(x: midX, y: botY), viewSize: viewBounds)
            }
            let inspAnchor: CGPoint? = inspA.flatMap { rec -> CGPoint? in
                guard rec.rect.count == 4 else { return nil }
                let midX = CGFloat((rec.rect[0] + rec.rect[2]) * 0.5)
                let botY = CGFloat(rec.rect[3])
                return overlayPoint(forPage: rec.page, normPoint: CGPoint(x: midX, y: botY), viewSize: viewBounds)
            }
            let dictAnchors: (top: CGPoint, bot: CGPoint)? = dictA.flatMap { rec -> (top: CGPoint, bot: CGPoint)? in
                guard rec.rect.count == 4 else { return nil }
                let midX = CGFloat((rec.rect[0] + rec.rect[2]) * 0.5)
                guard let t = overlayPoint(forPage: rec.page, normPoint: CGPoint(x: midX, y: CGFloat(rec.rect[1])), viewSize: viewBounds),
                      let b = overlayPoint(forPage: rec.page, normPoint: CGPoint(x: midX, y: CGFloat(rec.rect[3])), viewSize: viewBounds) else {
                    return nil
                }
                return (t, b)
            }
            if selTopAnchor != nil || inspAnchor != nil || dictAnchors != nil {
                DispatchQueue.main.async { [weak self] in
                    guard let self = self,
                          let vm = self.viewModel,
                          vm.renderer === self else { return }
                    if let p = selTopAnchor, vm.activeSelection == selA {
                        if vm.selectionScreenAnchor == nil || hypot(p.x - vm.selectionScreenAnchor!.x, p.y - vm.selectionScreenAnchor!.y) > 0.75 {
                            vm.selectionScreenAnchor = p
                        }
                    }
                    if let p = selBotAnchor, vm.activeSelection == selA {
                        if vm.selectionBottomAnchor == nil || hypot(p.x - vm.selectionBottomAnchor!.x, p.y - vm.selectionBottomAnchor!.y) > 0.75 {
                            vm.selectionBottomAnchor = p
                        }
                    }
                    if let p = inspAnchor, vm.inspectedAnnotation?.compositeID == inspA?.compositeID {
                        if vm.inspectedScreenAnchor == nil || hypot(p.x - vm.inspectedScreenAnchor!.x, p.y - vm.inspectedScreenAnchor!.y) > 0.75 {
                            vm.inspectedScreenAnchor = p
                        }
                    }
                    if let da = dictAnchors, vm.dictionaryAnnotationRecord?.compositeID == dictA?.compositeID {
                        if vm.dictionaryTopAnchor == nil || hypot(da.top.x - vm.dictionaryTopAnchor!.x, da.top.y - vm.dictionaryTopAnchor!.y) > 0.75 {
                            vm.dictionaryTopAnchor = da.top
                        }
                        if vm.dictionaryBottomAnchor == nil || hypot(da.bot.x - vm.dictionaryBottomAnchor!.x, da.bot.y - vm.dictionaryBottomAnchor!.y) > 0.75 {
                            vm.dictionaryBottomAnchor = da.bot
                        }
                    }
                }
            }
        }

        if now - lastHudPublish >= 0.08 {
            lastHudPublish = now
            timingLock.lock()
            let gpuMsSnap = latestGpuMs
            timingLock.unlock()

            let chIdx = Int(pages[reportedPageIndex].chapterIndex)
            let chTitle = (chIdx < store.chapters.count) ? store.chapters[chIdx].title : ""
            let lodLabel: String
            if !tier2Indices.isEmpty && lodPageCount == 0 {
                lodLabel = "Slug GPU Bézier"
            } else if !tier2Indices.isEmpty {
                lodLabel = "Hybrid Slug + LOD"
            } else {
                lodLabel = "LOD Line Silhouettes"
            }

            let isDevHud = viewModel?.showHud ?? false
            let t = FrameTelemetry(
                fps: smoothedFps,
                cpuEncodeMs: cpuMs,
                gpuExecMs: gpuMsSnap,
                visiblePages: visibleCount,
                tier2Pages: tier2Indices.count,
                visibleSlugGlyphs: tier2GlyphTotal,
                visibleRules: tier2RuleTotal,
                visibleLines: drawnLines,
                drawCalls: drawCalls,
                zoomPercent: zoom * 100.0,
                currentChapter: chTitle,
                currentPage: reportedPageIndex + 1,
                lodLabel: lodLabel,
                darkMode: activeTheme.isDarkChrome,
                readingTheme: activeTheme,
                ambientLux: ambSnap.lux,
                ambientCCT: ambSnap.cctKelvin,
                targetWhiteNits: renderState.targetWhiteNits,
                panelWhiteNits: ambSnap.panelSdrWhiteNits,
                ambientWhiteRatio: renderState.ambientWhiteRatio,
                trueToneEnabled: ambSnap.trueToneEnabled,
                einkRegime: renderState.regime.rawValue,
                rssMiB: isDevHud ? Self.currentRssMiB() : 0,
                loadTimeMs: store.loadTimeMs
            )
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.viewModel?.renderer === self else { return }
                self.viewModel?.telemetry = t
            }
        }
    }

    private static func currentRssMiB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard kr == KERN_SUCCESS else { return 0 }
        return Double(info.phys_footprint) / (1024.0 * 1024.0)
    }

    private static func writeDrawableToPNG(buffer: MTLBuffer, width: Int, height: Int, pixelFormat: MTLPixelFormat, path: String) {
        let bpr = width * 4
        let data: Data
        let bitmapInfo: CGBitmapInfo
        if pixelFormat == .rgba16Float {
            let count = width * height
            var out = Data(count: bpr * height)
            let src = buffer.contents().bindMemory(to: Float16.self, capacity: count * 4)
            out.withUnsafeMutableBytes { rawDst in
                guard let dst = rawDst.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
                @inline(__always) func linToSrgb8(_ x: Float) -> UInt8 {
                    let c = min(max(x.isFinite ? x : 0.0, 0.0), 1.0)
                    let s = (c <= 0.0031308) ? (12.92 * c) : (1.055 * pow(c, 1.0 / 2.4) - 0.055)
                    return UInt8(min(max((s * 255.0).rounded(), 0.0), 255.0))
                }
                for i in 0..<count {
                    let si = i * 4
                    dst[si]     = linToSrgb8(Float(src[si]))
                    dst[si + 1] = linToSrgb8(Float(src[si + 1]))
                    dst[si + 2] = linToSrgb8(Float(src[si + 2]))
                    dst[si + 3] = 255
                }
            }
            data = out
            bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue)
        } else {
            data = Data(bytes: buffer.contents(), count: bpr * height)
            bitmapInfo = CGBitmapInfo(rawValue: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue)
        }
        guard let provider = CGDataProvider(data: data as CFData) else { return }
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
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
            shouldInterpolate: false,
            intent: .defaultIntent
        ) else { return }
        let rep = NSBitmapImageRep(cgImage: cgImg)
        if let png = rep.representation(using: .png, properties: [:]) {
            try? png.write(to: URL(fileURLWithPath: path))
        }
    }
}

final class InteractiveBoardMetalView: NSView, NSMenuDelegate {
    let metalLayer = CAMetalLayer()
    private var displayLink: CAMetalDisplayLink?
    private var renderingPausedWanted: Bool = false
    weak var boardRenderer: BoardMetalRenderer?

    private var lastDragPoint: CGPoint?
    private var lastDragTime: Double = 0
    private var dragVel: CGPoint = .zero
    private var draggedDistance: CGFloat = 0

    // Native text selection state (active in Reading view over PDFium character boxes).
    private var hoverTrackingArea: NSTrackingArea?
    private var selectingPageIndex: Int? = nil
    private var selectingAnchorChar: Int? = nil
    private var isDraggingText: Bool = false
    private var handledMultiClickInMouseDown: Bool = false
    private var multiClickGeneration: UInt64 = 0
    private var currentDragSelection: ActiveTextSelection? = nil
    private var contextMenuTargetSelection: ActiveTextSelection? = nil
    private var isShowingIBeam: Bool = false
    private var isShowingHand: Bool = false

    func invalidatePendingTextGestures() {
        multiClickGeneration &+= 1
        contextMenuTargetSelection = nil
    }

    init(frame: NSRect, renderer: BoardMetalRenderer) {
        self.boardRenderer = renderer
        super.init(frame: frame)
        self.wantsLayer = true
        metalLayer.device = renderer.device
        metalLayer.pixelFormat = BoardMetalRenderer.livePixelFormat
        metalLayer.framebufferOnly = false
        metalLayer.isOpaque = true
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.extendedLinearSRGB)
        metalLayer.wantsExtendedDynamicRangeContent = true
        metalLayer.presentsWithTransaction = false
        metalLayer.displaySyncEnabled = true
        metalLayer.maximumDrawableCount = 3
        self.layer = metalLayer
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var acceptsFirstResponder: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let ta = hoverTrackingArea { removeTrackingArea(ta) }
        let ta = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(ta)
        hoverTrackingArea = ta
    }

    func setRenderingPaused(_ paused: Bool) {
        renderingPausedWanted = paused
        displayLink?.isPaused = paused
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        updateDrawableSize()
        boardRenderer?.ambientBridge?.updateScreenContext(screen: window?.screen, appActive: NSApplication.shared.isActive)
        if window != nil && displayLink == nil, let renderer = boardRenderer {
            let link = CAMetalDisplayLink(metalLayer: metalLayer)
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 120, maximum: 120, preferred: 120)
            link.preferredFrameLatency = 2
            link.delegate = renderer
            link.isPaused = renderingPausedWanted
            link.add(to: .main, forMode: .common)
            self.displayLink = link
        } else if window == nil {
            displayLink?.invalidate()
            displayLink = nil
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        updateDrawableSize()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        updateDrawableSize()
        boardRenderer?.ambientBridge?.updateScreenContext(screen: window?.screen, appActive: NSApplication.shared.isActive)
    }

    private func updateDrawableSize() {
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
        metalLayer.contentsScale = scale
        let w = max(1, Int((bounds.width * scale).rounded()))
        let h = max(1, Int((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: w, height: h)
    }

    deinit {
        displayLink?.invalidate()
    }

    private func setCursor(iBeam: Bool, hand: Bool) {
        if iBeam == isShowingIBeam && hand == isShowingHand { return }
        isShowingIBeam = iBeam
        isShowingHand = hand
        if iBeam {
            NSCursor.iBeam.set()
        } else if hand {
            NSCursor.pointingHand.set()
        } else {
            NSCursor.arrow.set()
        }
    }

    override func mouseMoved(with event: NSEvent) {
        guard let r = boardRenderer, let vm = r.viewModel,
              r.viewLevel == .reading,
              !vm.showSearch, !vm.showChapterPicker, !vm.showZoomMenu, !vm.showEInkLab else {
            setCursor(iBeam: false, hand: false)
            return
        }
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
        guard let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size) else {
            setCursor(iBeam: false, hand: false)
            return
        }
        if let layer = r.textCache.cachedPage(hit.pageIndex) {
            if layer.charIndex(atNormPoint: hit.normPoint) != nil {
                setCursor(iBeam: true, hand: false)
                return
            }
        } else {
            r.textCache.prefetch(pageIndex: hit.pageIndex)
        }
        if vm.annotationStore.hitTestAnnotation(page: hit.pageIndex, normPoint: hit.normPoint) != nil {
            setCursor(iBeam: false, hand: true)
            return
        }
        setCursor(iBeam: false, hand: false)
    }

    override func mouseExited(with event: NSEvent) {
        setCursor(iBeam: false, hand: false)
    }

    private func publishCompletedSelection(
        _ sel: ActiveTextSelection,
        renderer r: BoardMetalRenderer,
        vm: BoardViewModel,
        openDictionaryImmediately: Bool = false
    ) {
        r.syncSelectionSnapshot(sel)
        let midX = CGFloat((sel.unionRect[0] + sel.unionRect[2]) * 0.5)
        let topY = CGFloat(sel.unionRect[1])
        let botY = CGFloat(sel.unionRect[3])
        let topAnchor = r.overlayPoint(forPage: sel.pageIndex, normPoint: CGPoint(x: midX, y: topY), viewSize: bounds.size)
        let botAnchor = r.overlayPoint(forPage: sel.pageIndex, normPoint: CGPoint(x: midX, y: botY), viewSize: bounds.size)
        vm.inspectedAnnotation = nil
        r.syncInspectedSnapshot(nil)
        vm.activeSelection = sel
        vm.selectionScreenAnchor = topAnchor
        vm.selectionBottomAnchor = botAnchor
        if vm.quickHighlightMode && !openDictionaryImmediately {
            vm.commitSelectionHighlight(
                color: vm.annotationStore.activeColor,
                style: .highlight,
                openNoteEditor: false
            )
            return
        }
        vm.prefetchDictionaryForSelection(
            sel,
            pageLayer: r.textCache.cachedPage(sel.pageIndex),
            openPopoverImmediately: openDictionaryImmediately
        )
    }

    private func handleTextMultiClick(clickCount: Int, viewPt: CGPoint, renderer r: BoardMetalRenderer, vm: BoardViewModel) -> Bool {
        guard r.viewLevel == .reading,
              let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size) else {
            return false
        }
        let applyLayer: (PageTextLayer) -> Bool = { [weak self] layer in
            guard let self = self,
                  let charIdx = layer.charIndex(atNormPoint: hit.normPoint) else { return false }
            let range = (clickCount >= 3)
                ? layer.lineRange(around: charIdx)
                : layer.wordRange(around: charIdx)
            guard let range = range,
                  let geom = layer.selectionGeometry(range: range) else { return false }
            let sel = ActiveTextSelection(
                pageIndex: hit.pageIndex,
                startChar: range.lowerBound,
                endChar: range.upperBound,
                quote: geom.quote,
                rects: geom.rects,
                unionRect: geom.unionRect
            )
            self.publishCompletedSelection(sel, renderer: r, vm: vm)
            return true
        }
        multiClickGeneration &+= 1
        let gen = multiClickGeneration
        if let cached = r.textCache.cachedPage(hit.pageIndex) {
            return applyLayer(cached)
        }
        // If text geometry wasn't warm yet on first double-click, fetch async and apply only if gesture & page are still current.
        let targetPage = hit.pageIndex
        r.textCache.requestPage(targetPage) { [weak self] layer in
            guard let self = self,
                  self.multiClickGeneration == gen,
                  self.boardRenderer === r,
                  r.viewLevel == .reading,
                  let layer = layer else { return }
            _ = applyLayer(layer)
        }
        return true
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)

        multiClickGeneration &+= 1
        selectingPageIndex = nil
        selectingAnchorChar = nil
        isDraggingText = false
        handledMultiClickInMouseDown = false
        currentDragSelection = nil

        if event.clickCount >= 2, let r = boardRenderer, let vm = r.viewModel {
            if !event.modifierFlags.contains(.option),
               handleTextMultiClick(clickCount: event.clickCount, viewPt: viewPt, renderer: r, vm: vm) {
                handledMultiClickInMouseDown = true
                return
            }
            if event.clickCount == 2 {
                if r.zoom < r.wholeBoardFitZoom() * 4.0,
                   let hit = r.hitTestPage(viewPoint: viewPt, viewSize: bounds.size) {
                    r.focusPageForReading(hit, animated: true)
                    vm.pulseZoomPill()
                    handledMultiClickInMouseDown = true
                    return
                }
                let factor = event.modifierFlags.contains(.option) ? 0.45 : 2.2
                r.zoomAround(viewPoint: viewPt, factor: factor, viewSize: bounds.size)
                handledMultiClickInMouseDown = true
                return
            }
        }

        // In Reading view, arm text selection when clicking directly over text (unless Option is held for pan).
        if let r = boardRenderer, r.viewLevel == .reading,
           !event.modifierFlags.contains(.option),
           let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size) {
            if let layer = r.textCache.cachedPage(hit.pageIndex),
               let charIdx = layer.charIndex(atNormPoint: hit.normPoint) {
                selectingPageIndex = hit.pageIndex
                selectingAnchorChar = charIdx
            } else {
                r.textCache.prefetch(pageIndex: hit.pageIndex)
            }
        }

        lastDragPoint = pt
        lastDragTime = CFAbsoluteTimeGetCurrent()
        dragVel = .zero
        draggedDistance = 0
    }

    override func mouseDragged(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        let now = CFAbsoluteTimeGetCurrent()
        if let prev = lastDragPoint {
            draggedDistance += hypot(pt.x - prev.x, pt.y - prev.y)
        }

        // Character-accurate text selection drag when started on text in Reading view.
        if let pageIdx = selectingPageIndex,
           let anchorChar = selectingAnchorChar,
           let r = boardRenderer,
           let layer = r.textCache.cachedPage(pageIdx),
           draggedDistance >= 3.0 {
            if !isDraggingText {
                isDraggingText = true
                r.viewModel?.closeDictionaryPopover()
                r.viewModel?.inspectedAnnotation = nil
                r.syncInspectedSnapshot(nil)
                r.viewModel?.activeSelection = nil
            }
            let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
            // In 2-page spread mode, stop updating the drag cleanly when cursor enters a facing page.
            if let hitPage = r.hitTestPage(viewPoint: viewPt, viewSize: bounds.size), hitPage != pageIdx {
                lastDragPoint = pt
                lastDragTime = now
                return
            }
            let p = r.store.pages[pageIdx]
            let (wx, wy) = r.worldPoint(atViewPoint: viewPt, viewSize: bounds.size)
            let nx = ((wx - p.worldX) / max(Double(p.width), 1.0)).clamped(to: 0.0...1.0)
            let ny = ((wy - p.worldY) / max(Double(p.height), 1.0)).clamped(to: 0.0...1.0)

            if let endChar = layer.nearestCharIndex(forDragPoint: CGPoint(x: nx, y: ny)) {
                let lo = min(anchorChar, endChar)
                let hi = max(anchorChar, endChar)
                if let geom = layer.selectionGeometry(range: lo...hi) {
                    let sel = ActiveTextSelection(
                        pageIndex: pageIdx,
                        startChar: lo,
                        endChar: hi,
                        quote: geom.quote,
                        rects: geom.rects,
                        unionRect: geom.unionRect
                    )
                    currentDragSelection = sel
                    r.syncSelectionSnapshot(sel)
                }
            }
            lastDragPoint = pt
            lastDragTime = now
            return
        }

        // Default 2D spatial canvas drag-panning.
        if let prev = lastDragPoint {
            let dx = Double(pt.x - prev.x)
            let dy = Double(-(pt.y - prev.y))
            boardRenderer?.panByScreenDelta(dx: dx, dy: dy)
            if draggedDistance > 10 {
                boardRenderer?.viewModel?.notifyReadingScroll()
            }
            let dt = max(now - lastDragTime, 1e-4)
            dragVel = CGPoint(x: dx / dt, y: dy / dt)
        }
        lastDragPoint = pt
        lastDragTime = now
    }

    override func mouseUp(with event: NSEvent) {
        if handledMultiClickInMouseDown {
            handledMultiClickInMouseDown = false
            lastDragPoint = nil
            return
        }
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)

        if isDraggingText, let sel = currentDragSelection, let r = boardRenderer, let vm = r.viewModel {
            publishCompletedSelection(sel, renderer: r, vm: vm)
            selectingPageIndex = nil
            selectingAnchorChar = nil
            isDraggingText = false
            currentDragSelection = nil
            lastDragPoint = nil
            return
        }

        selectingPageIndex = nil
        selectingAnchorChar = nil
        isDraggingText = false
        currentDragSelection = nil

        if draggedDistance < 4.5, let r = boardRenderer, let vm = r.viewModel {
            let hadOverlays = vm.showSearch || vm.showChapterPicker || vm.showZoomMenu || vm.showEInkLab
            if hadOverlays {
                vm.closeOverlays()
            } else if vm.showDictionaryPopover {
                vm.closeDictionaryPopover()
                vm.clearSelection()
            } else if r.viewLevel == .reading,
                      let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size),
                      let existing = vm.annotationStore.hitTestAnnotation(page: hit.pageIndex, normPoint: hit.normPoint) {
                vm.clearSelection()
                vm.shouldFocusNoteEditor = false
                vm.inspectedAnnotation = existing
                r.syncInspectedSnapshot(existing)
                if existing.rect.count == 4 {
                    let midX = CGFloat((existing.rect[0] + existing.rect[2]) * 0.5)
                    let botY = CGFloat(existing.rect[3])
                    vm.inspectedScreenAnchor = r.overlayPoint(forPage: existing.page, normPoint: CGPoint(x: midX, y: botY), viewSize: bounds.size)
                }
            } else if vm.activeSelection != nil || vm.inspectedAnnotation != nil {
                vm.clearSelection()
                vm.inspectedAnnotation = nil
                r.syncInspectedSnapshot(nil)
            } else if let hit = r.hitTestPage(viewPoint: viewPt, viewSize: bounds.size),
                      (r.viewLevel != .reading || r.zoom < r.readingZoom(for: hit) * 0.72) {
                r.pushHistory()
                r.focusPageForReading(hit, animated: true)
                vm.pulseZoomPill()
            }
        } else if hypot(dragVel.x, dragVel.y) > 40 {
            boardRenderer?.applyInertia(vx: Double(dragVel.x) * 0.65, vy: Double(dragVel.y) * 0.65)
        }
        lastDragPoint = nil
    }

    /// Native macOS 3-finger tap / Force Click look-up gesture: selects the word under cursor and opens local dictionary.
    override func quickLook(with event: NSEvent) {
        guard let r = boardRenderer, let vm = r.viewModel, r.viewLevel == .reading else {
            super.quickLook(with: event)
            return
        }
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
        guard let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size) else { return }

        let applyLayer: (PageTextLayer) -> Void = { [weak self] layer in
            guard let self = self,
                  let charIdx = layer.charIndex(atNormPoint: hit.normPoint),
                  let range = layer.wordRange(around: charIdx),
                  let geom = layer.selectionGeometry(range: range),
                  LocalDictionaryService.isEligibleSelection(geom.quote) else { return }
            let sel = ActiveTextSelection(
                pageIndex: hit.pageIndex,
                startChar: range.lowerBound,
                endChar: range.upperBound,
                quote: geom.quote,
                rects: geom.rects,
                unionRect: geom.unionRect
            )
            self.publishCompletedSelection(sel, renderer: r, vm: vm, openDictionaryImmediately: true)
        }

        multiClickGeneration &+= 1
        let gen = multiClickGeneration
        if let cached = r.textCache.cachedPage(hit.pageIndex) {
            applyLayer(cached)
        } else {
            r.textCache.requestPage(hit.pageIndex) { [weak self] layer in
                guard let self = self,
                      self.multiClickGeneration == gen,
                      self.boardRenderer === r,
                      r.viewLevel == .reading,
                      let layer = layer else { return }
                applyLayer(layer)
            }
        }
    }

    private static func selectionContains(_ sel: ActiveTextSelection, pageIndex: Int, normPoint: CGPoint) -> Bool {
        guard sel.pageIndex == pageIndex else { return false }
        let px = Float(normPoint.x)
        let py = Float(normPoint.y)
        let pad: Float = 0.008
        for r in sel.rects where r.count == 4 {
            if px >= r[0] - pad && px <= r[2] + pad && py >= r[1] - pad && py <= r[3] + pad {
                return true
            }
        }
        return false
    }

    /// Right-click context menu on selected text or a word in Reading mode ("Definir", "Pronunciar", "Resaltar", "Copiar").
    /// Never mutates annotations before the user picks an item (safe even when Quick Highlight mode is enabled).
    override func menu(for event: NSEvent) -> NSMenu? {
        guard let r = boardRenderer, let vm = r.viewModel, r.viewLevel == .reading else {
            return nil
        }
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
        guard let hit = r.pageNormPoint(atViewPoint: viewPt, viewSize: bounds.size) else {
            return nil
        }

        // Advance gesture epoch before both warm & cold paths so any pending cold right-click is invalidated.
        multiClickGeneration &+= 1
        let gen = multiClickGeneration

        // Reuse an existing selection ONLY if the right-click landed inside it; otherwise resolve the word under cursor.
        var targetSelection: ActiveTextSelection? = nil
        if let existing = vm.activeSelection,
           Self.selectionContains(existing, pageIndex: hit.pageIndex, normPoint: hit.normPoint) {
            targetSelection = existing
        } else if let layer = r.textCache.cachedPage(hit.pageIndex) {
            if let charIdx = layer.charIndex(atNormPoint: hit.normPoint),
               let range = layer.wordRange(around: charIdx),
               let geom = layer.selectionGeometry(range: range) {
                let sel = ActiveTextSelection(
                    pageIndex: hit.pageIndex,
                    startChar: range.lowerBound,
                    endChar: range.upperBound,
                    quote: geom.quote,
                    rects: geom.rects,
                    unionRect: geom.unionRect
                )
                targetSelection = sel
                // Show visual selection highlight without invoking Quick Highlight auto-commit!
                r.syncSelectionSnapshot(sel)
            }
        } else {
            // Cold text layer: fetch asynchronously and pop up the context menu right at the click point if still current!
            let clickLocalPt = pt
            let targetPage = hit.pageIndex
            let targetNorm = hit.normPoint
            r.textCache.requestPage(targetPage) { [weak self] layer in
                guard let self = self,
                      self.multiClickGeneration == gen,
                      self.boardRenderer === r,
                      r.viewLevel == .reading,
                      let layer = layer,
                      let charIdx = layer.charIndex(atNormPoint: targetNorm),
                      let range = layer.wordRange(around: charIdx),
                      let geom = layer.selectionGeometry(range: range),
                      !geom.quote.isEmpty else { return }
                let sel = ActiveTextSelection(
                    pageIndex: targetPage,
                    startChar: range.lowerBound,
                    endChar: range.upperBound,
                    quote: geom.quote,
                    rects: geom.rects,
                    unionRect: geom.unionRect
                )
                r.syncSelectionSnapshot(sel)
                let asyncMenu = self.buildContextMenu(for: sel)
                asyncMenu.popUp(positioning: nil, at: clickLocalPt, in: self)
            }
            return nil
        }

        guard let sel = targetSelection, !sel.quote.isEmpty else {
            return nil
        }
        return buildContextMenu(for: sel)
    }

    private func buildContextMenu(for sel: ActiveTextSelection) -> NSMenu {
        contextMenuTargetSelection = sel

        let menu = NSMenu()
        menu.delegate = self
        let displayWord = sel.quote.count > 26 ? String(sel.quote.prefix(25)) + "…" : sel.quote

        if LocalDictionaryService.isEligibleSelection(sel.quote) {
            let defineItem = NSMenuItem(
                title: "Definir “\(displayWord)”",
                action: #selector(contextDefineSelection),
                keyEquivalent: ""
            )
            defineItem.target = self
            menu.addItem(defineItem)

            let speakItem = NSMenuItem(
                title: "Pronunciar “\(displayWord)”",
                action: #selector(contextSpeakSelection),
                keyEquivalent: ""
            )
            speakItem.target = self
            menu.addItem(speakItem)
            menu.addItem(.separator())
        }

        let hlItem = NSMenuItem(title: "Resaltar", action: #selector(contextHighlightSelection), keyEquivalent: "")
        hlItem.target = self
        menu.addItem(hlItem)

        let ulItem = NSMenuItem(title: "Subrayar", action: #selector(contextUnderlineSelection), keyEquivalent: "")
        ulItem.target = self
        menu.addItem(ulItem)

        let noteItem = NSMenuItem(title: "Resaltar y agregar nota…", action: #selector(contextNoteSelection), keyEquivalent: "")
        noteItem.target = self
        menu.addItem(noteItem)

        menu.addItem(.separator())

        let copyItem = NSMenuItem(title: "Copiar", action: #selector(contextCopySelection), keyEquivalent: "")
        copyItem.target = self
        menu.addItem(copyItem)

        return menu
    }

    func menuDidClose(_ menu: NSMenu) {
        DispatchQueue.main.async { [weak self] in
            guard let self = self, self.contextMenuTargetSelection != nil else { return }
            self.contextMenuTargetSelection = nil
            if let r = self.boardRenderer, let vm = r.viewModel {
                r.syncSelectionSnapshot(vm.activeSelection)
            }
        }
    }

    private func applyContextSelection(_ sel: ActiveTextSelection, openDictionary: Bool) {
        guard let r = boardRenderer, let vm = r.viewModel else { return }
        publishCompletedSelection(sel, renderer: r, vm: vm, openDictionaryImmediately: openDictionary)
    }

    @objc private func contextDefineSelection() {
        guard let sel = contextMenuTargetSelection else { return }
        contextMenuTargetSelection = nil
        applyContextSelection(sel, openDictionary: true)
    }

    @objc private func contextSpeakSelection() {
        guard let sel = contextMenuTargetSelection else { return }
        contextMenuTargetSelection = nil
        let hint: DocumentLanguageHint
        if let r = boardRenderer, let layer = r.textCache.cachedPage(sel.pageIndex) {
            hint = LocalDictionaryService.detectLanguageHint(sampleText: layer.textSample(maxChars: 340))
        } else {
            hint = .english
        }
        LocalPronouncer.shared.speak(sel.quote, language: hint == .spanish ? "es-ES" : "en-US")
    }

    @objc private func contextHighlightSelection() {
        guard let sel = contextMenuTargetSelection, let r = boardRenderer, let vm = r.viewModel else { return }
        contextMenuTargetSelection = nil
        vm.activeSelection = sel
        vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .highlight, openNoteEditor: false)
    }

    @objc private func contextUnderlineSelection() {
        guard let sel = contextMenuTargetSelection, let r = boardRenderer, let vm = r.viewModel else { return }
        contextMenuTargetSelection = nil
        vm.activeSelection = sel
        vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .underline, openNoteEditor: false)
    }

    @objc private func contextNoteSelection() {
        guard let sel = contextMenuTargetSelection, let r = boardRenderer, let vm = r.viewModel else { return }
        contextMenuTargetSelection = nil
        vm.activeSelection = sel
        vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .highlight, openNoteEditor: true)
    }

    @objc private func contextCopySelection() {
        guard let sel = contextMenuTargetSelection else { return }
        contextMenuTargetSelection = nil
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(sel.quote, forType: .string)
    }

    override func scrollWheel(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
        if event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control) || !event.hasPreciseScrollingDeltas {
            let delta = event.hasPreciseScrollingDeltas ? Double(event.scrollingDeltaY) * 0.012 : Double(event.scrollingDeltaY) * 0.14
            let factor = exp(delta)
            boardRenderer?.zoomAround(viewPoint: viewPt, factor: factor, viewSize: bounds.size)
        } else {
            let dx = Double(event.scrollingDeltaX)
            let dy = Double(event.scrollingDeltaY)
            if abs(dx) > 0.001 || abs(dy) > 0.001 {
                boardRenderer?.panByScreenDelta(dx: dx, dy: dy)
                if abs(dx) + abs(dy) > 2.5 {
                    boardRenderer?.viewModel?.notifyReadingScroll()
                }
            }
        }
    }

    override func magnify(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        let viewPt = CGPoint(x: pt.x, y: bounds.height - pt.y)
        let factor = exp(Double(event.magnification))
        boardRenderer?.zoomAround(viewPoint: viewPt, factor: factor, viewSize: bounds.size)
    }

    override func keyDown(with event: NSEvent) {
        guard let r = boardRenderer, let vm = r.viewModel else {
            super.keyDown(with: event)
            return
        }
        if handleReaderKey(event: event, renderer: r, vm: vm) {
            return
        }
        super.keyDown(with: event)
    }
}

/// Unified human-reader keyboard handler (shared by canvas & local key monitor when Search is closed).
func handleReaderKey(event: NSEvent, renderer r: BoardMetalRenderer, vm: BoardViewModel) -> Bool {
    let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
    let keyCode = event.keyCode
    let chars = event.charactersIgnoringModifiers?.lowercased() ?? ""

    // Escape cancels any pending cold text/lookup gesture first, then closes dictionary card, selection, inspector, or overlays.
    if keyCode == 53 {
        r.canvasView?.invalidatePendingTextGestures()
        if vm.showDictionaryPopover {
            vm.closeDictionaryPopover()
            return true
        }
        if vm.activeSelection != nil {
            vm.clearSelection()
            return true
        }
        if vm.inspectedAnnotation != nil {
            vm.inspectedAnnotation = nil
            r.syncInspectedSnapshot(nil)
            return true
        }
        if vm.quickHighlightMode {
            vm.quickHighlightMode = false
            return true
        }
        if vm.showSearch || vm.showChapterPicker || vm.showZoomMenu || vm.showEInkLab {
            vm.closeOverlays()
            return true
        }
        if !vm.activeSearchHitPages.isEmpty {
            vm.clearSearchHighlights()
            return true
        }
        return false
    }

    // Never steal typing when Spotlight search or Chapter Picker filter is open (except Esc/Cmd shortcuts).
    if vm.showSearch || vm.showChapterPicker { return false }

    // Option + Command + Up/Down: switch PDF in active workspace.
    if mods.contains(.option) && mods.contains(.command) {
        if keyCode == 126 {
            NotificationCenter.default.post(name: .hojaPrevWorkspaceDocument, object: nil)
            return true
        }
        if keyCode == 125 {
            NotificationCenter.default.post(name: .hojaNextWorkspaceDocument, object: nil)
            return true
        }
    }

    // Option + Left/Right: previous / next chapter.
    if mods.contains(.option) && !mods.contains(.command) {
        if keyCode == 124 { vm.nextChapter(); return true }
        if keyCode == 123 { vm.prevChapter(); return true }
    }

    // Command shortcuts.
    if mods.contains(.command) {
        if mods.contains(.control) && chars == "d" {
            if vm.showDictionaryPopover {
                vm.closeDictionaryPopover()
                return true
            }
            if vm.activeSelection != nil {
                vm.openDictionaryForSelection()
                return true
            }
            if let rec = vm.inspectedAnnotation, LocalDictionaryService.isEligibleSelection(rec.quote) {
                vm.openDictionary(forAnnotation: rec)
                return true
            }
            return false
        }
        if mods.contains(.control) && chars == "s" {
            NotificationCenter.default.post(name: .hojaToggleSidebar, object: nil)
            return true
        }
        if mods.contains(.shift) && chars == "n" {
            NotificationCenter.default.post(name: .hojaNewWorkspace, object: nil)
            return true
        }
        let cleanMods = mods.subtracting(.capsLock)
        if cleanMods == [.command, .shift] && chars == "f" {
            NotificationCenter.default.post(name: .hojaFocusSidebarFilter, object: nil)
            return true
        }
        if cleanMods == [.command, .shift] && chars == "h" {
            vm.toggleQuickHighlightMode()
            return true
        }
        if cleanMods == [.command, .shift] && chars == "a" {
            NotificationCenter.default.post(name: .hojaShowNotesSidebar, object: nil)
            return true
        }
        if cleanMods == [.command, .shift] && chars == "i" {
            NotificationCenter.default.post(name: .hojaShowIndexSidebar, object: nil)
            return true
        }
        switch chars {
        case "c":
            if vm.activeSelection != nil || vm.inspectedAnnotation != nil {
                vm.copyActiveSelection()
                return true
            }
            return false
        case "d":
            if cleanMods == [.command] {
                if !event.isARepeat {
                    NotificationCenter.default.post(name: .hojaToggleBookmark, object: nil)
                }
                return true
            }
            return false
        case "b":
            NotificationCenter.default.post(name: .hojaToggleSidebar, object: nil)
            return true
        case "o":
            NotificationCenter.default.post(name: .hojaOpenDocumentPanel, object: nil)
            return true
        case "k", "f", "g":
            vm.showChapterPicker = false
            vm.showZoomMenu = false
            vm.showEInkLab = false
            vm.showSearch.toggle()
            if vm.showSearch { vm.revealChrome(autoHide: false) }
            return true
        case "0": vm.toggleWholeBook(); return true
        case "1": vm.setSinglePageMode(); return true
        case "2": vm.setSpreadMode(); return true
        case "[": vm.goBack(); return true
        case "]": vm.goForward(); return true
        case "\\":
            vm.showSearch = false
            vm.showZoomMenu = false
            vm.showEInkLab = false
            vm.showChapterPicker.toggle()
            if vm.showChapterPicker { vm.revealChrome(autoHide: false) }
            return true
        case "=", "+":
            r.zoomAroundCenter(factor: 1.35)
            return true
        case "-":
            r.zoomAroundCenter(factor: 1.0 / 1.35)
            return true
        default:
            return false
        }
    }

    // When the Dictionary card is open, keep Tab cycling dictionary tabs and bare 'd' closing it
    // (works for both selection-backed and annotation-backed cards without falling through to board/HUD shortcuts).
    if vm.showDictionaryPopover && !mods.contains(.command) && !mods.contains(.control) {
        if keyCode == 48 { // Tab / Shift+Tab cycles dictionary tabs (EN->ES / English / Sinonimos)
            vm.cycleDictionaryTab(delta: mods.contains(.shift) ? -1 : 1)
            return true
        }
        if chars == "d" {
            vm.closeDictionaryPopover()
            return true
        }
    }

    // Contextual hotkeys while text is actively selected: d define, 1-4 color highlight, h highlight, u underline, n note.
    if let sel = vm.activeSelection, !mods.contains(.command) && !mods.contains(.control) {
        switch chars {
        case "d":
            if LocalDictionaryService.isEligibleSelection(sel.quote) {
                if vm.showDictionaryPopover {
                    vm.closeDictionaryPopover()
                } else {
                    vm.openDictionaryForSelection()
                }
                return true
            }
            break
        case "1": vm.commitSelectionHighlight(color: .amber, style: .highlight, openNoteEditor: false); return true
        case "2": vm.commitSelectionHighlight(color: .mint, style: .highlight, openNoteEditor: false); return true
        case "3": vm.commitSelectionHighlight(color: .sky, style: .highlight, openNoteEditor: false); return true
        case "4": vm.commitSelectionHighlight(color: .rose, style: .highlight, openNoteEditor: false); return true
        case "h": vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .highlight, openNoteEditor: false); return true
        case "u": vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .underline, openNoteEditor: false); return true
        case "n": vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .highlight, openNoteEditor: true); return true
        default: break
        }
    }

    // Shift+H toggles Skim-style 1-swipe / double-click Quick Highlighter mode without clobbering vim 'h' prevPage.
    if mods.contains(.shift) && !mods.contains(.command) && chars == "h" {
        vm.toggleQuickHighlightMode()
        return true
    }

    // Shift+E toggles the floating E Ink & Paper Lab control popover.
    if mods.contains(.shift) && !mods.contains(.command) && chars == "e" {
        vm.toggleEInkLab()
        return true
    }

    // While the E Ink Lab popover is open, allow Tab/Shift+Tab, arrows, and Space to drive its SwiftUI controls.
    if vm.showEInkLab && !mods.contains(.command) && !mods.contains(.control) {
        switch keyCode {
        case 48, 49, 123, 124, 125, 126: // Tab, Space, Arrows
            return false
        default:
            break
        }
    }

    // Special physical keys (arrows, Space, Tab/Shift+Tab, Backspace, PageUp/Down).
    switch keyCode {
    case 124, 121: // Right Arrow, PageDown
        vm.nextPage(); return true
    case 123, 116: // Left Arrow, PageUp
        vm.prevPage(); return true
    case 125: // Down Arrow
        vm.scrollReading(down: true, pageStep: false); return true
    case 126: // Up Arrow
        vm.scrollReading(down: false, pageStep: false); return true
    case 49: // Space / Shift+Space
        vm.scrollReading(down: !mods.contains(.shift), pageStep: true); return true
    case 48: // Tab -> Chapter Contact Sheet, Shift+Tab -> Whole Book Map
        if mods.contains(.shift) {
            vm.toggleWholeBook()
        } else {
            vm.toggleChapterContactSheet()
        }
        return true
    case 51: // Backspace -> Jump back in history
        vm.goBack(); return true
    default:
        break
    }

    // Single-key reading shortcuts.
    switch chars {
    case "0": vm.toggleWholeBook(); return true
    case "1": vm.setSinglePageMode(); return true
    case "2": vm.setSpreadMode(); return true
    case "l", "n": vm.nextPage(); return true
    case "h", "p": vm.prevPage(); return true
    case "j": vm.scrollReading(down: true, pageStep: false); return true
    case "k": vm.scrollReading(down: false, pageStep: false); return true
    case "]": vm.nextChapter(); return true
    case "[": vm.prevChapter(); return true
    case "t": vm.toggleTheme(); return true
    case "e": vm.toggleEInkMode(); return true
    case "d": vm.showHud.toggle(); return true
    case "c":
        vm.showSearch = false
        vm.showZoomMenu = false
        vm.showEInkLab = false
        vm.showChapterPicker.toggle()
        if vm.showChapterPicker { vm.revealChrome(autoHide: false) }
        return true
    case "/", "g":
        vm.showChapterPicker = false
        vm.showZoomMenu = false
        vm.showEInkLab = false
        vm.showSearch = true
        vm.revealChrome(autoHide: false)
        return true
    case "4": vm.jumpToChowHomology(macro: false); return true
    case "z": vm.jumpToChowHomology(macro: true); return true
    case "b": vm.startInteractiveBench(); return true
    case "=", "+":
        r.zoomAroundCenter(factor: 1.35)
        return true
    case "-":
        r.zoomAroundCenter(factor: 1.0 / 1.35)
        return true
    default:
        return false
    }
}

struct MetalBoardViewRepresentable: NSViewRepresentable {
    let renderer: BoardMetalRenderer

    func makeNSView(context: Context) -> InteractiveBoardMetalView {
        let v = InteractiveBoardMetalView(frame: NSRect(x: 0, y: 0, width: 1440, height: 900), renderer: renderer)
        renderer.canvasView = v
        DispatchQueue.main.async {
            renderer.fitWholeBoard(animated: false)
        }
        return v
    }

    func updateNSView(_ nsView: InteractiveBoardMetalView, context: Context) {}
}

private extension Double {
    func clamped(to range: ClosedRange<Double>) -> Double {
        min(max(self, range.lowerBound), range.upperBound)
    }
}
