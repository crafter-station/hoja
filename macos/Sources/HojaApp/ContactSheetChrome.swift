import AppKit
import SwiftUI

// ---------------------------------------------------------------------------
// Graphite Contact-Sheet Palette (High-contrast tactile HUD over Paper & Dark)
// ---------------------------------------------------------------------------

enum ContactSheetStyle {
    static func pillFill(dark: Bool) -> Color {
        dark
            ? Color(red: 0.132, green: 0.135, blue: 0.146).opacity(0.96)
            : Color(red: 0.115, green: 0.118, blue: 0.128).opacity(0.94)
    }

    static func cardFill(dark: Bool) -> Color {
        dark
            ? Color(red: 0.122, green: 0.125, blue: 0.136).opacity(0.98)
            : Color(red: 0.108, green: 0.111, blue: 0.122).opacity(0.97)
    }

    static func stroke(dark: Bool) -> Color {
        Color.white.opacity(dark ? 0.15 : 0.12)
    }

    static func shadow(dark: Bool) -> Color {
        Color.black.opacity(dark ? 0.52 : 0.26)
    }

    static let textPrimary = Color.white.opacity(0.94)
    static let textSecondary = Color.white.opacity(0.58)
    static let textTertiary = Color.white.opacity(0.36)
    static let divider = Color.white.opacity(0.14)
    static let activeFill = Color.white.opacity(0.17)
    static let hoverFill = Color.white.opacity(0.10)

    static let accentOrange = Color(red: 0.96, green: 0.45, blue: 0.16)
    static let accentMint = Color(red: 0.31, green: 0.84, blue: 0.56)
    static let accentAmber = Color(red: 0.95, green: 0.72, blue: 0.25)
}

// ---------------------------------------------------------------------------
// Live Metal Offscreen Thumbnail Views (Zero-Flicker LRU + Async GPU Render)
// ---------------------------------------------------------------------------

struct LivePageThumbnailView: View {
    let pageIndex: Int
    let darkMode: Bool
    let previewRenderer: PreviewRenderer?
    let refreshToken: Int

    @State private var image: NSImage? = nil
    @State private var loadedKey: String = ""

    private var currentKey: String {
        "\(pageIndex)-\(darkMode)-\(refreshToken)"
    }

    var body: some View {
        let cached = previewRenderer?.cachedPageThumbnail(pageIndex: pageIndex, darkMode: darkMode)
        let shown = (loadedKey == currentKey ? image : nil) ?? cached

        ZStack {
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(darkMode ? Color(red: 0.09, green: 0.09, blue: 0.10) : Color(red: 0.95, green: 0.94, blue: 0.90))

            if let img = shown {
                Image(nsImage: img)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            } else {
                ProgressView()
                    .controlSize(.small)
                    .tint(.white.opacity(0.45))
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(Color.white.opacity(0.10), lineWidth: 0.5)
        )
        .task(id: currentKey) {
            let key = currentKey
            if let hit = previewRenderer?.cachedPageThumbnail(pageIndex: pageIndex, darkMode: darkMode) {
                self.image = hit
                self.loadedKey = key
                return
            }
            previewRenderer?.requestPageThumbnail(pageIndex: pageIndex, darkMode: darkMode) { img in
                if self.currentKey == key {
                    self.image = img
                    self.loadedKey = key
                }
            }
        }
    }
}

struct LiveChapterThumbnailView: View {
    let chapterIndex: Int
    let darkMode: Bool
    let previewRenderer: PreviewRenderer?

    @State private var image: NSImage? = nil
    @State private var loadedKey: String = ""

    private var currentKey: String {
        "\(chapterIndex)-\(darkMode)"
    }

