import AppKit
import Combine
import CryptoKit
import Metal
import QuartzCore
import SwiftUI
import UniformTypeIdentifiers

extension Notification.Name {
    static let hojaOpenDocumentPanel = Notification.Name("run.crafter.hoja.openDocumentPanel")
    static let hojaToggleSidebar = Notification.Name("run.crafter.hoja.toggleSidebar")
    static let hojaShowLibrary = Notification.Name("run.crafter.hoja.showLibrary")
    static let hojaNewWorkspace = Notification.Name("run.crafter.hoja.newWorkspace")
    static let hojaFocusSidebarFilter = Notification.Name("run.crafter.hoja.focusSidebarFilter")
    static let hojaShowIndexSidebar = Notification.Name("run.crafter.hoja.showIndexSidebar")
    static let hojaShowNotesSidebar = Notification.Name("run.crafter.hoja.showNotesSidebar")
    static let hojaToggleBookmark = Notification.Name("run.crafter.hoja.toggleBookmark")
    static let hojaPrevWorkspaceDocument = Notification.Name("run.crafter.hoja.prevWorkspaceDocument")
    static let hojaNextWorkspaceDocument = Notification.Name("run.crafter.hoja.nextWorkspaceDocument")
}

struct LaunchConfig {
    var boardPath: String?
    var pdfPath: String?
    var epubPath: String?
    var autoBench: Bool
    var showPerfHud: Bool
    var benchOutDir: String
    var initialPage1: Int?
    var initialChapter: Int?
    var initialTheme: ReadingTheme?
    var initialDark: Bool { initialTheme == .silverDark }
    var initialSearch: String?
    var initialSidebarOverride: Bool?
    var initialSidebarTab: SidebarTab?
    var openLibrary: Bool

    var hasReaderIntentFlags: Bool {
        initialPage1 != nil
            || initialChapter != nil
            || initialSearch != nil
            || initialTheme != nil
            || initialSidebarTab == .index
            || initialSidebarTab == .notes
    }

    static func parse() -> LaunchConfig {
        let args = CommandLine.arguments
        var board: String? = nil
        var pdf: String? = nil
        var epub: String? = nil
        var bench = false
        var perf = false
        var outDir = "/tmp/hoja-stacks/bench"
        var initPage: Int? = nil
        var initChapter: Int? = nil
        var initTheme: ReadingTheme? = nil
        var initSearch: String? = nil
        var sidebarOverride: Bool? = nil
        var sidebarTab: SidebarTab? = nil
        var openLib = false

        var i = 1
        while i < args.count {
            switch args[i] {
            case "--board":
                if i + 1 < args.count { board = args[i + 1]; i += 1 }
            case "--pdf":
                if i + 1 < args.count { pdf = args[i + 1]; i += 1 }
            case "--epub":
                if i + 1 < args.count { epub = args[i + 1]; i += 1 }
            case "--bench":
                bench = true
                perf = true
            case "--perf":
                perf = true
            case "--out-dir":
                if i + 1 < args.count { outDir = args[i + 1]; i += 1 }
            case "--page":
                if i + 1 < args.count, let n = Int(args[i + 1]) { initPage = n; i += 1 }
            case "--chapter":
                if i + 1 < args.count, let n = Int(args[i + 1]) { initChapter = n; i += 1 }
            case "--dark":
                initTheme = .silverDark
            case "--eink":
                initTheme = .einkCarta
            case "--kaleido":
                initTheme = .einkKaleido
            case "--library":
                openLib = true
            case "--search":
                if i + 1 < args.count { initSearch = args[i + 1]; i += 1 }
            case "--sidebar":
                sidebarOverride = true
            case "--no-sidebar":
                sidebarOverride = false
            case "--index":
                sidebarOverride = true
                sidebarTab = .index
            case "--sidebar-tab":
                if i + 1 < args.count {
                    switch args[i + 1].lowercased() {
                    case "library", "workspaces": sidebarTab = .workspaces
                    case "index", "outline", "contents": sidebarTab = .index
                    case "notes": sidebarTab = .notes
                    default: break
                    }
                    sidebarOverride = true
                    i += 1
                }
            default:
                let lower = args[i].lowercased()
                if lower.hasSuffix(".hoja-board") {
                    board = args[i]
                } else if lower.hasSuffix(".pdf") {
                    pdf = args[i]
                } else if lower.hasSuffix(".epub") {
                    epub = args[i]
                }
            }
            i += 1
        }
        return LaunchConfig(
            boardPath: board,
            pdfPath: pdf,
            epubPath: epub,
            autoBench: bench,
            showPerfHud: perf,
            benchOutDir: outDir,
            initialPage1: initPage,
            initialChapter: initChapter,
            initialTheme: initTheme,
            initialSearch: initSearch,
            initialSidebarOverride: sidebarOverride,
            initialSidebarTab: sidebarTab,
            openLibrary: openLib
        )
    }
}

private final class HojaHostingView<Content: View>: NSHostingView<Content> {
    var shouldAcceptHit: ((NSPoint) -> Bool)?

    override var mouseDownCanMoveWindow: Bool { false }

    override func hitTest(_ point: NSPoint) -> NSView? {
        if let check = shouldAcceptHit, !check(point) {
            return nil
        }
        return super.hitTest(point)
    }
}

private struct EmptyDeskView: View {
    @ObservedObject var vm: BoardViewModel
    let onOpenPDF: () -> Void

    var body: some View {
        ZStack {
            (vm.darkMode
                ? Color(red: 0.086, green: 0.086, blue: 0.090)
                : Color(red: 0.919, green: 0.915, blue: 0.899))
                .ignoresSafeArea()

            VStack(spacing: 14) {
                Image(systemName: "doc.richtext")
                    .font(.system(size: 34, weight: .light))
                    .foregroundStyle(vm.darkMode ? Color.white.opacity(0.45) : Color.black.opacity(0.38))

                Text("Drop PDFs or EPUBs here or open from your library")
                    .font(.system(size: 14.5, weight: .medium, design: .serif))
                    .foregroundStyle(vm.darkMode ? Color.white.opacity(0.84) : Color.black.opacity(0.78))

                Text("⌘B toggles the sidebar · ⌘O opens PDFs & EPUBs")
                    .font(.system(size: 11.5))
                    .foregroundStyle(vm.darkMode ? Color.white.opacity(0.48) : Color.black.opacity(0.48))

                Button(action: onOpenPDF) {
                    HStack(spacing: 6) {
                        Image(systemName: "plus")
                            .font(.system(size: 11.5, weight: .semibold))
                        Text("Open PDF or EPUB…")
                            .font(.system(size: 12.5, weight: .semibold))
                    }
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                    .background(Capsule().fill(ContactSheetStyle.pillFill(dark: vm.darkMode)))
                    .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.6))
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
            }
            .padding(.leading, vm.sidebarReservedWidth)
        }
    }
}

/// Non-clipping AppKit container giving the floating paper sidebar a GPU-cached
/// page elevation shadow while letting all mouse/scroll events on the shadow pass through to Metal.
private final class FloatingSidebarContainerView: NSView {
    let cardView: NSView
    private var isDark: Bool = false

    init(cardView: NSView, dark: Bool) {
        self.cardView = cardView
        self.isDark = dark
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = false
        layer?.backgroundColor = NSColor.clear.cgColor

        cardView.wantsLayer = true
        cardView.layer?.cornerRadius = 6
        cardView.layer?.masksToBounds = true
        addSubview(cardView)
        updateShadow(dark: dark)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var mouseDownCanMoveWindow: Bool { false }

    func updateShadow(dark: Bool) {
        self.isDark = dark
        guard let l = layer else { return }
        l.shadowColor = NSColor.black.cgColor
        l.shadowOpacity = dark ? 0.54 : 0.16
        l.shadowRadius = dark ? 18.0 : 14.0
        l.shadowOffset = CGSize(width: 0, height: dark ? -7.0 : -5.0)
        refreshShadowPath()
    }

    private func refreshShadowPath() {
        guard let l = layer else { return }
        let r = cardView.frame
        if r.width > 1 && r.height > 1 {
            l.shadowPath = CGPath(roundedRect: r, cornerWidth: 6, cornerHeight: 6, transform: nil)
        } else {
            l.shadowPath = nil
        }
    }

    override func layout() {
        super.layout()
        cardView.frame = bounds
        refreshShadowPath()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, alphaValue > 0.05 else { return nil }
        let local = convert(point, from: superview)
        guard cardView.frame.contains(local) else { return nil }
        return cardView.hitTest(local)
    }
}

/// AppKit container hosting the full-width 120 Hz Metal dot-grid canvas with
/// the floating "Hoja índice" paper sidebar sheet above it (zero drawable resize on ⌘B).
private final class BoardRootContainerView: NSView {
    private static let sheetLeadingInset: CGFloat = HojaChromeMetrics.sheetLeadingInset
    private static let sheetTopInset: CGFloat = HojaChromeMetrics.sheetTopInset
    private static let sheetBottomInset: CGFloat = HojaChromeMetrics.sheetBottomInset

    private let sidebarHost: HojaHostingView<WorkspaceSidebarView>
    private let floatingSidebar: FloatingSidebarContainerView
    private let resizeHandle = SidebarResizeHandleView(frame: .zero)
    private(set) var metalView: InteractiveBoardMetalView?
    private var overlaysHost: HojaHostingView<HojaOverlaysView>?
    private var emptyDeskHost: HojaHostingView<EmptyDeskView>?
    private let titlebarHost: HojaHostingView<TopBreadcrumbBarView>
    private var libraryHost: HojaHostingView<LibraryHomeView>?
    private let libraryViewFactory: (() -> LibraryHomeView)?
    private(set) var screenMode: AppScreenMode = .reader

    private weak var vm: BoardViewModel?
    private weak var workspaceStore: WorkspaceStore?
    private weak var renderer: BoardMetalRenderer?

    private var topTrackingArea: NSTrackingArea?
    private var bottomTrackingArea: NSTrackingArea?
    private var sidebarDisplayLink: CADisplayLink?
    private var sidebarWidth: CGFloat
    private var isSidebarCollapsed: Bool
    private var sidebarProgress: CGFloat
    private var animStartProgress: CGFloat = 0
    private var animTargetProgress: CGFloat = 0
    private var animStartTime: Double = 0
    private let animDuration: Double = 0.24
    private var dragStartSidebarWidth: CGFloat = 0
    private var lastTrackedContentFrame: NSRect = .zero

    var onDropPDFURLs: (([URL]) -> Void)?
    var onRequestOpenPDF: (() -> Void)?

