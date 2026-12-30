import AppKit
import SwiftUI
import UniformTypeIdentifiers

// ---------------------------------------------------------------------------
// Shared Chrome Metrics & Library Visual Palette
// Paper with shadow = content; floating graphite = instrument.
// ---------------------------------------------------------------------------

enum HojaChromeMetrics {
    static let sheetLeadingInset: CGFloat = 10
    static let sheetTopInset: CGFloat = 46
    static let sheetBottomInset: CGFloat = 10
}

struct LibraryPalette {
    let dark: Bool
    let sidebar: SidebarPaperPalette

    init(dark: Bool) {
        self.dark = dark
        self.sidebar = SidebarPaperPalette(dark: dark)
    }

    /// Exact match to EmptyDeskView / Metal desk background.
    var desk: Color {
        dark
            ? Color(red: 0.086, green: 0.086, blue: 0.090)
            : Color(red: 0.919, green: 0.915, blue: 0.899)
    }

    var deskDot: Color {
        dark ? Color.white.opacity(0.055) : Color.black.opacity(0.065)
    }

    var paper: Color { sidebar.paper }
    var anchorFill: Color { sidebar.anchorFill }
    var hairline: Color { sidebar.hairline }
    var divider: Color { sidebar.divider }
    var hoverFill: Color { sidebar.hoverFill }
    var selectedFill: Color { sidebar.selectedFill }
    var inputFill: Color { sidebar.inputFill }
    var textPrimary: Color { sidebar.textPrimary }
    var textSecondary: Color { sidebar.textSecondary }
    var textTertiary: Color { sidebar.textTertiary }
    var coverMat: Color { sidebar.coverMat }
    var coverStroke: Color { sidebar.coverStroke }
    var accent: Color { ContactSheetStyle.accentOrange }
    var mint: Color { ContactSheetStyle.accentMint }
    var amber: Color { ContactSheetStyle.accentAmber }
    /// Exact H3 "Wash Cálido" highlight shared with Index (`OutlineChrome.swift`).
    var activeAccentInk: Color { sidebar.activeAccentInk }
    var activeWarmWash: Color { sidebar.activeWarmWash }

    var sheetShadow: Color {
        Color.black.opacity(dark ? 0.54 : 0.16)
    }

    var cardShadow: Color {
        Color.black.opacity(dark ? 0.45 : 0.11)
    }
}

// ---------------------------------------------------------------------------
// Drag & Drop Helper (Finder Files + In-Process Opaque Session Tokens)
// Never exports file paths as plain text and never trusts external text drops.
// ---------------------------------------------------------------------------

private final class LibraryDragSessionRegistry {
    static let shared = LibraryDragSessionRegistry()
    private static let prefix = "hoja.drag.session.v1:"
    private static let maxSessions = 16
    private static let maxDocIDsPerDrag = 500

    private let lock = NSLock()
    private var sessions: [String: [String]] = [:]
    private var order: [String] = []

    func register(docIDs: [String]) -> String {
        var seen = Set<String>()
        var unique: [String] = []
        unique.reserveCapacity(min(docIDs.count, Self.maxDocIDsPerDrag))
        for id in docIDs {
            if seen.insert(id).inserted {
                unique.append(id)
                if unique.count >= Self.maxDocIDsPerDrag { break }
            }
        }
        let token = Self.prefix + UUID().uuidString
        lock.lock()
        sessions[token] = unique
        order.append(token)
        while order.count > Self.maxSessions {
            let evict = order.removeFirst()
            sessions.removeValue(forKey: evict)
        }
        lock.unlock()
        return token
    }

    func resolve(rawToken: String) -> [String]? {
        guard rawToken.utf8.count <= 128, rawToken.hasPrefix(Self.prefix) else {
            return nil
        }
        lock.lock()
        defer { lock.unlock() }
        return sessions[rawToken]
    }
}

private enum LibraryDropHelper {
    static let dragType = UTType(exportedAs: "run.crafter.hoja.library-drag-token", conformingTo: .data)
    static let acceptedTypes: [UTType] = [.fileURL, dragType]
    private static let maxProvidersPerDrop = 64

    static func makeProvider(docIDs: [String]) -> NSItemProvider {
        let token = LibraryDragSessionRegistry.shared.register(docIDs: docIDs)
        let provider = NSItemProvider()
        let tokenData = Data(token.utf8)
        provider.registerDataRepresentation(forTypeIdentifier: dragType.identifier, visibility: .ownProcess) { completion in
            completion(tokenData, nil)
            return nil
        }
        return provider
    }

    static func handleDrop(
        providers: [NSItemProvider],
        onFiles: @escaping ([URL]) -> Void,
        onInternalDocs: @escaping ([String]) -> Void
    ) -> Bool {
        let bounded = Array(providers.prefix(maxProvidersPerDrop))
        var handled = false
        var collectedURLs: [URL] = []
        var collectedDocIDs: [String] = []
        let group = DispatchGroup()
        let lock = NSLock()

        for provider in bounded {
            if provider.hasItemConformingToTypeIdentifier(dragType.identifier) {
                handled = true
                group.enter()
                provider.loadDataRepresentation(forTypeIdentifier: dragType.identifier) { data, _ in
                    defer { group.leave() }
                    guard let data = data,
                          data.count <= 128,
                          let token = String(data: data, encoding: .utf8),
                          let resolvedIDs = LibraryDragSessionRegistry.shared.resolve(rawToken: token),
                          !resolvedIDs.isEmpty else {
                        return
                    }
                    lock.lock()
                    collectedDocIDs.append(contentsOf: resolvedIDs)
                    lock.unlock()
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                handled = true
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                    defer { group.leave() }
                    var resolved: URL? = nil
                    if let data = item as? Data, data.count <= 8192 {
                        resolved = URL(dataRepresentation: data, relativeTo: nil)
                    } else if let url = item as? URL {
                        resolved = url
                    } else if let str = item as? String, str.utf8.count <= 8192 {
                        resolved = URL(string: str)
                    }
                    if let url = resolved, WorkspaceStore.isReadableRegularFile(url) {
                        let ext = url.pathExtension.lowercased()
                        if ext == "pdf" || ext == "epub" || ext == "hoja-board" {
                            lock.lock()
                            collectedURLs.append(url)
                            lock.unlock()
                        }
                    }
                }
            }
        }

        group.notify(queue: .main) {
            lock.lock()
            let urls = collectedURLs
            var seen = Set<String>()
            let ids = collectedDocIDs.filter { seen.insert($0).inserted }.prefix(500)
            lock.unlock()
            if !urls.isEmpty {
                onFiles(urls)
            }
            if !ids.isEmpty {
                onInternalDocs(Array(ids))
            }
        }
        return handled
    }
}

// ---------------------------------------------------------------------------
// Subtle Procedural Dot-Grid Desk Backdrop (Static Canvas, Zero GPU Spin)
// ---------------------------------------------------------------------------

private struct LibraryDeskBackdrop: View {
    let palette: LibraryPalette

    var body: some View {
        ZStack {
            palette.desk
            Canvas(opaque: false, colorMode: .linear, rendersAsynchronously: true) { ctx, size in
                let step: CGFloat = 22.0
                let dotR: CGFloat = 0.85
                var path = Path()
                var y: CGFloat = 11.0
                while y < size.height {
                    var x: CGFloat = 11.0
                    while x < size.width {
                        path.addEllipse(in: CGRect(x: x - dotR, y: y - dotR, width: dotR * 2, height: dotR * 2))
                        x += step
                    }
                    y += step
                }
                ctx.fill(path, with: .color(palette.deskDot))
            }
        }
        .ignoresSafeArea()
    }
}

// ---------------------------------------------------------------------------
// High-Resolution Card Cover View (Observes ONLY coverStore.cards)
// ---------------------------------------------------------------------------

private struct LibraryCardCoverView: View {
    let row: LibraryRow
    @ObservedObject var cardCovers: CardCoverCache
    let coverStore: CoverStore
    let darkMode: Bool
    let palette: LibraryPalette
    @State private var interestToken = UUID()

    private var image: NSImage? {
        cardCovers.image(for: row.coverRevisionKey, darkMode: darkMode)
    }

    var body: some View {
        GeometryReader { geo in
            let boxW = max(1, geo.size.width)
            let boxH = max(1, geo.size.height)

            ZStack(alignment: .bottom) {
                if let img = image {
                    let fitted = fittedSize(for: img.size, in: CGSize(width: boxW, height: boxH))
                    ZStack(alignment: .bottom) {
                        Image(nsImage: img)
                            .resizable()
                            .interpolation(.high)
                            .frame(width: fitted.width, height: fitted.height)
                            .clipShape(RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                                    .strokeBorder(palette.coverStroke, lineWidth: 0.55)
                            )
                            .overlay(alignment: .bottom) {
                                if row.isStarted, let frac = row.progressFraction {
                                    ZStack(alignment: .leading) {
                                        Rectangle()
                                            .fill(palette.dark ? Color.black.opacity(0.35) : Color.black.opacity(0.08))
                                        Rectangle()
                                            .fill(palette.accent)
                                            .frame(width: max(4, fitted.width * CGFloat(frac)))
                                    }
                                    .frame(height: 2.5)
                                    .clipShape(RoundedRectangle(cornerRadius: 1, style: .continuous))
                                }
                            }
                            .shadow(color: palette.cardShadow, radius: darkMode ? 8 : 6, y: 3)
                    }
                    .frame(width: boxW, height: boxH, alignment: .bottom)
                } else {
                    // Editorial title-page paper placeholder (no fake skeleton lines).
                    let placeW = min(boxW, boxH * 0.75)
                    let placeH = min(boxH, placeW / 0.75)
                    ZStack(alignment: .bottom) {
                        RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                            .fill(palette.paper)
                            .frame(width: placeW, height: placeH)
                            .overlay(
                                VStack(spacing: 8) {
                                    Text(row.formatLabel)
                                        .font(.system(size: 9, weight: .semibold, design: .monospaced))
                                        .tracking(0.8)
                                        .foregroundStyle(palette.textTertiary)
                                    Text(row.title)
                                        .font(.system(size: 13, weight: .semibold, design: .serif))
                                        .foregroundStyle(palette.textPrimary)
                                        .multilineTextAlignment(.center)
                                        .lineLimit(4)
                                        .padding(.horizontal, 14)
                                }
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                                    .strokeBorder(palette.coverStroke, lineWidth: 0.6)
                            )
                            .overlay(alignment: .bottom) {
                                if row.isStarted, let frac = row.progressFraction {
                                    ZStack(alignment: .leading) {
                                        Rectangle().fill(palette.divider)
                                        Rectangle()
                                            .fill(palette.accent)
                                            .frame(width: max(4, placeW * CGFloat(frac)))
                                    }
                                    .frame(height: 2.5)
                                }
                            }
                            .shadow(color: palette.cardShadow, radius: darkMode ? 8 : 6, y: 3)
                    }
                    .frame(width: boxW, height: boxH, alignment: .bottom)
                }
            }
            .opacity(row.isAvailable ? 1.0 : 0.55)
            .saturation(row.isAvailable ? 1.0 : 0.0)
        }
        .aspectRatio(0.75, contentMode: .fit)
        .task(id: "\(row.coverRevisionKey)-\(darkMode)-\(cardCovers.evictionEpoch)") {
            coverStore.requestCardCover(for: row.doc, darkMode: darkMode, token: interestToken)
        }
        .onDisappear {
            coverStore.releaseCardCover(docID: row.id, token: interestToken)
        }
    }