    var body: some View {
        let cached = previewRenderer?.cachedChapterThumbnail(chapterIndex: chapterIndex, darkMode: darkMode)
        let shown = (loadedKey == currentKey ? image : nil) ?? cached

        ZStack {
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(darkMode ? Color(red: 0.07, green: 0.07, blue: 0.08) : Color(red: 0.80, green: 0.79, blue: 0.76))

            if let img = shown {
                Image(nsImage: img)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: .fill)
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(Color.white.opacity(0.12), lineWidth: 0.5)
        )
        .task(id: currentKey) {
            let key = currentKey
            if let hit = previewRenderer?.cachedChapterThumbnail(chapterIndex: chapterIndex, darkMode: darkMode) {
                self.image = hit
                self.loadedKey = key
                return
            }
            previewRenderer?.requestChapterThumbnail(chapterIndex: chapterIndex, darkMode: darkMode) { img in
                if self.currentKey == key {
                    self.image = img
                    self.loadedKey = key
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Floating Graphite Icon Button
// ---------------------------------------------------------------------------

struct PillIconButton: View {
    let systemName: String
    let active: Bool
    let badgeDot: Bool
    let helpText: String
    let action: () -> Void
    @State private var hovered = false

    init(
        systemName: String,
        active: Bool = false,
        badgeDot: Bool = false,
        helpText: String,
        action: @escaping () -> Void
    ) {
        self.systemName = systemName
        self.active = active
        self.badgeDot = badgeDot
        self.helpText = helpText
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: systemName)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(active ? ContactSheetStyle.textPrimary : Color.white.opacity(hovered ? 0.92 : 0.68))
                    .frame(width: 28, height: 26)
                    .background(
                        Circle()
                            .fill(active ? ContactSheetStyle.activeFill : (hovered ? ContactSheetStyle.hoverFill : Color.clear))
                    )
                    .contentShape(Circle())

                if badgeDot {
                    Circle()
                        .fill(ContactSheetStyle.accentOrange)
                        .frame(width: 5.5, height: 5.5)
                        .offset(x: -3, y: 3)
                }
            }
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(helpText)
    }
}

// ---------------------------------------------------------------------------
// Shared Fixed Top-Left Graphite Navigation Pill ([Library | Sidebar])
// Anchored at the exact same pixel (x=78, y=6, h=32) in BOTH Library & Reader,
// and always visible so navigation never vanishes during scrolling or mode switch.
// ---------------------------------------------------------------------------

struct TopLeftNavPillView: View {
    let isInLibrary: Bool
    let isSidebarOpen: Bool
    let canReturnToReader: Bool
    let darkMode: Bool
    let onLibraryTap: () -> Void
    let onSidebarTap: () -> Void
    @State private var sidebarHovered: Bool = false

    var body: some View {
        HStack(spacing: 4) {
            PillIconButton(
                systemName: "books.vertical",
                active: isInLibrary,
                helpText: isInLibrary
                    ? (canReturnToReader ? "Return to reader (⌘⇧L)" : "Library Home")
                    : "Library Home (⌘⇧L / ⌘↑)"
            ) {
                onLibraryTap()
            }

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(width: 0.5, height: 14)

            Button(action: onSidebarTap) {
                Image(systemName: "sidebar.leading")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(
                        Color.white.opacity(
                            sidebarHovered ? 0.96 : (isSidebarOpen ? 0.90 : 0.48)
                        )
                    )
                    .frame(width: 28, height: 26)
                    .background(
                        Circle()
                            .fill(sidebarHovered ? ContactSheetStyle.hoverFill : Color.clear)
                    )
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .onHover { sidebarHovered = $0 }
            .help(isSidebarOpen ? "Hide sidebar (⌘B)" : "Show sidebar (⌘B)")
        }
        .padding(.horizontal, 4)
        .frame(height: 32)
        .background(
            Capsule()
                .fill(ContactSheetStyle.pillFill(dark: darkMode))
        )
        .overlay(
            Capsule()
                .strokeBorder(ContactSheetStyle.stroke(dark: darkMode), lineWidth: 0.6)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: darkMode), radius: 12, y: 4)
    }
}

// ---------------------------------------------------------------------------
// Top Floating Breadcrumb Pill + Right Utility Pill (Titlebar Lane)
// ---------------------------------------------------------------------------

struct TopBreadcrumbBarView: View {
    @ObservedObject var vm: BoardViewModel
    @State private var pillHovered = false

    private var visible: Bool {
        vm.isChromeVisible || vm.isOverview || vm.showSearch || vm.showChapterPicker || vm.showZoomMenu || vm.showEInkLab
    }

    private var chapterCount: Int { vm.store?.chapters.count ?? 0 }
    private var pageCount: Int { Int(vm.store?.header.pageCount ?? 0) }

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width
            // On wide windows, optically center the breadcrumb pill over the unobstructed desk [leftInset, w].
            let leftDeskBias = w > 960 ? max(0, vm.sidebarReservedWidth - 150) : 0
            HStack(spacing: 0) {
                // Always-visible fixed Graphite Library + Sidebar Toggle Pill next to traffic lights.
                TopLeftNavPillView(
                    isInLibrary: false,
                    isSidebarOpen: !vm.isSidebarCollapsed,
                    canReturnToReader: false,
                    darkMode: vm.darkMode,
                    onLibraryTap: {
                        NotificationCenter.default.post(name: .hojaShowLibrary, object: nil)
                    },
                    onSidebarTap: {
                        NotificationCenter.default.post(name: .hojaToggleSidebar, object: nil)
                    }
                )

                // Left window drag lane (with smooth optical bias over unobstructed reading desk).
                if leftDeskBias > 1 {
                    TitlebarDragArea()
                        .frame(width: leftDeskBias, height: 32)
                }
                TitlebarDragArea()
                    .frame(minWidth: 12, maxWidth: .infinity, maxHeight: .infinity)

                if vm.store != nil {
                    // Center floating graphite breadcrumb pill (3-level spatial hierarchy).
                    Button {
                        vm.showSearch = false
                        vm.showZoomMenu = false
                        vm.showEInkLab = false
                        vm.showChapterPicker.toggle()
                        if vm.showChapterPicker {
                            vm.revealChrome(autoHide: false)
                        }
                    } label: {
                        HStack(spacing: 7) {
                            Text(vm.displayTitle)
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(vm.viewLevel == .wholeBook ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                                .lineLimit(1)
                                .frame(maxWidth: 190, alignment: .leading)
                                .fixedSize(horizontal: true, vertical: false)

                            if vm.viewLevel == .wholeBook {
                                Text("·")
                                    .foregroundStyle(ContactSheetStyle.textTertiary)
                                Text(chapterCount > 0 ? "\(pageCount) pp · \(chapterCount) caps" : "\(pageCount) pp")
                                    .font(.system(size: 11.5, weight: .medium).monospacedDigit())
                                    .foregroundStyle(ContactSheetStyle.textSecondary)
                            } else {
                                if let ch = vm.currentChapterItem {
                                    Text("/")
                                        .font(.system(size: 11.5, weight: .regular))
                                        .foregroundStyle(ContactSheetStyle.textTertiary)

                                    Text(ch.title)
                                        .font(.system(size: 12.5, weight: vm.viewLevel == .chapterSheet ? .semibold : .medium))
                                        .foregroundStyle(vm.viewLevel == .chapterSheet ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                        .frame(maxWidth: 260, alignment: .leading)
                                }

                                if vm.viewLevel == .reading {
                                    Text("/")
                                        .font(.system(size: 11.5, weight: .regular))
                                        .foregroundStyle(ContactSheetStyle.textTertiary)
                                    Text("p. \(vm.telemetry.currentPage)")
                                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                                        .foregroundStyle(ContactSheetStyle.textPrimary)
                                }
                            }

                            Image(systemName: vm.showChapterPicker ? "chevron.up" : "chevron.down")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                                .padding(.leading, 1)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 32)
                        .background(
                            Capsule()
                                .fill(ContactSheetStyle.pillFill(dark: vm.darkMode))
                        )
                        .overlay(
                            Capsule()
                                .strokeBorder(
                                    pillHovered || vm.showChapterPicker
                                        ? Color.white.opacity(0.22)
                                        : ContactSheetStyle.stroke(dark: vm.darkMode),
                                    lineWidth: 0.6
                                )
                        )
                        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 14, y: 5)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .onHover { pillHovered = $0 }
                    .help("Chapters contact sheet (C)")
                    .opacity(visible ? 1.0 : 0.0)
                    .animation(.easeInOut(duration: 0.18), value: visible)
                }

                // Right window drag lane.
                TitlebarDragArea()
                    .frame(minWidth: 16, maxWidth: .infinity, maxHeight: .infinity)

                // Compact right-side utility pill.
                HStack(spacing: 2) {
                    if vm.canGoBack {
                        PillIconButton(
                            systemName: "chevron.backward",
                            helpText: "Back (⌫ / ⌘[)"
                        ) {
                            vm.goBack()
                        }
                    }

                    PillIconButton(
                        systemName: "highlighter",
                        active: vm.quickHighlightMode,
                        badgeDot: vm.quickHighlightMode,
                        helpText: vm.quickHighlightMode
                            ? "Quick Highlight ON: double-click or drag words (⇧H / Esc)"
                            : "Quick Highlight mode (⇧H)"
                    ) {
                        vm.toggleQuickHighlightMode()
                    }

                    PillIconButton(
                        systemName: "magnifyingglass",
                        active: vm.showSearch,
                        badgeDot: !vm.activeSearchHitPages.isEmpty,
                        helpText: "Search & jump (⌘K / /)"
                    ) {
                        vm.showChapterPicker = false
                        vm.showZoomMenu = false
                        vm.showEInkLab = false
                        vm.showSearch.toggle()
                        if vm.showSearch { vm.revealChrome(autoHide: false) }
                    }

                    PillIconButton(
                        systemName: "square.grid.3x3",
                        active: vm.viewLevel == .wholeBook,
                        helpText: "Whole book map (0 / ⇧Tab)"
                    ) {
                        vm.toggleWholeBook()
                    }

                    PillIconButton(
                        systemName: "slider.horizontal.3",
                        active: vm.showEInkLab,
                        badgeDot: vm.readingTheme.isEInk,
                        helpText: vm.readingTheme.isEInk
                            ? "\(vm.readingTheme.displayName) · Paper & E Ink Lab (⇧E)"
                            : "Paper & E Ink Lab (⇧E) · Toggle E Ink (E)"
                    ) {
                        vm.toggleEInkLab()
                    }

                    PillIconButton(
                        systemName: vm.readingTheme.symbolName,
                        helpText: "Theme: \(vm.readingTheme.displayName) · Next: \(vm.readingTheme.nextTheme.displayName) (T)"
                    ) {
                        vm.toggleTheme()
                    }
                }
                .padding(.horizontal, 5)
                .frame(height: 32)
                .background(
                    Capsule()
                        .fill(ContactSheetStyle.pillFill(dark: vm.darkMode))
                )
                .overlay(
                    Capsule()
                        .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.6)
                )
                .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 12, y: 4)
                .opacity(visible ? 1.0 : 0.0)
                .animation(.easeInOut(duration: 0.18), value: visible)
            }
            .padding(.leading, 78)
            .padding(.trailing, 14)
            .padding(.top, 6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
    }
}

// ---------------------------------------------------------------------------
// Visual Chapter Contact-Sheet Dropdown Popover (Top-Center, Taiyo Pattern)
// ---------------------------------------------------------------------------

struct ChapterContactSheetPopoverView: View {
    @ObservedObject var vm: BoardViewModel
    let store: BoardStore
    @FocusState private var filterFocused: Bool

    var body: some View {
        let list = vm.filteredChapters
        let activeCh = vm.currentChapterIndex

        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                // Header + instant filter
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textSecondary)

                    TextField(
                        "",
                        text: $vm.chapterFilterQuery,
                        prompt: Text("Filter \(store.chapters.count) chapters…")
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                    )
                        .textFieldStyle(.plain)
                        .font(.system(size: 12.5))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .focused($filterFocused)

                    if !vm.chapterFilterQuery.isEmpty {
                        Button {
                            vm.chapterFilterQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 12))
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                        }
                        .buttonStyle(.plain)
                    }

                    if vm.viewLevel != .wholeBook {
                        Button {
                            vm.showChapterPicker = false
                            vm.fitWholeBoard()
                        } label: {
                            Text("Book Map")
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3.5)
                                .background(ContactSheetStyle.hoverFill, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .help("Fit whole book (0)")
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)

                Rectangle()
                    .fill(ContactSheetStyle.divider)
                    .frame(height: 0.5)

                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 4) {
                            ForEach(list) { ch in
                                ChapterVisualRowView(
                                    ch: ch,
                                    isCurrent: ch.id == activeCh,
                                    figureCount: store.chapterFigureCount(ch.id),
                                    searchHitCount: searchHitsInChapter(ch),
                                    darkMode: vm.darkMode,
                                    previewRenderer: vm.previewRenderer,
                                    onFitSheet: { vm.jumpToChapter(ch, openContactSheet: true) },
                                    onReadFirst: { vm.jumpToChapter(ch, openContactSheet: false) }
                                )
                                .id(ch.id)
                            }
                        }
                        .padding(8)
                    }
                    .frame(maxHeight: 420)
                    .clipped()
                    .onAppear {
                        if activeCh >= 0 {
                            DispatchQueue.main.async {
                                proxy.scrollTo(activeCh, anchor: .center)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 456)
            .background(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
            )
            .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 30, y: 12)
            .padding(.horizontal, 12)
            .padding(.top, 46)

            Spacer()
        }
        .onAppear {
            vm.chapterFilterQuery = ""
        }
    }