    init(
        frame: NSRect,
        renderer: BoardMetalRenderer?,
        vm: BoardViewModel,
        workspaceStore: WorkspaceStore,
        sidebarState: SidebarChromeState,
        outlineStore: DocumentOutlineStore,
        coverStore: CoverStore,
        initialCollapsed: Bool,
        initialWidth: CGFloat,
        libraryViewFactory: (() -> LibraryHomeView)? = nil
    ) {
        self.vm = vm
        self.workspaceStore = workspaceStore
        self.renderer = renderer
        self.sidebarWidth = initialWidth
        self.isSidebarCollapsed = initialCollapsed
        self.sidebarProgress = initialCollapsed ? 0.0 : 1.0
        self.libraryViewFactory = libraryViewFactory
        self.sidebarHost = HojaHostingView(
            rootView: WorkspaceSidebarView(
                workspaceStore: workspaceStore,
                sidebarState: sidebarState,
                annotationStore: vm.annotationStore,
                outlineStore: outlineStore,
                coverStore: coverStore
            )
        )
        self.floatingSidebar = FloatingSidebarContainerView(cardView: sidebarHost, dark: vm.darkMode)
        self.titlebarHost = HojaHostingView(rootView: TopBreadcrumbBarView(vm: vm))
        super.init(frame: frame)

        wantsLayer = true
        registerForDraggedTypes([.fileURL])

        sidebarHost.safeAreaRegions = []

        // Top full-width lane (46 pt): traffic lights (0..74), fixed Home + Sidebar toggle pill (74..156),
        // floating breadcrumb pill, and right utility pill.
        titlebarHost.safeAreaRegions = []
        titlebarHost.wantsLayer = true
        titlebarHost.layer?.backgroundColor = NSColor.clear.cgColor
        titlebarHost.shouldAcceptHit = { [weak self, weak vm] pt in
            guard let self = self, let vm = vm, self.screenMode == .reader else { return false }
            guard self.titlebarHost.frame.contains(pt) else { return false }
            // Keep macOS window traffic lights (top-left 0..74 pt) 100% natively interactive.
            if pt.x < 74 { return false }
            // Top-left [Library | Sidebar] navigation pill stays always visible and clickable.
            if pt.x <= 156 {
                return true
            }
            let visible = vm.isChromeVisible || vm.isOverview || vm.showSearch || vm.showChapterPicker || vm.showZoomMenu || vm.showEInkLab || vm.store == nil
            return visible
        }
        addSubview(titlebarHost)

        // Floating paper sidebar sheet above the Metal canvas & overlays, below titlebar.
        addSubview(floatingSidebar, positioned: .below, relativeTo: titlebarHost)

        // Invisible seam resize handle straddling the floating sheet's right edge.
        resizeHandle.darkMode = vm.darkMode
        resizeHandle.onDragBegan = { [weak self] in
            guard let self = self else { return }
            self.dragStartSidebarWidth = self.computeLayoutMetrics().effectiveW
        }
        resizeHandle.onDragDeltaX = { [weak self] dx in
            guard let self = self else { return }
            let clamped = min(
                max(self.dragStartSidebarWidth + dx, CGFloat(WorkspaceStore.minSidebarWidth)),
                CGFloat(WorkspaceStore.maxSidebarWidth)
            )
            self.sidebarWidth = clamped
            self.layoutSplit()
            self.syncViewModelSidebarState()
            self.workspaceStore?.setSidebarWidth(Double(clamped), notify: false)
        }
        resizeHandle.onDoubleClickReset = { [weak self] in
            guard let self = self else { return }
            self.sidebarWidth = CGFloat(WorkspaceStore.defaultSidebarWidth)
            self.layoutSplit()
            self.syncViewModelSidebarState()
            self.workspaceStore?.setSidebarWidth(WorkspaceStore.defaultSidebarWidth, notify: false)
        }
        addSubview(resizeHandle, positioned: .above, relativeTo: floatingSidebar)

        attachRenderer(renderer)
        layoutSplit()
        syncViewModelSidebarState()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    deinit {
        stopSidebarDisplayLink()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let win = window, let dark = vm?.darkMode {
            win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        } else if window == nil {
            stopSidebarDisplayLink()
        }
    }

    func updateThemeAppearance(dark: Bool) {
        resizeHandle.darkMode = dark
        floatingSidebar.updateShadow(dark: dark)
        window?.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
    }

    func isFirstResponderInSidebar() -> Bool {
        guard let responder = window?.firstResponder as? NSView else { return false }
        return responder.isDescendant(of: sidebarHost)
    }

    func focusLibraryHost() {
        if let lh = libraryHost {
            window?.makeFirstResponder(lh)
        }
    }

    func setScreenMode(_ mode: AppScreenMode) {
        screenMode = mode
        if mode == .library && libraryHost == nil, let factory = libraryViewFactory {
            let host = HojaHostingView(rootView: factory())
            host.safeAreaRegions = []
            host.frame = bounds
            host.shouldAcceptHit = { [weak self] pt in
                guard let self = self, self.screenMode == .library else { return false }
                // Preserve native macOS window traffic lights (top-left 0..78 pt, top 46 pt).
                if pt.x < 78 && pt.y > self.bounds.height - Self.sheetTopInset {
                    return false
                }
                return true
            }
            addSubview(host, positioned: .above, relativeTo: titlebarHost)
            self.libraryHost = host
        }
        applyScreenMode()
    }

    private func applyScreenMode() {
        let isLib = (screenMode == .library)
        if let lh = libraryHost {
            lh.frame = bounds
            lh.isHidden = !isLib
        }
        metalView?.isHidden = isLib
        metalView?.setRenderingPaused(isLib)
        overlaysHost?.isHidden = isLib
        emptyDeskHost?.isHidden = isLib
        titlebarHost.isHidden = isLib
        layoutSplit()
        if isLib, let lh = libraryHost {
            // Never allow a hidden reader/sidebar NSTextView to retain first responder.
            if let fr = window?.firstResponder as? NSView, !fr.isDescendant(of: lh) {
                window?.makeFirstResponder(lh)
            } else if window?.firstResponder == nil {
                window?.makeFirstResponder(lh)
            }
        }
    }

    private func computeLayoutMetrics() -> (effectiveW: CGFloat, leftInset: CGFloat) {
        let w = bounds.width
        let maxAllowed = max(CGFloat(WorkspaceStore.minSidebarWidth), min(CGFloat(WorkspaceStore.maxSidebarWidth), w * 0.44))
        let effectiveW = min(sidebarWidth, maxAllowed)
        let leftInset = ((Self.sheetLeadingInset + effectiveW) * sidebarProgress).rounded()
        return (effectiveW, leftInset)
    }

    func attachRenderer(_ newRenderer: BoardMetalRenderer?) {
        self.renderer = newRenderer

        metalView?.removeFromSuperview()
        metalView = nil
        overlaysHost?.removeFromSuperview()
        overlaysHost = nil
        emptyDeskHost?.removeFromSuperview()
        emptyDeskHost = nil

        guard let vm = vm else { return }

        let metrics = computeLayoutMetrics()
        newRenderer?.contentLeftInset = Double(metrics.leftInset)

        if let r = newRenderer {
            let mv = InteractiveBoardMetalView(frame: bounds, renderer: r)
            r.canvasView = mv
            addSubview(mv, positioned: .below, relativeTo: floatingSidebar)
            self.metalView = mv

            let ov = HojaHostingView(rootView: HojaOverlaysView(vm: vm, renderer: r))
            ov.safeAreaRegions = []
            ov.wantsLayer = true
            ov.layer?.backgroundColor = NSColor.clear.cgColor
            ov.shouldAcceptHit = { [weak self, weak vm] pt in
                guard let self = self, let vm = vm, let ovFrame = self.overlaysHost?.frame else { return false }
                guard ovFrame.contains(pt) else { return false }
                let localPt = NSPoint(x: pt.x - ovFrame.minX, y: pt.y - ovFrame.minY)
                let w = ovFrame.width
                let h = ovFrame.height

                if vm.showSearch {
                    let boxW = min(708, max(340, w - 16))
                    let left = (w - boxW) * 0.5
                    if localPt.x >= left && localPt.x <= left + boxW && localPt.y >= h - 516 && localPt.y <= h - 44 {
                        return true
                    }
                }
                if vm.showChapterPicker {
                    let boxW = min(472, max(320, w - 16))
                    let left = (w - boxW) * 0.5
                    if localPt.x >= left && localPt.x <= left + boxW && localPt.y >= h - 536 && localPt.y <= h - 42 {
                        return true
                    }
                }
                if vm.showEInkLab {
                    let measured = vm.einkLabCardSize
                    let boxW = max(312, measured.width) + 12
                    let boxH = min(max(180, measured.height) + 12, max(180, h - 52))
                    let right = w - 8
                    let left = max(6, right - boxW)
                    let topY = h - 44
                    let botY = max(6, topY - boxH)
                    if localPt.x >= left && localPt.x <= right && localPt.y >= botY && localPt.y <= topY {
                        return true
                    }
                }
                if vm.showZoomMenu {
                    let boxW = min(760, w)
                    let zLeft = (w - boxW) * 0.5
                    if localPt.x >= zLeft && localPt.x <= zLeft + boxW && localPt.y >= 0 && localPt.y <= 360 {
                        return true
                    }
                }
                // Floating Local-First Dictionary Popover Card (shared geometry with SwiftUI).
                if !vm.showSearch,
                   vm.showDictionaryPopover,
                   let topA = vm.effectiveDictionaryTopAnchor,
                   let botA = vm.effectiveDictionaryBottomAnchor {
                    let topDownPt = CGPoint(x: localPt.x, y: h - localPt.y)
                    let rect = AnnotationChromeLayout.dictionaryCardFrame(
                        topAnchor: topA,
                        bottomAnchor: botA,
                        paneSize: CGSize(width: w, height: h)
                    )
                    if rect.insetBy(dx: -8, dy: -8).contains(topDownPt) {
                        return true
                    }
                }
                // Floating Graphite Selection Toolbar + Inline Dictionary Strip (shared geometry with SwiftUI).
                if !vm.showSearch,
                   !vm.showDictionaryPopover,
                   let sel = vm.activeSelection,
                   let anchor = vm.selectionScreenAnchor {
                    let topDownPt = CGPoint(x: localPt.x, y: h - localPt.y)
                    let canDefine = LocalDictionaryService.isEligibleSelection(sel.quote)
                    let hasInline = canDefine && vm.activeDictionaryResult?.inlinePreview != nil
                    let rect = AnnotationChromeLayout.selectionToolbarFrame(
                        anchor: anchor,
                        paneSize: CGSize(width: w, height: h),
                        canDefine: canDefine,
                        hasInlineDictionary: hasInline
                    )
                    if rect.insetBy(dx: -8, dy: -8).contains(topDownPt) {
                        return true
                    }
                }
                // Floating Annotation Inspector & Inline Note Editor Popover (exact visibility parity with SwiftUI).
                if !vm.showSearch, !vm.showDictionaryPopover, let rec = vm.inspectedAnnotation, let anchor = vm.inspectedScreenAnchor {
                    let topDownPt = CGPoint(x: localPt.x, y: h - localPt.y)
                    let rect = AnnotationChromeLayout.inspectorCardFrame(anchor: anchor, paneSize: CGSize(width: w, height: h), isAgent: rec.isAgent)
                    if rect.insetBy(dx: -8, dy: -8).contains(topDownPt) {
                        return true
                    }
                }
                if vm.showHud && localPt.y >= 54 && localPt.y <= 172 && localPt.x <= min(620, w) {
                    return true
                }
                if localPt.y <= 78 {
                    let boxW = min(760, w)
                    let pLeft = (w - boxW) * 0.5
                    if !vm.showSearch && localPt.x >= pLeft && localPt.x <= pLeft + boxW {
                        return true
                    }
                }
                if !vm.isOverview && !vm.showSearch && !vm.showChapterPicker && !vm.showZoomMenu && !vm.showEInkLab {
                    let midY = h * 0.5
                    if abs(localPt.y - midY) <= 95 && (localPt.x <= 60 || localPt.x >= w - 60) {
                        return true
                    }
                }
                return false
            }
            addSubview(ov, positioned: .above, relativeTo: mv)
            self.overlaysHost = ov
        } else {
            let empty = HojaHostingView(rootView: EmptyDeskView(vm: vm) { [weak self] in
                self?.onRequestOpenPDF?()
            })
            empty.safeAreaRegions = []
            addSubview(empty, positioned: .below, relativeTo: floatingSidebar)
            self.emptyDeskHost = empty
        }

        if let lh = libraryHost {
            addSubview(lh, positioned: .above, relativeTo: titlebarHost)
        }
        applyScreenMode()
    }

    func setSidebarCollapsed(_ collapsed: Bool, animated: Bool) {
        let target: CGFloat = collapsed ? 0.0 : 1.0
        isSidebarCollapsed = collapsed
        syncViewModelSidebarState()

        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if !animated || reduceMotion || abs(sidebarProgress - target) < 0.001 {
            stopSidebarDisplayLink()
            sidebarProgress = target
            layoutSplit()
            syncViewModelSidebarState()
            return
        }

        animStartProgress = sidebarProgress
        animTargetProgress = target
        animStartTime = CACurrentMediaTime()

        if sidebarDisplayLink == nil {
            let link = self.displayLink(target: self, selector: #selector(stepSidebarAnimation(_:)))
            link.add(to: .main, forMode: .common)
            sidebarDisplayLink = link
        }
    }

    func setSidebarWidth(_ width: CGFloat) {
        sidebarWidth = min(max(width, CGFloat(WorkspaceStore.minSidebarWidth)), CGFloat(WorkspaceStore.maxSidebarWidth))
        layoutSplit()
        syncViewModelSidebarState()
    }

    private func stopSidebarDisplayLink() {
        sidebarDisplayLink?.invalidate()
        sidebarDisplayLink = nil
    }

    @objc private func stepSidebarAnimation(_ link: CADisplayLink) {
        let elapsed = CACurrentMediaTime() - animStartTime
        let rawT = min(1.0, max(0.0, elapsed / animDuration))
        let eased = 1.0 - pow(1.0 - rawT, 3.6)
        sidebarProgress = animStartProgress + (animTargetProgress - animStartProgress) * CGFloat(eased)
        layoutSplit()
        syncViewModelSidebarState()

        if rawT >= 1.0 {
            sidebarProgress = animTargetProgress
            stopSidebarDisplayLink()
            layoutSplit()
            syncViewModelSidebarState()
        }
    }

    private func syncViewModelSidebarState() {
        guard let vm = vm else { return }
        let metrics = computeLayoutMetrics()
        if vm.isSidebarCollapsed != isSidebarCollapsed {
            vm.isSidebarCollapsed = isSidebarCollapsed
        }
        if abs(vm.sidebarReservedWidth - metrics.leftInset) > 0.5 {
            vm.sidebarReservedWidth = metrics.leftInset
        }
    }

    override func layout() {
        super.layout()
        layoutSplit()
    }

    private func layoutSplit() {
        let w = bounds.width
        let h = bounds.height
        guard w > 1, h > 1 else { return }

        let metrics = computeLayoutMetrics()
        let effectiveW = metrics.effectiveW
        let leftInset = metrics.leftInset

        // Metal canvas ALWAYS stays full-window (zero drawable reallocation on ⌘B!).
        if metalView?.frame != bounds {
            metalView?.frame = bounds
        }
        if emptyDeskHost?.frame != bounds {
            emptyDeskHost?.frame = bounds
        }
        if libraryHost?.frame != bounds {
            libraryHost?.frame = bounds
        }
        renderer?.contentLeftInset = Double(leftInset)

        // Overlays frame covers the unobstructed reading desk [leftInset, w].
        let overlayFrame = NSRect(x: leftInset, y: 0, width: max(1, w - leftInset), height: h)
        if overlaysHost?.frame != overlayFrame {
            overlaysHost?.frame = overlayFrame
        }

        // Floating paper sheet sits at (10, 10) below the 46 pt titlebar lane, sliding cleanly off-left on ⌘B.
        let sheetH = max(1, h - Self.sheetTopInset - Self.sheetBottomInset)
        let hiddenX = -(effectiveW + 24)
        let sheetX = (hiddenX + (Self.sheetLeadingInset - hiddenX) * sidebarProgress).rounded()
        floatingSidebar.frame = NSRect(x: sheetX, y: Self.sheetBottomInset, width: effectiveW, height: sheetH)
        floatingSidebar.alphaValue = min(1.0, max(0.0, sidebarProgress * 1.45))
        floatingSidebar.isHidden = (screenMode == .library) || sidebarProgress < 0.005

        resizeHandle.frame = NSRect(x: sheetX + effectiveW - 4, y: Self.sheetBottomInset, width: 8, height: sheetH)
        resizeHandle.isHidden = (screenMode == .library) || isSidebarCollapsed || sidebarProgress < 0.92

        // Full-width top titlebar lane.
        let barH: CGFloat = Self.sheetTopInset
        titlebarHost.frame = NSRect(x: 0, y: h - barH, width: w, height: barH)

        if overlayFrame != lastTrackedContentFrame {
            rebuildEdgeTrackingAreas(overlayFrame: overlayFrame)
        }
    }

    // -----------------------------------------------------------------------
    // Window-level Drag & Drop of PDFs directly onto the Metal Canvas
    // -----------------------------------------------------------------------

    private static func extractSupportedURLs(from draggingInfo: NSDraggingInfo) -> [URL] {
        guard let urls = draggingInfo.draggingPasteboard.readObjects(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]
        ) as? [URL] else {
            return []
        }
        return urls.filter { url in
            let ext = url.pathExtension.lowercased()
            return (ext == "pdf" || ext == "epub" || ext == "hoja-board") && WorkspaceStore.isReadableRegularFile(url)
        }
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        Self.extractSupportedURLs(from: sender).isEmpty ? [] : .copy
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let urls = Self.extractSupportedURLs(from: sender)
        guard !urls.isEmpty else { return false }
        onDropPDFURLs?(urls)
        return true
    }

    private func rebuildEdgeTrackingAreas(overlayFrame cf: NSRect? = nil) {
        if let ta = topTrackingArea { removeTrackingArea(ta) }
        if let ba = bottomTrackingArea { removeTrackingArea(ba) }
        topTrackingArea = nil
        bottomTrackingArea = nil

        let targetFrame = cf ?? overlaysHost?.frame ?? bounds
        lastTrackedContentFrame = targetFrame
        guard bounds.width > 1, bounds.height > 1 else { return }

        // Full-width top strip so hovering over the fixed toggle pill or breadcrumb reveals top chrome.
        let topStrip = NSRect(x: 0, y: max(0, bounds.height - 52), width: bounds.width, height: 52)
        let ta = NSTrackingArea(
            rect: topStrip,
            options: [.mouseEnteredAndExited, .activeInKeyWindow],
            owner: self,
            userInfo: ["zone": "top"]
        )
        addTrackingArea(ta)
        topTrackingArea = ta

        let botStrip = NSRect(x: targetFrame.minX, y: 0, width: max(1, targetFrame.width), height: 74)
        let ba = NSTrackingArea(
            rect: botStrip,
            options: [.mouseEnteredAndExited, .activeInKeyWindow],
            owner: self,
            userInfo: ["zone": "bottom"]
        )
        addTrackingArea(ba)
        bottomTrackingArea = ba
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        rebuildEdgeTrackingAreas()
    }

    override func mouseEntered(with event: NSEvent) {
        guard screenMode == .reader else { return }
        let zone = event.trackingArea?.userInfo?["zone"] as? String
        if zone == "bottom" {
            vm?.revealBottomChrome(autoHide: false)
        } else {
            vm?.revealChrome(autoHide: false)
        }
    }

    override func mouseExited(with event: NSEvent) {
        guard screenMode == .reader else { return }
        let zone = event.trackingArea?.userInfo?["zone"] as? String
        guard let vm = vm, !vm.isOverview, !vm.showSearch, !vm.showChapterPicker, !vm.showZoomMenu else { return }
        if zone == "bottom" {
            vm.revealBottomChrome(autoHide: true)
        } else {
            vm.revealChrome(autoHide: true)
        }
    }
}

struct TitlebarDragArea: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { TitlebarDragNSView() }
    func updateNSView(_ nsView: NSView, context: Context) {}
}

private final class TitlebarDragNSView: NSView {
    override var mouseDownCanMoveWindow: Bool { false }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 {
            let action = UserDefaults.standard.persistentDomain(forName: UserDefaults.globalDomain)?["AppleActionOnDoubleClick"] as? String ?? "Maximize"
            switch action {
            case "Minimize":
                window?.performMiniaturize(nil)
            case "None":
                break
            default:
                window?.performZoom(nil)
            }
        } else {
            window?.performDrag(with: event)
        }
    }
}

// ---------------------------------------------------------------------------
// Spotlight Search + Live Right-Hand GPU Preview Pane (B2 Pattern)
// ---------------------------------------------------------------------------

private struct SpotlightSearchView: View {
    @ObservedObject var vm: BoardViewModel
    let availableWidth: CGFloat
    @FocusState private var searchFocused: Bool