    private func fittedSize(for imgSize: NSSize, in box: CGSize) -> CGSize {
        let iw = max(1, imgSize.width)
        let ih = max(1, imgSize.height)
        let scale = min(box.width / iw, box.height / ih)
        return CGSize(width: max(20, (iw * scale).rounded()), height: max(20, (ih * scale).rounded()))
    }
}

// ---------------------------------------------------------------------------
// Root Library Home View
// ---------------------------------------------------------------------------

struct LibraryHomeView: View {
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore

    @State private var renamingTagKey: String? = nil
    @State private var renameTagDraft: String = ""
    @State private var confirmDeleteTag: TagCountItem? = nil
    @State private var renameDocDraft: String = ""
    @State private var isDropTargetedMain: Bool = false

    @FocusState private var searchFocused: Bool

    private var palette: LibraryPalette { LibraryPalette(dark: model.darkMode) }

    private var sidebarSheetWidth: CGFloat {
        CGFloat(min(max(workspaceStore.prefs.sidebarWidth, WorkspaceStore.minSidebarWidth), WorkspaceStore.maxSidebarWidth))
    }

    var body: some View {
        let p = palette
        let sheetW = sidebarSheetWidth

        GeometryReader { geo in
            let winW = geo.size.width
            let winH = geo.size.height
            let sidebarVisible = !model.isSidebarCollapsed
            let leftEdge: CGFloat = sidebarVisible ? (HojaChromeMetrics.sheetLeadingInset + sheetW + 16) : 0
            let inspectorW: CGFloat = (model.inspectorDocIDs != nil && winW >= 820) ? 304 : 0
            let contentW = max(240, winW - leftEdge - (inspectorW > 0 ? inspectorW + 14 : 0))

            ZStack(alignment: .topLeading) {
                LibraryDeskBackdrop(palette: p)

                // Top 46 pt Toolbar Lane with pixel-identical TopLeftNavPillView ([Library | Sidebar]) next to traffic lights.
                LibraryToolbarView(
                    model: model,
                    palette: p,
                    leadingOffset: leftEdge,
                    sidebarVisible: sidebarVisible,
                    windowWidth: winW,
                    searchFocused: $searchFocused
                )
                .frame(width: winW, height: HojaChromeMetrics.sheetTopInset)

                // Left Floating Paper Sheet (matches reader "Hoja índice" geometry, slides cleanly on ⌘B).
                LibrarySidebarSheetView(
                    model: model,
                    workspaceStore: workspaceStore,
                    palette: p,
                    onRequestRenameTag: { item in
                        renamingTagKey = item.key
                        renameTagDraft = item.display
                    },
                    onRequestDeleteTag: { item in
                        confirmDeleteTag = item
                    }
                )
                .frame(
                    width: sheetW,
                    height: max(120, winH - HojaChromeMetrics.sheetTopInset - HojaChromeMetrics.sheetBottomInset)
                )
                .background(p.paper)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(p.hairline, lineWidth: 0.6)
                )
                .shadow(
                    color: p.sheetShadow,
                    radius: p.dark ? 18 : 14,
                    y: p.dark ? 7 : 5
                )
                .offset(
                    x: sidebarVisible ? HojaChromeMetrics.sheetLeadingInset : -(sheetW + 24),
                    y: HojaChromeMetrics.sheetTopInset
                )
                .opacity(sidebarVisible ? 1.0 : 0.0)
                .allowsHitTesting(sidebarVisible)

                // Main Content Area + Bottom Status Bar
                VStack(spacing: 0) {
                    if model.isPersistenceReadOnly {
                        HStack(spacing: 8) {
                            Image(systemName: "lock.fill")
                                .font(.system(size: 10.5, weight: .semibold))
                            Text("Library is read-only: workspaces.json couldn't be loaded safely. Original file preserved.")
                                .font(.system(size: 11.5, weight: .medium))
                            Spacer()
                        }
                        .foregroundStyle(p.dark ? Color.black : Color(red: 0.25, green: 0.16, blue: 0.02))
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(p.amber.opacity(0.92), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .padding(.horizontal, 20)
                        .padding(.top, 8)
                    }

                    ZStack {
                        if model.allDocumentCount == 0 {
                            emptyLibraryState(palette: p)
                        } else if model.rows.isEmpty {
                            emptyFilteredState(palette: p)
                        } else if model.viewMode == .grid {
                            LibraryGridContentView(
                                model: model,
                                workspaceStore: workspaceStore,
                                coverStore: coverStore,
                                palette: p,
                                availableWidth: contentW,
                                onBeginRenameDoc: { row in
                                    model.renamingDocID = row.id
                                    renameDocDraft = row.title
                                }
                            )
                        } else {
                            LibraryListContentView(
                                model: model,
                                workspaceStore: workspaceStore,
                                coverStore: coverStore,
                                palette: p,
                                onBeginRenameDoc: { row in
                                    model.renamingDocID = row.id
                                    renameDocDraft = row.title
                                }
                            )
                        }

                        if isDropTargetedMain {
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(p.accent, style: StrokeStyle(lineWidth: 2, dash: [7, 5]))
                                .background(
                                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                                        .fill(p.accent.opacity(0.06))
                                )
                                .padding(14)
                                .allowsHitTesting(false)
                        }

                        // Transient Graphite Toast Pill
                        if let toast = model.toastMessage {
                            VStack {
                                Spacer()
                                Text(toast)
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(ContactSheetStyle.textPrimary)
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 7)
                                    .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                                    .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                                    .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 14, y: 5)
                                    .padding(.bottom, 12)
                            }
                            .transition(.opacity.combined(with: .move(edge: .bottom)))
                            .allowsHitTesting(false)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .onDrop(of: LibraryDropHelper.acceptedTypes, isTargeted: $isDropTargetedMain) { providers in
                        guard !model.isPersistenceReadOnly else { return false }
                        let targetWS: String?
                        if case .workspace(let wsID) = model.query.scope {
                            targetWS = wsID
                        } else {
                            targetWS = nil
                        }
                        let activeTags = model.query.tagKeys
                        return LibraryDropHelper.handleDrop(
                            providers: providers,
                            onFiles: { urls in
                                model.onImportDroppedURLs?(urls, targetWS, activeTags)
                            },
                            onInternalDocs: { _ in }
                        )
                    }

                    LibraryStatusBarView(
                        hoverState: model.hoverState,
                        shownCount: model.rows.count,
                        totalCount: model.allDocumentCount,
                        tagCount: model.tagCounts.count,
                        selectedCount: model.selectedIDs.count,
                        indexingText: model.indexingStatusText,
                        palette: p
                    )
                }
                .frame(width: contentW, height: max(120, winH - HojaChromeMetrics.sheetTopInset))
                .offset(x: leftEdge, y: HojaChromeMetrics.sheetTopInset)

                // Floating Right-Side Paper Inspector Sheet (Tags + Workspaces + Metadata)
                if let inspIDs = model.inspectorDocIDs, !inspIDs.isEmpty {
                    let effW: CGFloat = min(304, max(260, winW - 40))
                    LibraryInspectorSheetView(
                        docIDs: inspIDs,
                        model: model,
                        workspaceStore: workspaceStore,
                        coverStore: coverStore,
                        palette: p
                    )
                    .frame(
                        width: effW,
                        height: max(180, winH - HojaChromeMetrics.sheetTopInset - HojaChromeMetrics.sheetBottomInset)
                    )
                    .background(p.paper)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(p.hairline, lineWidth: 0.6)
                    )
                    .shadow(
                        color: p.sheetShadow,
                        radius: p.dark ? 18 : 14,
                        y: p.dark ? 7 : 5
                    )
                    .offset(x: winW - effW - HojaChromeMetrics.sheetLeadingInset, y: HojaChromeMetrics.sheetTopInset)
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.20), value: model.isSidebarCollapsed)
            .animation(.easeOut(duration: 0.16), value: model.inspectorDocIDs != nil)
            .animation(.easeOut(duration: 0.16), value: model.toastMessage)
        }
        .preferredColorScheme(model.darkMode ? .dark : .light)
        .onChange(of: searchFocused) { _, focused in
            model.isSearchFieldFocused = focused
        }
        .onChange(of: model.focusSearchTick) { _, _ in
            DispatchQueue.main.async { searchFocused = true }
        }
        .alert(
            "Remove from Library?",
            isPresented: Binding(
                get: { (model.confirmRemoveDocIDs?.isEmpty == false) },
                set: { if !$0 { model.confirmRemoveDocIDs = nil } }
            )
        ) {
            Button("Cancel", role: .cancel) {
                model.confirmRemoveDocIDs = nil
            }
            Button("Remove", role: .destructive) {
                if let ids = model.confirmRemoveDocIDs {
                    for id in ids {
                        workspaceStore.removeDocumentFromLibrary(id: id)
                    }
                    model.confirmRemoveDocIDs = nil
                    model.recomputeNow()
                    model.showToast(ids.count == 1 ? "Removed from library" : "Removed \(ids.count) documents")
                }
            }
        } message: {
            let count = model.confirmRemoveDocIDs?.count ?? 0
            Text(count == 1
                ? "This removes the document from Hoja's library. Your original file on disk will not be deleted."
                : "This removes \(count) documents from Hoja's library. Your original files on disk will not be deleted.")
        }
        .alert(
            "Delete Tag?",
            isPresented: Binding(
                get: { confirmDeleteTag != nil },
                set: { if !$0 { confirmDeleteTag = nil } }
            )
        ) {
            Button("Cancel", role: .cancel) {
                confirmDeleteTag = nil
            }
            Button("Delete", role: .destructive) {
                if let tag = confirmDeleteTag {
                    workspaceStore.deleteTag(key: tag.key)
                    model.removeTagFilter(key: tag.key)
                    confirmDeleteTag = nil
                    model.recomputeNow()
                    model.showToast("Deleted tag #\(tag.display)")
                }
            }
        } message: {
            if let tag = confirmDeleteTag {
                Text("Remove #\(tag.display) from \(tag.count) \(tag.count == 1 ? "document" : "documents")?")
            }
        }
        .sheet(
            isPresented: Binding(
                get: { renamingTagKey != nil },
                set: { if !$0 { renamingTagKey = nil } }
            )
        ) {
            RenameSheetView(
                title: "Rename Tag",
                subtitle: "If another tag already uses this name, both tags will merge.",
                placeholder: "Tag name…",
                text: $renameTagDraft,
                palette: p,
                onCancel: { renamingTagKey = nil },
                onCommit: { newName in
                    if let oldKey = renamingTagKey,
                       let norm = WorkspaceStore.normalizeTag(newName) {
                        let newKey = WorkspaceStore.tagKey(norm)
                        workspaceStore.renameTag(fromKey: oldKey, to: norm)
                        if let idx = model.query.tagKeys.firstIndex(of: oldKey) {
                            model.query.tagKeys[idx] = newKey
                            // Deduplicate if merged with another active tag filter
                            var seen = Set<String>()
                            model.query.tagKeys = model.query.tagKeys.filter { seen.insert($0).inserted }
                        }
                        model.recomputeNow()
                        model.showToast("Renamed tag to #\(norm)")
                    }
                    renamingTagKey = nil
                }
            )
        }
        .sheet(
            isPresented: Binding(
                get: { model.renamingDocID != nil },
                set: { if !$0 { model.renamingDocID = nil } }
            )
        ) {
            RenameSheetView(
                title: "Rename Document",
                subtitle: "Updates the display title in Hoja without renaming the file on disk.",
                placeholder: "Document title…",
                text: $renameDocDraft,
                palette: p,
                onCancel: { model.renamingDocID = nil },
                onCommit: { newTitle in
                    if let docID = model.renamingDocID {
                        workspaceStore.renameDocument(id: docID, to: newTitle)
                        model.recomputeNow()
                    }
                    model.renamingDocID = nil
                }
            )
        }
    }

    @ViewBuilder
    private func emptyLibraryState(palette p: LibraryPalette) -> some View {
        VStack(spacing: 14) {
            Image(systemName: "doc.richtext")
                .font(.system(size: 36, weight: .light))
                .foregroundStyle(p.textTertiary)

            Text("Drop PDFs or EPUBs here")
                .font(.system(size: 16, weight: .semibold, design: .serif))
                .foregroundStyle(p.textPrimary)

            Text("Your entire library lives here with tags, workspaces, and fuzzy search. ⌘O to add files.")
                .font(.system(size: 12))
                .foregroundStyle(p.textSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 340)

            Button {
                model.onRequestAddDocuments?(model.query.scope, model.query.tagKeys)
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "plus")
                        .font(.system(size: 11.5, weight: .bold))
                        .foregroundStyle(p.accent)
                    Text("Add document")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 10, y: 4)
            }
            .buttonStyle(.plain)
            .disabled(model.isPersistenceReadOnly)
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func emptyFilteredState(palette p: LibraryPalette) -> some View {
        VStack(spacing: 10) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 26, weight: .light))
                .foregroundStyle(p.textTertiary)

            Text("No matching documents")
                .font(.system(size: 15, weight: .semibold, design: .serif))
                .foregroundStyle(p.textPrimary)

            Text("Try clearing a tag or searching by title, workspace, or #tag.")
                .font(.system(size: 12))
                .foregroundStyle(p.textSecondary)

            if model.query.hasActiveFilters {
                Button {
                    model.resetFilters()
                } label: {
                    Text("Reset filters")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 6)
                        .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// ---------------------------------------------------------------------------
// Top Toolbar Lane (Graphite Tools + Traffic-Light Safe Drag Area)
// ---------------------------------------------------------------------------

private struct LibraryToolbarView: View {
    @ObservedObject var model: LibraryModel
    let palette: LibraryPalette
    let leadingOffset: CGFloat
    let sidebarVisible: Bool
    let windowWidth: CGFloat
    var searchFocused: FocusState<Bool>.Binding

    @State private var searchExpandedCompact: Bool = false

    private var isCompact: Bool { windowWidth < 920 }

    var body: some View {
        let p = palette
        // TopLeftNavPillView starts at x=78, width=72.5 (4+28+4+0.5+4+28+4) -> right edge ~= 151.
        // HStack(spacing: 8) contributes 8 pt before and 8 pt after the drag spacer (16 pt total).
        let pillRightEdge: CGFloat = 151
        let desiredTitleStart: CGFloat = sidebarVisible ? (leadingOffset + 22) : (pillRightEdge + 20)
        let spacerW: CGFloat = max(0, desiredTitleStart - pillRightEdge - 16)

        HStack(spacing: 8) {
            // Pixel-identical fixed Graphite [Library | Sidebar] pill next to traffic lights.
            TopLeftNavPillView(
                isInLibrary: true,
                isSidebarOpen: sidebarVisible,
                canReturnToReader: model.mountedDocumentID != nil,
                darkMode: p.dark,
                onLibraryTap: {
                    if model.mountedDocumentID != nil {
                        model.onResumeReading?()
                    }
                },
                onSidebarTap: {
                    model.isSidebarCollapsed.toggle()
                }
            )

            // Window drag spacer aligning "All documents" exactly to the card grid left edge.
            if spacerW > 0 {
                TitlebarDragArea()
                    .frame(width: spacerW, height: 32)
            }

            // Active Scope Title + Count + Removable Filter Pills
            HStack(spacing: 8) {
                Text(model.scopeTitle)
                    .font(.system(size: 15, weight: .semibold, design: .serif))
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(1)

                Text("\(model.rows.count)")
                    .font(.system(size: 11.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(p.textTertiary)

                ForEach(model.query.tagKeys, id: \.self) { key in
                    filterPill(label: "#\(model.displayName(forTagKey: key))", dark: p.dark) {
                        model.removeTagFilter(key: key)
                    }
                }

                if model.query.format != .any {
                    filterPill(label: model.query.format.label, dark: p.dark) {
                        model.setFormatFilter(.any)
                    }
                }

                if model.query.status != .any {
                    filterPill(label: model.query.status.label, dark: p.dark) {
                        model.setStatusFilter(.any)
                    }
                }

                if (model.query.tagKeys.count + (model.query.format != .any ? 1 : 0) + (model.query.status != .any ? 1 : 0)) > 1 {
                    Button {
                        model.resetFilters()
                    } label: {
                        Text("Clear")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(p.textSecondary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .fixedSize(horizontal: true, vertical: false)

            // Flexible window drag lane
            TitlebarDragArea()
                .frame(minWidth: 12, maxWidth: .infinity, maxHeight: 32)

            // Resume / Continue Reading Pill
            if let resumeDoc = model.resumeTargetDocument {
                let isMounted = (model.mountedDocumentID == resumeDoc.id)
                Button {
                    if isMounted {
                        model.onResumeReading?()
                    } else {
                        model.onOpenDocument?(resumeDoc.id)
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: isMounted ? "play.fill" : "book.closed")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(p.accent)
                        Text(isMounted ? resumeDoc.title : "Continue \(resumeDoc.title)")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .lineLimit(1)
                            .frame(maxWidth: isCompact ? 110 : 165, alignment: .leading)
                        if isMounted {
                            Text("p. \(model.mountedDocumentPage1)")
                                .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                        }
                    }
                    .padding(.horizontal, 11)
                    .frame(height: 32)
                    .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                    .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                    .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 12, y: 4)
                }
                .buttonStyle(.plain)
                .help(isMounted ? "Resume reading (⌘⇧L)" : "Continue reading \(resumeDoc.title)")
            }

            // Fuzzy Search Pill (explicit dark appearance so Light Mode window never darkens white-on-graphite text)
            if !isCompact || searchExpandedCompact || !model.query.text.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(Color.white.opacity(0.72))

                    ZStack(alignment: .leading) {
                        if model.query.text.isEmpty {
                            Text("Search library or #tag…")
                                .font(.system(size: 12))
                                .foregroundStyle(Color.white.opacity(0.58))
                                .allowsHitTesting(false)
                        }
                        TextField(
                            "",
                            text: Binding(
                                get: { model.query.text },
                                set: { model.setSearchText($0) }
                            )
                        )
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(Color.white.opacity(0.95))
                        .focused(searchFocused)
                        .onSubmit {
                            model.openSelectedOrFirst()
                        }
                    }

                    if !model.query.text.isEmpty {
                        Button {
                            model.setSearchText("")
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Color.white.opacity(0.66))
                        }
                        .buttonStyle(.plain)
                    } else {
                        Text("⌘F")
                            .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(Color.white.opacity(0.54))
                            .padding(.horizontal, 4)
                            .padding(.vertical, 1.5)
                            .background(Color.white.opacity(0.11), in: RoundedRectangle(cornerRadius: 3.5))
                    }
                }
                .padding(.horizontal, 10)
                .frame(width: isCompact ? 175 : 220, height: 32)
                .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                .overlay(
                    Capsule().strokeBorder(
                        searchFocused.wrappedValue ? p.accent.opacity(0.75) : ContactSheetStyle.stroke(dark: p.dark),
                        lineWidth: searchFocused.wrappedValue ? 1.0 : 0.6
                    )
                )
                .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 12, y: 4)
                .environment(\.colorScheme, .dark)
            } else {
                Button {
                    searchExpandedCompact = true
                    DispatchQueue.main.async { searchFocused.wrappedValue = true }
                } label: {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .frame(width: 32, height: 32)
                        .background(Circle().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                        .overlay(Circle().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                }
                .buttonStyle(.plain)
                .help("Search library (⌘F)")
            }

            // Right Unified Utility Graphite Pill (Sort | Filter | Grid/List | Theme)
            HStack(spacing: 2) {
                // Sort Menu
                Menu {
                    if model.isSearchActive {
                        Text("Sorted by Relevance")
                        Divider()
                    }
                    ForEach(LibrarySortField.allCases, id: \.self) { field in
                        Button {
                            model.setSortField(field)
                        } label: {
                            HStack {
                                Text(field.label)
                                if model.sortField == field {
                                    Image(systemName: model.sortAscending ? "arrow.up" : "arrow.down")
                                }
                            }
                        }
                    }
                    Divider()
                    Button {
                        model.toggleSortDirection()
                    } label: {
                        Label(
                            model.sortAscending ? "Sort Descending" : "Sort Ascending",
                            systemImage: "arrow.up.arrow.down"
                        )
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "arrow.up.arrow.down")
                            .font(.system(size: 11.5, weight: .medium))
                        if !isCompact {
                            Text(model.isSearchActive ? "Relevance" : model.sortField.label)
                                .font(.system(size: 11, weight: .medium))
                        }
                    }
                    .foregroundStyle(Color.white.opacity(0.92))
                    .padding(.horizontal, 7)
                    .frame(height: 26)
                    .contentShape(Rectangle())
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .help("Sort documents")

                Rectangle().fill(ContactSheetStyle.divider).frame(width: 0.5, height: 14)

                // Filter Menu (Format & Status)
                let filterActive = model.query.format != .any || model.query.status != .any
                Menu {
                    Section("Format") {
                        ForEach(LibraryFormatFilter.allCases, id: \.self) { fmt in
                            Button {
                                model.setFormatFilter(fmt)
                            } label: {
                                Label(fmt.label, systemImage: model.query.format == fmt ? "checkmark" : "")
                            }
                        }
                    }
                    Section("Reading Status") {
                        ForEach(LibraryStatusFilter.allCases, id: \.self) { st in
                            Button {
                                model.setStatusFilter(st)
                            } label: {
                                Label(st.label, systemImage: model.query.status == st ? "checkmark" : "")
                            }
                        }
                    }
                    if model.query.hasActiveFilters {
                        Divider()
                        Button("Reset all filters") {
                            model.resetFilters()
                        }
                    }
                } label: {
                    ZStack(alignment: .topTrailing) {
                        Image(systemName: "line.3.horizontal.decrease")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(filterActive ? Color.white : Color.white.opacity(0.84))
                            .frame(width: 26, height: 26)
                        if filterActive {
                            Circle()
                                .fill(p.accent)
                                .frame(width: 5.5, height: 5.5)
                                .offset(x: -3, y: 3)
                        }
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .help("Filter by format or reading status")

                Rectangle().fill(ContactSheetStyle.divider).frame(width: 0.5, height: 14)

                // List / Grid Toggle
                PillIconButton(
                    systemName: "list.bullet",
                    active: model.viewMode == .list,
                    helpText: "List view"
                ) {
                    model.setViewMode(.list)
                }

                PillIconButton(
                    systemName: "square.grid.2x2",
                    active: model.viewMode == .grid,
                    helpText: "Grid contact-sheet view"
                ) {
                    model.setViewMode(.grid)
                }

                Rectangle().fill(ContactSheetStyle.divider).frame(width: 0.5, height: 14)

                // Theme Toggle
                PillIconButton(
                    systemName: p.dark ? "sun.max" : "moon",
                    helpText: p.dark ? "Warm Paper Light" : "Silver Point OKLab Dark"
                ) {
                    model.onToggleTheme?()
                }
            }
            .padding(.horizontal, 5)
            .frame(height: 32)
            .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
            .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
            .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 12, y: 4)
            .environment(\.colorScheme, .dark)
        }
        .padding(.leading, 78)
        .padding(.trailing, 14)
        .padding(.top, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .onChange(of: model.focusSearchTick) { _, _ in
            if isCompact && !searchExpandedCompact {
                searchExpandedCompact = true
            }
            DispatchQueue.main.async {
                searchFocused.wrappedValue = true
            }
        }
        .onChange(of: searchFocused.wrappedValue) { _, focused in
            if !focused && isCompact && model.query.text.isEmpty {
                searchExpandedCompact = false
            }
        }
    }

    @ViewBuilder
    private func filterPill(label: String, dark: Bool, onRemove: @escaping () -> Void) -> some View {
        HStack(spacing: 4) {
            Text(label)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(ContactSheetStyle.textPrimary)
                .lineLimit(1)
            Button(action: onRemove) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 8)
        .frame(height: 22)
        .background(Capsule().fill(ContactSheetStyle.pillFill(dark: dark)))
        .overlay(Capsule().strokeBorder(ContactSheetStyle.accentOrange.opacity(0.65), lineWidth: 0.7))
    }
}

// ---------------------------------------------------------------------------
// Left Floating Library Sidebar Sheet (Add | All / Inbox | Workspaces | Tags)
// ---------------------------------------------------------------------------

private struct LibrarySidebarSheetView: View {
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let palette: LibraryPalette
    let onRequestRenameTag: (TagCountItem) -> Void
    let onRequestDeleteTag: (TagCountItem) -> Void

    @State private var newWorkspaceName: String = ""
    @State private var renamingWorkspaceID: String? = nil
    @State private var renameWorkspaceDraft: String = ""
    @State private var dropTargetWorkspaceID: String? = nil
    @State private var dropTargetTagKey: String? = nil

    @FocusState private var newWorkspaceFocused: Bool
    @FocusState private var renameWorkspaceFocused: Bool

    var body: some View {
        let p = palette
        let visibleTags = model.sortedSidebarTags

        VStack(alignment: .leading, spacing: 0) {
            // Editorial Sheet Header (mirrors "Hoja índice" rhythm: serif identity + quiet action)
            HStack(alignment: .center, spacing: 6) {
                Text("Hoja")
                    .font(.system(size: 14.5, weight: .semibold, design: .serif))
                    .foregroundStyle(p.textPrimary)
                Text("Library")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(p.textTertiary)
                Spacer()
            }
            .padding(.horizontal, 14)
            .padding(.top, 11)
            .padding(.bottom, 8)

            // Paper-native "+ Add document" button (consistent with OutlineChrome's sheet controls)
            Button {
                model.onRequestAddDocuments?(model.query.scope, model.query.tagKeys)
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "plus")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(p.activeAccentInk)
                    Text("Add document")
                        .font(.system(size: 11.8, weight: .medium))
                        .foregroundStyle(p.textPrimary)
                }
                .frame(maxWidth: .infinity)
                .frame(height: 29)
                .background(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(p.inputFill)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(p.divider, lineWidth: 0.6)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(model.isPersistenceReadOnly)
            .opacity(model.isPersistenceReadOnly ? 0.45 : 1.0)
            .padding(.horizontal, 12)
            .padding(.bottom, 9)
            .help("Import PDF or EPUB into Library (⌘O)")

            // Top Smart Scopes: All documents & Inbox
            VStack(spacing: 1) {
                sidebarScopeRow(
                    icon: "square.stack",
                    title: "All documents",
                    count: model.allDocumentCount,
                    isActive: model.query.scope == .all,
                    palette: p
                ) {
                    model.setScope(.all)
                }

                sidebarScopeRow(
                    icon: "tray",
                    title: "Inbox",
                    count: model.inboxCount,
                    isActive: model.query.scope == .inbox,
                    palette: p
                ) {
                    model.setScope(.inbox)
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 9)

            Rectangle()
                .fill(p.divider)
                .frame(height: 0.5)
                .padding(.horizontal, 12)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 12) {
                    // WORKSPACES SECTION
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text("WORKSPACES")
                                .font(.system(size: 9.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(p.textTertiary)
                            Spacer()
                            Button {
                                model.isCreatingWorkspace = true
                                newWorkspaceName = ""
                                DispatchQueue.main.async { newWorkspaceFocused = true }
                            } label: {
                                Image(systemName: "plus")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(p.textTertiary)
                                    .frame(width: 20, height: 20)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(model.isPersistenceReadOnly)
                            .help("New Workspace (⌘⇧N)")
                        }
                        .padding(.horizontal, 8)
                        .padding(.bottom, 2)

                        if model.isCreatingWorkspace {
                            HStack(spacing: 6) {
                                Image(systemName: "folder.badge.plus")
                                    .font(.system(size: 11))
                                    .foregroundStyle(p.accent)
                                TextField(
                                    "",
                                    text: $newWorkspaceName,
                                    prompt: Text("Workspace name…").foregroundStyle(p.textTertiary)
                                )
                                .textFieldStyle(.plain)
                                .font(.system(size: 12))
                                .foregroundStyle(p.textPrimary)
                                .focused($newWorkspaceFocused)
                                .onSubmit { commitNewWorkspace() }
                                .onExitCommand {
                                    model.isCreatingWorkspace = false
                                    newWorkspaceName = ""
                                }
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(RoundedRectangle(cornerRadius: 6).fill(p.inputFill))
                            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(p.accent.opacity(0.65), lineWidth: 0.9))
                        }

                        ForEach(workspaceStore.workspaces) { ws in
                            let isScope = (model.query.scope == .workspace(ws.id))
                            let isDropTarget = (dropTargetWorkspaceID == ws.id)
                            if renamingWorkspaceID == ws.id {
                                HStack(spacing: 6) {
                                    Image(systemName: ws.icon)
                                        .font(.system(size: 11))
                                        .foregroundStyle(p.accent)
                                    TextField("", text: $renameWorkspaceDraft)
                                        .textFieldStyle(.plain)
                                        .font(.system(size: 12, weight: .medium))
                                        .foregroundStyle(p.textPrimary)
                                        .focused($renameWorkspaceFocused)
                                        .onSubmit {
                                            workspaceStore.renameWorkspace(id: ws.id, to: renameWorkspaceDraft)
                                            renamingWorkspaceID = nil
                                            model.recomputeNow()
                                        }
                                        .onExitCommand { renamingWorkspaceID = nil }
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 5)
                                .background(RoundedRectangle(cornerRadius: 6).fill(p.inputFill))
                                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(p.accent.opacity(0.65), lineWidth: 0.9))
                            } else {
                                sidebarScopeRow(
                                    icon: ws.icon,
                                    title: ws.name,
                                    count: model.workspaceCounts[ws.id] ?? 0,
                                    isActive: isScope,
                                    isDropTargeted: isDropTarget,
                                    palette: p
                                ) {
                                    model.setScope(.workspace(ws.id))
                                }
                                .contextMenu {
                                    if !model.isPersistenceReadOnly {
                                        Button("Rename Workspace…") {
                                            renamingWorkspaceID = ws.id
                                            renameWorkspaceDraft = ws.name
                                            DispatchQueue.main.async { renameWorkspaceFocused = true }
                                        }
                                        if workspaceStore.workspaces.count > 1 {
                                            Divider()
                                            Button("Delete Workspace", role: .destructive) {
                                                workspaceStore.deleteWorkspace(id: ws.id)
                                                model.recomputeNow()
                                            }
                                        }
                                    }
                                }
                                .onDrop(
                                    of: LibraryDropHelper.acceptedTypes,
                                    isTargeted: Binding(
                                        get: { dropTargetWorkspaceID == ws.id },
                                        set: { targeted in
                                            if targeted {
                                                dropTargetWorkspaceID = ws.id
                                            } else if dropTargetWorkspaceID == ws.id {
                                                dropTargetWorkspaceID = nil
                                            }
                                        }
                                    )
                                ) { providers in
                                    guard !model.isPersistenceReadOnly else { return false }
                                    return LibraryDropHelper.handleDrop(
                                        providers: providers,
                                        onFiles: { urls in
                                            model.onImportDroppedURLs?(urls, ws.id, model.query.tagKeys)
                                        },
                                        onInternalDocs: { docIDs in
                                            var added = 0
                                            for id in docIDs where workspaceStore.documents[id] != nil {
                                                workspaceStore.addDocument(id: id, toWorkspace: ws.id)
                                                added += 1
                                            }
                                            if added > 0 {
                                                model.recomputeNow()
                                                model.showToast("Added \(added) to \(ws.name)")
                                            }
                                        }
                                    )
                                }
                            }
                        }
                    }

                    Rectangle()
                        .fill(p.divider)
                        .frame(height: 0.5)
                        .padding(.horizontal, 4)

                    // TAGS SECTION
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text("TAGS")
                                .font(.system(size: 9.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(p.textTertiary)
                            Spacer()
                            if !model.tagCounts.isEmpty {
                                Button {
                                    model.toggleTagSortMode()
                                } label: {
                                    HStack(spacing: 2) {
                                        Text(model.tagSortMode == .count ? "Count" : "A–Z")
                                            .font(.system(size: 9.5, weight: .medium))
                                        Image(systemName: "arrow.down")
                                            .font(.system(size: 8, weight: .semibold))
                                    }
                                    .foregroundStyle(p.textTertiary)
                                }
                                .buttonStyle(.plain)
                                .help("Toggle tag sort order (Count / A–Z)")
                            }
                        }
                        .padding(.horizontal, 8)

                        if model.tagCounts.count > 6 || !model.tagFilterQuery.isEmpty {
                            HStack(spacing: 5) {
                                TextField(
                                    "",
                                    text: $model.tagFilterQuery,
                                    prompt: Text("Find a tag…").foregroundStyle(p.textTertiary)
                                )
                                .textFieldStyle(.plain)
                                .font(.system(size: 11.5))
                                .foregroundStyle(p.textPrimary)

                                if !model.tagFilterQuery.isEmpty {
                                    Button {
                                        model.tagFilterQuery = ""
                                    } label: {
                                        Image(systemName: "xmark.circle.fill")
                                            .font(.system(size: 10))
                                            .foregroundStyle(p.textTertiary)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(.horizontal, 8)
                            .frame(height: 25)
                            .background(RoundedRectangle(cornerRadius: 5.5).fill(p.inputFill))
                            .overlay(RoundedRectangle(cornerRadius: 5.5).strokeBorder(p.divider, lineWidth: 0.5))
                            .padding(.horizontal, 2)
                            .padding(.bottom, 2)
                        }

                        if model.tagCounts.isEmpty {
                            Text("Press ⌘I or right-click a book to add tags.")
                                .font(.system(size: 11))
                                .foregroundStyle(p.textTertiary)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 4)
                        } else if visibleTags.isEmpty {
                            Text("No matching tags")
                                .font(.system(size: 11))
                                .foregroundStyle(p.textTertiary)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 4)
                        } else {
                            VStack(spacing: 1) {
                                ForEach(visibleTags) { tag in
                                    let isActive = model.query.tagKeys.contains(tag.key)
                                    let isDropTarget = (dropTargetTagKey == tag.key)
                                    SidebarTagRowView(
                                        item: tag,
                                        isActive: isActive,
                                        isDropTargeted: isDropTarget,
                                        palette: p
                                    ) { additive in
                                        model.selectTag(key: tag.key, additive: additive)
                                    }
                                    .contextMenu {
                                        Button(isActive ? "Remove from Filter" : "Filter by #\(tag.display)") {
                                            model.selectTag(key: tag.key, additive: false)
                                        }
                                        if !isActive {
                                            Button("Add to Current Filter (AND)") {
                                                model.selectTag(key: tag.key, additive: true)
                                            }
                                        }
                                        if !model.isPersistenceReadOnly {
                                            Divider()
                                            Button("Rename Tag…") {
                                                onRequestRenameTag(tag)
                                            }
                                            Button("Delete Tag…", role: .destructive) {
                                                onRequestDeleteTag(tag)
                                            }
                                        }
                                    }
                                    .onDrop(
                                        of: LibraryDropHelper.acceptedTypes,
                                        isTargeted: Binding(
                                            get: { dropTargetTagKey == tag.key },
                                            set: { targeted in
                                                if targeted {
                                                    dropTargetTagKey = tag.key
                                                } else if dropTargetTagKey == tag.key {
                                                    dropTargetTagKey = nil
                                                }
                                            }
                                        )
                                    ) { providers in
                                        guard !model.isPersistenceReadOnly else { return false }
                                        let targetWS: String?
                                        if case .workspace(let wsID) = model.query.scope {
                                            targetWS = wsID
                                        } else {
                                            targetWS = nil
                                        }
                                        var tagsToApply = model.query.tagKeys
                                        if !tagsToApply.contains(tag.key) {
                                            tagsToApply.append(tag.key)
                                        }
                                        return LibraryDropHelper.handleDrop(
                                            providers: providers,
                                            onFiles: { urls in
                                                model.onImportDroppedURLs?(urls, targetWS, tagsToApply)
                                            },
                                            onInternalDocs: { docIDs in
                                                let valid = docIDs.filter { workspaceStore.documents[$0] != nil }
                                                guard !valid.isEmpty else { return }
                                                _ = workspaceStore.addTag(tag.display, toDocumentIDs: valid)
                                                model.recomputeNow()
                                                model.showToast("Tagged \(valid.count) with #\(tag.display)")
                                            }
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.top, 10)
                .padding(.bottom, 16)
            }
        }
        .onChange(of: model.focusNewWorkspaceTick) { _, _ in
            guard !model.isPersistenceReadOnly else { return }
            model.isCreatingWorkspace = true
            newWorkspaceName = ""
            DispatchQueue.main.async { newWorkspaceFocused = true }
        }
        .onChange(of: newWorkspaceFocused) { _, focused in
            model.isInlineSidebarEditing = focused || renameWorkspaceFocused
        }
        .onChange(of: renameWorkspaceFocused) { _, focused in
            model.isInlineSidebarEditing = newWorkspaceFocused || focused
        }
    }

    private func commitNewWorkspace() {
        let trimmed = newWorkspaceName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty, let created = workspaceStore.createWorkspace(name: trimmed, icon: "folder") {
            model.setScope(.workspace(created.id))
        }
        newWorkspaceName = ""
        model.isCreatingWorkspace = false
    }

    @ViewBuilder
    private func sidebarScopeRow(
        icon: String,
        title: String,
        count: Int,
        isActive: Bool,
        isDropTargeted: Bool = false,
        palette p: LibraryPalette,
        action: @escaping () -> Void
    ) -> some View {
        SidebarHoverableRow(
            isActive: isActive,
            isDropTargeted: isDropTargeted,
            palette: p,
            action: action
        ) {
            HStack(spacing: 8) {
                Image(systemName: icon)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(isActive ? p.activeAccentInk : p.textTertiary)
                    .frame(width: 14)
                Text(title)
                    .font(.system(size: 11.8, weight: .medium))
                    .foregroundStyle(isActive ? p.activeAccentInk : p.textPrimary.opacity(p.dark ? 0.86 : 0.88))
                    .lineLimit(1)
                Spacer(minLength: 4)
                Text("\(count)")
                    .font(.system(size: 9.5, weight: .regular, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(isActive ? p.activeAccentInk : p.textTertiary.opacity(0.8))
            }
        }
    }
}

private struct SidebarHoverableRow<Content: View>: View {
    let isActive: Bool
    let isDropTargeted: Bool
    let palette: LibraryPalette
    let action: () -> Void
    @ViewBuilder let content: () -> Content
    @State private var hovered: Bool = false

    var body: some View {
        Button(action: action) {
            content()
                .padding(.horizontal, 10)
                .frame(height: 28)
                .background(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(
                            isDropTargeted
                                ? palette.activeWarmWash
                                : (isActive ? palette.activeWarmWash : (hovered ? palette.hoverFill : Color.clear))
                        )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(isDropTargeted ? palette.activeAccentInk.opacity(0.75) : Color.clear, lineWidth: 1)
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
    }
}

private struct SidebarTagRowView: View {
    let item: TagCountItem
    let isActive: Bool
    let isDropTargeted: Bool
    let palette: LibraryPalette
    let onClick: (_ additive: Bool) -> Void
    @State private var hovered: Bool = false

    var body: some View {
        Button {
            let additive = NSEvent.modifierFlags.contains(.command)
            onClick(additive)
        } label: {
            HStack(spacing: 6) {
                Text("#")
                    .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(isActive ? palette.activeAccentInk : palette.textTertiary)
                Text(item.display)
                    .font(.system(size: 11.5, weight: .regular))
                    .foregroundStyle(isActive ? palette.activeAccentInk : palette.textSecondary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Text("\(item.count)")
                    .font(.system(size: 9.5, weight: .regular, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(isActive ? palette.activeAccentInk : palette.textTertiary.opacity(0.8))
            }
            .padding(.horizontal, 10)
            .frame(height: 26)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(
                        isDropTargeted
                            ? palette.activeWarmWash
                            : (isActive ? palette.activeWarmWash : (hovered ? palette.hoverFill : Color.clear))
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(isDropTargeted ? palette.activeAccentInk.opacity(0.75) : Color.clear, lineWidth: 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help("Click to filter by #\(item.display) · ⌘-click to combine tags")
    }
}

// ---------------------------------------------------------------------------
// Visual Contact-Sheet Grid View + Document Card
// ---------------------------------------------------------------------------

private struct LibraryGridContentView: View {
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let palette: LibraryPalette
    let availableWidth: CGFloat
    let onBeginRenameDoc: (LibraryRow) -> Void

    private var computedColumns: Int {
        let usable = max(180, availableWidth - 44)
        return max(1, Int((usable + 20) / (178 + 20)))
    }

    var body: some View {
        let cols = computedColumns
        let gridItems = Array(repeating: GridItem(.flexible(minimum: 154, maximum: 280), spacing: 20, alignment: .top), count: cols)

        ScrollViewReader { proxy in
            ScrollView(.vertical, showsIndicators: true) {
                LazyVGrid(columns: gridItems, alignment: .leading, spacing: 22) {
                    ForEach(model.rows) { row in
                        let isSelected = model.selectedIDs.contains(row.id)
                        let isCursor = (model.cursorID == row.id)
                        LibraryGridCardView(
                            row: row,
                            model: model,
                            workspaceStore: workspaceStore,
                            coverStore: coverStore,
                            palette: palette,
                            isSelected: isSelected,
                            isCursor: isCursor,
                            onBeginRenameDoc: onBeginRenameDoc
                        )
                        .id(row.id)
                    }
                }
                .padding(.horizontal, 22)
                .padding(.top, 12)
                .padding(.bottom, 28)
            }
            .onAppear {
                if model.columnCount != cols {
                    model.columnCount = cols
                }
            }
            .onChange(of: cols) { _, newCols in
                if model.columnCount != newCols {
                    model.columnCount = newCols
                }
            }
            .onChange(of: model.scrollToDocID) { _, targetID in
                guard let id = targetID else { return }
                withAnimation(.easeOut(duration: 0.16)) {
                    proxy.scrollTo(id, anchor: .center)
                }
                DispatchQueue.main.async {
                    if model.scrollToDocID == id {
                        model.scrollToDocID = nil
                    }
                }
            }
        }
    }
}

private struct LibraryGridCardView: View {
    let row: LibraryRow
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let palette: LibraryPalette
    let isSelected: Bool
    let isCursor: Bool
    let onBeginRenameDoc: (LibraryRow) -> Void

    @State private var hovered: Bool = false

    private var reduceMotion: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }

    var body: some View {
        let p = palette
        let activeTagSet = Set(model.query.tagKeys)

        VStack(alignment: .leading, spacing: 0) {
            // Top Preview Stage (3:4 shelf-aligned crisp 512 px Retina cover)
            ZStack(alignment: .topLeading) {
                LibraryCardCoverView(
                    row: row,
                    cardCovers: coverStore.cards,
                    coverStore: coverStore,
                    darkMode: model.darkMode,
                    palette: p
                )
                .padding(.horizontal, 12)
                .padding(.top, 12)
                .padding(.bottom, 8)

                // Top-left status badge (Reading / Missing)
                HStack(spacing: 4) {
                    if row.isMounted {
                        HStack(spacing: 4) {
                            Circle()
                                .fill(p.accent)
                                .frame(width: 5.5, height: 5.5)
                            Text("Reading")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Capsule().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                        .overlay(Capsule().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.5))
                    } else if !row.isAvailable {
                        Text("Missing")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(Color.black)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Capsule().fill(p.amber))
                    }

                    Spacer(minLength: 0)

                    // Hover Info / Tags button (top-right)
                    if hovered || isSelected {
                        Button {
                            let ids = isSelected && model.selectedIDs.count > 1
                                ? model.rows.map(\.id).filter { model.selectedIDs.contains($0) }
                                : [row.id]
                            model.openInspector(for: ids)
                        } label: {
                            Image(systemName: "info")
                                .font(.system(size: 10, weight: .bold))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                                .frame(width: 22, height: 22)
                                .background(Circle().fill(ContactSheetStyle.pillFill(dark: p.dark)))
                                .overlay(Circle().strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                                .shadow(color: ContactSheetStyle.shadow(dark: p.dark), radius: 5, y: 2)
                        }
                        .buttonStyle(.plain)
                        .help("Tags & Document Info (⌘I)")
                    }
                }
                .padding(8)

                // Indexing / Pending Open Overlay
                if row.isIndexing || row.isPendingOpen {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(p.paper.opacity(0.76))
                        .overlay(
                            VStack(spacing: 6) {
                                ProgressView()
                                    .controlSize(.small)
                                Text(row.isPendingOpen ? "Opening…" : "Indexing…")
                                    .font(.system(size: 10.5, weight: .medium))
                                    .foregroundStyle(p.textSecondary)
                            }
                        )
                }
            }
            .frame(maxWidth: .infinity)
            .background(p.anchorFill)

            Rectangle()
                .fill(p.divider)
                .frame(height: 0.5)

            // Bottom Editorial Metadata Footer
            VStack(alignment: .leading, spacing: 5) {
                Text(row.title)
                    .font(.system(size: 12.5, weight: .semibold, design: .serif))
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, minHeight: 32, alignment: .topLeading)

                HStack(spacing: 6) {
                    Text(row.cardMetaText)
                        .font(.system(size: 10.5, weight: .regular).monospacedDigit())
                        .foregroundStyle(row.isAvailable ? p.textTertiary : p.amber)
                        .lineLimit(1)

                    Spacer(minLength: 4)

                    if let pagesText = row.pagesCompactText {
                        HStack(spacing: 3) {
                            Image(systemName: "doc.on.doc")
                                .font(.system(size: 9.5, weight: .medium))
                            Text(pagesText)
                                .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        }
                        .foregroundStyle(p.textSecondary)
                    }
                }

                if !row.tags.isEmpty {
                    HStack(spacing: 4) {
                        ForEach(Array(row.tags.prefix(2)), id: \.self) { tag in
                            let key = WorkspaceStore.tagKey(tag)
                            let isTagActive = activeTagSet.contains(key)
                            Button {
                                let additive = NSEvent.modifierFlags.contains(.command)
                                model.selectTag(key: key, additive: additive)
                            } label: {
                                Text("#\(tag)")
                                    .font(.system(size: 10, weight: .medium))
                                    .foregroundStyle(isTagActive ? p.activeAccentInk : p.textSecondary)
                                    .lineLimit(1)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(
                                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                                            .fill(isTagActive ? p.activeWarmWash : p.anchorFill)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                                            .strokeBorder(isTagActive ? p.activeAccentInk.opacity(0.45) : p.hairline, lineWidth: 0.5)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                        if row.tags.count > 2 {
                            Text("+\(row.tags.count - 2)")
                                .font(.system(size: 9.5, weight: .medium).monospacedDigit())
                                .foregroundStyle(p.textTertiary)
                                .padding(.horizontal, 4)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.top, 1)
                }
            }
            .padding(.horizontal, 11)
            .padding(.top, 9)
            .padding(.bottom, 10)
        }
        .background(p.paper)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(
                    (isSelected || isCursor) ? p.accent : (hovered ? p.textTertiary.opacity(0.45) : p.hairline),
                    lineWidth: (isSelected || isCursor) ? 1.8 : 0.6
                )
        )
        .shadow(
            color: (isSelected || isCursor)
                ? p.accent.opacity(p.dark ? 0.28 : 0.18)
                : p.cardShadow,
            radius: hovered ? (p.dark ? 16 : 14) : (p.dark ? 10 : 8),
            y: hovered ? 6 : 3
        )
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovered)
        .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .onTapGesture {
            let mods = NSEvent.modifierFlags
            model.handleCardClick(
                docID: row.id,
                commandHeld: mods.contains(.command),
                shiftHeld: mods.contains(.shift)
            )
        }
        .onHover { over in
            hovered = over
            if over {
                model.hoverState.hoveredRow = row
            } else if model.hoverState.hoveredRow?.id == row.id {
                model.hoverState.hoveredRow = nil
            }
        }
        .onDrag {
            let dragIDs: [String]
            if isSelected && model.selectedIDs.count > 1 {
                dragIDs = model.rows.map(\.id).filter { model.selectedIDs.contains($0) }
            } else {
                dragIDs = [row.id]
            }
            return LibraryDropHelper.makeProvider(docIDs: dragIDs)
        }
        .contextMenu {
            LibraryDocumentContextMenu(
                row: row,
                model: model,
                workspaceStore: workspaceStore,
                onBeginRenameDoc: onBeginRenameDoc
            )
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(row.accessibilityLabel)
        .accessibilityAction(named: "Open") {
            model.onOpenDocument?(row.id)
        }
        .accessibilityAction(named: "Show Info") {
            model.openInspector(for: [row.id])
        }
    }
}

// ---------------------------------------------------------------------------
// Compact List View + Sortable Column Headers
// ---------------------------------------------------------------------------

private struct LibraryListContentView: View {
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let palette: LibraryPalette
    let onBeginRenameDoc: (LibraryRow) -> Void

    var body: some View {
        let p = palette
        VStack(spacing: 0) {
            // Sortable Column Header Row
            HStack(spacing: 12) {
                Color.clear.frame(width: 26, height: 1)
                columnHeader("Title", field: .title, alignment: .leading, palette: p)
                    .frame(minWidth: 160, maxWidth: .infinity, alignment: .leading)
                Text("Tags")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(p.textTertiary)
                    .frame(width: 150, alignment: .leading)
                columnHeader("Pages", field: .pages, alignment: .trailing, palette: p)
                    .frame(width: 56, alignment: .trailing)
                columnHeader("Progress", field: .progress, alignment: .leading, palette: p)
                    .frame(width: 90, alignment: .leading)
                columnHeader("Opened", field: .lastOpened, alignment: .trailing, palette: p)
                    .frame(width: 92, alignment: .trailing)
                Text("Workspace")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(p.textTertiary)
                    .frame(width: 104, alignment: .leading)
                Color.clear.frame(width: 24, height: 1)
            }
            .padding(.horizontal, 14)
            .frame(height: 30)
            .background(p.paper)

            Rectangle().fill(p.divider).frame(height: 0.6)

            ScrollViewReader { proxy in
                ScrollView(.vertical, showsIndicators: true) {
                    LazyVStack(spacing: 0) {
                        ForEach(model.rows) { row in
                            let isSelected = model.selectedIDs.contains(row.id)
                            let isCursor = (model.cursorID == row.id)
                            LibraryListRowView(
                                row: row,
                                model: model,
                                workspaceStore: workspaceStore,
                                coverStore: coverStore,
                                palette: p,
                                isSelected: isSelected,
                                isCursor: isCursor,
                                onBeginRenameDoc: onBeginRenameDoc
                            )
                            .id(row.id)

                            Rectangle()
                                .fill(p.divider)
                                .frame(height: 0.5)
                                .padding(.leading, 52)
                        }
                    }
                }
                .background(p.paper)
                .onChange(of: model.scrollToDocID) { _, targetID in
                    guard let id = targetID else { return }
                    withAnimation(.easeOut(duration: 0.16)) {
                        proxy.scrollTo(id, anchor: .center)
                    }
                    DispatchQueue.main.async {
                        if model.scrollToDocID == id {
                            model.scrollToDocID = nil
                        }
                    }
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(p.hairline, lineWidth: 0.6)
        )
        .shadow(color: p.cardShadow, radius: p.dark ? 12 : 8, y: 3)
        .padding(.horizontal, 22)
        .padding(.top, 10)
        .padding(.bottom, 16)
    }

    @ViewBuilder
    private func columnHeader(
        _ title: String,
        field: LibrarySortField,
        alignment: Alignment,
        palette p: LibraryPalette
    ) -> some View {
        let isSorted = !model.isSearchActive && model.sortField == field
        Button {
            model.setSortField(field)
        } label: {
            HStack(spacing: 3) {
                if alignment == .trailing { Spacer(minLength: 0) }
                Text(title)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(isSorted ? p.textPrimary : p.textTertiary)
                if isSorted {
                    Image(systemName: model.sortAscending ? "chevron.up" : "chevron.down")
                        .font(.system(size: 8.5, weight: .bold))
                        .foregroundStyle(p.accent)
                }
                if alignment == .leading { Spacer(minLength: 0) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

private struct LibraryListRowView: View {
    let row: LibraryRow
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let palette: LibraryPalette
    let isSelected: Bool
    let isCursor: Bool
    let onBeginRenameDoc: (LibraryRow) -> Void

    @State private var hovered: Bool = false

    var body: some View {
        let p = palette
        let activeTagSet = Set(model.query.tagKeys)

        HStack(spacing: 12) {
            BookCoverThumbnailView(
                doc: row.doc,
                coverStore: coverStore,
                darkMode: model.darkMode,
                isActive: row.isMounted,
                isIndexing: row.isIndexing || row.isPendingOpen,
                isAvailable: row.isAvailable,
                boxSize: CGSize(width: 26, height: 34),
                palette: p.sidebar
            )

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(row.title)
                        .font(.system(size: 12.5, weight: .semibold, design: .serif))
                        .foregroundStyle(row.isAvailable ? p.textPrimary : p.textTertiary)
                        .lineLimit(1)
                    if row.isMounted {
                        Circle().fill(p.accent).frame(width: 5.5, height: 5.5)
                    }
                    if row.isEpub {
                        Text("EPUB")
                            .font(.system(size: 9, weight: .semibold, design: .monospaced))
                            .foregroundStyle(p.textTertiary)
                            .padding(.horizontal, 4)
                            .padding(.vertical, 1)
                            .background(p.anchorFill, in: RoundedRectangle(cornerRadius: 3))
                    }
                }
            }
            .frame(minWidth: 160, maxWidth: .infinity, alignment: .leading)

            // Tags Column
            HStack(spacing: 4) {
                ForEach(Array(row.tags.prefix(2)), id: \.self) { tag in
                    let key = WorkspaceStore.tagKey(tag)
                    let isTagActive = activeTagSet.contains(key)
                    Button {
                        model.selectTag(key: key, additive: NSEvent.modifierFlags.contains(.command))
                    } label: {
                        Text("#\(tag)")
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(isTagActive ? p.activeAccentInk : p.textSecondary)
                            .lineLimit(1)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1.5)
                            .background(RoundedRectangle(cornerRadius: 4).fill(isTagActive ? p.activeWarmWash : p.anchorFill))
                    }
                    .buttonStyle(.plain)
                }
                if row.tags.count > 2 {
                    Text("+\(row.tags.count - 2)")
                        .font(.system(size: 9.5).monospacedDigit())
                        .foregroundStyle(p.textTertiary)
                }
                Spacer(minLength: 0)
            }
            .frame(width: 150, alignment: .leading)

            // Pages Column
            Text(row.pagesCompactText ?? "—")
                .font(.system(size: 11.5).monospacedDigit())
                .foregroundStyle(p.textSecondary)
                .frame(width: 56, alignment: .trailing)

            // Progress Column
            HStack(spacing: 6) {
                if row.isStarted, let frac = row.progressFraction, let pct = row.progressPercentText {
                    ZStack(alignment: .leading) {
                        Capsule().fill(p.divider)
                        Capsule()
                            .fill(p.accent)
                            .frame(width: max(3, 44 * CGFloat(frac)))
                    }
                    .frame(width: 44, height: 3.5)
                    Text(pct)
                        .font(.system(size: 10.5).monospacedDigit())
                        .foregroundStyle(p.textSecondary)
                } else {
                    Text(row.isAvailable ? "Not started" : "Missing")
                        .font(.system(size: 10.5))
                        .foregroundStyle(row.isAvailable ? p.textTertiary : p.amber)
                }
                Spacer(minLength: 0)
            }
            .frame(width: 90, alignment: .leading)

            // Last Opened Column
            Text(row.relativeDateText)
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(p.textTertiary)
                .lineLimit(1)
                .frame(width: 92, alignment: .trailing)

            // Workspace Column
            Text(row.workspaceNames.first ?? "Inbox")
                .font(.system(size: 11))
                .foregroundStyle(row.workspaceNames.isEmpty ? p.textTertiary : p.textSecondary)
                .lineLimit(1)
                .frame(width: 104, alignment: .leading)

            // Info Button
            Button {
                model.openInspector(for: [row.id])
            } label: {
                Image(systemName: "info.circle")
                    .font(.system(size: 12))
                    .foregroundStyle(hovered || isSelected ? p.textSecondary : Color.clear)
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Tags & Document Info (⌘I)")
        }
        .padding(.horizontal, 14)
        .frame(height: 44)
        .background(
            (isSelected || isCursor)
                ? p.activeWarmWash
                : (hovered ? p.hoverFill : Color.clear)
        )
        .contentShape(Rectangle())
        .onTapGesture {
            let mods = NSEvent.modifierFlags
            model.handleCardClick(
                docID: row.id,
                commandHeld: mods.contains(.command),
                shiftHeld: mods.contains(.shift)
            )
        }
        .onHover { over in
            hovered = over
            if over {
                model.hoverState.hoveredRow = row
            } else if model.hoverState.hoveredRow?.id == row.id {
                model.hoverState.hoveredRow = nil
            }
        }
        .onDrag {
            let dragIDs = (isSelected && model.selectedIDs.count > 1)
                ? model.rows.map(\.id).filter { model.selectedIDs.contains($0) }
                : [row.id]
            return LibraryDropHelper.makeProvider(docIDs: dragIDs)
        }
        .contextMenu {
            LibraryDocumentContextMenu(
                row: row,
                model: model,
                workspaceStore: workspaceStore,
                onBeginRenameDoc: onBeginRenameDoc
            )
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(row.accessibilityLabel)
        .accessibilityAction(named: "Open") { model.onOpenDocument?(row.id) }
        .accessibilityAction(named: "Show Info") { model.openInspector(for: [row.id]) }
    }
}

// ---------------------------------------------------------------------------
// Shared Context Menu for Grid Cards & List Rows
// ---------------------------------------------------------------------------

private struct LibraryDocumentContextMenu: View {
    let row: LibraryRow
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let onBeginRenameDoc: (LibraryRow) -> Void

    private var targetIDs: [String] {
        if model.selectedIDs.contains(row.id) && model.selectedIDs.count > 1 {
            return model.rows.map(\.id).filter { model.selectedIDs.contains($0) }
        }
        return [row.id]
    }

    var body: some View {
        let targets = targetIDs
        let isMulti = targets.count > 1
        let readOnly = model.isPersistenceReadOnly
        let topTags = Array(model.tagCounts.sorted { lhs, rhs in
            if lhs.count != rhs.count { return lhs.count > rhs.count }
            return lhs.display.localizedStandardCompare(rhs.display) == .orderedAscending
        }.prefix(12))

        Button("Open") {
            model.onOpenDocument?(row.id)
        }

        Button(isMulti ? "Tags & Info (\(targets.count) Selected)…" : "Tags & Info…") {
            model.openInspector(for: targets)
        }

        if !isMulti {
            Button("Reveal in Finder") {
                if let url = row.doc.preferredURL {
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                }
            }
            .disabled(!row.isAvailable)
        }

        if !readOnly {
            if !isMulti {
                Button("Rename…") {
                    onBeginRenameDoc(row)
                }
            }

            Divider()

            Menu("Tags") {
                ForEach(topTags) { tag in
                    let allHaveTag = targets.allSatisfy { id in
                        guard let d = workspaceStore.documents[id] else { return false }
                        return workspaceStore.sanitizedTags(for: d).contains { WorkspaceStore.tagKey($0) == tag.key }
                    }
                    Button {
                        if allHaveTag {
                            workspaceStore.removeTag(key: tag.key, fromDocumentIDs: targets)
                        } else {
                            _ = workspaceStore.addTag(tag.display, toDocumentIDs: targets)
                        }
                        model.recomputeNow()
                    } label: {
                        Label("#\(tag.display)", systemImage: allHaveTag ? "checkmark" : "")
                    }
                }
                if !topTags.isEmpty {
                    Divider()
                }
                Button("Edit Tags…") {
                    model.openInspector(for: targets)
                }
            }

            Menu("Add to Workspace") {
                ForEach(workspaceStore.workspaces) { ws in
                    let alreadyIn = targets.allSatisfy { ws.documentIDs.contains($0) }
                    Button {
                        for id in targets {
                            workspaceStore.addDocument(id: id, toWorkspace: ws.id)
                        }
                        model.recomputeNow()
                        model.showToast("Added to \(ws.name)")
                    } label: {
                        Label(ws.name, systemImage: alreadyIn ? "checkmark" : ws.icon)
                    }
                }
            }

            if case .workspace(let wsID) = model.query.scope,
               let ws = workspaceStore.workspaces.first(where: { $0.id == wsID }) {
                Button("Remove from \(ws.name)") {
                    for id in targets {
                        workspaceStore.removeDocument(id: id, fromWorkspace: wsID)
                    }
                    model.recomputeNow()
                }
            }

            Divider()

            Button(isMulti ? "Remove \(targets.count) from Library…" : "Remove from Library…", role: .destructive) {
                model.confirmRemoveDocIDs = targets
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Floating Right-Side Paper Inspector (Title, Tag Token Editor, Workspaces, Info)
// ---------------------------------------------------------------------------

private struct LibraryInspectorSheetView: View {
    let docIDs: [String]
    @ObservedObject var model: LibraryModel
    @ObservedObject var workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let palette: LibraryPalette

    @State private var titleDraft: String = ""
    @State private var tagInput: String = ""
    @State private var selectedSuggestionIdx: Int = 0
    @State private var suggestionCursorActive: Bool = false
    @FocusState private var tagFieldFocused: Bool

    private var docs: [LibraryDocument] {
        docIDs.compactMap { workspaceStore.documents[$0] }
    }

    private var singleDoc: LibraryDocument? {
        docs.count == 1 ? docs.first : nil
    }

    private var singleRow: LibraryRow? {
        guard let id = singleDoc?.id else { return nil }
        return model.rows.first(where: { $0.id == id })
    }

    private var aggregatedTags: [(key: String, display: String, sharedByAll: Bool)] {
        let canonical = workspaceStore.canonicalTagSpellings()
        var counts: [String: Int] = [:]
        var order: [String] = []
        var displayByKey: [String: String] = [:]
        for doc in docs {
            let clean = WorkspaceStore.sanitizeTags(doc.tags, canonicalMap: canonical) ?? []
            for tag in clean {
                let k = WorkspaceStore.tagKey(tag)
                if counts[k] == nil {
                    order.append(k)
                    displayByKey[k] = canonical[k] ?? tag
                }
                counts[k, default: 0] += 1
            }
        }
        let total = max(1, docs.count)
        return order.map { k in
            (key: k, display: displayByKey[k] ?? k, sharedByAll: (counts[k] ?? 0) == total)
        }
    }

    var body: some View {
        let p = palette
        let tagEntries = aggregatedTags
        let fullyAppliedKeys = Set(tagEntries.filter(\.sharedByAll).map(\.key))
        let suggestions = Array(
            FuzzyMatcher.rankTagSuggestions(
                query: tagInput,
                tags: model.tagCounts,
                excludingKeys: fullyAppliedKeys
            ).prefix(6)
        )

        VStack(alignment: .leading, spacing: 0) {
            // Header
            HStack {
                Text(singleDoc != nil ? "Document Info" : "\(docs.count) Documents Selected")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(p.textPrimary)
                Spacer()
                Button {
                    model.closeInspector()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(p.textSecondary)
                        .frame(width: 24, height: 24)
                        .background(p.inputFill, in: Circle())
                }
                .buttonStyle(.plain)
                .help("Close inspector (Esc)")
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)

            Rectangle().fill(p.divider).frame(height: 0.5)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 14) {
                    if let doc = singleDoc {
                        // Crisp Cover Preview + Editable Title
                        if let row = singleRow {
                            HStack {
                                Spacer()
                                LibraryCardCoverView(
                                    row: row,
                                    cardCovers: coverStore.cards,
                                    coverStore: coverStore,
                                    darkMode: model.darkMode,
                                    palette: p
                                )
                                .frame(width: 116, height: 154)
                                Spacer()
                            }
                            .padding(.top, 2)
                        }

                        VStack(alignment: .leading, spacing: 4) {
                            Text("TITLE")
                                .font(.system(size: 9.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(p.textTertiary)
                            TextField("", text: $titleDraft)
                                .textFieldStyle(.plain)
                                .font(.system(size: 14, weight: .semibold, design: .serif))
                                .foregroundStyle(p.textPrimary)
                                .disabled(model.isPersistenceReadOnly)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 6)
                                .background(RoundedRectangle(cornerRadius: 6).fill(p.inputFill))
                                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(p.divider, lineWidth: 0.5))
                                .onSubmit {
                                    workspaceStore.renameDocument(id: doc.id, to: titleDraft)
                                    model.recomputeNow()
                                }
                        }
                    }

                    // Tags Token Editor
                    VStack(alignment: .leading, spacing: 7) {
                        HStack {
                            Text("TAGS")
                                .font(.system(size: 9.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(p.textTertiary)
                            Spacer()
                            if !tagEntries.isEmpty {
                                Text("\(tagEntries.count)")
                                    .font(.system(size: 10).monospacedDigit())
                                    .foregroundStyle(p.textTertiary)
                            }
                        }

                        if !tagEntries.isEmpty {
                            InspectorTagWrapLayout(spacing: 5) {
                                ForEach(tagEntries, id: \.key) { entry in
                                    HStack(spacing: 4) {
                                        Button {
                                            if !entry.sharedByAll && !model.isPersistenceReadOnly {
                                                _ = workspaceStore.addTag(entry.display, toDocumentIDs: docIDs)
                                                model.recomputeNow()
                                            }
                                        } label: {
                                            Text("#\(entry.display)")
                                                .font(.system(size: 11, weight: .medium))
                                                .foregroundStyle(p.textPrimary)
                                        }
                                        .buttonStyle(.plain)

                                        if !model.isPersistenceReadOnly {
                                            Button {
                                                workspaceStore.removeTag(key: entry.key, fromDocumentIDs: docIDs)
                                                model.recomputeNow()
                                            } label: {
                                                Image(systemName: "xmark")
                                                    .font(.system(size: 8.5, weight: .bold))
                                                    .foregroundStyle(p.textTertiary)
                                            }
                                            .buttonStyle(.plain)
                                        }
                                    }
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 3.5)
                                    .background(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .fill(entry.sharedByAll ? p.selectedFill : Color.clear)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .strokeBorder(
                                                entry.sharedByAll ? p.hairline : p.textTertiary.opacity(0.6),
                                                style: entry.sharedByAll
                                                    ? StrokeStyle(lineWidth: 0.6)
                                                    : StrokeStyle(lineWidth: 0.8, dash: [3, 2])
                                            )
                                    )
                                }
                            }
                        }

                        if !model.isPersistenceReadOnly {
                            HStack(spacing: 6) {
                                Text("#")
                                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(p.textTertiary)
                                TextField(
                                    "",
                                    text: $tagInput,
                                    prompt: Text("Add tag (Return or comma)…").foregroundStyle(p.textTertiary)
                                )
                                .textFieldStyle(.plain)
                                .font(.system(size: 12))
                                .foregroundStyle(p.textPrimary)
                                .focused($tagFieldFocused)
                                .onSubmit {
                                    commitTagInput(suggestions: suggestions)
                                }
                                .onKeyPress(.delete) {
                                    if tagInput.isEmpty, let last = tagEntries.last {
                                        workspaceStore.removeTag(key: last.key, fromDocumentIDs: docIDs)
                                        model.recomputeNow()
                                        return .handled
                                    }
                                    return .ignored
                                }
                                .onKeyPress(.downArrow) {
                                    if !suggestions.isEmpty {
                                        if suggestionCursorActive {
                                            selectedSuggestionIdx = (selectedSuggestionIdx + 1) % suggestions.count
                                        } else {
                                            suggestionCursorActive = true
                                            selectedSuggestionIdx = 0
                                        }
                                        return .handled
                                    }
                                    return .ignored
                                }
                                .onKeyPress(.upArrow) {
                                    if !suggestions.isEmpty {
                                        if suggestionCursorActive {
                                            selectedSuggestionIdx = (selectedSuggestionIdx - 1 + suggestions.count) % suggestions.count
                                        } else {
                                            suggestionCursorActive = true
                                            selectedSuggestionIdx = suggestions.count - 1
                                        }
                                        return .handled
                                    }
                                    return .ignored
                                }
                                .onChange(of: tagInput) { _, newVal in
                                    selectedSuggestionIdx = 0
                                    suggestionCursorActive = false
                                    if newVal.contains(",") {
                                        let bounded = String(newVal.prefix(4096))
                                        let parts = bounded
                                            .split(separator: ",", maxSplits: 65, omittingEmptySubsequences: true)
                                            .map(String.init)
                                        let res = workspaceStore.addTags(parts, toDocumentIDs: docIDs)
                                        tagInput = ""
                                        model.recomputeNow()
                                        if res.skippedCount > 0 {
                                            model.showToast("Added \(res.added.count) tags · \(res.skippedCount) skipped (cap reached)")
                                        }
                                    }
                                }
                            }
                            .padding(.horizontal, 8)
                            .frame(height: 28)
                            .background(RoundedRectangle(cornerRadius: 6).fill(p.inputFill))
                            .overlay(
                                RoundedRectangle(cornerRadius: 6)
                                    .strokeBorder(tagFieldFocused ? p.accent.opacity(0.75) : p.divider, lineWidth: tagFieldFocused ? 1 : 0.5)
                            )

                            if !suggestions.isEmpty {
                                VStack(alignment: .leading, spacing: 2) {
                                    ForEach(Array(suggestions.enumerated()), id: \.element.id) { idx, item in
                                        Button {
                                            _ = workspaceStore.addTag(item.display, toDocumentIDs: docIDs)
                                            tagInput = ""
                                            model.recomputeNow()
                                        } label: {
                                            HStack(spacing: 6) {
                                                Text("#\(item.display)")
                                                    .font(.system(size: 11.5, weight: .medium))
                                                    .foregroundStyle(p.textPrimary)
                                                Spacer()
                                                Text("\(item.count)")
                                                    .font(.system(size: 10).monospacedDigit())
                                                    .foregroundStyle(p.textTertiary)
                                            }
                                            .padding(.horizontal, 8)
                                            .padding(.vertical, 4)
                                            .background(
                                                RoundedRectangle(cornerRadius: 5)
                                                    .fill(suggestionCursorActive && idx == selectedSuggestionIdx ? p.selectedFill : p.anchorFill)
                                            )
                                            .contentShape(Rectangle())
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                            }
                        }
                    }

                    Rectangle().fill(p.divider).frame(height: 0.5)

                    // Workspaces Assignment Chips
                    VStack(alignment: .leading, spacing: 7) {
                        Text("WORKSPACES")
                            .font(.system(size: 9.5, weight: .semibold))
                            .tracking(0.6)
                            .foregroundStyle(p.textTertiary)

                        InspectorTagWrapLayout(spacing: 5) {
                            ForEach(workspaceStore.workspaces) { ws in
                                let allIn = !docIDs.isEmpty && docIDs.allSatisfy { ws.documentIDs.contains($0) }
                                let someIn = !allIn && docIDs.contains { ws.documentIDs.contains($0) }
                                Button {
                                    guard !model.isPersistenceReadOnly else { return }
                                    if allIn {
                                        for id in docIDs {
                                            workspaceStore.removeDocument(id: id, fromWorkspace: ws.id)
                                        }
                                    } else {
                                        for id in docIDs {
                                            workspaceStore.addDocument(id: id, toWorkspace: ws.id)
                                        }
                                    }
                                    model.recomputeNow()
                                } label: {
                                    HStack(spacing: 5) {
                                        Image(systemName: ws.icon)
                                            .font(.system(size: 10))
                                        Text(ws.name)
                                            .font(.system(size: 11, weight: allIn ? .semibold : .medium))
                                    }
                                    .foregroundStyle(allIn ? p.activeAccentInk : p.textSecondary)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .fill(allIn ? p.activeWarmWash : p.anchorFill)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .strokeBorder(
                                                allIn ? p.activeAccentInk.opacity(0.45) : (someIn ? p.activeAccentInk.opacity(0.4) : p.hairline),
                                                style: someIn ? StrokeStyle(lineWidth: 0.8, dash: [3, 2]) : StrokeStyle(lineWidth: 0.6)
                                            )
                                    )
                                }
                                .buttonStyle(.plain)
                                .disabled(model.isPersistenceReadOnly)
                            }
                        }
                    }

                    // Single-Document Read-Only Metadata
                    if let doc = singleDoc, let row = singleRow {
                        Rectangle().fill(p.divider).frame(height: 0.5)

                        VStack(alignment: .leading, spacing: 6) {
                            Text("DETAILS")
                                .font(.system(size: 9.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(p.textTertiary)

                            metadataRow("Format", value: row.formatLabel, palette: p)
                            if let pages = doc.pageCount, pages > 0 {
                                metadataRow("Pages", value: "\(pages)", palette: p)
                            }
                            if let caps = doc.chapterCount, caps > 0 {
                                metadataRow("Chapters", value: "\(caps)", palette: p)
                            }
                            metadataRow(
                                "Progress",
                                value: row.isStarted
                                    ? "p. \(doc.lastPage1 ?? 1) · \(row.progressPercentText ?? "0%")"
                                    : "Not started",
                                palette: p
                            )
                            metadataRow("Last opened", value: row.fullDateText, palette: p)
                            metadataRow("Status", value: row.isAvailable ? "Available" : "Missing on disk", palette: p)

                            if !row.shortPathText.isEmpty {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("Path")
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(p.textTertiary)
                                    Text(row.shortPathText)
                                        .font(.system(size: 10.5, design: .monospaced))
                                        .foregroundStyle(p.textSecondary)
                                        .lineLimit(2)
                                        .truncationMode(.middle)
                                }
                                .padding(.top, 2)
                            }
                        }
                    }
                }
                .padding(14)
            }

            if let doc = singleDoc {
                Rectangle().fill(p.divider).frame(height: 0.5)
                VStack(spacing: 7) {
                    Button {
                        if let url = doc.preferredURL {
                            NSWorkspace.shared.activateFileViewerSelecting([url])
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "folder")
                                .font(.system(size: 11))
                            Text("Reveal in Finder")
                                .font(.system(size: 12, weight: .medium))
                        }
                        .foregroundStyle(p.textPrimary)
                        .frame(maxWidth: .infinity)
                        .frame(height: 30)
                        .background(RoundedRectangle(cornerRadius: 7).fill(p.inputFill))
                        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(p.hairline, lineWidth: 0.6))
                    }
                    .buttonStyle(.plain)

                    Button {
                        model.onOpenDocument?(doc.id)
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "book")
                                .font(.system(size: 11))
                            Text("Open in Reader")
                                .font(.system(size: 12, weight: .semibold))
                        }
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .frame(maxWidth: .infinity)
                        .frame(height: 32)
                        .background(RoundedRectangle(cornerRadius: 7).fill(ContactSheetStyle.pillFill(dark: p.dark)))
                        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(ContactSheetStyle.stroke(dark: p.dark), lineWidth: 0.6))
                    }
                    .buttonStyle(.plain)
                }
                .padding(12)
            }
        }
        .onAppear {
            titleDraft = singleDoc?.title ?? ""
            DispatchQueue.main.async { tagFieldFocused = true }
        }
        .onChange(of: docIDs) { _, _ in
            titleDraft = singleDoc?.title ?? ""
            tagInput = ""
        }
    }

    private func commitTagInput(suggestions: [TagCountItem]) {
        if suggestionCursorActive, selectedSuggestionIdx >= 0, selectedSuggestionIdx < suggestions.count {
            _ = workspaceStore.addTag(suggestions[selectedSuggestionIdx].display, toDocumentIDs: docIDs)
            tagInput = ""
            suggestionCursorActive = false
            selectedSuggestionIdx = 0
            model.recomputeNow()
            return
        }
        let trimmed = tagInput.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return }
        _ = workspaceStore.addTag(trimmed, toDocumentIDs: docIDs)
        tagInput = ""
        suggestionCursorActive = false
        model.recomputeNow()
    }

    @ViewBuilder
    private func metadataRow(_ label: String, value: String, palette p: LibraryPalette) -> some View {
        HStack {
            Text(label)
                .font(.system(size: 11))
                .foregroundStyle(p.textTertiary)
            Spacer()
            Text(value)
                .font(.system(size: 11, weight: .medium).monospacedDigit())
                .foregroundStyle(p.textSecondary)
                .lineLimit(1)
        }
    }
}

private struct InspectorTagWrapLayout: Layout {
    var spacing: CGFloat = 5

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxW = proposal.width ?? 260
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowH: CGFloat = 0
        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > 0 && x + sz.width > maxW {
                x = 0
                y += rowH + spacing
                rowH = 0
            }
            x += sz.width + spacing
            rowH = max(rowH, sz.height)
        }
        return CGSize(width: maxW, height: y + rowH)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var rowH: CGFloat = 0
        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > bounds.minX && x + sz.width > bounds.maxX {
                x = bounds.minX
                y += rowH + spacing
                rowH = 0
            }
            sub.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(sz))
            x += sz.width + spacing
            rowH = max(rowH, sz.height)
        }
    }
}

// ---------------------------------------------------------------------------
// Isolated Bottom Status Bar (Observes ONLY hoverState)
// ---------------------------------------------------------------------------

private struct LibraryStatusBarView: View {
    @ObservedObject var hoverState: LibraryHoverState
    let shownCount: Int
    let totalCount: Int
    let tagCount: Int
    let selectedCount: Int
    let indexingText: String?
    let palette: LibraryPalette

    var body: some View {
        let p = palette
        HStack(spacing: 10) {
            if let hovered = hoverState.hoveredRow {
                Text(hovered.statusBarText)
                    .font(.system(size: 11).monospacedDigit())
                    .foregroundStyle(p.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            } else {
                let summary: String = {
                    if shownCount != totalCount {
                        return "Showing \(shownCount) of \(totalCount) \(totalCount == 1 ? "document" : "documents")"
                    }
                    let docWord = totalCount == 1 ? "document" : "documents"
                    if tagCount > 0 {
                        let tagWord = tagCount == 1 ? "tag" : "tags"
                        return "\(totalCount) \(docWord) · \(tagCount) \(tagWord)"
                    }
                    return "\(totalCount) \(docWord)"
                }()
                Text(summary)
                    .font(.system(size: 11).monospacedDigit())
                    .foregroundStyle(p.textTertiary)
                    .lineLimit(1)

                if selectedCount > 1 {
                    Text("· \(selectedCount) selected")
                        .font(.system(size: 11, weight: .medium).monospacedDigit())
                        .foregroundStyle(p.accent)
                }
            }

            Spacer(minLength: 8)

            if let idx = indexingText {
                HStack(spacing: 5) {
                    ProgressView()
                        .controlSize(.mini)
                        .scaleEffect(0.75)
                    Text(idx)
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(p.textSecondary)
                        .lineLimit(1)
                }
            }
        }
        .padding(.horizontal, 22)
        .frame(height: 26)
    }
}

// ---------------------------------------------------------------------------
// Clean Inline Rename Sheet (Document or Tag Rename / Merge)
// ---------------------------------------------------------------------------

private struct RenameSheetView: View {
    let title: String
    let subtitle: String
    let placeholder: String
    @Binding var text: String
    let palette: LibraryPalette
    let onCancel: () -> Void
    let onCommit: (String) -> Void
    @FocusState private var fieldFocused: Bool

    var body: some View {
        let p = palette
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.system(size: 14, weight: .semibold, design: .serif))
                .foregroundStyle(p.textPrimary)

            Text(subtitle)
                .font(.system(size: 11.5))
                .foregroundStyle(p.textSecondary)

            TextField(placeholder, text: $text)
                .textFieldStyle(.plain)
                .font(.system(size: 13))
                .foregroundStyle(p.textPrimary)
                .focused($fieldFocused)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: 6).fill(p.inputFill))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(p.accent.opacity(0.7), lineWidth: 1))
                .onSubmit { onCommit(text) }

            HStack {
                Spacer()
                Button("Cancel", action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("Save") { onCommit(text) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.top, 4)
        }
        .padding(18)
        .frame(width: 340)
        .background(p.paper)
        .preferredColorScheme(p.dark ? .dark : .light)
        .onAppear {
            DispatchQueue.main.async { fieldFocused = true }
        }
    }
}