    private func searchHitsInChapter(_ ch: ChapterItem) -> Int {
        guard !vm.activeSearchHitPages.isEmpty else { return 0 }
        let lo = ch.firstPage
        let hi = ch.firstPage + ch.pageCount
        var c = 0
        for p in vm.activeSearchHitPages where p >= lo && p < hi {
            c += 1
        }
        return c
    }
}

private struct ChapterVisualRowView: View {
    let ch: ChapterItem
    let isCurrent: Bool
    let figureCount: Int
    let searchHitCount: Int
    let darkMode: Bool
    let previewRenderer: PreviewRenderer?
    let onFitSheet: () -> Void
    let onReadFirst: () -> Void
    @State private var hovered = false

    private var metaText: String {
        var parts: [String] = []
        parts.append(ch.pageCount == 1 ? "1 pág" : "\(ch.pageCount) págs")
        if figureCount > 0 {
            parts.append(figureCount == 1 ? "1 figura" : "\(figureCount) figuras")
        }
        let first1 = ch.firstPage + 1
        let last1 = ch.firstPage + max(1, ch.pageCount)
        parts.append(first1 == last1 ? "p. \(first1)" : "pp. \(first1)–\(last1)")
        return parts.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 12) {
            LiveChapterThumbnailView(
                chapterIndex: ch.id,
                darkMode: darkMode,
                previewRenderer: previewRenderer
            )
            .frame(width: 96, height: 60)
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(
                        isCurrent ? ContactSheetStyle.accentOrange : Color.clear,
                        lineWidth: isCurrent ? 1.5 : 0
                    )
            )