    var body: some View {
        let items = vm.spotlightItems
        let jumpCount = vm.parsedJumpPage != nil ? 1 : 0
        let chList = vm.visibleChapterHits
        let chStart = jumpCount
        let hitStart = jumpCount + chList.count
        let clampedSel = items.isEmpty ? -1 : max(0, min(vm.searchSelectedIndex, items.count - 1))
        let selectedEntry: SpotlightEntry? = (clampedSel >= 0) ? items[clampedSel] : nil
        let maxW = max(320, availableWidth - 24)
        let showPreviewPane = maxW >= 580
        let cardWidth = min(items.isEmpty ? 520 : (showPreviewPane ? 688 : 460), maxW)
        let resultsWidth = showPreviewPane ? max(220, cardWidth - 241) : cardWidth

        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                // Search Input Row
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                    TextField(
                        "",
                        text: $vm.searchQuery,
                        prompt: Text("Search text, chapters, or page number (e.g. p 70)…")
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                    )
                        .textFieldStyle(.plain)
                        .font(.system(size: 14))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .focused($searchFocused)
                        .onSubmit { vm.commitTopSearchResult() }
                        .onChange(of: vm.searchQuery) { _, _ in vm.runSearch() }
                    if !vm.searchQuery.isEmpty {
                        Button {
                            vm.searchQuery = ""
                            vm.runSearch()
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                        }
                        .buttonStyle(.plain)
                    }
                    Text("Esc")
                        .font(.system(size: 10, weight: .medium, design: .monospaced))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 2)
                        .background(ContactSheetStyle.hoverFill, in: RoundedRectangle(cornerRadius: 4))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)

                if !items.isEmpty {
                    Rectangle().fill(ContactSheetStyle.divider).frame(height: 0.5)

                    HStack(alignment: .top, spacing: 0) {
                        // Left results column
                        ScrollViewReader { proxy in
                            ScrollView {
                                LazyVStack(alignment: .leading, spacing: 2) {
                                    if let p = vm.parsedJumpPage {
                                        spotlightJumpRow(pageIndex: p, isSel: clampedSel == 0)
                                            .id(0)
                                    }

                                    if !chList.isEmpty {
                                        spotlightChaptersSection(
                                            chList: chList,
                                            chStart: chStart,
                                            clampedSel: clampedSel
                                        )
                                    }

                                    if !vm.searchHits.isEmpty {
                                        spotlightPassagesSection(
                                            hitStart: hitStart,
                                            clampedSel: clampedSel
                                        )
                                    }
                                }
                                .padding(8)
                            }
                            .frame(width: resultsWidth, height: 360)
                            .clipped()
                            .onChange(of: vm.searchSelectedIndex) { _, newIdx in
                                withAnimation(.easeOut(duration: 0.12)) {
                                    proxy.scrollTo(newIdx, anchor: .center)
                                }
                            }
                        }

                        if showPreviewPane {
                            Rectangle()
                                .fill(ContactSheetStyle.divider)
                                .frame(width: 0.5, height: 360)

                            // Right Live Metal Preview Pane
                            spotlightPreviewPane(entry: selectedEntry)
                                .frame(width: 240, height: 360, alignment: .top)
                        }
                    }
                    .frame(height: 360)

                    Rectangle().fill(ContactSheetStyle.divider).frame(height: 0.5)
                    HStack(spacing: 14) {
                        Text("↑↓ navigate")
                        Text("↵ open")
                        Text("Esc close")
                        Spacer()
                        Text("\(clampedSel + 1) / \(items.count)")
                    }
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textTertiary)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 6)
                }
            }
            .frame(width: cardWidth)
            .background(
                RoundedRectangle(cornerRadius: 15, style: .continuous)
                    .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 15, style: .continuous)
                    .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
            )
            .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 30, y: 12)
            .padding(.top, 52)
            Spacer()
        }
        .onAppear {
            vm.searchSelectedIndex = 0
            searchFocused = true
        }
    }

    @ViewBuilder
    private func spotlightJumpRow(pageIndex: Int, isSel: Bool) -> some View {
        Button {
            vm.commitSearchEntry(.jumpPage(pageIndex))
        } label: {
            HStack {
                Image(systemName: "arrow.right.circle.fill")
                    .foregroundStyle(ContactSheetStyle.accentOrange)
                Text("Jump to page \(pageIndex + 1)")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Spacer()
                if isSel {
                    Text("↵")
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(ContactSheetStyle.accentOrange)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(isSel ? ContactSheetStyle.activeFill : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { if $0 { vm.searchSelectedIndex = 0 } }
    }

    @ViewBuilder
    private func spotlightChaptersSection(chList: [ChapterItem], chStart: Int, clampedSel: Int) -> some View {
        let heading = vm.searchQuery.trimmingCharacters(in: .whitespaces).isEmpty ? "Chapters" : "Matching Chapters"
        Text(heading)
            .font(.system(size: 10.5, weight: .semibold))
            .foregroundStyle(ContactSheetStyle.textTertiary)
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 2)

        ForEach(Array(chList.enumerated()), id: \.element.id) { offset, ch in
            let globalIdx = chStart + offset
            let isSel = clampedSel == globalIdx
            let pageLabel = "p. \(ch.firstPage + 1)"
            Button {
                vm.commitSearchEntry(.chapter(ch))
            } label: {
                HStack(spacing: 8) {
                    Text(ch.title)
                        .font(.system(size: 12.5, weight: isSel ? .semibold : .medium))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .lineLimit(1)
                    Spacer()
                    Text(pageLabel)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                    if isSel {
                        Text("↵")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.accentOrange)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(isSel ? ContactSheetStyle.activeFill : Color.clear)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .id(globalIdx)
            .onHover { if $0 { vm.searchSelectedIndex = globalIdx } }
        }
    }

    @ViewBuilder
    private func spotlightPassagesSection(hitStart: Int, clampedSel: Int) -> some View {
        HStack {
            Text("Passages")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(ContactSheetStyle.textTertiary)
            Spacer()
            Text(String(format: "%d hits · %.1f ms", vm.searchHits.count, vm.searchElapsedMs))
                .font(.system(size: 10, design: .monospaced))
                .foregroundStyle(ContactSheetStyle.textTertiary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 8)
        .padding(.bottom, 2)

        ForEach(Array(vm.searchHits.enumerated()), id: \.element.id) { offset, hit in
            let globalIdx = hitStart + offset
            let isSel = clampedSel == globalIdx
            let rowTitle = hit.chapterTitle.isEmpty ? "Page \(hit.pageIndex + 1)" : hit.chapterTitle
            let pageLabel = "p. \(hit.pageIndex + 1)"
            Button {
                vm.commitSearchEntry(.passage(hit))
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        Text(rowTitle)
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .lineLimit(1)
                        Spacer()
                        Text(pageLabel)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                        if isSel {
                            Text("↵")
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(ContactSheetStyle.accentOrange)
                        }
                    }
                    Text(hit.snippet)
                        .font(.system(size: 11.5))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .lineLimit(2)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(isSel ? ContactSheetStyle.activeFill : Color.clear)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .id(globalIdx)
            .onHover { if $0 { vm.searchSelectedIndex = globalIdx } }
        }
    }

    @ViewBuilder
    private func spotlightPreviewPane(entry: SpotlightEntry?) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if let entry = entry, let store = vm.store {
                switch entry {
                case .jumpPage(let pi):
                    LivePageThumbnailView(
                        pageIndex: pi,
                        darkMode: vm.darkMode,
                        previewRenderer: vm.previewRenderer,
                        refreshToken: vm.previewUpgradeTick
                    )
                    .frame(width: 204, height: 264)
                    pagePreviewFooter(store: store, pageIndex: pi)

                case .passage(let hit):
                    LivePageThumbnailView(
                        pageIndex: hit.pageIndex,
                        darkMode: vm.darkMode,
                        previewRenderer: vm.previewRenderer,
                        refreshToken: vm.previewUpgradeTick
                    )
                    .frame(width: 204, height: 264)
                    pagePreviewFooter(store: store, pageIndex: hit.pageIndex)

                case .chapter(let ch):
                    VStack(alignment: .leading, spacing: 10) {
                        Spacer(minLength: 4)
                        LiveChapterThumbnailView(
                            chapterIndex: ch.id,
                            darkMode: vm.darkMode,
                            previewRenderer: vm.previewRenderer
                        )
                        .frame(width: 208, height: 132)

                        Text(ch.title)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .lineLimit(2)

                        let figs = store.chapterFigureCount(ch.id)
                        Text("\(ch.pageCount) págs · \(figs) figuras · p. \(ch.firstPage + 1)")
                            .font(.system(size: 11))
                            .foregroundStyle(ContactSheetStyle.textSecondary)

                        Text("↵ Opens chapter contact sheet")
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.accentOrange.opacity(0.9))
                            .padding(.top, 2)
                        Spacer()
                    }
                }
            } else {
                Spacer()
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    @ViewBuilder
    private func pagePreviewFooter(store: BoardStore, pageIndex: Int) -> some View {
        let chTitle = store.chapter(forPage: pageIndex)?.title ?? ""
        let hasRaster = (pageIndex >= 0 && pageIndex < store.pages.count)
            && (store.pages[pageIndex].flags & PAGE_FLAG_HAS_RASTER) != 0
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text("p. \(pageIndex + 1)")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Spacer()
                if hasRaster {
                    Text("Figura")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.accentMint)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(ContactSheetStyle.accentMint.opacity(0.18), in: Capsule())
                }
            }
            if !chTitle.isEmpty {
                Text(chTitle)
                    .font(.system(size: 11))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
                    .lineLimit(1)
            }
        }
    }
}

private struct DevTelemetryHudView: View {
    @ObservedObject var vm: BoardViewModel

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 10) {
                Text(String(format: "%.0f FPS", vm.telemetry.fps))
                    .font(.system(size: 14, weight: .bold, design: .monospaced))
                    .foregroundStyle(vm.telemetry.fps >= 110 ? Color.green : Color.orange)
                Text(String(format: "GPU %.2f ms", vm.telemetry.gpuExecMs))
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Text(String(format: "CPU %.2f ms", vm.telemetry.cpuEncodeMs))
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
                Text(vm.telemetry.lodLabel)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(ContactSheetStyle.accentOrange)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(ContactSheetStyle.accentOrange.opacity(0.18), in: Capsule())
                Button("1750%") { vm.jumpToChowHomology(macro: true) }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                Button("Bench") { vm.startInteractiveBench() }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
            }
            HStack(spacing: 10) {
                Text("Pages \(vm.telemetry.visiblePages) (Slug \(vm.telemetry.tier2Pages))")
                Text("Glyphs \(vm.telemetry.visibleSlugGlyphs.formatted())")
                Text("Draws \(vm.telemetry.drawCalls)")
                Text(String(format: "RAM %.0f MiB", vm.telemetry.rssMiB))
                Text(String(format: "mmap %.1f ms", vm.telemetry.loadTimeMs))
            }
            .font(.system(size: 10.5, design: .monospaced))
            .foregroundStyle(ContactSheetStyle.textSecondary)
            HStack(spacing: 10) {
                Text(vm.telemetry.readingTheme.displayName)
                    .foregroundStyle(vm.telemetry.readingTheme.isEInk ? ContactSheetStyle.accentOrange : ContactSheetStyle.textPrimary)
                Text(String(format: "ALS %.0f lx · %.0f K", vm.telemetry.ambientLux, vm.telemetry.ambientCCT))
                Text(String(format: "Target %.1f / Panel %.0f nits", vm.telemetry.targetWhiteNits, vm.telemetry.panelWhiteNits))
                Text(String(format: "WR %.2f", vm.telemetry.ambientWhiteRatio))
                if vm.telemetry.trueToneEnabled {
                    Text("TT")
                }
            }
            .font(.system(size: 10, design: .monospaced))
            .foregroundStyle(ContactSheetStyle.textSecondary)
            if let status = vm.benchStatus {
                Text(status)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(ContactSheetStyle.accentOrange)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(ContactSheetStyle.pillFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.6)
        )
    }
}

private struct GhostEdgeArrowsView: View {
    @ObservedObject var vm: BoardViewModel
    @State private var leftHovered = false
    @State private var rightHovered = false

    private var totalPages: Int { Int(vm.store?.header.pageCount ?? 1) }
    private var canPrev: Bool { vm.telemetry.currentPage > 1 }
    private var canNext: Bool { vm.telemetry.currentPage < totalPages }

    var body: some View {
        VStack {
            Spacer()
            HStack {
                ZStack(alignment: .leading) {
                    Color.clear
                        .frame(width: 56, height: 180)
                        .contentShape(Rectangle())
                    if canPrev {
                        Button { vm.prevPage() } label: {
                            Image(systemName: "chevron.left")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                                .frame(width: 36, height: 36)
                                .background(ContactSheetStyle.pillFill(dark: vm.darkMode), in: Circle())
                                .overlay(Circle().strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.6))
                                .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 10, y: 3)
                        }
                        .buttonStyle(.plain)
                        .padding(.leading, 14)
                        .opacity(leftHovered ? 0.96 : 0.0)
                        .scaleEffect(leftHovered ? 1.0 : 0.92)
                        .animation(.easeOut(duration: 0.16), value: leftHovered)
                        .help("Previous page (←)")
                    }
                }
                .onHover { leftHovered = $0 }

                Spacer()

                ZStack(alignment: .trailing) {
                    Color.clear
                        .frame(width: 56, height: 180)
                        .contentShape(Rectangle())
                    if canNext {
                        Button { vm.nextPage() } label: {
                            Image(systemName: "chevron.right")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                                .frame(width: 36, height: 36)
                                .background(ContactSheetStyle.pillFill(dark: vm.darkMode), in: Circle())
                                .overlay(Circle().strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.6))
                                .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 10, y: 3)
                        }
                        .buttonStyle(.plain)
                        .padding(.trailing, 14)
                        .opacity(rightHovered ? 0.96 : 0.0)
                        .scaleEffect(rightHovered ? 1.0 : 0.92)
                        .animation(.easeOut(duration: 0.16), value: rightHovered)
                        .help("Next page (→)")
                    }
                }
                .onHover { rightHovered = $0 }
            }
            Spacer()
        }
    }
}

private struct HojaOverlaysView: View {
    @ObservedObject var vm: BoardViewModel
    let renderer: BoardMetalRenderer

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .top) {
                Color.clear

                if !vm.isOverview && !vm.showSearch && !vm.showChapterPicker && !vm.showZoomMenu && !vm.showEInkLab {
                    GhostEdgeArrowsView(vm: vm)
                }

                if vm.showChapterPicker, let store = vm.store {
                    ChapterContactSheetPopoverView(vm: vm, store: store)
                        .preferredColorScheme(.dark)
                        .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .top)))
                }

                if vm.showEInkLab {
                    HStack {
                        Spacer()
                        EInkLabPopoverView(vm: vm, maxHeight: max(220, geo.size.height - 64))
                            .preferredColorScheme(.dark)
                    }
                    .padding(.top, 48)
                    .padding(.trailing, 14)
                    .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
                }

                // Bottom Layer: Unified Contact-Sheet Pill + Optional Dev HUD (stacked cleanly above pill)
                VStack(spacing: 8) {
                    Spacer()
                    if vm.showHud {
                        HStack {
                            DevTelemetryHudView(vm: vm)
                            Spacer()
                        }
                    }
                    if !vm.showSearch {
                        BottomContactSheetPillView(
                            vm: vm,
                            renderer: renderer,
                            availableWidth: max(260, geo.size.width - 28)
                        )
                    }
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 14)

                if vm.showSearch {
                    SpotlightSearchView(vm: vm, availableWidth: geo.size.width)
                        .preferredColorScheme(.dark)
                        .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .top)))
                }

                if let sel = vm.activeSelection,
                   let anchor = vm.selectionScreenAnchor,
                   !vm.showSearch,
                   !vm.showDictionaryPopover {
                    SelectionToolbarOverlayView(
                        vm: vm,
                        selection: sel,
                        anchorScreenPoint: anchor,
                        paneSize: geo.size
                    )
                    .transition(.opacity.combined(with: .scale(scale: 0.94)))
                }

                if vm.showDictionaryPopover,
                   let topA = vm.effectiveDictionaryTopAnchor,
                   let botA = vm.effectiveDictionaryBottomAnchor,
                   !vm.showSearch {
                    DictionaryPopoverView(
                        vm: vm,
                        topAnchor: topA,
                        bottomAnchor: botA,
                        paneSize: geo.size
                    )
                    .transition(.opacity.combined(with: .scale(scale: 0.96)))
                }

                if let rec = vm.inspectedAnnotation,
                   let anchor = vm.inspectedScreenAnchor,
                   !vm.showSearch,
                   !vm.showDictionaryPopover {
                    AnnotationInspectorPopoverView(
                        vm: vm,
                        record: rec,
                        anchorScreenPoint: anchor,
                        paneSize: geo.size
                    )
                    .transition(.opacity.combined(with: .scale(scale: 0.96)))
                }
            }
            .animation(.easeOut(duration: 0.16), value: vm.showChapterPicker)
            .animation(.easeOut(duration: 0.16), value: vm.showSearch)
            .animation(.easeOut(duration: 0.16), value: vm.showEInkLab)
            .animation(.easeOut(duration: 0.14), value: vm.activeSelection)
            .animation(.easeOut(duration: 0.14), value: vm.showDictionaryPopover)
            .animation(.easeOut(duration: 0.14), value: vm.inspectedAnnotation?.compositeID)
            .preferredColorScheme(vm.darkMode ? .dark : .light)
        }
    }
}

private struct LastOpenedRecord: Codable {
    let boardPath: String
    let pdfPath: String?
}