            VStack(alignment: .leading, spacing: 3) {
                if !ch.partTitle.isEmpty {
                    Text(ch.partTitle)
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                        .lineLimit(1)
                }
                Text(ch.title)
                    .font(.system(size: 13, weight: isCurrent ? .semibold : .medium))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    Text(metaText)
                        .font(.system(size: 11.5))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .lineLimit(1)

                    if searchHitCount > 0 {
                        Text("\(searchHitCount) hit\(searchHitCount == 1 ? "" : "s")")
                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.accentOrange)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(ContactSheetStyle.accentOrange.opacity(0.18), in: Capsule())
                    }
                }
            }

            Spacer(minLength: 4)

            if hovered || isCurrent {
                Button(action: onReadFirst) {
                    Image(systemName: "doc.text")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 26, height: 26)
                        .background(ContactSheetStyle.hoverFill, in: Circle())
                }
                .buttonStyle(.plain)
                .help("Read page \(ch.firstPage + 1)")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .fill(isCurrent ? ContactSheetStyle.activeFill : (hovered ? ContactSheetStyle.hoverFill : Color.clear))
        )
        .contentShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .onHover { hovered = $0 }
        .onTapGesture { onFitSheet() }
    }
}

// ---------------------------------------------------------------------------
// Bottom Unified Contact-Sheet Filmstrip Pill + Hover GPU Loupe Card
// ---------------------------------------------------------------------------

struct BottomContactSheetPillView: View {
    @ObservedObject var vm: BoardViewModel
    let renderer: BoardMetalRenderer
    let availableWidth: CGFloat

    @State private var pillHovered = false
    @State private var isDragging = false
    @State private var hoverSlot: Int? = nil
    @State private var hoverTargetPage: Int? = nil
    @State private var hoverTargetChapter: Int? = nil
    @State private var hoverAnchorX: CGFloat = 0
    @State private var railWidth: CGFloat = 200
    @State private var railMidXInPill: CGFloat = 0
    @State private var pillTotalWidth: CGFloat = 460

    private var store: BoardStore? { vm.store }

    /// In Whole-Book overview with chapters, ticks represent chapters;
    /// in Chapter Contact Sheet or Reading mode, ticks represent pages of the current chapter.
    private var isChapterTickScope: Bool {
        vm.viewLevel == .wholeBook && (store?.chapters.count ?? 0) > 1
    }

    private var pageRange: Range<Int> {
        guard let store = store else { return 0..<1 }
        return store.chapterPageRange(for: vm.currentChapterIndex)
    }

    private var totalItemsInScope: Int {
        if isChapterTickScope {
            return max(1, store?.chapters.count ?? 1)
        }
        return max(1, pageRange.count)
    }

    private var isCompactLayout: Bool {
        availableWidth < 470
    }

    private var maxRailWidth: CGFloat {
        let reservedChrome: CGFloat = isCompactLayout ? 216 : 300
        return max(44, availableWidth - reservedChrome)
    }

    private var visualTickCount: Int {
        let baseMax = isChapterTickScope ? 36 : 32
        let widthMax = max(5, Int(((maxRailWidth - 16) / 6.2).rounded(.down)))
        return min(totalItemsInScope, min(baseMax, widthMax))
    }

    private var activeIndexInScope: Int {
        if isChapterTickScope {
            return max(0, min(vm.currentChapterIndex, totalItemsInScope - 1))
        }
        let p0 = vm.currentPageIndex0
        return max(0, min(p0 - pageRange.lowerBound, totalItemsInScope - 1))
    }

    private var activeSlot: Int {
        guard visualTickCount > 1, totalItemsInScope > 1 else { return 0 }
        let frac = Double(activeIndexInScope) / Double(totalItemsInScope - 1)
        return max(0, min(visualTickCount - 1, Int((frac * Double(visualTickCount - 1)).rounded())))
    }

    private var counterLabel: String {
        if isChapterTickScope {
            if let ch = hoverTargetChapter {
                return "\(ch + 1)/\(totalItemsInScope)"
            }
            return "\(totalItemsInScope) caps"
        }
        if let hp = hoverTargetPage {
            let local = max(1, min(totalItemsInScope, hp - pageRange.lowerBound + 1))
            return "\(local)/\(totalItemsInScope)"
        }
        if vm.viewLevel == .chapterSheet {
            return "\(totalItemsInScope) pp"
        }
        return "\(activeIndexInScope + 1)/\(totalItemsInScope)"
    }

    private var pillVisible: Bool {
        vm.isOverview || vm.isBottomChromeVisible || vm.isZoomPillVisible || vm.showZoomMenu || pillHovered || isDragging
    }

    private var showingHoverCard: Bool {
        !vm.showZoomMenu && !vm.showSearch && (hoverTargetPage != nil || hoverTargetChapter != nil)
    }

    private var zoomLabel: String {
        let z = vm.telemetry.zoomPercent
        return z < 10 ? String(format: "%.1f%%", z) : String(format: "%.0f%%", z)
    }

    private var tickSpacing: CGFloat {
        visualTickCount <= 14 ? 8.5 : (visualTickCount <= 24 ? 6.5 : 5.0)
    }

    private var desiredRailWidth: CGFloat {
        let n = CGFloat(max(1, visualTickCount))
        let tickW: CGFloat = 2.6
        let natural = max(44, n * tickW + max(0, n - 1) * tickSpacing + 16)
        return min(natural, maxRailWidth)
    }