final class HojaAppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    var window: NSWindow?
    private var rootContainer: BoardRootContainerView?
    var renderer: BoardMetalRenderer?
    private var activeRendererDocumentID: String?
    private var suppressTelemetryUntilPoseReady: Bool = false
    private var didStartBench: Bool = false
    private(set) var screenMode: AppScreenMode = .reader
    private var libraryModel: LibraryModel?
    var device: MTLDevice?
    var commandQueue: MTLCommandQueue?
    var perfActivity: NSObjectProtocol?
    var keyMonitor: Any?
    var notificationObservers: [NSObjectProtocol] = []
    var workspaceWakeObserver: NSObjectProtocol?
    var cancellables: Set<AnyCancellable> = []
    var pendingFinderURLs: [URL] = []
    let vm = BoardViewModel()
    let config: LaunchConfig
    let workspaceStore: WorkspaceStore
    let sidebarState = SidebarChromeState()
    let outlineStore = DocumentOutlineStore()
    let coverStore = CoverStore()
    let ambientBridge = AmbientLightBridge()

    private let indexQueue = DispatchQueue(label: "run.crafter.hoja.index", qos: .userInitiated)
    private var activeOpenGeneration: Int = 0
    private var pendingOpenGeneration: Int = 0

    override init() {
        let parsed = LaunchConfig.parse()
        self.config = parsed
        let collapsedOverride: Bool? = parsed.autoBench
            ? true
            : parsed.initialSidebarOverride.map { !$0 }
        self.workspaceStore = WorkspaceStore(
            readOnlyPersistence: parsed.autoBench,
            initialSidebarCollapsedOverride: collapsedOverride
        )
        super.init()
    }

    private var appSupportDir: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Hoja", isDirectory: true)
    }

    private var boardsCacheDir: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Caches/hoja/boards", isDirectory: true)
    }

    private var lastOpenedURL: URL {
        appSupportDir.appendingPathComponent("last-opened.json")
    }

    func resolveHelperPath() -> String {
        let bundleHelper = Bundle.main.bundleURL
            .appendingPathComponent("Contents/Helpers/hoja-board").path
        if FileManager.default.isExecutableFile(atPath: bundleHelper) {
            return bundleHelper
        }
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let devFallback = "\(home)/Programming/crafter-station/hoja/board-engine/target/release/hoja-board"
        if FileManager.default.isExecutableFile(atPath: devFallback) {
            return devFallback
        }
        return "\(home)/.local/bin/hoja-board"
    }

    func resolveHojaCliPath() -> String? {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let candidates = [
            Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/hoja").path,
            "\(home)/.local/bin/hoja",
            "/opt/homebrew/bin/hoja",
            "/usr/local/bin/hoja",
            "\(home)/Programming/crafter-station/hoja/target/release/hoja"
        ]
        for path in candidates {
            if FileManager.default.isExecutableFile(atPath: path) {
                return path
            }
        }
        return nil
    }

    private struct EpubCompilePayload: Decodable {
        let pdf_path: String
        let title: String
    }

    private func compileEpubToPdf(epubURL: URL) throws -> (pdfURL: URL, title: String) {
        guard let cliPath = resolveHojaCliPath() else {
            throw NSError(
                domain: "HojaApp",
                code: 104,
                userInfo: [NSLocalizedDescriptionKey: "Bundled hoja EPUB compiler helper not found."]
            )
        }
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: cliPath)
        proc.arguments = ["epub-pdf", epubURL.path, "--json"]
        let outPipe = Pipe()
        let errPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = errPipe

        try proc.run()

        // Enforce a strict 60s wall-clock deadline with SIGTERM -> SIGKILL escalation
        // and bounded pipe waits so a wedged child/descendant can never stall indexQueue.
        let stateLock = NSLock()
        var timedOut = false
        let killTimer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
        killTimer.schedule(deadline: .now() + 60.0)
        killTimer.setEventHandler {
            stateLock.lock()
            timedOut = true
            stateLock.unlock()
            if proc.isRunning {
                let pid = proc.processIdentifier
                proc.terminate()
                DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 2.0) {
                    if proc.isRunning {
                        _ = Darwin.kill(pid, SIGKILL)
                    }
                }
            }
        }
        killTimer.resume()

        let ioGroup = DispatchGroup()
        var outData = Data()
        var errData = Data()
        ioGroup.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            outData = outPipe.fileHandleForReading.readDataToEndOfFile()
            ioGroup.leave()
        }
        ioGroup.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            errData = errPipe.fileHandleForReading.readDataToEndOfFile()
            ioGroup.leave()
        }
        let waitResult = ioGroup.wait(timeout: .now() + 63.0)
        if waitResult == .timedOut {
            if proc.isRunning {
                _ = Darwin.kill(proc.processIdentifier, SIGKILL)
            }
            try? outPipe.fileHandleForReading.close()
            try? errPipe.fileHandleForReading.close()
        }
        proc.waitUntilExit()
        killTimer.cancel()

        stateLock.lock()
        let didTimeout = timedOut || waitResult == .timedOut
        stateLock.unlock()

        if didTimeout {
            throw NSError(
                domain: "HojaApp",
                code: 105,
                userInfo: [NSLocalizedDescriptionKey: "EPUB conversion timed out after 60s for \(epubURL.lastPathComponent)."]
            )
        }

        guard proc.terminationStatus == 0 else {
            let msg = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines)
            throw NSError(
                domain: "HojaApp",
                code: 106,
                userInfo: [NSLocalizedDescriptionKey: (msg?.isEmpty == false ? msg! : "EPUB conversion failed for \(epubURL.lastPathComponent)")]
            )
        }

        let payload = try JSONDecoder().decode(EpubCompilePayload.self, from: outData)
        let compiledURL = URL(fileURLWithPath: payload.pdf_path).standardizedFileURL
        guard WorkspaceStore.isReadableRegularFile(compiledURL) else {
            throw NSError(
                domain: "HojaApp",
                code: 107,
                userInfo: [NSLocalizedDescriptionKey: "Compiled EPUB PDF missing or unreadable: \(compiledURL.path)"]
            )
        }
        return (compiledURL, payload.title)
    }

    private func saveLastOpened(boardURL: URL, pdfURL: URL?) {
        guard !config.autoBench else { return }
        do {
            let rec = LastOpenedRecord(boardPath: boardURL.path, pdfPath: pdfURL?.path)
            let data = try JSONEncoder().encode(rec)
            try WorkspaceStore.writePrivateAtomically(data, to: lastOpenedURL, directoryURL: appSupportDir)
        } catch {}
    }

    private func loadLastOpened() -> (board: URL, pdf: URL?)? {
        if let activeID = workspaceStore.activeDocumentID,
           let doc = workspaceStore.document(forID: activeID) {
            if let b = doc.boardPath, FileManager.default.fileExists(atPath: b) {
                let pdf = doc.pdfPath.flatMap { FileManager.default.fileExists(atPath: $0) ? URL(fileURLWithPath: $0) : nil }
                return (URL(fileURLWithPath: b), pdf)
            }
        }
        if let data = try? Data(contentsOf: lastOpenedURL),
           let rec = try? JSONDecoder().decode(LastOpenedRecord.self, from: data),
           !workspaceStore.isBoardDismissed(rec.boardPath),
           FileManager.default.fileExists(atPath: rec.boardPath) {
            let pdf = rec.pdfPath.flatMap { FileManager.default.fileExists(atPath: $0) ? URL(fileURLWithPath: $0) : nil }
            return (URL(fileURLWithPath: rec.boardPath), pdf)
        }
        if let files = try? FileManager.default.contentsOfDirectory(
            at: boardsCacheDir,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: .skipsHiddenFiles
        ) {
            let boards = files.filter {
                $0.pathExtension == "hoja-board"
                    && !$0.lastPathComponent.hasPrefix("epub-")
                    && !workspaceStore.isBoardDismissed($0.path)
            }
                .sorted {
                    let d0 = (try? $0.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
                    let d1 = (try? $1.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
                    return d0 > d1
                }
            if let newest = boards.first {
                let candidatePdf = newest.deletingPathExtension().appendingPathExtension("pdf")
                let pdf = FileManager.default.fileExists(atPath: candidatePdf.path) ? candidatePdf : nil
                return (newest, pdf)
            }
        }
        return nil
    }

    private func ensureBoard(forPdf pdfURL: URL, derivedPrefix: String = "") throws -> URL {
        try FileManager.default.createDirectory(at: boardsCacheDir, withIntermediateDirectories: true)
        let fd = Darwin.open(pdfURL.path, O_RDONLY | O_NONBLOCK)
        guard fd >= 0 else {
            throw NSError(domain: "HojaApp", code: 101, userInfo: [NSLocalizedDescriptionKey: "Cannot read PDF: \(pdfURL.path)"])
        }
        defer { Darwin.close(fd) }
        var st = stat()
        guard fstat(fd, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG else {
            throw NSError(domain: "HojaApp", code: 103, userInfo: [NSLocalizedDescriptionKey: "Not a regular PDF file: \(pdfURL.path)"])
        }
        let fh = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
        var hasher = SHA256()
        while autoreleasepool(invoking: {
            let chunk = try? fh.read(upToCount: 1024 * 1024)
            guard let chunk = chunk, !chunk.isEmpty else { return false }
            hasher.update(data: chunk)
            return true
        }) {}
        let sha16 = hasher.finalize().prefix(8).map { String(format: "%02x", $0) }.joined()
        let rawBase = pdfURL.deletingPathExtension().lastPathComponent.lowercased()
        let slugChars = rawBase.map { ($0.isASCII && ($0.isLetter || $0.isNumber)) ? $0 : "-" }
        let slug = String(slugChars)
            .split(separator: "-")
            .joined(separator: "-")
            .prefix(48)
        let cleanSlug = slug.isEmpty ? "document" : String(slug)
        let boardURL = boardsCacheDir.appendingPathComponent("\(derivedPrefix)\(cleanSlug)-\(sha16).hoja-board")
        if FileManager.default.fileExists(atPath: boardURL.path) {
            return boardURL
        }

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: resolveHelperPath())
        proc.arguments = ["build", pdfURL.path, "-o", boardURL.path, "--cols", "12"]
        let errPipe = Pipe()
        proc.standardError = errPipe
        try proc.run()
        let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
        proc.waitUntilExit()
        guard proc.terminationStatus == 0, FileManager.default.fileExists(atPath: boardURL.path) else {
            let msg = String(data: errData, encoding: .utf8) ?? "hoja-board build failed"
            throw NSError(domain: "HojaApp", code: 102, userInfo: [NSLocalizedDescriptionKey: msg])
        }
        return boardURL
    }

    private func beginPerfActivityIfNeeded() {
        guard perfActivity == nil else { return }
        perfActivity = ProcessInfo.processInfo.beginActivity(
            options: [.userInitiated, .latencyCritical],
            reason: "Hoja 120 FPS Metal + Slug Canvas"
        )
    }

    private func endPerfActivityIfNeeded() {
        if let act = perfActivity {
            ProcessInfo.processInfo.endActivity(act)
            perfActivity = nil
        }
    }

    private func ensureLibraryModel() -> LibraryModel {
        if let existing = libraryModel {
            return existing
        }
        let m = LibraryModel(
            workspaceStore: workspaceStore,
            coverRevisionProvider: { [weak coverStore] doc in
                coverStore?.revisionKey(for: doc) ?? doc.id
            }
        )
        m.darkMode = vm.darkMode
        m.mountedDocumentID = activeRendererDocumentID
        m.mountedDocumentPage1 = max(1, vm.telemetry.currentPage)
        m.onOpenDocument = { [weak self] docID in
            self?.openFromLibrary(docID: docID)
        }
        m.onResumeReading = { [weak self] in
            self?.resumeReadingAction()
        }
        m.onToggleTheme = { [weak self] in
            guard let self = self else { return }
            self.vm.toggleTheme()
        }
        m.onRequestAddDocuments = { [weak self] scope, tagKeys in
            self?.presentLibraryAddDocumentsPanel(scope: scope, applyTagKeys: tagKeys)
        }
        m.onImportDroppedURLs = { [weak self] urls, targetWS, tagKeys in
            guard let self = self else { return }
            let placement: WorkspacePlacement = targetWS.map { .explicit($0) } ?? .keepExistingOrNone
            self.importURLs(urls, placement: placement, openFirst: false, applyTagKeys: tagKeys)
        }
        self.libraryModel = m
        return m
    }

    private func cancelPendingOpens() {
        activeOpenGeneration &+= 1
        pendingOpenGeneration = 0
        if libraryModel?.pendingOpenDocID != nil {
            libraryModel?.pendingOpenDocID = nil
            if libraryModel?.isActive == true {
                libraryModel?.recomputeNow()
            }
        }
    }

    func setScreenMode(_ mode: AppScreenMode, cancelInFlightOpens: Bool = true) {
        if mode == .library {
            guard !config.autoBench else { return }
            persistCurrentReadingPose()
            if cancelInFlightOpens {
                cancelPendingOpens()
            }
            vm.closeOverlays()
            vm.clearSelection()
            vm.closeDictionaryPopover()
            vm.dismissInspector()
            endPerfActivityIfNeeded()
            vm.isReaderActiveForHardware = false
            ambientBridge.stop()
            ambientBridge.restoreHardwareBrightnessIfNeeded()

            screenMode = .library
            let lm = ensureLibraryModel()
            lm.darkMode = vm.darkMode
            lm.mountedDocumentID = activeRendererDocumentID
            lm.mountedDocumentPage1 = max(1, vm.telemetry.currentPage)
            lm.pendingOpenDocID = nil
            lm.isActive = true

            let (win, root) = ensureWindowAndContainer()
            root.updateThemeAppearance(dark: vm.darkMode)
            root.setScreenMode(.library)
            win.title = "Library"
            win.makeKeyAndOrderFront(nil)
            NSApplication.shared.activate(ignoringOtherApps: true)
            workspaceStore.refreshAvailabilityAsync()
        } else {
            if cancelInFlightOpens {
                cancelPendingOpens()
            } else {
                pendingOpenGeneration = 0
                libraryModel?.pendingOpenDocID = nil
            }
            screenMode = .reader
            libraryModel?.isActive = false
            coverStore.trimCardCache(toBytes: 24 * 1024 * 1024)
            beginPerfActivityIfNeeded()

            let (win, root) = ensureWindowAndContainer()
            root.updateThemeAppearance(dark: vm.darkMode)
            root.setScreenMode(.reader)
            win.title = vm.displayTitle
            vm.isReaderActiveForHardware = !config.autoBench
            if !config.autoBench {
                ambientBridge.updateScreenContext(screen: win.screen, appActive: NSApplication.shared.isActive)
                ambientBridge.start()
            }
            if !root.isFirstResponderInSidebar(), let mv = root.metalView {
                win.makeFirstResponder(mv)
            }
        }
    }

    func openFromLibrary(docID: String) {
        if docID == activeRendererDocumentID && renderer != nil {
            setScreenMode(.reader, cancelInFlightOpens: true)
            return
        }
        guard let doc = workspaceStore.document(forID: docID) else { return }
        openDocumentAsync(doc, placement: .keepExistingOrNone, applyLaunchFlags: false, trackLibraryPending: true)
    }

    private func ensureWindowAndContainer() -> (NSWindow, BoardRootContainerView) {
        if let win = self.window, let root = self.rootContainer {
            return (win, root)
        }
        let newWin = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1440, height: 900),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        newWin.titlebarAppearsTransparent = true
        newWin.titleVisibility = .hidden
        newWin.isMovableByWindowBackground = false
        newWin.toolbar = nil
        newWin.appearance = NSAppearance(named: vm.darkMode ? .darkAqua : .aqua)
        newWin.minSize = NSSize(width: 720, height: 480)
        newWin.center()

        let frame = newWin.contentView?.bounds ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let libFactory: (() -> LibraryHomeView)? = config.autoBench ? nil : { [unowned self] in
            let lm = self.ensureLibraryModel()
            return LibraryHomeView(model: lm, workspaceStore: self.workspaceStore, coverStore: self.coverStore)
        }
        let root = BoardRootContainerView(
            frame: frame,
            renderer: self.renderer,
            vm: vm,
            workspaceStore: workspaceStore,
            sidebarState: sidebarState,
            outlineStore: outlineStore,
            coverStore: coverStore,
            initialCollapsed: workspaceStore.isSidebarCollapsed,
            initialWidth: CGFloat(workspaceStore.prefs.sidebarWidth),
            libraryViewFactory: libFactory
        )
        root.onDropPDFURLs = { [weak self] urls in
            guard let self = self else { return }
            if self.screenMode == .library {
                let scope = self.libraryModel?.query.scope ?? .all
                let targetWS: String? = {
                    if case .workspace(let id) = scope { return id }
                    return nil
                }()
                let placement: WorkspacePlacement = targetWS.map { .explicit($0) } ?? .keepExistingOrNone
                let tags = self.libraryModel?.query.tagKeys ?? []
                self.importURLs(urls, placement: placement, openFirst: false, applyTagKeys: tags)
            } else {
                let placement: WorkspacePlacement = self.workspaceStore.activeWorkspaceID.map { .explicit($0) } ?? .activeOrFirst
                self.importURLs(urls, placement: placement, openFirst: true)
            }
        }
        root.onRequestOpenPDF = { [weak self] in
            guard let self = self else { return }
            if self.screenMode == .library {
                let lm = self.ensureLibraryModel()
                self.presentLibraryAddDocumentsPanel(scope: lm.query.scope, applyTagKeys: lm.query.tagKeys)
            } else {
                self.presentOpenDocumentPanel(targetWorkspaceID: self.workspaceStore.activeWorkspaceID)
            }
        }

        newWin.contentView = root
        newWin.title = screenMode == .library ? "Library" : vm.displayTitle
        newWin.makeKeyAndOrderFront(nil)
        NSApplication.shared.activate(ignoringOtherApps: true)

        self.window = newWin
        self.rootContainer = root
        return (newWin, root)
    }

    private func installMainMenu() {
        let mainMenu = NSMenu()
        let appMenuItem = NSMenuItem()
        mainMenu.addItem(appMenuItem)
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Quit Hoja", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appMenuItem.submenu = appMenu

        let fileMenuItem = NSMenuItem()
        mainMenu.addItem(fileMenuItem)
        let fileMenu = NSMenu(title: "File")
        let openItem = NSMenuItem(title: "Open PDF or EPUB…", action: #selector(presentOpenDocumentPanelAction), keyEquivalent: "o")
        openItem.target = self
        fileMenu.addItem(openItem)

        let newWsItem = NSMenuItem(title: "New Workspace…", action: #selector(newWorkspaceAction), keyEquivalent: "N")
        newWsItem.keyEquivalentModifierMask = [.command, .shift]
        newWsItem.target = self
        fileMenu.addItem(newWsItem)

        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileMenuItem.submenu = fileMenu

        let editMenuItem = NSMenuItem()
        mainMenu.addItem(editMenuItem)
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenuItem.submenu = editMenu

        let viewMenuItem = NSMenuItem()
        mainMenu.addItem(viewMenuItem)
        let viewMenu = NSMenu(title: "View")
        let toggleSidebarItem = NSMenuItem(title: "Toggle Sidebar", action: #selector(toggleSidebarAction), keyEquivalent: "b")
        toggleSidebarItem.target = self
        viewMenu.addItem(toggleSidebarItem)

        let showIndexItem = NSMenuItem(title: "Show Book Index", action: #selector(showIndexSidebarAction), keyEquivalent: "I")
        showIndexItem.keyEquivalentModifierMask = [.command, .shift]
        showIndexItem.target = self
        viewMenu.addItem(showIndexItem)

        let showNotesItem = NSMenuItem(title: "Show Notes & Highlights", action: #selector(showNotesSidebarAction), keyEquivalent: "A")
        showNotesItem.keyEquivalentModifierMask = [.command, .shift]
        showNotesItem.target = self
        viewMenu.addItem(showNotesItem)

        let bookmarkPageItem = NSMenuItem(title: "Bookmark Current Page", action: #selector(toggleCurrentPageBookmarkAction), keyEquivalent: "d")
        bookmarkPageItem.keyEquivalentModifierMask = [.command]
        bookmarkPageItem.target = self
        viewMenu.addItem(bookmarkPageItem)

        let highlightModeItem = NSMenuItem(title: "Toggle Quick Highlight Mode", action: #selector(toggleQuickHighlightAction), keyEquivalent: "H")
        highlightModeItem.keyEquivalentModifierMask = [.command, .shift]
        highlightModeItem.target = self
        viewMenu.addItem(highlightModeItem)

        let lookupWordItem = NSMenuItem(title: "Look Up Word in Local Dictionary", action: #selector(lookupSelectionAction), keyEquivalent: "d")
        lookupWordItem.keyEquivalentModifierMask = [.command, .control]
        lookupWordItem.target = self
        viewMenu.addItem(lookupWordItem)

        let filterSidebarItem = NSMenuItem(title: "Filter Sidebar (Library, Index, Notes)", action: #selector(focusSidebarFilterAction), keyEquivalent: "F")
        filterSidebarItem.keyEquivalentModifierMask = [.command, .shift]
        filterSidebarItem.target = self
        viewMenu.addItem(filterSidebarItem)

        viewMenu.addItem(.separator())
        let themeMenuItem = NSMenuItem(title: "Reading Theme", action: nil, keyEquivalent: "")
        let themeSubmenu = NSMenu(title: "Reading Theme")
        let warmItem = NSMenuItem(title: "Warm Paper", action: #selector(selectWarmPaperThemeAction), keyEquivalent: "")
        warmItem.target = self
        themeSubmenu.addItem(warmItem)
        let darkItem = NSMenuItem(title: "Silver Point Dark", action: #selector(selectSilverDarkThemeAction), keyEquivalent: "")
        darkItem.target = self
        themeSubmenu.addItem(darkItem)
        let cartaItem = NSMenuItem(title: "E Ink Carta 1300 (Monochrome)", action: #selector(selectEInkCartaThemeAction), keyEquivalent: "")
        cartaItem.target = self
        themeSubmenu.addItem(cartaItem)
        let kaleidoItem = NSMenuItem(title: "E Ink Kaleido Color", action: #selector(selectEInkKaleidoThemeAction), keyEquivalent: "")
        kaleidoItem.target = self
        themeSubmenu.addItem(kaleidoItem)
        themeSubmenu.addItem(.separator())
        let einkLabItem = NSMenuItem(title: "Paper & E Ink Lab…", action: #selector(toggleEInkLabAction), keyEquivalent: "")
        einkLabItem.target = self
        themeSubmenu.addItem(einkLabItem)
        themeMenuItem.submenu = themeSubmenu
        viewMenu.addItem(themeMenuItem)

        viewMenu.addItem(.separator())
        let prevDocItem = NSMenuItem(title: "Previous PDF in Workspace", action: #selector(prevWorkspaceDocumentAction), keyEquivalent: String(Character(UnicodeScalar(NSUpArrowFunctionKey)!)))
        prevDocItem.keyEquivalentModifierMask = [.option, .command]
        prevDocItem.target = self
        viewMenu.addItem(prevDocItem)

        let nextDocItem = NSMenuItem(title: "Next PDF in Workspace", action: #selector(nextWorkspaceDocumentAction), keyEquivalent: String(Character(UnicodeScalar(NSDownArrowFunctionKey)!)))
        nextDocItem.keyEquivalentModifierMask = [.option, .command]
        nextDocItem.target = self
        viewMenu.addItem(nextDocItem)
        viewMenuItem.submenu = viewMenu

        let goMenuItem = NSMenuItem()
        mainMenu.addItem(goMenuItem)
        let goMenu = NSMenu(title: "Go")
        let libraryItem = NSMenuItem(title: "Library", action: #selector(toggleLibraryAction), keyEquivalent: "L")
        libraryItem.keyEquivalentModifierMask = [.command, .shift]
        libraryItem.target = self
        goMenu.addItem(libraryItem)

        let resumeItem = NSMenuItem(title: "Resume Reading", action: #selector(resumeReadingAction), keyEquivalent: "")
        resumeItem.target = self
        goMenu.addItem(resumeItem)
        goMenuItem.submenu = goMenu

        NSApplication.shared.mainMenu = mainMenu
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(toggleLibraryAction):
            return !config.autoBench
        case #selector(resumeReadingAction):
            return screenMode == .library && (renderer != nil || workspaceStore.activeDocumentID != nil)
        case #selector(newWorkspaceAction):
            return !workspaceStore.isPersistenceReadOnly
        case #selector(presentOpenDocumentPanelAction):
            if screenMode == .library {
                return !workspaceStore.isPersistenceReadOnly
            }
            return true
        case #selector(toggleSidebarAction):
            return !config.autoBench
        case #selector(showIndexSidebarAction),
             #selector(showNotesSidebarAction),
             #selector(toggleCurrentPageBookmarkAction),
             #selector(toggleQuickHighlightAction),
             #selector(lookupSelectionAction),
             #selector(prevWorkspaceDocumentAction),
             #selector(nextWorkspaceDocumentAction),
             #selector(toggleEInkLabAction):
            return screenMode == .reader
        case #selector(selectWarmPaperThemeAction):
            menuItem.state = (vm.readingTheme == .paperLight) ? .on : .off
            return true
        case #selector(selectSilverDarkThemeAction):
            menuItem.state = (vm.readingTheme == .silverDark) ? .on : .off
            return true
        case #selector(selectEInkCartaThemeAction):
            menuItem.state = (vm.readingTheme == .einkCarta) ? .on : .off
            return screenMode == .reader
        case #selector(selectEInkKaleidoThemeAction):
            menuItem.state = (vm.readingTheme == .einkKaleido) ? .on : .off
            return screenMode == .reader
        default:
            return true
        }
    }

    @objc func selectWarmPaperThemeAction() { vm.setReadingTheme(.paperLight) }
    @objc func selectSilverDarkThemeAction() { vm.setReadingTheme(.silverDark) }
    @objc func selectEInkCartaThemeAction() { vm.setReadingTheme(.einkCarta) }
    @objc func selectEInkKaleidoThemeAction() { vm.setReadingTheme(.einkKaleido) }
    @objc func toggleEInkLabAction() { vm.toggleEInkLab() }

    @objc func toggleLibraryAction() {
        guard !config.autoBench else { return }
        if screenMode == .library {
            if renderer != nil {
                setScreenMode(.reader, cancelInFlightOpens: true)
            }
        } else {
            setScreenMode(.library)
        }
    }

    @objc func resumeReadingAction() {
        if renderer != nil {
            setScreenMode(.reader, cancelInFlightOpens: true)
        } else if let activeID = workspaceStore.activeDocumentID {
            openFromLibrary(docID: activeID)
        }
    }

    @objc func presentOpenDocumentPanelAction() {
        if screenMode == .library {
            guard !workspaceStore.isPersistenceReadOnly else { return }
            let lm = ensureLibraryModel()
            presentLibraryAddDocumentsPanel(scope: lm.query.scope, applyTagKeys: lm.query.tagKeys)
        } else {
            presentOpenDocumentPanel(targetWorkspaceID: workspaceStore.activeWorkspaceID)
        }
    }

    @objc func toggleSidebarAction() {
        if screenMode == .library {
            let lm = ensureLibraryModel()
            lm.isSidebarCollapsed.toggle()
            return
        }
        guard screenMode == .reader else { return }
        workspaceStore.toggleSidebar(animated: true)
    }

    @objc func newWorkspaceAction() {
        guard !workspaceStore.isPersistenceReadOnly else { return }
        if screenMode == .library {
            let lm = ensureLibraryModel()
            lm.focusNewWorkspaceTick &+= 1
            return
        }
        vm.closeOverlays()
        vm.sidebarTab = .workspaces
        sidebarState.selectTab(.workspaces)
        if workspaceStore.isSidebarCollapsed {
            workspaceStore.setSidebarCollapsed(false, animated: true, persistPref: true)
        }
        workspaceStore.isCreatingWorkspace = true
        sidebarState.createWorkspaceFocusTick &+= 1
    }

    @objc func focusSidebarFilterAction() {
        if screenMode == .library {
            let lm = ensureLibraryModel()
            lm.focusSearchTick &+= 1
            return
        }
        vm.closeOverlays()
        if workspaceStore.isSidebarCollapsed {
            workspaceStore.setSidebarCollapsed(false, animated: true, persistPref: true)
        }
        switch sidebarState.sidebarTab {
        case .notes:
            sidebarState.focusNotesFilterTick &+= 1
        case .index:
            sidebarState.focusIndexFilterTick &+= 1
        case .workspaces:
            sidebarState.focusLibraryFilterTick &+= 1
        }
    }

    @objc func showIndexSidebarAction() {
        guard screenMode == .reader else { return }
        vm.closeOverlays()
        vm.sidebarTab = .index
        sidebarState.selectTab(.index)
        if workspaceStore.isSidebarCollapsed {
            workspaceStore.setSidebarCollapsed(false, animated: true, persistPref: true)
        }
        sidebarState.locateCurrentOutlineTick &+= 1
    }

    @objc func showNotesSidebarAction() {
        guard screenMode == .reader else { return }
        vm.closeOverlays()
        vm.sidebarTab = .notes
        sidebarState.selectTab(.notes)
        if workspaceStore.isSidebarCollapsed {
            workspaceStore.setSidebarCollapsed(false, animated: true, persistPref: true)
        }
    }

    @objc func toggleCurrentPageBookmarkAction() {
        guard screenMode == .reader else { return }
        // Never mutate or delete bookmarks while a text editor (e.g. inline bookmark rename or filter) owns focus.
        if window?.firstResponder is NSTextView { return }
        guard let docID = activeRendererDocumentID ?? workspaceStore.activeDocumentID,
              let store = vm.store,
              !store.pages.isEmpty else { return }
        let pageIdx: Int
        if let r = self.renderer {
            pageIdx = max(0, min(r.currentCenterPage, store.pages.count - 1))
        } else {
            pageIdx = max(0, min(sidebarState.currentPageIndex, store.pages.count - 1))
        }
        toggleBookmark(documentID: docID, pageIndex: pageIdx)
    }

    func toggleBookmark(documentID docID: String, pageIndex: Int) {
        // Reject actions originating from an obsolete document mount.
        let liveDocID = activeRendererDocumentID ?? workspaceStore.activeDocumentID
        guard liveDocID == docID,
              let store = vm.store,
              !store.pages.isEmpty,
              pageIndex >= 0,
              pageIndex < store.pages.count else { return }
        let suggested = outlineStore.bestTitleForPage(pageIndex)
        workspaceStore.toggleBookmark(
            pageIndex: pageIndex,
            defaultTitle: suggested,
            inDocumentID: docID
        )
    }

    @objc func toggleQuickHighlightAction() {
        guard screenMode == .reader else { return }
        vm.toggleQuickHighlightMode()
    }

    @objc func lookupSelectionAction() {
        guard screenMode == .reader else { return }
        if vm.showDictionaryPopover {
            vm.closeDictionaryPopover()
        } else if vm.activeSelection != nil {
            vm.openDictionaryForSelection()
        } else if let rec = vm.inspectedAnnotation, LocalDictionaryService.isEligibleSelection(rec.quote) {
            vm.openDictionary(forAnnotation: rec)
        }
    }

    @objc func prevWorkspaceDocumentAction() {
        guard screenMode == .reader else { return }
        workspaceStore.stepDocumentInActiveWorkspace(delta: -1)
    }

    @objc func nextWorkspaceDocumentAction() {
        guard screenMode == .reader else { return }
        workspaceStore.stepDocumentInActiveWorkspace(delta: 1)
    }

    func presentLibraryAddDocumentsPanel(scope: LibraryScope, applyTagKeys: [String]) {
        guard !workspaceStore.isPersistenceReadOnly else { return }
        let panel = NSOpenPanel()
        panel.title = "Add PDFs or EPUBs to Hoja Library"
        panel.prompt = "Add"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        var types: [UTType] = [.pdf]
        if let epubType = UTType(filenameExtension: "epub") {
            types.append(epubType)
        }
        panel.allowedContentTypes = types
        if panel.runModal() == .OK, !panel.urls.isEmpty {
            let placement: WorkspacePlacement
            if case .workspace(let wsID) = scope {
                placement = .explicit(wsID)
            } else {
                placement = .keepExistingOrNone
            }
            importURLs(panel.urls, placement: placement, openFirst: false, applyTagKeys: applyTagKeys)
        }
    }

    func presentOpenDocumentPanel(targetWorkspaceID: String? = nil) {
        let panel = NSOpenPanel()
        panel.title = "Open PDFs or EPUBs in Hoja"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        var types: [UTType] = [.pdf]
        if let epubType = UTType(filenameExtension: "epub") {
            types.append(epubType)
        }
        panel.allowedContentTypes = types
        if panel.runModal() == .OK, !panel.urls.isEmpty {
            importURLs(panel.urls, intoWorkspace: targetWorkspaceID ?? workspaceStore.activeWorkspaceID)
        }
    }

    private func persistCurrentReadingPose() {
        guard !config.autoBench,
              let r = self.renderer,
              let docID = self.activeRendererDocumentID else { return }
        let pose = r.captureReadingPose()
        workspaceStore.updateDocumentPose(forDocumentID: docID, pose: pose, currentPage1: pose.pageIndex + 1)
    }

    private func showOpenError(_ error: Error, generation: Int? = nil) {
        if generation == nil || generation == pendingOpenGeneration {
            pendingOpenGeneration = 0
            libraryModel?.pendingOpenDocID = nil
            if libraryModel?.isActive == true {
                libraryModel?.recomputeNow()
            }
        }
        workspaceStore.refreshAvailabilityAsync()
        fputs("error: \(error)\n", stderr)
        if config.autoBench {
            exit(1)
        }
        let alert = NSAlert()
        alert.messageText = "Could not open document"
        alert.informativeText = error.localizedDescription
        alert.runModal()
        if renderer == nil {
            setScreenMode(.library)
        }
    }

    func importURLs(_ urls: [URL], intoWorkspace workspaceID: String?) {
        let placement: WorkspacePlacement = workspaceID.map { .explicit($0) } ?? .activeOrFirst
        importURLs(urls, placement: placement, openFirst: true)
    }

    func importURLs(
        _ urls: [URL],
        placement: WorkspacePlacement,
        openFirst: Bool,
        applyTagKeys: [String] = []
    ) {
        if workspaceStore.isPersistenceReadOnly {
            if !openFirst {
                ensureLibraryModel().showToast("Library is read-only")
                return
            }
            // In read-only persistence mode, Finder/direct opens run transiently without mutating the library store.
            let supported = urls.filter { url in
                let ext = url.pathExtension.lowercased()
                return (ext == "pdf" || ext == "epub" || ext == "hoja-board") && WorkspaceStore.isReadableRegularFile(url)
            }
            guard let firstURL = supported.first else { return }
            let ext = firstURL.pathExtension.lowercased()
            let transient = LibraryDocument(
                id: WorkspaceStore.canonicalID(
                    epubURL: ext == "epub" ? firstURL : nil,
                    pdfURL: ext == "pdf" ? firstURL : nil,
                    boardURL: ext == "hoja-board" ? firstURL : nil
                ),
                title: WorkspaceStore.cleanDisplayTitle(from: firstURL),
                pdfPath: ext == "pdf" ? firstURL.standardizedFileURL.path : nil,
                boardPath: ext == "hoja-board" ? firstURL.standardizedFileURL.path : nil,
                sourcePath: ext == "epub" ? firstURL.standardizedFileURL.path : nil,
                pdfModTime: nil,
                pdfFileSize: nil,
                pageCount: nil,
                chapterCount: nil,
                lastPage1: nil,
                lastOpenedAt: Date(),
                savedPose: nil
            )
            openDocumentAsync(transient, placement: .keepExistingOrNone, applyLaunchFlags: false)
            return
        }
        let supported = urls.filter { url in
            let ext = url.pathExtension.lowercased()
            return (ext == "pdf" || ext == "epub" || ext == "hoja-board") && WorkspaceStore.isReadableRegularFile(url)
        }
        guard !supported.isEmpty else { return }

        let canonicalTags = workspaceStore.canonicalTagSpellings()
        let existingIDsBefore = Set(workspaceStore.documents.keys)

        // Register all dropped/selected files immediately without stealing activeDocumentID before mount.
        var registeredDocs: [(url: URL, doc: LibraryDocument)] = []
        var newlyAddedCount = 0
        for url in supported {
            let ext = url.pathExtension.lowercased()
            let existedBefore = workspaceStore.findExistingDocument(
                epubURL: ext == "epub" ? url : nil,
                pdfURL: ext == "pdf" ? url : nil,
                boardURL: ext == "hoja-board" ? url : nil
            ) != nil
            let doc = workspaceStore.registerDocument(
                boardURL: ext == "hoja-board" ? url : nil,
                pdfURL: ext == "pdf" ? url : nil,
                epubURL: ext == "epub" ? url : nil,
                placement: placement,
                makeActive: false
            )
            if !existedBefore && !existingIDsBefore.contains(doc.id) {
                newlyAddedCount += 1
            }
            if !applyTagKeys.isEmpty {
                let spellings = applyTagKeys.map { canonicalTags[$0] ?? $0 }
                _ = workspaceStore.addTags(spellings, toDocumentIDs: [doc.id])
            }
            registeredDocs.append((url, doc))
        }

        let targetWorkspaceID: String? = {
            if case .explicit(let id) = placement { return id }
            return nil
        }()

        let backgroundItems: [(url: URL, doc: LibraryDocument)]
        if openFirst {
            if let first = registeredDocs.first {
                openDocumentAsync(first.doc, targetWorkspaceID: targetWorkspaceID, placement: placement, applyLaunchFlags: false)
            }
            backgroundItems = Array(registeredDocs.dropFirst())
        } else {
            // Library-only import: stay in Library, ensure dropped items appear in current view, select & toast.
            let lm = ensureLibraryModel()
            if !lm.query.text.isEmpty {
                lm.setSearchText("")
            }
            let importedIDs = registeredDocs.map(\.doc.id)
            lm.selectedIDs = Set(importedIDs)
            lm.cursorID = importedIDs.first
            lm.scrollToDocID = importedIDs.first
            lm.recomputeNow()

            let needsWarmCount = registeredDocs.filter { !$0.doc.isCachedBoardFresh() }.count
            if newlyAddedCount == 0 {
                if !applyTagKeys.isEmpty {
                    lm.showToast("Updated tags for \(importedIDs.count) \(importedIDs.count == 1 ? "document" : "documents")")
                } else {
                    lm.showToast("Already in library")
                }
            } else {
                let suffix = needsWarmCount > 0 ? " · Indexing…" : ""
                let dest = lm.scopeTitle
                lm.showToast("Added \(newlyAddedCount) to \(dest)\(suffix)")
            }
            backgroundItems = registeredDocs
        }

        // Warm-index PDFs and EPUBs in the background so opening them is instant.
        for item in backgroundItems {
            let ext = item.url.pathExtension.lowercased()
            guard ext == "pdf" || ext == "epub" else { continue }
            if item.doc.isCachedBoardFresh() { continue }
            let docID = item.doc.id
            workspaceStore.beginIndexing(docID: docID, statusText: nil)
            indexQueue.async { [weak self] in
                guard let self = self else { return }
                var targetPdf = item.url
                var epubURL: URL? = nil
                var resolvedTitle: String? = nil
                var preEpubRev: (mtime: TimeInterval, size: UInt64)? = nil
                if ext == "epub" {
                    epubURL = item.url
                    preEpubRev = WorkspaceStore.fileRevision(atPath: item.url.path)
                    guard let res = try? self.compileEpubToPdf(epubURL: item.url) else {
                        DispatchQueue.main.async { self.workspaceStore.finishIndexing(docID: docID) }
                        return
                    }
                    targetPdf = res.pdfURL
                    resolvedTitle = res.title
                }
                let built = try? self.ensureBoard(forPdf: targetPdf, derivedPrefix: ext == "epub" ? "epub-" : "")
                DispatchQueue.main.async {
                    self.workspaceStore.finishIndexing(docID: docID)
                    guard self.workspaceStore.document(forID: docID) != nil else { return }
                    if let boardURL = built {
                        self.workspaceStore.attachBuiltBoard(
                            forDocumentID: docID,
                            boardURL: boardURL,
                            pdfURL: targetPdf,
                            epubURL: epubURL,
                            epubRevision: preEpubRev,
                            resolvedTitle: resolvedTitle
                        )
                    }
                }
            }
        }
    }

    func openDocumentAsync(
        _ doc: LibraryDocument,
        targetWorkspaceID: String? = nil,
        placement: WorkspacePlacement? = nil,
        applyLaunchFlags: Bool,
        trackLibraryPending: Bool = false
    ) {
        persistCurrentReadingPose()
        activeOpenGeneration &+= 1
        let gen = activeOpenGeneration
        // Always clear any superseded Library pending spinner so an overriding Finder open never strands it.
        if libraryModel?.pendingOpenDocID != nil || pendingOpenGeneration != 0 {
            pendingOpenGeneration = 0
            libraryModel?.pendingOpenDocID = nil
            if libraryModel?.isActive == true {
                libraryModel?.recomputeNow()
            }
        }
        let liveDoc = workspaceStore.document(forID: doc.id) ?? doc
        let epubURL: URL? = liveDoc.sourcePath.flatMap {
            let u = URL(fileURLWithPath: $0)
            return ($0.lowercased().hasSuffix(".epub") && FileManager.default.fileExists(atPath: $0)) ? u : nil
        }

        // Fast path: cached .hoja-board exists AND matches the current on-disk PDF/EPUB revision.
        if liveDoc.isCachedBoardFresh(), let bPath = liveDoc.boardPath {
            let boardURL = URL(fileURLWithPath: bPath)
            let pdfURL = liveDoc.pdfPath.flatMap { FileManager.default.fileExists(atPath: $0) ? URL(fileURLWithPath: $0) : nil }
            do {
                try loadBoard(
                    boardURL: boardURL,
                    pdfURL: pdfURL,
                    epubURL: epubURL,
                    targetWorkspaceID: targetWorkspaceID,
                    placement: placement,
                    applyLaunchFlags: applyLaunchFlags,
                    preferredPose: liveDoc.savedPose
                )
            } catch {
                showOpenError(error, generation: gen)
            }
            return
        }

        if trackLibraryPending {
            pendingOpenGeneration = gen
            libraryModel?.pendingOpenDocID = liveDoc.id
            libraryModel?.recomputeNow()
        }

        // Background compile + index path for EPUBs or uncached/modified PDFs (keeps 120 FPS UI responsive).
        if let eURL = epubURL {
            _ = ensureWindowAndContainer()
            workspaceStore.beginIndexing(docID: liveDoc.id, statusText: "Converting \(liveDoc.title)…")
            indexQueue.async { [weak self] in
                guard let self = self else { return }
                do {
                    // Capture EPUB revision BEFORE compiling so an edit mid-conversion is detected as stale.
                    let preEpubRev = WorkspaceStore.fileRevision(atPath: eURL.path)
                    let compiled = try self.compileEpubToPdf(epubURL: eURL)
                    DispatchQueue.main.async {
                        if self.workspaceStore.indexingDocumentIDs.contains(liveDoc.id) {
                            self.workspaceStore.indexingStatusText = "Indexing \(compiled.title)…"
                        }
                    }
                    let boardURL = try self.ensureBoard(forPdf: compiled.pdfURL, derivedPrefix: "epub-")
                    DispatchQueue.main.async {
                        self.workspaceStore.finishIndexing(docID: liveDoc.id)
                        guard self.workspaceStore.document(forID: liveDoc.id) != nil else {
                            if self.pendingOpenGeneration == gen {
                                self.pendingOpenGeneration = 0
                                self.libraryModel?.pendingOpenDocID = nil
                            }
                            return
                        }
                        self.workspaceStore.attachBuiltBoard(
                            forDocumentID: liveDoc.id,
                            boardURL: boardURL,
                            pdfURL: compiled.pdfURL,
                            epubURL: eURL,
                            epubRevision: preEpubRev,
                            resolvedTitle: compiled.title
                        )
                        guard self.activeOpenGeneration == gen else {
                            if self.pendingOpenGeneration == gen {
                                self.pendingOpenGeneration = 0
                                self.libraryModel?.pendingOpenDocID = nil
                            }
                            return
                        }
                        let refreshedPose = self.workspaceStore.document(forID: liveDoc.id)?.savedPose ?? liveDoc.savedPose
                        do {
                            try self.loadBoard(
                                boardURL: boardURL,
                                pdfURL: compiled.pdfURL,
                                epubURL: eURL,
                                epubRevision: preEpubRev,
                                customTitle: compiled.title,
                                targetWorkspaceID: targetWorkspaceID,
                                placement: placement,
                                applyLaunchFlags: applyLaunchFlags,
                                preferredPose: refreshedPose
                            )
                        } catch {
                            self.showOpenError(error, generation: gen)
                        }
                    }
                } catch {
                    DispatchQueue.main.async {
                        self.workspaceStore.finishIndexing(docID: liveDoc.id)
                        if self.activeOpenGeneration == gen {
                            self.showOpenError(error, generation: gen)
                        }
                    }
                }
            }
            return
        }

        guard let pPath = liveDoc.pdfPath, FileManager.default.fileExists(atPath: pPath) else {
            let err = NSError(domain: "HojaApp", code: 103, userInfo: [NSLocalizedDescriptionKey: "File no longer exists on disk: \(liveDoc.sourcePath ?? liveDoc.pdfPath ?? liveDoc.boardPath ?? liveDoc.title)"])
            showOpenError(err, generation: gen)
            return
        }
        let pdfURL = URL(fileURLWithPath: pPath)
        _ = ensureWindowAndContainer()
        workspaceStore.beginIndexing(docID: liveDoc.id, statusText: "Indexing \(liveDoc.title)…")

        indexQueue.async { [weak self] in
            guard let self = self else { return }
            do {
                let boardURL = try self.ensureBoard(forPdf: pdfURL)
                DispatchQueue.main.async {
                    self.workspaceStore.finishIndexing(docID: liveDoc.id)
                    // Do not resurrect a document that the user deleted while indexing ran.
                    guard self.workspaceStore.document(forID: liveDoc.id) != nil else {
                        if self.pendingOpenGeneration == gen {
                            self.pendingOpenGeneration = 0
                            self.libraryModel?.pendingOpenDocID = nil
                        }
                        return
                    }
                    self.workspaceStore.attachBuiltBoard(
                        forDocumentID: liveDoc.id,
                        boardURL: boardURL,
                        pdfURL: pdfURL
                    )
                    guard self.activeOpenGeneration == gen else {
                        if self.pendingOpenGeneration == gen {
                            self.pendingOpenGeneration = 0
                            self.libraryModel?.pendingOpenDocID = nil
                        }
                        return
                    }
                    let refreshedPose = self.workspaceStore.document(forID: liveDoc.id)?.savedPose ?? liveDoc.savedPose
                    do {
                        try self.loadBoard(
                            boardURL: boardURL,
                            pdfURL: pdfURL,
                            targetWorkspaceID: targetWorkspaceID,
                            placement: placement,
                            applyLaunchFlags: applyLaunchFlags,
                            preferredPose: refreshedPose
                        )
                    } catch {
                        self.showOpenError(error, generation: gen)
                    }
                }
            } catch {
                DispatchQueue.main.async {
                    self.workspaceStore.finishIndexing(docID: liveDoc.id)
                    if self.activeOpenGeneration == gen {
                        self.showOpenError(error, generation: gen)
                    }
                }
            }
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        guard !urls.isEmpty else { return }
        if device == nil {
            pendingFinderURLs.append(contentsOf: urls)
        } else {
            importURLs(urls, intoWorkspace: workspaceStore.activeWorkspaceID)
        }
    }

    private func loadBoard(
        boardURL: URL,
        pdfURL: URL?,
        epubURL: URL? = nil,
        epubRevision: (mtime: TimeInterval, size: UInt64)? = nil,
        customTitle: String? = nil,
        targetWorkspaceID: String? = nil,
        placement: WorkspacePlacement? = nil,
        applyLaunchFlags: Bool,
        preferredPose: DocumentReadingPose? = nil
    ) throws {
        guard let device = self.device, let queue = self.commandQueue else { return }
        persistCurrentReadingPose()

        let store = try BoardStore(url: boardURL, sourcePdfURL: pdfURL, device: device, commandQueue: queue)
        let renderer = try BoardMetalRenderer(
            device: device,
            commandQueue: queue,
            store: store,
            helperPath: resolveHelperPath(),
            viewModel: vm
        )
        print(String(
            format: "[HOJA] Mapped %@ (%d pages, %d chapters, %llu glyphs, %d unique Slug shapes) in %.2f ms on %@",
            boardURL.lastPathComponent,
            store.header.pageCount,
            store.header.chapterCount,
            store.header.glyphInstanceCount,
            store.header.glyphCatalogCount,
            store.loadTimeMs,
            device.name
        ))
        fflush(stdout)

        // Commit document registration, renderer, annotations, and outline together only after both
        // BoardStore and BoardMetalRenderer succeeded (so a failed load leaves the previous book intact).
        let registered: LibraryDocument
        if workspaceStore.isPersistenceReadOnly {
            let stdEpub = epubURL?.standardizedFileURL
            let stdPdf = pdfURL?.standardizedFileURL
            let stdBoard = boardURL.standardizedFileURL
            let fallbackTitle = customTitle ?? WorkspaceStore.cleanDisplayTitle(from: stdEpub ?? stdPdf ?? stdBoard)
            registered = workspaceStore.findExistingDocument(epubURL: stdEpub, pdfURL: stdPdf, boardURL: stdBoard)
                ?? LibraryDocument(
                    id: WorkspaceStore.canonicalID(epubURL: stdEpub, pdfURL: stdPdf, boardURL: stdBoard),
                    title: fallbackTitle,
                    pdfPath: stdPdf?.path,
                    boardPath: stdBoard.path,
                    sourcePath: stdEpub?.path,
                    pdfModTime: nil,
                    pdfFileSize: nil,
                    pageCount: Int(store.header.pageCount),
                    chapterCount: Int(store.header.chapterCount),
                    lastPage1: nil,
                    lastOpenedAt: Date(),
                    savedPose: nil
                )
        } else {
            saveLastOpened(boardURL: boardURL, pdfURL: pdfURL)
            registered = workspaceStore.registerDocument(
                boardURL: boardURL,
                pdfURL: pdfURL,
                epubURL: epubURL,
                epubRevision: epubRevision,
                customTitle: customTitle,
                pageCount: Int(store.header.pageCount),
                chapterCount: Int(store.header.chapterCount),
                targetWorkspaceID: targetWorkspaceID,
                placement: placement,
                makeActive: true
            )
        }
        let hasExplicitCameraFlag = applyLaunchFlags && (config.initialPage1 != nil || config.initialChapter != nil)
        let poseToRestore = (hasExplicitCameraFlag || config.autoBench) ? nil : (preferredPose ?? registered.savedPose)

        let targetTheme: ReadingTheme
        if applyLaunchFlags, let explicit = config.initialTheme {
            targetTheme = explicit
        } else {
            targetTheme = vm.readingTheme
        }
        self.renderer?.textCache.invalidate()
        vm.closeOverlays()
        vm.clearSelection()
        vm.resetDocumentDictionaryState()
        vm.inspectedAnnotation = nil
        vm.inspectedScreenAnchor = nil
        vm.activeSearchHitPages = []
        vm.visitedPages = []
        vm.searchQuery = ""
        vm.searchHits = []
        vm.chapterHits = []
        vm.customDisplayTitle = registered.title
        let totalPages = Int(store.header.pageCount)
        let initialPageIndex: Int
        if applyLaunchFlags, let p1 = config.initialPage1 {
            initialPageIndex = max(0, min(p1 - 1, max(0, totalPages - 1)))
        } else if applyLaunchFlags, let ch = config.initialChapter, ch >= 0, ch < store.chapters.count {
            initialPageIndex = max(0, min(store.chapters[ch].firstPage, max(0, totalPages - 1)))
        } else if let saved = poseToRestore {
            initialPageIndex = max(0, min(saved.pageIndex, max(0, totalPages - 1)))
        } else {
            initialPageIndex = 0
        }

        vm.store = store
        vm.renderer = renderer
        self.renderer = renderer
        self.activeRendererDocumentID = registered.id

        vm.annotationStore.bind(
            pdfURL: pdfURL,
            title: registered.title,
            pageCount: totalPages
        )
        sidebarState.indexFilterQuery = ""
        sidebarState.activePageCount = totalPages
        sidebarState.currentPageIndex = initialPageIndex
        outlineStore.bind(
            documentID: registered.id,
            pdfURL: pdfURL,
            pageCount: totalPages,
            fallbackChapters: store.chapters,
            initialPageIndex: initialPageIndex,
            pageTextProvider: { [store] pageIdx in
                store.pageText(for: pageIdx)
            }
        )

        renderer.ambientBridge = config.autoBench ? nil : ambientBridge
        renderer.einkSettings = vm.einkSettings
        vm.setReadingTheme(targetTheme, persist: !config.autoBench && !(applyLaunchFlags && config.initialTheme != nil))

        let (win, root) = ensureWindowAndContainer()
        let keepSidebarFocus = (screenMode == .reader) && root.isFirstResponderInSidebar()
        root.updateThemeAppearance(dark: vm.darkMode)
        self.suppressTelemetryUntilPoseReady = true
        root.attachRenderer(renderer)
        setScreenMode(.reader)
        win.title = vm.displayTitle
        win.makeKeyAndOrderFront(nil)
        if !keepSidebarFocus, let mv = root.metalView {
            win.makeFirstResponder(mv)
        }
        NSApplication.shared.activate(ignoringOtherApps: true)

        // Upgrade both Light & Dark covers for the active book from live Metal PreviewRenderer.
        coverStore.upgradeFromPreviewRenderer(doc: registered, previewRenderer: renderer.previewRenderer, darkMode: false)
        coverStore.upgradeFromPreviewRenderer(doc: registered, previewRenderer: renderer.previewRenderer, darkMode: true)

        DispatchQueue.main.async {
            guard self.renderer === renderer else { return }
            if applyLaunchFlags, let p1 = self.config.initialPage1 {
                renderer.focusPageForReading(max(0, p1 - 1), animated: false)
            } else if applyLaunchFlags, let ch = self.config.initialChapter {
                renderer.fitChapter(ch, animated: false)
            } else if let saved = poseToRestore {
                renderer.restoreReadingPose(saved)
            } else if store.chapters.count > 1 && store.pages.count > 24 {
                renderer.fitWholeBoard(animated: false)
            } else if store.chapters.count >= 1 {
                renderer.fitChapter(0, animated: false)
            } else {
                renderer.fitWholeBoard(animated: false)
            }
            self.sidebarState.currentPageIndex = initialPageIndex
            self.suppressTelemetryUntilPoseReady = false
            if applyLaunchFlags, let initTab = self.config.initialSidebarTab {
                self.vm.sidebarTab = initTab
                self.sidebarState.selectTab(initTab)
            }
            if applyLaunchFlags, let q = self.config.initialSearch {
                self.vm.searchQuery = q
                self.vm.showSearch = true
                self.vm.runSearch()
                self.vm.revealChrome(autoHide: false)
            }
            if self.config.autoBench && !self.didStartBench {
                self.didStartBench = true
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak benchRenderer = renderer] in
                    benchRenderer?.startBenchmark(exitOnComplete: true, outDir: self.config.benchOutDir)
                }
            }
        }
    }

    private func bindWorkspaceCallbacksAndObservers() {
        workspaceStore.onSelectDocument = { [weak self] doc, wsID in
            self?.openDocumentAsync(doc, targetWorkspaceID: wsID, applyLaunchFlags: false)
        }
        workspaceStore.onRequestOpenPanel = { [weak self] wsID in
            self?.presentOpenDocumentPanel(targetWorkspaceID: wsID)
        }
        workspaceStore.onImportPDFURLs = { [weak self] urls, wsID in
            self?.importURLs(urls, intoWorkspace: wsID)
        }
        workspaceStore.onSidebarCollapsedChanged = { [weak self] collapsed, animated in
            self?.rootContainer?.setSidebarCollapsed(collapsed, animated: animated)
        }
        workspaceStore.onSidebarWidthChanged = { [weak self] width in
            self?.rootContainer?.setSidebarWidth(CGFloat(width))
        }

        sidebarState.darkMode = vm.darkMode
        sidebarState.sidebarTab = vm.sidebarTab
        sidebarState.activeDocumentID = workspaceStore.activeDocumentID
        sidebarState.activeDocumentTitle = vm.displayTitle
        sidebarState.onCloseOverlays = { [weak self] in
            self?.vm.closeOverlays()
        }
        sidebarState.onSelectSidebarTab = { [weak self] tab in
            guard let self = self else { return }
            if self.vm.sidebarTab != tab {
                self.vm.sidebarTab = tab
            }
        }
        sidebarState.onJumpToAnnotation = { [weak self] item in
            self?.vm.jumpToAnnotation(item)
        }
        sidebarState.onDismissInspector = { [weak self] in
            self?.vm.dismissInspector()
        }
        sidebarState.onJumpToOutlinePage = { [weak self] pageIndex, yFrac, title in
            self?.vm.jumpToOutlinePage(pageIndex, yFrac: yFrac, headingTitle: title)
        }
        sidebarState.onToggleBookmark = { [weak self] docID, pageIndex in
            self?.toggleBookmark(documentID: docID, pageIndex: pageIndex)
        }

        let nc = NotificationCenter.default
        notificationObservers = [
            nc.addObserver(forName: .hojaOpenDocumentPanel, object: nil, queue: .main) { [weak self] _ in
                self?.presentOpenDocumentPanelAction()
            },
            nc.addObserver(forName: .hojaToggleSidebar, object: nil, queue: .main) { [weak self] _ in
                self?.toggleSidebarAction()
            },
            nc.addObserver(forName: .hojaShowLibrary, object: nil, queue: .main) { [weak self] _ in
                self?.setScreenMode(.library)
            },
            nc.addObserver(forName: .hojaNewWorkspace, object: nil, queue: .main) { [weak self] _ in
                self?.newWorkspaceAction()
            },
            nc.addObserver(forName: .hojaFocusSidebarFilter, object: nil, queue: .main) { [weak self] _ in
                self?.focusSidebarFilterAction()
            },
            nc.addObserver(forName: .hojaShowIndexSidebar, object: nil, queue: .main) { [weak self] _ in
                self?.showIndexSidebarAction()
            },
            nc.addObserver(forName: .hojaShowNotesSidebar, object: nil, queue: .main) { [weak self] _ in
                self?.showNotesSidebarAction()
            },
            nc.addObserver(forName: .hojaToggleBookmark, object: nil, queue: .main) { [weak self] _ in
                self?.toggleCurrentPageBookmarkAction()
            },
            nc.addObserver(forName: .hojaPrevWorkspaceDocument, object: nil, queue: .main) { [weak self] _ in
                self?.prevWorkspaceDocumentAction()
            },
            nc.addObserver(forName: .hojaNextWorkspaceDocument, object: nil, queue: .main) { [weak self] _ in
                self?.nextWorkspaceDocumentAction()
            },
            nc.addObserver(forName: .hojaPreviewDidUpgrade, object: nil, queue: .main) { [weak self] note in
                guard let self = self,
                      (note.userInfo?["pageIndex"] as? Int) == 0,
                      let docID = self.activeRendererDocumentID,
                      let doc = self.workspaceStore.document(forID: docID),
                      let pr = self.renderer?.previewRenderer else { return }
                self.coverStore.upgradeFromPreviewRenderer(doc: doc, previewRenderer: pr, darkMode: false)
                self.coverStore.upgradeFromPreviewRenderer(doc: doc, previewRenderer: pr, darkMode: true)
            },
            nc.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
                guard let self = self else { return }
                self.workspaceStore.refreshAvailabilityAsync()
                if !self.config.autoBench && self.screenMode == .reader {
                    self.ambientBridge.updateScreenContext(screen: self.window?.screen, appActive: true)
                }
            },
            nc.addObserver(forName: NSWindow.didChangeScreenNotification, object: nil, queue: .main) { [weak self] _ in
                guard let self = self else { return }
                if !self.config.autoBench {
                    self.ambientBridge.updateScreenContext(screen: self.window?.screen, appActive: NSApplication.shared.isActive)
                }
            },
            nc.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
                guard let self = self else { return }
                if !self.config.autoBench {
                    self.ambientBridge.updateScreenContext(screen: self.window?.screen, appActive: NSApplication.shared.isActive)
                }
            }
        ]
        workspaceWakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self = self else { return }
            if !self.config.autoBench {
                self.ambientBridge.retryPendingRestoreIfNeeded()
                self.ambientBridge.updateScreenContext(screen: self.window?.screen, appActive: NSApplication.shared.isActive)
            }
        }

        ambientBridge.onSnapshotUpdated = { [weak self] snap in
            guard let self = self, !self.config.autoBench else { return }
            self.vm.applyAmbientSnapshot(snap, isReaderActive: self.screenMode == .reader)
        }

        // Keep sidebar progress subtitle, active index section, and saved reading pose live for the currently mounted renderer.
        vm.$telemetry
            .map(\.currentPage)
            .removeDuplicates()
            .sink { [weak self] page1 in
                guard let self = self,
                      !self.config.autoBench,
                      !self.suppressTelemetryUntilPoseReady,
                      let r = self.renderer,
                      self.vm.renderer === r,
                      let docID = self.activeRendererDocumentID,
                      page1 >= 1 else { return }
                if self.sidebarState.currentPageIndex != page1 - 1 {
                    self.sidebarState.currentPageIndex = page1 - 1
                }
                self.libraryModel?.mountedDocumentPage1 = page1
                let pose = r.captureReadingPose()
                self.workspaceStore.updateDocumentPose(forDocumentID: docID, pose: pose, currentPage1: page1)
            }
            .store(in: &cancellables)

        vm.$darkMode
            .removeDuplicates()
            .sink { [weak self] dark in
                self?.sidebarState.darkMode = dark
                self?.libraryModel?.darkMode = dark
                self?.rootContainer?.updateThemeAppearance(dark: dark)
            }
            .store(in: &cancellables)

        vm.$sidebarTab
            .removeDuplicates()
            .sink { [weak self] tab in
                guard let self = self else { return }
                if self.sidebarState.sidebarTab != tab {
                    self.sidebarState.sidebarTab = tab
                }
            }
            .store(in: &cancellables)

        vm.$inspectedAnnotation
            .map { $0?.compositeID }
            .removeDuplicates()
            .sink { [weak self] compID in
                self?.sidebarState.inspectedAnnotationID = compID
            }
            .store(in: &cancellables)

        workspaceStore.$activeDocumentID
            .removeDuplicates()
            .sink { [weak self] docID in
                self?.sidebarState.activeDocumentID = docID
            }
            .store(in: &cancellables)

        vm.$customDisplayTitle
            .removeDuplicates()
            .sink { [weak self] title in
                guard let self = self else { return }
                self.sidebarState.activeDocumentTitle = title ?? self.vm.displayTitle
            }
            .store(in: &cancellables)

        // Reflect inline document renames from the sidebar in the top breadcrumb and window title.
        workspaceStore.$documents
            .sink { [weak self] docs in
                guard let self = self,
                      let activeID = self.activeRendererDocumentID,
                      let activeDoc = docs[activeID] else { return }
                if self.vm.customDisplayTitle != activeDoc.title {
                    self.vm.customDisplayTitle = activeDoc.title
                    if self.screenMode == .reader {
                        self.window?.title = activeDoc.title
                    }
                }
            }
            .store(in: &cancellables)
    }

    private func handleLibraryKey(_ event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let cleanMods = mods.subtracting(.capsLock)
        let ch = event.charactersIgnoringModifiers?.lowercased() ?? ""
        let keyCode = event.keyCode
        let lm = ensureLibraryModel()

        // ⌘⇧L toggles back to reader if a book is mounted, otherwise swallows cleanly (no beep).
        if cleanMods == [.command, .shift] && ch == "l" {
            if renderer != nil {
                setScreenMode(.reader, cancelInFlightOpens: true)
            }
            return true
        }

        // If a sheet/modal (rename alert/sheet) is open, let AppKit handle it natively.
        if window?.attachedSheet != nil {
            return false
        }

        let isTextFocused = (window?.firstResponder is NSTextView)
        if isTextFocused {
            if (cleanMods == [.command] && ch == "b") || (cleanMods == [.command, .control] && ch == "s") {
                lm.isSidebarCollapsed.toggle()
                return true
            }
            if cleanMods == [.command] && ch == "f" {
                lm.focusSearchTick &+= 1
                return true
            }
            if cleanMods == [.command] && ch == "o" {
                presentLibraryAddDocumentsPanel(scope: lm.query.scope, applyTagKeys: lm.query.tagKeys)
                return true
            }
            if cleanMods == [.command, .shift] && ch == "n" {
                if !workspaceStore.isPersistenceReadOnly {
                    lm.focusNewWorkspaceTick &+= 1
                }
                return true
            }
            // Leave Escape & arrow keys completely to inline sidebar workspace create/rename editors.
            if lm.isInlineSidebarEditing {
                return false
            }
            if keyCode == 53 { // Esc
                if lm.isSearchFieldFocused {
                    if !lm.query.text.isEmpty {
                        lm.setSearchText("")
                    } else {
                        rootContainer?.focusLibraryHost()
                    }
                    return true
                }
                if lm.inspectorDocIDs != nil {
                    lm.closeInspector()
                    rootContainer?.focusLibraryHost()
                    return true
                }
                return false
            }
            // Down arrow ONLY from the Library Search field moves focus directly into the grid/list.
            if keyCode == 125 && lm.isSearchFieldFocused {
                rootContainer?.focusLibraryHost()
                lm.moveSelection(delta: 1)
                return true
            }
            return false
        }

        // Non-text Library keyboard controls
        if cleanMods.contains(.command) {
            if (cleanMods == [.command] && ch == "b") || (cleanMods == [.command, .control] && ch == "s") {
                lm.isSidebarCollapsed.toggle()
                return true
            }
            if (cleanMods == [.command] && ch == "f") || (cleanMods == [.command, .shift] && ch == "f") {
                lm.focusSearchTick &+= 1
                return true
            }
            if cleanMods == [.command] && ch == "o" {
                presentLibraryAddDocumentsPanel(scope: lm.query.scope, applyTagKeys: lm.query.tagKeys)
                return true
            }
            if cleanMods == [.command, .shift] && ch == "n" {
                if !workspaceStore.isPersistenceReadOnly {
                    lm.focusNewWorkspaceTick &+= 1
                }
                return true
            }
            if cleanMods == [.command] && ch == "i" {
                lm.toggleInspectorForSelection()
                return true
            }
            if cleanMods == [.command] && ch == "a" {
                lm.selectAllVisible()
                return true
            }
            if cleanMods == [.command] && keyCode == 125 { // ⌘↓ opens selected
                lm.openSelectedOrFirst()
                return true
            }
            if cleanMods == [.command] && keyCode == 51 { // ⌘⌫ remove from library
                lm.requestRemoveSelected()
                return true
            }
            // Swallow reader-only Command shortcuts so none leak or beep in Library mode.
            if (cleanMods == [.command] && (ch == "d" || ch == "[" || ch == "]" || ch == "\\"))
                || (cleanMods == [.command, .control] && ch == "d")
                || (cleanMods == [.command, .shift] && (ch == "i" || ch == "a" || ch == "h"))
                || (cleanMods == [.command, .option] && (keyCode == 125 || keyCode == 126)) {
                return true
            }
            return false
        }

        if cleanMods.contains(.control) {
            return false
        }

        switch keyCode {
        case 53: // Esc
            if lm.pendingOpenDocID != nil {
                cancelPendingOpens()
                return true
            }
            if lm.inspectorDocIDs != nil {
                lm.closeInspector()
                return true
            }
            if !lm.selectedIDs.isEmpty {
                lm.clearSelection()
                return true
            }
            if !lm.query.text.isEmpty {
                lm.setSearchText("")
                return true
            }
            return true
        case 36, 76: // Return / Enter
            lm.openSelectedOrFirst()
            return true
        case 49: // Space
            lm.toggleInspectorForSelection()
            return true
        case 51: // Backspace
            lm.requestRemoveSelected()
            return true
        case 123: // Left
            lm.moveSelection(delta: -1)
            return true
        case 124: // Right
            lm.moveSelection(delta: 1)
            return true
        case 126: // Up
            let step = (lm.viewMode == .grid) ? max(1, lm.columnCount) : 1
            lm.moveSelection(delta: -step)
            return true
        case 125: // Down
            let step = (lm.viewMode == .grid) ? max(1, lm.columnCount) : 1
            lm.moveSelection(delta: step)
            return true
        default:
            break
        }

        if ch == "/" {
            lm.focusSearchTick &+= 1
            return true
        }

        // Type-to-search for printable characters (no Cmd/Ctrl)
        if !cleanMods.contains(.option),
           let chars = event.characters,
           chars.count == 1,
           let scalar = chars.unicodeScalars.first,
           !CharacterSet.controlCharacters.contains(scalar),
           !CharacterSet.whitespacesAndNewlines.contains(scalar) {
            lm.setSearchText(lm.query.text + chars)
            lm.focusSearchTick &+= 1
            return true
        }

        return false
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApplication.shared.setActivationPolicy(.regular)
        installMainMenu()
        vm.ambientBridge = ambientBridge
        vm.suppressThemePersistence = config.autoBench
        vm.showHud = config.showPerfHud
        if let savedEInk = UserDefaults.standard.string(forKey: EInkSettings.lastEInkThemeDefaultsKey),
           let parsedEInk = ReadingTheme(rawValue: savedEInk), parsedEInk.isEInk {
            vm.lastEInkTheme = parsedEInk
        }
        if let explicitTheme = config.initialTheme {
            vm.setReadingTheme(explicitTheme, persist: false)
        } else if !config.autoBench,
                  let savedTheme = UserDefaults.standard.string(forKey: EInkSettings.themeDefaultsKey),
                  let parsed = ReadingTheme(rawValue: savedTheme) {
            vm.setReadingTheme(parsed, persist: false)
        }

        guard let device = MTLCreateSystemDefaultDevice(),
              let queue = device.makeCommandQueue() else {
            fputs("error: Metal device unavailable\n", stderr)
            NSApplication.shared.terminate(nil)
            return
        }
        self.device = device
        self.commandQueue = queue

        bindWorkspaceCallbacksAndObservers()
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 0.4) {
            LocalDictionaryService.shared.warmUp()
        }

        self.keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self = self, event.window == self.window else { return event }

            // Library Home captures all keys before any reader shortcut can run.
            if self.screenMode == .library {
                return self.handleLibraryKey(event) ? nil : event
            }

            let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            let cleanMods = mods.subtracting(.capsLock)
            let ch = event.charactersIgnoringModifiers?.lowercased() ?? ""

            // Route sidebar text editors FIRST so typing/Enter/Esc in filter, rename, or new-workspace
            // never gets stolen by Spotlight or Chapter Picker overlays.
            if self.window?.firstResponder is NSTextView,
               self.rootContainer?.isFirstResponderInSidebar() == true {
                if cleanMods.contains(.command) {
                    if cleanMods == [.command, .shift] && ch == "l" {
                        self.toggleLibraryAction()
                        return nil
                    }
                    if (cleanMods == [.command] && ch == "b") || (cleanMods == [.command, .control] && ch == "s") {
                        self.toggleSidebarAction()
                        if let cv = self.renderer?.canvasView { self.window?.makeFirstResponder(cv) }
                        return nil
                    }
                    if cleanMods == [.command] && ch == "o" {
                        self.presentOpenDocumentPanelAction()
                        return nil
                    }
                    if cleanMods == [.command, .shift] && ch == "n" {
                        self.newWorkspaceAction()
                        return nil
                    }
                    if cleanMods == [.command, .shift] && ch == "f" {
                        self.focusSidebarFilterAction()
                        return nil
                    }
                    if cleanMods == [.command, .shift] && ch == "i" {
                        self.showIndexSidebarAction()
                        return nil
                    }
                    if cleanMods == [.command, .shift] && ch == "a" {
                        self.showNotesSidebarAction()
                        return nil
                    }
                }
                if event.keyCode == 53 {
                    DispatchQueue.main.async {
                        if let cv = self.renderer?.canvasView {
                            self.window?.makeFirstResponder(cv)
                        }
                    }
                }
                return event
            }

            // Full keyboard navigation inside Spotlight (↑/↓, Ctrl+N/P, Tab/⇧Tab, Enter, Esc).
            if self.vm.showSearch {
                if cleanMods == [.command, .shift] && ch == "l" {
                    self.toggleLibraryAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "f" {
                    self.focusSidebarFilterAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "i" {
                    self.showIndexSidebarAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "a" {
                    self.showNotesSidebarAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "n" {
                    self.newWorkspaceAction()
                    return nil
                }
                if event.keyCode == 53 || (mods.contains(.command) && !mods.contains(.shift) && (ch == "k" || ch == "f" || ch == "g")) {
                    self.vm.closeOverlays()
                    if let cv = self.renderer?.canvasView { self.window?.makeFirstResponder(cv) }
                    return nil
                }
                if event.keyCode == 125 || (mods.contains(.control) && ch == "n") || (event.keyCode == 48 && !mods.contains(.shift)) {
                    self.vm.moveSearchSelection(delta: 1)
                    return nil
                }
                if event.keyCode == 126 || (mods.contains(.control) && ch == "p") || (event.keyCode == 48 && mods.contains(.shift)) {
                    self.vm.moveSearchSelection(delta: -1)
                    return nil
                }
                if event.keyCode == 36 || event.keyCode == 76 {
                    self.vm.commitTopSearchResult()
                    if let cv = self.renderer?.canvasView { self.window?.makeFirstResponder(cv) }
                    return nil
                }
                return event
            }

            // Keyboard escape / toggle while Chapter Contact-Sheet filter is open.
            if self.vm.showChapterPicker {
                if event.keyCode == 53 || (mods.contains(.command) && ch == "\\") {
                    self.vm.closeOverlays()
                    if let cv = self.renderer?.canvasView { self.window?.makeFirstResponder(cv) }
                    return nil
                }
                if event.keyCode == 36 || event.keyCode == 76 {
                    if let first = self.vm.filteredChapters.first {
                        self.vm.jumpToChapter(first, openContactSheet: true)
                        if let cv = self.renderer?.canvasView { self.window?.makeFirstResponder(cv) }
                        return nil
                    }
                }
                return event
            }

            // Protect any non-Spotlight/non-ChapterPicker NSTextView (e.g. inline Annotation Note editor).
            if self.window?.firstResponder is NSTextView {
                if event.keyCode == 53 {
                    DispatchQueue.main.async {
                        if let cv = self.renderer?.canvasView {
                            self.window?.makeFirstResponder(cv)
                        }
                    }
                }
                return event
            }

            // Reader -> Library shortcuts (⌘⇧L or Finder-style ⌘↑ when not typing in a text view).
            if (cleanMods == [.command, .shift] && ch == "l") || (cleanMods == [.command] && event.keyCode == 126) {
                self.setScreenMode(.library)
                return nil
            }

            // Global sidebar/file shortcuts even when no document is loaded yet.
            if let r = self.renderer {
                if handleReaderKey(event: event, renderer: r, vm: self.vm) {
                    return nil
                }
                return event
            } else if cleanMods.contains(.command) {
                if (cleanMods == [.command] && ch == "b") || (cleanMods == [.command, .control] && ch == "s") {
                    self.toggleSidebarAction()
                    return nil
                }
                if cleanMods == [.command] && ch == "o" {
                    self.presentOpenDocumentPanelAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "n" {
                    self.newWorkspaceAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "f" {
                    self.focusSidebarFilterAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "i" {
                    self.showIndexSidebarAction()
                    return nil
                }
                if cleanMods == [.command, .shift] && ch == "a" {
                    self.showNotesSidebarAction()
                    return nil
                }
            }
            return event
        }

        do {
            // Startup Table:
            // 1. --bench runs the exact legacy reader chain (never creates Library host/model).
            if config.autoBench {
                beginPerfActivityIfNeeded()
                if !pendingFinderURLs.isEmpty {
                    let urls = pendingFinderURLs
                    pendingFinderURLs = []
                    importURLs(urls, intoWorkspace: workspaceStore.activeWorkspaceID)
                } else if let bPath = config.boardPath {
                    let boardURL = URL(fileURLWithPath: bPath)
                    let pdfURL = config.pdfPath.map { URL(fileURLWithPath: $0) }
                    let epubURL = config.epubPath.map { URL(fileURLWithPath: $0) }
                    try loadBoard(boardURL: boardURL, pdfURL: pdfURL, epubURL: epubURL, applyLaunchFlags: true)
                } else if let ePath = config.epubPath {
                    let epubURL = URL(fileURLWithPath: ePath)
                    let doc = workspaceStore.registerDocument(
                        boardURL: nil,
                        pdfURL: nil,
                        epubURL: epubURL,
                        targetWorkspaceID: workspaceStore.activeWorkspaceID,
                        makeActive: false
                    )
                    openDocumentAsync(doc, targetWorkspaceID: workspaceStore.activeWorkspaceID, applyLaunchFlags: true)
                } else if let pPath = config.pdfPath {
                    let pdfURL = URL(fileURLWithPath: pPath)
                    let boardURL = try ensureBoard(forPdf: pdfURL)
                    try loadBoard(boardURL: boardURL, pdfURL: pdfURL, applyLaunchFlags: true)
                } else if let activeID = workspaceStore.activeDocumentID,
                          let activeDoc = workspaceStore.document(forID: activeID),
                          !activeDoc.isCachedBoardFresh() {
                    openDocumentAsync(activeDoc, targetWorkspaceID: workspaceStore.activeWorkspaceID, applyLaunchFlags: true)
                } else if let last = loadLastOpened() {
                    try loadBoard(boardURL: last.board, pdfURL: last.pdf, applyLaunchFlags: true)
                } else {
                    fputs("error: --bench requires a readable --board, --pdf, --epub, or cached board\n", stderr)
                    exit(1)
                }
                return
            }

            // 2. Explicit file inputs (Finder double-click / CLI path).
            let hasExplicitFiles = !pendingFinderURLs.isEmpty || config.boardPath != nil || config.epubPath != nil || config.pdfPath != nil
            if hasExplicitFiles {
                if config.openLibrary {
                    var urls = pendingFinderURLs
                    pendingFinderURLs = []
                    setScreenMode(.library)
                    // When CLI passes a paired (--board + --pdf / --epub), register ONCE with its prebuilt board
                    // instead of importing two separate records.
                    if config.epubPath != nil || config.pdfPath != nil || config.boardPath != nil {
                        let epubURL = config.epubPath.map { URL(fileURLWithPath: $0) }
                        let pdfURL = config.pdfPath.map { URL(fileURLWithPath: $0) }
                        let boardURL = config.boardPath.map { URL(fileURLWithPath: $0) }
                        if !workspaceStore.isPersistenceReadOnly {
                            if let bURL = boardURL, (epubURL != nil || pdfURL != nil) {
                                let validB = WorkspaceStore.isReadableRegularFile(bURL) ? bURL : nil
                                let validE = epubURL.flatMap { WorkspaceStore.isReadableRegularFile($0) ? $0 : nil }
                                let validP = pdfURL.flatMap { WorkspaceStore.isReadableRegularFile($0) ? $0 : nil }
                                if validE != nil || validP != nil || validB != nil {
                                    let counts = validB.flatMap { WorkspaceStore.peekBoardHeaderCounts(at: $0) }
                                    let doc = workspaceStore.registerDocument(
                                        boardURL: validB,
                                        pdfURL: validP,
                                        epubURL: validE,
                                        pageCount: counts?.pages,
                                        chapterCount: counts?.chapters,
                                        placement: .keepExistingOrNone,
                                        makeActive: false
                                    )
                                    let lm = ensureLibraryModel()
                                    lm.selectedIDs = [doc.id]
                                    lm.cursorID = doc.id
                                    lm.scrollToDocID = doc.id
                                    lm.recomputeNow()
                                }
                            } else {
                                if let e = epubURL { urls.append(e) }
                                else if let p = pdfURL { urls.append(p) }
                                else if let b = boardURL { urls.append(b) }
                            }
                        }
                    }
                    if !urls.isEmpty {
                        importURLs(urls, placement: .keepExistingOrNone, openFirst: false)
                    }
                } else if !pendingFinderURLs.isEmpty {
                    let urls = pendingFinderURLs
                    pendingFinderURLs = []
                    importURLs(urls, intoWorkspace: workspaceStore.activeWorkspaceID)
                } else if let bPath = config.boardPath {
                    let boardURL = URL(fileURLWithPath: bPath)
                    let pdfURL = config.pdfPath.map { URL(fileURLWithPath: $0) }
                    let epubURL = config.epubPath.map { URL(fileURLWithPath: $0) }
                    try loadBoard(boardURL: boardURL, pdfURL: pdfURL, epubURL: epubURL, applyLaunchFlags: true)
                } else if let ePath = config.epubPath {
                    let epubURL = URL(fileURLWithPath: ePath)
                    let doc = workspaceStore.registerDocument(
                        boardURL: nil,
                        pdfURL: nil,
                        epubURL: epubURL,
                        targetWorkspaceID: workspaceStore.activeWorkspaceID,
                        makeActive: false
                    )
                    openDocumentAsync(doc, targetWorkspaceID: workspaceStore.activeWorkspaceID, applyLaunchFlags: true)
                } else if let pPath = config.pdfPath {
                    let pdfURL = URL(fileURLWithPath: pPath)
                    let boardURL = try ensureBoard(forPdf: pdfURL)
                    try loadBoard(boardURL: boardURL, pdfURL: pdfURL, applyLaunchFlags: true)
                }
                return
            }

            // 3. Explicit --library flag.
            if config.openLibrary {
                setScreenMode(.library)
                return
            }

            // 4. Reader-intent CLI flags (--page, --chapter, --search, --index, --sidebar-tab notes|index).
            if config.hasReaderIntentFlags {
                if let activeID = workspaceStore.activeDocumentID,
                   let activeDoc = workspaceStore.document(forID: activeID),
                   !activeDoc.isCachedBoardFresh() {
                    openDocumentAsync(activeDoc, targetWorkspaceID: workspaceStore.activeWorkspaceID, applyLaunchFlags: true)
                    return
                } else if let last = loadLastOpened() {
                    try loadBoard(boardURL: last.board, pdfURL: last.pdf, applyLaunchFlags: true)
                    return
                }
            }

            // 5. Default launch (Dock, Spotlight, `open -a Hoja`, `hoja-mac` with no file):
            // Open directly into the visual Library Home without loading a heavy board first.
            setScreenMode(.library)
        } catch {
            fputs("error: \(error)\n", stderr)
            _ = ensureWindowAndContainer()
            showOpenError(error)
        }
    }

    func applicationDidResignActive(_ notification: Notification) {
        ambientBridge.updateScreenContext(screen: window?.screen, appActive: false)
        ambientBridge.restoreHardwareBrightnessIfNeeded()
        persistCurrentReadingPose()
        workspaceStore.flushSaveNow()
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let obs = workspaceWakeObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
            workspaceWakeObserver = nil
        }
        ambientBridge.stop()
        ambientBridge.restoreHardwareBrightnessIfNeeded()
        persistCurrentReadingPose()
        workspaceStore.flushSaveNow()
        renderer?.textCache.invalidate()
        vm.annotationStore.stopWatching()
        LocalPronouncer.shared.stop()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}

@main
struct HojaMain {
    static func main() {
        let app = NSApplication.shared
        let delegate = HojaAppDelegate()
        app.delegate = delegate
        app.run()
    }
}