    var body: some View {
        ZStack(alignment: .bottom) {
            // Floating Zoom Menu popover above the right end of the pill.
            if vm.showZoomMenu {
                HStack {
                    Spacer()
                    ZoomPresetPopoverView(vm: vm, renderer: renderer)
                }
                .frame(maxWidth: desiredRailWidth + 270)
                .padding(.bottom, 54)
                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomTrailing)))
            }

            // Floating GPU Contact-Sheet Loupe Card directly above the hovered tick!
            if showingHoverCard, let store = store {
                HoverLoupePreviewCard(
                    store: store,
                    vm: vm,
                    pageIndex: hoverTargetPage,
                    chapterIndex: hoverTargetChapter,
                    pageRange: pageRange
                )
                .offset(x: clampedPreviewOffsetX(), y: -56)
                .allowsHitTesting(false)
                .transition(.opacity.combined(with: .scale(scale: 0.95, anchor: .bottom)))
            }

            // Unified Dark Graphite Contact-Sheet Pill
            HStack(spacing: 0) {
                // Previous button
                Button {
                    if isChapterTickScope {
                        vm.prevChapter()
                    } else {
                        vm.prevPage()
                    }
                } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 28, height: 32)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(isChapterTickScope ? "Previous chapter ([)" : "Previous page (←)")

                // Discrete Vertical Tick Filmstrip
                tickRailView
                    .frame(width: desiredRailWidth, height: 34)
                    .background(
                        GeometryReader { rg in
                            Color.clear
                                .onAppear { railMidXInPill = rg.frame(in: .named("contactPillSpace")).midX }
                                .onChange(of: rg.frame(in: .named("contactPillSpace")).midX) { _, nx in railMidXInPill = nx }
                        }
                    )

                // Counter (`3/11` or `11 pp` or `50 caps`)
                Text(counterLabel)
                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
                    .frame(minWidth: 48)
                    .padding(.leading, 4)

                // Next button
                Button {
                    if isChapterTickScope {
                        vm.nextChapter()
                    } else {
                        vm.nextPage()
                    }
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 28, height: 32)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(isChapterTickScope ? "Next chapter (])" : "Next page (→)")

                if !isCompactLayout {
                    Rectangle()
                        .fill(ContactSheetStyle.divider)
                        .frame(width: 0.7, height: 18)
                        .padding(.horizontal, 6)

                    // Spread mode toggle (1-page / 2-page spread)
                    PillIconButton(
                        systemName: "rectangle.split.2x1",
                        active: vm.isSpreadMode,
                        helpText: vm.isSpreadMode ? "Single page (1)" : "2-page spread (2)"
                    ) {
                        vm.toggleSpreadMode()
                    }

                    // Fit Chapter Contact Sheet toggle (mirrors Taiyo's ↗↙ button)
                    PillIconButton(
                        systemName: "arrow.up.left.and.arrow.down.right",
                        active: vm.viewLevel == .reading,
                        helpText: vm.viewLevel == .chapterSheet ? "Return to reading (Tab)" : "Chapter contact sheet (Tab)"
                    ) {
                        vm.toggleChapterContactSheet()
                    }
                    .padding(.leading, 2)
                }

                Rectangle()
                    .fill(ContactSheetStyle.divider)
                    .frame(width: 0.7, height: 18)
                    .padding(.horizontal, 6)

                // Integrated Zoom readout + preset popover trigger
                Button {
                    vm.showSearch = false
                    vm.showChapterPicker = false
                    vm.showEInkLab = false
                    vm.showZoomMenu.toggle()
                } label: {
                    HStack(spacing: 4) {
                        Text(zoomLabel)
                            .font(.system(size: 12, weight: .semibold, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .frame(minWidth: 38, alignment: .trailing)
                        Image(systemName: vm.showZoomMenu ? "chevron.down" : "chevron.up")
                            .font(.system(size: 8.5, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                    }
                    .padding(.horizontal, 8)
                    .frame(height: 28)
                    .background(
                        Capsule()
                            .fill(vm.showZoomMenu ? ContactSheetStyle.activeFill : Color.clear)
                    )
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("Zoom presets")
            }
            .padding(.horizontal, 10)
            .frame(height: 44)
            .background(
                GeometryReader { pg in
                    Capsule()
                        .fill(ContactSheetStyle.pillFill(dark: vm.darkMode))
                        .onAppear { pillTotalWidth = pg.size.width }
                        .onChange(of: pg.size.width) { _, nw in pillTotalWidth = nw }
                }
            )
            .overlay(
                Capsule()
                    .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
            )
            .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 22, y: 8)
            .coordinateSpace(name: "contactPillSpace")
            .onHover { inside in
                pillHovered = inside
                if inside {
                    vm.revealBottomChrome(autoHide: false)
                } else if !isDragging && !vm.showZoomMenu {
                    vm.revealBottomChrome(autoHide: true)
                }
            }
        }
        .opacity(pillVisible ? 1.0 : 0.0)
        .offset(y: pillVisible ? 0 : 10)
        .animation(.easeOut(duration: 0.18), value: pillVisible)
        .animation(.easeOut(duration: 0.14), value: showingHoverCard)
        .animation(.easeOut(duration: 0.15), value: vm.showZoomMenu)
    }

    private var tickRailView: some View {
        GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let count = visualTickCount
            let focusedSlot = hoverSlot ?? activeSlot

            HStack(spacing: tickSpacing) {
                ForEach(0..<count, id: \.self) { slot in
                    let dist = abs(slot - focusedSlot)
                    let isFocused = (slot == focusedSlot)
                    let tickH: CGFloat = isFocused ? 22 : (dist == 1 ? 16.5 : (dist == 2 ? 13.5 : 11.0))
                    let tickW: CGFloat = isFocused ? 3.0 : 2.4

                    Capsule()
                        .fill(tickColor(forSlot: slot, isFocused: isFocused))
                        .frame(width: tickW, height: tickH)
                        .animation(.spring(response: 0.18, dampingFraction: 0.78), value: focusedSlot)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .onAppear { railWidth = w }
            .onChange(of: w) { _, newW in railWidth = newW }
            .onContinuousHover { phase in
                switch phase {
                case .active(let loc):
                    updateHover(x: loc.x, width: w)
                case .ended:
                    if !isDragging {
                        clearHover()
                    }
                }
            }
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { val in
                        if !isDragging {
                            isDragging = true
                            vm.beginScrub()
                        }
                        updateHover(x: val.location.x, width: w)
                        if isChapterTickScope, let chIdx = hoverTargetChapter {
                            vm.renderer?.fitChapter(chIdx, animated: true)
                        } else if let pi = hoverTargetPage {
                            vm.scrubToPage(pi)
                        }
                    }
                    .onEnded { val in
                        let dragDist = abs(val.translation.width)
                        updateHover(x: val.location.x, width: w)
                        if dragDist < 4 {
                            if isChapterTickScope, let chIdx = hoverTargetChapter {
                                vm.fitChapter(chIdx)
                            } else if let pi = hoverTargetPage {
                                vm.jumpToPage(pi)
                            }
                        }
                        isDragging = false
                        if !pillHovered {
                            clearHover()
                        }
                    }
            )
        }
    }

    private func updateHover(x: CGFloat, width: CGFloat) {
        let pad: CGFloat = 8
        let usable = max(width - pad * 2, 1)
        let frac = max(0, min(1, (x - pad) / usable))
        let slot = visualTickCount > 1
            ? max(0, min(visualTickCount - 1, Int((frac * CGFloat(visualTickCount - 1)).rounded())))
            : 0
        hoverSlot = slot
        hoverAnchorX = x - width * 0.5

        if isChapterTickScope {
            let chIdx = totalItemsInScope > 1
                ? max(0, min(totalItemsInScope - 1, Int((frac * CGFloat(totalItemsInScope - 1)).rounded())))
                : 0
            hoverTargetChapter = chIdx
            hoverTargetPage = nil
            if let ch = store?.chapters[chIdx] {
                vm.setPreviewHoverPage(ch.firstPage)
            }
        } else {
            let localIdx = totalItemsInScope > 1
                ? max(0, min(totalItemsInScope - 1, Int((frac * CGFloat(totalItemsInScope - 1)).rounded())))
                : 0
            let pageIdx = pageRange.lowerBound + localIdx
            hoverTargetPage = pageIdx
            hoverTargetChapter = nil
            vm.setPreviewHoverPage(pageIdx)
        }
    }

    private func clearHover() {
        hoverSlot = nil
        hoverTargetPage = nil
        hoverTargetChapter = nil
        vm.setPreviewHoverPage(nil)
    }

    private func clampedPreviewOffsetX() -> CGFloat {
        // Exact center of hovered tick relative to the pill's horizontal center.
        let pillCenterX = pillTotalWidth * 0.5
        let railShift = (railMidXInPill > 0 && pillTotalWidth > 0) ? (railMidXInPill - pillCenterX) : -78
        let raw = railShift + hoverAnchorX
        let limit = max(160, pillTotalWidth * 0.52)
        return max(-limit, min(limit, raw))
    }

    private func tickColor(forSlot slot: Int, isFocused: Bool) -> Color {
        if isFocused {
            return Color.white
        }
        guard let store = store else { return Color.white.opacity(0.32) }

        if isChapterTickScope {
            let lo = (slot * totalItemsInScope) / max(1, visualTickCount)
            let hi = max(lo + 1, ((slot + 1) * totalItemsInScope) / max(1, visualTickCount))
            var hasSearchHit = false
            var hasAnnotation = false
            var hasFigures = false
            for ci in lo..<min(hi, store.chapters.count) {
                let ch = store.chapters[ci]
                if !vm.activeSearchHitPages.isEmpty {
                    for p in ch.firstPage..<(ch.firstPage + ch.pageCount) {
                        if vm.activeSearchHitPages.contains(p) { hasSearchHit = true; break }
                    }
                }
                if !vm.annotatedPages.isEmpty {
                    for p in ch.firstPage..<(ch.firstPage + ch.pageCount) {
                        if vm.annotatedPages.contains(p) { hasAnnotation = true; break }
                    }
                }
                if store.chapterFigureCount(ci) > 0 { hasFigures = true }
            }
            if hasSearchHit { return ContactSheetStyle.accentOrange }
            if hasAnnotation { return ContactSheetStyle.accentAmber }
            if hasFigures { return ContactSheetStyle.accentMint.opacity(0.82) }
            return Color.white.opacity(0.34)
        } else {
            let count = pageRange.count
            let lo = pageRange.lowerBound + (slot * count) / max(1, visualTickCount)
            let hi = min(pageRange.upperBound, pageRange.lowerBound + max((slot * count) / max(1, visualTickCount) + 1, ((slot + 1) * count) / max(1, visualTickCount)))
            var hasSearchHit = false
            var hasAnnotation = false
            var hasRaster = false
            var isVisited = false
            for pi in lo..<hi {
                if vm.activeSearchHitPages.contains(pi) { hasSearchHit = true }
                if vm.annotatedPages.contains(pi) { hasAnnotation = true }
                if (store.pages[pi].flags & PAGE_FLAG_HAS_RASTER) != 0 { hasRaster = true }
                if vm.visitedPages.contains(pi) { isVisited = true }
            }
            if hasSearchHit { return ContactSheetStyle.accentOrange }
            if hasAnnotation { return ContactSheetStyle.accentAmber }
            if hasRaster { return ContactSheetStyle.accentMint.opacity(0.88) }
            if isVisited { return Color.white.opacity(0.58) }
            return Color.white.opacity(0.32)
        }
    }
}

// ---------------------------------------------------------------------------
// Floating Loupe Preview Card (Anchored Above Hovered Tick)
// ---------------------------------------------------------------------------

private struct HoverLoupePreviewCard: View {
    let store: BoardStore
    @ObservedObject var vm: BoardViewModel
    let pageIndex: Int?
    let chapterIndex: Int?
    let pageRange: Range<Int>

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let pi = pageIndex, pi >= 0, pi < store.pages.count {
                let p = store.pages[pi]
                let hasRaster = (p.flags & PAGE_FLAG_HAS_RASTER) != 0
                let isSearchHit = vm.activeSearchHitPages.contains(pi)
                let isChapterStart = (p.flags & PAGE_FLAG_CHAPTER_START) != 0
                let localIdx = max(1, pi - pageRange.lowerBound + 1)
                let title = store.pagePreviewTitle(for: pi)

                LivePageThumbnailView(
                    pageIndex: pi,
                    darkMode: vm.darkMode,
                    previewRenderer: vm.previewRenderer,
                    refreshToken: vm.previewUpgradeTick
                )
                .frame(width: 196, height: 248)

                VStack(alignment: .leading, spacing: 2.5) {
                    HStack(spacing: 6) {
                        Text("p. \(pi + 1)")
                            .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textPrimary)

                        Text("\(localIdx)/\(max(1, pageRange.count))")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textSecondary)

                        Spacer()

                        if isSearchHit {
                            badge("Match", color: ContactSheetStyle.accentOrange)
                        } else if hasRaster {
                            badge("Figura", color: ContactSheetStyle.accentMint)
                        } else if isChapterStart {
                            badge("Inicio", color: ContactSheetStyle.accentAmber)
                        }
                    }

                    if !title.isEmpty {
                        Text(title)
                            .font(.system(size: 11))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                .padding(.horizontal, 2)
            } else if let ci = chapterIndex, ci >= 0, ci < store.chapters.count {
                let ch = store.chapters[ci]
                let figs = store.chapterFigureCount(ci)

                LiveChapterThumbnailView(
                    chapterIndex: ci,
                    darkMode: vm.darkMode,
                    previewRenderer: vm.previewRenderer
                )
                .frame(width: 212, height: 132)

                VStack(alignment: .leading, spacing: 2.5) {
                    Text(ch.title)
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        Text("\(ch.pageCount) págs · p. \(ch.firstPage + 1)")
                            .font(.system(size: 11))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                        Spacer()
                        if figs > 0 {
                            badge("\(figs) fig", color: ContactSheetStyle.accentMint)
                        }
                    }
                }
                .padding(.horizontal, 2)
            }
        }
        .padding(10)
        .frame(width: pageIndex != nil ? 216 : 232)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 26, y: 10)
    }

    private func badge(_ text: String, color: Color) -> some View {
        Text(text)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 1.5)
            .background(color.opacity(0.18), in: Capsule())
    }
}

// ---------------------------------------------------------------------------
// Integrated Zoom Preset Menu Popover (Above Right Side of Bottom Pill)
// ---------------------------------------------------------------------------

private struct ZoomPresetPopoverView: View {
    @ObservedObject var vm: BoardViewModel
    let renderer: BoardMetalRenderer

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 4) {
                Button {
                    renderer.zoomAroundCenter(factor: 1.0 / 1.30)
                } label: {
                    Image(systemName: "minus")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .frame(maxWidth: .infinity, minHeight: 26)
                        .background(ContactSheetStyle.hoverFill, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)

                Button {
                    renderer.zoomAroundCenter(factor: 1.30)
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .frame(maxWidth: .infinity, minHeight: 26)
                        .background(ContactSheetStyle.hoverFill, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)
            }
            .padding(.bottom, 4)

            menuRow("Fit Page", shortcut: "1", active: vm.viewLevel == .reading && !vm.isSpreadMode) {
                vm.setSinglePageMode()
            }
            menuRow("2-Page Spread", shortcut: "2", active: vm.viewLevel == .reading && vm.isSpreadMode) {
                vm.setSpreadMode()
            }
            menuRow("Chapter Sheet", shortcut: "Tab", active: vm.viewLevel == .chapterSheet) {
                vm.fitChapter()
            }
            menuRow("Whole Book", shortcut: "0", active: vm.viewLevel == .wholeBook) {
                vm.fitWholeBoard()
            }

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(height: 0.5)
                .padding(.vertical, 4)

            menuRow("100%", shortcut: nil, active: false) { vm.setZoomPreset(1.0) }
            menuRow("150%", shortcut: nil, active: false) { vm.setZoomPreset(1.5) }
            menuRow("250%", shortcut: nil, active: false) { vm.setZoomPreset(2.5) }
        }
        .padding(8)
        .frame(width: 176)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 22, y: 8)
    }

    private func menuRow(_ title: String, shortcut: String?, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack {
                Text(title)
                    .font(.system(size: 12, weight: active ? .semibold : .regular))
                    .foregroundStyle(active ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                Spacer()
                if let sc = shortcut {
                    Text(sc)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(active ? ContactSheetStyle.activeFill : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
