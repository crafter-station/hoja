import AppKit
import SwiftUI
import UniformTypeIdentifiers

// ---------------------------------------------------------------------------
// Unified Paper Sheet Sidebar Palette ("Hoja índice" — Option C)
// Shared by WorkspaceSidebarView and SidebarNotesTabView (zero duplication).
// ---------------------------------------------------------------------------

struct SidebarPaperPalette {
    let dark: Bool

    /// Matches Hoja's page sheet material in Light Warm Paper & OKLab Dark.
    var paper: Color {
        dark
            ? Color(red: 0.131, green: 0.131, blue: 0.133)
            : Color(red: 0.984, green: 0.980, blue: 0.965)
    }

    var anchorFill: Color {
        dark ? Color.white.opacity(0.032) : Color.black.opacity(0.026)
    }

    var hairline: Color {
        dark ? Color.white.opacity(0.10) : Color.black.opacity(0.085)
    }

    var divider: Color {
        dark ? Color.white.opacity(0.085) : Color.black.opacity(0.075)
    }

    var hoverFill: Color {
        dark ? Color.white.opacity(0.052) : Color.black.opacity(0.038)
    }

    var selectedFill: Color {
        dark ? Color.white.opacity(0.092) : Color.black.opacity(0.062)
    }

    var inputFill: Color {
        dark ? Color.white.opacity(0.058) : Color.black.opacity(0.042)
    }

    var textPrimary: Color {
        dark ? Color.white.opacity(0.93) : Color(red: 0.085, green: 0.085, blue: 0.092)
    }

    var textSecondary: Color {
        dark ? Color.white.opacity(0.68) : Color(red: 0.30, green: 0.29, blue: 0.27)
    }

    /// >= 5:1 contrast on both Light (#FBFAF6) and Dark (#212122) sheets.
    var textTertiary: Color {
        dark ? Color.white.opacity(0.50) : Color(red: 0.44, green: 0.43, blue: 0.40)
    }

    var coverMat: Color {
        dark ? Color.white.opacity(0.06) : Color.black.opacity(0.04)
    }

    var coverStroke: Color {
        dark ? Color.white.opacity(0.16) : Color.black.opacity(0.14)
    }

    var accent: Color { ContactSheetStyle.accentOrange }
    var mint: Color { ContactSheetStyle.accentMint }
    var amber: Color { ContactSheetStyle.accentAmber }

    /// Shared H3 "Wash Cálido" active highlight used across Index, Bookmarks, and Library Home sidebar.
    var activeAccentInk: Color {
        dark ? accent : Color(red: 0.78, green: 0.31, blue: 0.06)
    }

    var activeWarmWash: Color {
        activeAccentInk.opacity(dark ? 0.13 : 0.10)
    }
}

// ---------------------------------------------------------------------------
// Low-Frequency Sidebar State (Isolated from 12 Hz BoardViewModel.telemetry)
// ---------------------------------------------------------------------------

final class SidebarChromeState: ObservableObject {
    @Published var darkMode: Bool = false
    @Published var sidebarTab: SidebarTab = .workspaces
    @Published var activeDocumentID: String? = nil
    @Published var activeDocumentTitle: String = "Hoja"
    @Published var currentPageIndex: Int = 0
    @Published var activePageCount: Int = 0
    @Published var inspectedAnnotationID: String? = nil
    @Published var libraryFilterQuery: String = ""
    @Published var indexFilterQuery: String = ""
    @Published var notesFilterQuery: String = ""
    @Published var focusLibraryFilterTick: Int = 0
    @Published var focusIndexFilterTick: Int = 0
    @Published var focusNotesFilterTick: Int = 0
    @Published var locateCurrentOutlineTick: Int = 0
    @Published var createWorkspaceFocusTick: Int = 0

    var onCloseOverlays: (() -> Void)?
    var onSelectSidebarTab: ((SidebarTab) -> Void)?
    var onJumpToAnnotation: ((AnnotationRecord) -> Void)?
    var onDismissInspector: (() -> Void)?
    var onJumpToOutlinePage: ((Int, Double?, String?) -> Void)?
    var onToggleBookmark: ((String, Int) -> Void)?

    func selectTab(_ tab: SidebarTab) {
        if sidebarTab != tab {
            sidebarTab = tab
        }
        onSelectSidebarTab?(tab)
    }
}

// ---------------------------------------------------------------------------
// Miniature Book Cover View (Portrait & Landscape Safe + Active Orange Ring)
// ---------------------------------------------------------------------------

struct BookCoverThumbnailView: View {
    let doc: LibraryDocument
    @ObservedObject var coverStore: CoverStore
    let darkMode: Bool
    let isActive: Bool
    let isIndexing: Bool
    let isAvailable: Bool
    let boxSize: CGSize
    let palette: SidebarPaperPalette

    private var coverImage: NSImage? {
        coverStore.coverImage(for: doc, darkMode: darkMode)
    }

    var body: some View {
        let p = palette
        ZStack {
            if let img = coverImage {
                Image(nsImage: img)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 2.2, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 2.2, style: .continuous)
                            .strokeBorder(
                                isActive ? p.accent : p.coverStroke,
                                lineWidth: isActive ? 1.8 : 0.55
                            )
                    )
                    .shadow(
                        color: isActive ? p.accent.opacity(darkMode ? 0.34 : 0.24) : Color.black.opacity(darkMode ? 0.35 : 0.12),
                        radius: isActive ? 4 : 1.5,
                        y: 1
                    )
            } else {
                // Minimalist miniature paper placeholder (portrait aspect)
                RoundedRectangle(cornerRadius: 2.2, style: .continuous)
                    .fill(p.paper)
                    .overlay(
                        VStack(alignment: .leading, spacing: 3) {
                            RoundedRectangle(cornerRadius: 0.7)
                                .fill(p.textTertiary.opacity(0.42))
                                .frame(width: boxSize.width * 0.52, height: 2)
                            RoundedRectangle(cornerRadius: 0.7)
                                .fill(p.textTertiary.opacity(0.24))
                                .frame(width: boxSize.width * 0.68, height: 1.5)
                            RoundedRectangle(cornerRadius: 0.7)
                                .fill(p.textTertiary.opacity(0.20))
                                .frame(width: boxSize.width * 0.60, height: 1.5)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 4)
                        .padding(.top, 6)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 2.2, style: .continuous)
                            .strokeBorder(
                                isActive ? p.accent : p.coverStroke,
                                lineWidth: isActive ? 1.8 : 0.6
                            )
                    )
            }

            if isIndexing {
                RoundedRectangle(cornerRadius: 2.2, style: .continuous)
                    .fill(p.paper.opacity(0.76))
                ProgressView()
                    .controlSize(.mini)
                    .scaleEffect(0.72)
            } else if !isAvailable {
                VStack {
                    HStack {
                        Spacer()
                        Circle()
                            .fill(p.amber)
                            .frame(width: 6.5, height: 6.5)
                            .overlay(Circle().strokeBorder(p.paper, lineWidth: 1))
                            .offset(x: 2, y: -2)
                    }
                    Spacer()
                }
            }
        }
        .frame(width: boxSize.width, height: boxSize.height)
        .onAppear {
            coverStore.ensureCover(for: doc, darkMode: darkMode)
        }
        .onChange(of: darkMode) { _, newDark in
            coverStore.ensureCover(for: doc, darkMode: newDark)
        }
        .onChange(of: doc.pdfModTime) { _, _ in
            coverStore.ensureCover(for: doc, darkMode: darkMode)
        }
    }
}

// ---------------------------------------------------------------------------
// Drag & Drop Payload Helper
// ---------------------------------------------------------------------------

private struct SidebarDocDragPayload: Codable {
    let kind: String
    let docID: String
    let sourceWorkspaceID: String?

    init(docID: String, sourceWorkspaceID: String?) {
        self.kind = "hoja.sidebar.doc.v1"
        self.docID = docID
        self.sourceWorkspaceID = sourceWorkspaceID
    }
}

private enum SidebarDropHelper {
    static let acceptedTypes: [UTType] = [.fileURL, .utf8PlainText]

    static func makeProvider(docID: String, sourceWorkspaceID: String?) -> NSItemProvider {
        let payload = SidebarDocDragPayload(docID: docID, sourceWorkspaceID: sourceWorkspaceID)
        if let data = try? JSONEncoder().encode(payload),
           let str = String(data: data, encoding: .utf8) {
            return NSItemProvider(object: str as NSString)
        }
        return NSItemProvider(object: docID as NSString)
    }

    static func handleDrop(
        providers: [NSItemProvider],
        targetWorkspaceID: String,
        beforeDocID: String? = nil,
        store: WorkspaceStore
    ) -> Bool {
        var handled = false
        var collectedURLs: [URL] = []
        let group = DispatchGroup()
        let urlLock = NSLock()

        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                handled = true
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                    defer { group.leave() }
                    var resolved: URL? = nil
                    if let data = item as? Data {
                        resolved = URL(dataRepresentation: data, relativeTo: nil)
                    } else if let url = item as? URL {
                        resolved = url
                    } else if let str = item as? String {
                        resolved = URL(string: str)
                    }
                    if let url = resolved, WorkspaceStore.isReadableRegularFile(url) {
                        let ext = url.pathExtension.lowercased()
                        if ext == "pdf" || ext == "epub" || ext == "hoja-board" {
                            urlLock.lock()
                            collectedURLs.append(url)
                            urlLock.unlock()
                        }
                    }
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.utf8PlainText.identifier) {
                handled = true
                provider.loadItem(forTypeIdentifier: UTType.utf8PlainText.identifier, options: nil) { item, _ in
                    var text: String? = nil
                    if let data = item as? Data {
                        text = String(data: data, encoding: .utf8)
                    } else if let str = item as? String {
                        text = str
                    }
                    guard let raw = text,
                          let data = raw.data(using: .utf8),
                          let payload = try? JSONDecoder().decode(SidebarDocDragPayload.self, from: data),
                          payload.kind == "hoja.sidebar.doc.v1" else {
                        return
                    }
                    DispatchQueue.main.async {
                        if let srcWS = payload.sourceWorkspaceID {
                            store.moveDocument(
                                id: payload.docID,
                                fromWorkspace: srcWS,
                                toWorkspace: targetWorkspaceID,
                                beforeDocID: beforeDocID
                            )
                        } else {
                            store.addDocument(
                                id: payload.docID,
                                toWorkspace: targetWorkspaceID,
                                beforeDocID: beforeDocID
                            )
                        }
                    }
                }
            }
        }

        group.notify(queue: .main) {
            urlLock.lock()
            let urls = collectedURLs
            urlLock.unlock()
            if !urls.isEmpty {
                store.onImportPDFURLs?(urls, targetWorkspaceID)
            }
        }
        return handled
    }
}

// ---------------------------------------------------------------------------
// Root Floating Paper Index Sheet ("Hoja índice")
// ---------------------------------------------------------------------------

struct WorkspaceSidebarView: View {
    @ObservedObject var workspaceStore: WorkspaceStore
    @ObservedObject var sidebarState: SidebarChromeState
    @ObservedObject var annotationStore: DocumentAnnotationStore
    @ObservedObject var outlineStore: DocumentOutlineStore
    @ObservedObject var coverStore: CoverStore

    @State private var newWorkspaceName: String = ""
    @State private var renamingWorkspaceID: String? = nil
    @State private var renameWorkspaceDraft: String = ""
    @State private var renamingDocKey: String? = nil
    @State private var renamingDocTargetID: String? = nil
    @State private var renameDocDraft: String = ""
    @State private var copiedNotesFeedback: Bool = false
    @State private var showAllRecents: Bool = false

    @FocusState private var newWorkspaceFocused: Bool
    @FocusState private var libraryFilterFocused: Bool
    @FocusState private var renameWorkspaceFocused: Bool
    @FocusState private var renameDocFocused: Bool

    private var palette: SidebarPaperPalette { SidebarPaperPalette(dark: sidebarState.darkMode) }

    var body: some View {
        let p = palette
        let noteCount = annotationStore.allVisibleItems.count
        let activeDoc = sidebarState.activeDocumentID.flatMap { workspaceStore.document(forID: $0) }

        VStack(spacing: 0) {
            // Editorial Text-Tab Header: Library | Index | Notes N  +  Single Action Control
            HStack(alignment: .center, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: 11) {
                    editorialTabButton(
                        title: "Library",
                        count: nil,
                        active: sidebarState.sidebarTab == .workspaces,
                        palette: p
                    ) {
                        sidebarState.selectTab(.workspaces)
                    }

                    editorialTabButton(
                        title: "Index",
                        count: nil,
                        active: sidebarState.sidebarTab == .index,
                        palette: p
                    ) {
                        sidebarState.selectTab(.index)
                    }

                    editorialTabButton(
                        title: "Notes",
                        count: noteCount,
                        active: sidebarState.sidebarTab == .notes,
                        palette: p
                    ) {
                        sidebarState.selectTab(.notes)
                    }
                }

                Spacer(minLength: 4)

                Group {
                    if sidebarState.sidebarTab == .notes {
                        if noteCount > 0 {
                            Button {
                                let md = annotationStore.exportMarkdown()
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(md, forType: .string)
                                copiedNotesFeedback = true
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) {
                                    copiedNotesFeedback = false
                                }
                            } label: {
                                Image(systemName: copiedNotesFeedback ? "checkmark" : "doc.on.doc")
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(copiedNotesFeedback ? p.mint : p.textSecondary)
                                    .frame(width: 24, height: 24)
                                    .background(p.inputFill, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .help("Copy all notes as Markdown")
                        } else {
                            Color.clear
                                .frame(width: 24, height: 24)
                        }
                    } else if sidebarState.sidebarTab == .index {
                        let curPage = max(0, sidebarState.currentPageIndex)
                        let safePage1 = curPage < Int.max ? curPage + 1 : Int.max
                        let isBookmarked = activeDoc.map {
                            workspaceStore.isPageBookmarked(curPage, inDocumentID: $0.id)
                        } ?? false
                        let readOnly = workspaceStore.isPersistenceReadOnly
                        Menu {
                            if let doc = activeDoc {
                                Button {
                                    sidebarState.onToggleBookmark?(doc.id, curPage)
                                } label: {
                                    Label(
                                        isBookmarked ? "Remove Bookmark on Page \(safePage1)" : "Bookmark Page \(safePage1)",
                                        systemImage: isBookmarked ? "bookmark.slash" : "bookmark"
                                    )
                                }
                                .disabled(readOnly)
                            }

                            Button {
                                sidebarState.locateCurrentOutlineTick &+= 1
                            } label: {
                                Label("Find Current Section", systemImage: "scope")
                            }
                            .disabled(outlineStore.roots.isEmpty)

                            Divider()

                            Button {
                                outlineStore.expandAll()
                            } label: {
                                Label("Expand All", systemImage: "arrow.up.left.and.arrow.down.right")
                            }
                            .disabled(outlineStore.branchIDs.isEmpty || outlineStore.areAllExpanded)

                            Button {
                                outlineStore.collapseAll()
                            } label: {
                                Label("Collapse All", systemImage: "arrow.down.right.and.arrow.up.left")
                            }
                            .disabled(!outlineStore.hasAnyExpanded)

                            Divider()

                            Button {
                                outlineStore.wrapLongTitles.toggle()
                            } label: {
                                Label(
                                    "Wrap Long Titles",
                                    systemImage: outlineStore.wrapLongTitles ? "checkmark" : "text.alignleft"
                                )
                            }
                        } label: {
                            Image(systemName: "ellipsis")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(p.textSecondary)
                                .frame(width: 24, height: 24)
                                .contentShape(Rectangle())
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .frame(width: 24, height: 24)
                        .background(p.inputFill, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                        .help("Index options")
                    } else {
                        Menu {
                            Button {
                                workspaceStore.onRequestOpenPanel?(workspaceStore.activeWorkspaceID)
                            } label: {
                                Label("Open PDF or EPUB…", systemImage: "doc.badge.plus")
                            }
                            Button {
                                beginCreateWorkspace()
                            } label: {
                                Label("New Workspace…", systemImage: "folder.badge.plus")
                            }
                        } label: {
                            Image(systemName: "plus")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(p.textSecondary)
                                .frame(width: 24, height: 24)
                                .contentShape(Rectangle())
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .frame(width: 24, height: 24)
                        .background(p.inputFill, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                        .help("Open PDF/EPUB (⌘O) or New Workspace (⌘⇧N)")
                    }
                }
                .frame(width: 24, height: 24)
            }
            .frame(height: 24)
            .padding(.horizontal, 14)
            .padding(.top, 11)
            .padding(.bottom, 8)

            if sidebarState.sidebarTab == .notes {
                SidebarNotesTabView(
                    annotationStore: annotationStore,
                    sidebarState: sidebarState,
                    coverStore: coverStore,
                    activeDocument: activeDoc,
                    palette: p
                )
            } else if sidebarState.sidebarTab == .index {
                SidebarIndexTabView(
                    outlineStore: outlineStore,
                    workspaceStore: workspaceStore,
                    sidebarState: sidebarState,
                    coverStore: coverStore,
                    activeDocument: activeDoc,
                    palette: p
                )
            } else {
                let query = sidebarState.libraryFilterQuery
                let visibleWorkspaces = workspaceStore.filteredWorkspaces(matching: query)
                let recentLimit = showAllRecents ? 10_000 : 15
                let recentInfo = workspaceStore.visibleRecentDocuments(matching: query, limit: recentLimit)

                // Inline Library Filter directly under the tabs (no bottom footer).
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(p.textTertiary)

                    TextField(
                        "",
                        text: $sidebarState.libraryFilterQuery,
                        prompt: Text("Filter library…").foregroundStyle(p.textTertiary)
                    )
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    .foregroundStyle(p.textPrimary)
                    .focused($libraryFilterFocused)
                    .onExitCommand {
                        sidebarState.libraryFilterQuery = ""
                        libraryFilterFocused = false
                    }

                    if !sidebarState.libraryFilterQuery.isEmpty {
                        Button {
                            sidebarState.libraryFilterQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 10.5))
                                .foregroundStyle(p.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 8)
                .frame(height: 26)
                .background(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(p.inputFill)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(p.divider, lineWidth: 0.5)
                )
                .padding(.horizontal, 12)
                .padding(.bottom, 9)

                Rectangle()
                    .fill(p.divider)
                    .frame(height: 0.5)
                    .padding(.horizontal, 12)

                // Scrollable Workspaces + Deduplicated Recents List
                ScrollView(.vertical, showsIndicators: false) {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        if workspaceStore.isCreatingWorkspace {
                            inlineNewWorkspaceRow(palette: p)
                                .padding(.horizontal, 12)
                                .padding(.top, 8)
                        }

                        // Pre-registration indexing notice (only when compiling a brand-new PDF not yet in any row)
                        if let status = workspaceStore.indexingStatusText,
                           workspaceStore.indexingDocumentIDs.isEmpty {
                            HStack(spacing: 7) {
                                ProgressView()
                                    .controlSize(.mini)
                                Text(status)
                                    .font(.system(size: 10.5, weight: .medium))
                                    .foregroundStyle(p.textSecondary)
                                    .lineLimit(1)
                                Spacer()
                            }
                            .padding(.horizontal, 14)
                            .padding(.top, 8)
                        }

                        ForEach(visibleWorkspaces) { ws in
                            WorkspaceSectionView(
                                workspace: ws,
                                docs: workspaceStore.documents(in: ws, matching: query),
                                activeDocumentID: workspaceStore.activeDocumentID,
                                indexingDocumentIDs: workspaceStore.indexingDocumentIDs,
                                allWorkspaces: workspaceStore.workspaces,
                                isFiltering: !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                                isRenamingWorkspace: renamingWorkspaceID == ws.id,
                                renameWorkspaceDraft: $renameWorkspaceDraft,
                                renameWorkspaceFocused: $renameWorkspaceFocused,
                                renamingDocKey: renamingDocKey,
                                renameDocDraft: $renameDocDraft,
                                renameDocFocused: $renameDocFocused,
                                palette: p,
                                workspaceStore: workspaceStore,
                                coverStore: coverStore,
                                onCommitWorkspaceRename: commitWorkspaceRename,
                                onCancelWorkspaceRename: { renamingWorkspaceID = nil },
                                onBeginWorkspaceRename: {
                                    sidebarState.onCloseOverlays?()
                                    renamingDocKey = nil
                                    renamingDocTargetID = nil
                                    renamingWorkspaceID = ws.id
                                    renameWorkspaceDraft = ws.name
                                    DispatchQueue.main.async { renameWorkspaceFocused = true }
                                },
                                onBeginDocRename: { doc in
                                    sidebarState.onCloseOverlays?()
                                    renamingWorkspaceID = nil
                                    renamingDocKey = "\(ws.id)::\(doc.id)"
                                    renamingDocTargetID = doc.id
                                    renameDocDraft = doc.title
                                    DispatchQueue.main.async { renameDocFocused = true }
                                },
                                onCommitDocRename: commitDocRename,
                                onCancelDocRename: {
                                    renamingDocKey = nil
                                    renamingDocTargetID = nil
                                }
                            )
                        }

                        if visibleWorkspaces.isEmpty && !query.isEmpty && recentInfo.shown.isEmpty {
                            Text("No matching workspaces or books")
                                .font(.system(size: 11.5))
                                .foregroundStyle(p.textTertiary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                        }

                        if !recentInfo.shown.isEmpty {
                            Rectangle()
                                .fill(p.divider)
                                .frame(height: 0.5)
                                .padding(.horizontal, 12)
                                .padding(.top, 2)

                            RecentsSectionView(
                                recents: recentInfo.shown,
                                totalCount: recentInfo.totalCount,
                                isShowingAll: showAllRecents,
                                isCollapsed: workspaceStore.prefs.isRecentsCollapsed && query.isEmpty,
                                activeDocumentID: workspaceStore.activeDocumentID,
                                indexingDocumentIDs: workspaceStore.indexingDocumentIDs,
                                allWorkspaces: workspaceStore.workspaces,
                                palette: p,
                                workspaceStore: workspaceStore,
                                coverStore: coverStore,
                                onToggleCollapsed: { workspaceStore.toggleRecentsCollapsed() },
                                onToggleShowAll: { showAllRecents.toggle() }
                            )
                        }
                    }
                    .padding(.top, 4)
                    .padding(.bottom, 14)
                }
            }
        }
        .background(p.paper)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(p.hairline, lineWidth: 0.6)
        )
        .preferredColorScheme(sidebarState.darkMode ? .dark : .light)
        .onChange(of: sidebarState.libraryFilterQuery) { _, newValue in
            if workspaceStore.filterQuery != newValue {
                workspaceStore.filterQuery = newValue
            }
        }
        .onChange(of: workspaceStore.isCreatingWorkspace) { _, creating in
            if creating {
                sidebarState.selectTab(.workspaces)
                newWorkspaceName = ""
                DispatchQueue.main.async { newWorkspaceFocused = true }
            }
        }
        .onChange(of: sidebarState.focusLibraryFilterTick) { _, _ in
            DispatchQueue.main.async { libraryFilterFocused = true }
        }
        .onChange(of: sidebarState.createWorkspaceFocusTick) { _, _ in
            sidebarState.selectTab(.workspaces)
            renamingWorkspaceID = nil
            renamingDocKey = nil
            renamingDocTargetID = nil
            if !workspaceStore.isCreatingWorkspace {
                newWorkspaceName = ""
                workspaceStore.isCreatingWorkspace = true
            }
            DispatchQueue.main.async { newWorkspaceFocused = true }
        }
    }

    private func beginCreateWorkspace() {
        sidebarState.onCloseOverlays?()
        sidebarState.selectTab(.workspaces)
        renamingWorkspaceID = nil
        renamingDocKey = nil
        renamingDocTargetID = nil
        newWorkspaceName = ""
        workspaceStore.isCreatingWorkspace = true
        DispatchQueue.main.async { newWorkspaceFocused = true }
    }

    @ViewBuilder
    private func editorialTabButton(
        title: String,
        count: Int?,
        active: Bool,
        palette p: SidebarPaperPalette,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    ZStack {
                        // Reserve constant semibold width so switching tabs causes 0.0 pt horizontal shift.
                        Text(title)
                            .font(.system(size: 12, weight: .semibold))
                            .hidden()
                        Text(title)
                            .font(.system(size: 12, weight: active ? .semibold : .medium))
                            .foregroundStyle(active ? p.textPrimary : p.textTertiary)
                    }
                    if let count = count, count > 0 {
                        Text("\(count)")
                            .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(active ? p.accent : p.textTertiary)
                    }
                }
                Rectangle()
                    .fill(active ? p.textPrimary : Color.clear)
                    .frame(height: 1.5)
                    .clipShape(Capsule())
            }
            .fixedSize(horizontal: true, vertical: false)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func commitNewWorkspace() {
        let trimmed = newWorkspaceName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            workspaceStore.createWorkspace(name: trimmed, icon: "folder")
        }
        newWorkspaceName = ""
        workspaceStore.isCreatingWorkspace = false
    }

    private func commitWorkspaceRename() {
        if let id = renamingWorkspaceID {
            workspaceStore.renameWorkspace(id: id, to: renameWorkspaceDraft)
        }
        renamingWorkspaceID = nil
    }

    private func commitDocRename() {
        if let id = renamingDocTargetID {
            workspaceStore.renameDocument(id: id, to: renameDocDraft)
        }
        renamingDocKey = nil
        renamingDocTargetID = nil
    }

    @ViewBuilder
    private func inlineNewWorkspaceRow(palette p: SidebarPaperPalette) -> some View {
        HStack(spacing: 7) {
            Image(systemName: "folder.badge.plus")
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(p.accent)

            TextField(
                "",
                text: $newWorkspaceName,
                prompt: Text("Workspace name…").foregroundStyle(p.textTertiary)
            )
            .textFieldStyle(.plain)
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(p.textPrimary)
            .focused($newWorkspaceFocused)
            .onSubmit { commitNewWorkspace() }
            .onExitCommand {
                newWorkspaceName = ""
                workspaceStore.isCreatingWorkspace = false
            }

            Button {
                commitNewWorkspace()
            } label: {
                Image(systemName: "checkmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(p.accent)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(p.inputFill)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(p.accent.opacity(0.65), lineWidth: 1)
        )
    }
}

// ---------------------------------------------------------------------------
// Workspace Group Section (2 Clean Alignment Axes, Zero Hover Layout Shift)
// ---------------------------------------------------------------------------

private struct WorkspaceSectionView: View {
    let workspace: WorkspaceGroup
    let docs: [LibraryDocument]
    let activeDocumentID: String?
    let indexingDocumentIDs: Set<String>
    let allWorkspaces: [WorkspaceGroup]
    let isFiltering: Bool
    let isRenamingWorkspace: Bool
    @Binding var renameWorkspaceDraft: String
    var renameWorkspaceFocused: FocusState<Bool>.Binding
    let renamingDocKey: String?
    @Binding var renameDocDraft: String
    var renameDocFocused: FocusState<Bool>.Binding
    let palette: SidebarPaperPalette
    let workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let onCommitWorkspaceRename: () -> Void
    let onCancelWorkspaceRename: () -> Void
    let onBeginWorkspaceRename: () -> Void
    let onBeginDocRename: (LibraryDocument) -> Void
    let onCommitDocRename: () -> Void
    let onCancelDocRename: () -> Void

    @State private var headerHovered = false
    @State private var isDropTargeted = false

    private var expanded: Bool {
        isFiltering || !workspace.isCollapsed
    }

    var body: some View {
        let p = palette
        VStack(alignment: .leading, spacing: 2) {
            // Workspace Header Row (fixed 26 pt height, 20x20 fixed trailing slot)
            HStack(spacing: 5) {
                Button {
                    withAnimation(.easeOut(duration: 0.15)) {
                        workspaceStore.toggleWorkspaceCollapsed(id: workspace.id)
                    }
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8.5, weight: .semibold))
                        .foregroundStyle(p.textTertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                        .frame(width: 11, height: 16)
                }
                .buttonStyle(.plain)

                if isRenamingWorkspace {
                    TextField(
                        "",
                        text: $renameWorkspaceDraft,
                        prompt: Text("Workspace name").foregroundStyle(p.textTertiary)
                    )
                    .textFieldStyle(.plain)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(p.textPrimary)
                    .focused(renameWorkspaceFocused)
                    .onSubmit { onCommitWorkspaceRename() }
                    .onExitCommand { onCancelWorkspaceRename() }
                } else {
                    Text(workspace.name.uppercased())
                        .font(.system(size: 9.5, weight: .semibold))
                        .tracking(0.75)
                        .foregroundStyle(p.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }

                Spacer(minLength: 4)

                ZStack {
                    if !workspace.documentIDs.isEmpty {
                        Text("\(workspace.documentIDs.count)")
                            .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(p.textTertiary)
                            .opacity(headerHovered && !isRenamingWorkspace ? 0 : 1)
                    }

                    Button {
                        workspaceStore.activeWorkspaceID = workspace.id
                        workspaceStore.onRequestOpenPanel?(workspace.id)
                    } label: {
                        Image(systemName: "plus")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(p.textSecondary)
                            .frame(width: 20, height: 20)
                            .background(p.selectedFill, in: RoundedRectangle(cornerRadius: 4.5, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .opacity(headerHovered && !isRenamingWorkspace ? 1 : 0)
                    .allowsHitTesting(headerHovered && !isRenamingWorkspace)
                    .help("Add PDFs to \(workspace.name)")
                }
                .frame(width: 20, height: 20)
            }
            .padding(.horizontal, 6)
            .frame(height: 26)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isDropTargeted ? p.accent.opacity(0.14) : (headerHovered ? p.hoverFill : Color.clear))
            )
            .contentShape(Rectangle())
            .onHover { headerHovered = $0 }
            .onTapGesture(count: 2) {
                onBeginWorkspaceRename()
            }
            .onTapGesture(count: 1) {
                withAnimation(.easeOut(duration: 0.15)) {
                    workspaceStore.toggleWorkspaceCollapsed(id: workspace.id)
                }
            }
            .contextMenu {
                Button("Add PDFs to \"\(workspace.name)\"…") {
                    workspaceStore.activeWorkspaceID = workspace.id
                    workspaceStore.onRequestOpenPanel?(workspace.id)
                }
                Button("Rename Workspace…") {
                    onBeginWorkspaceRename()
                }
                Menu("Icon") {
                    ForEach(WorkspaceStore.workspaceIconChoices, id: \.symbol) { choice in
                        Button {
                            workspaceStore.setWorkspaceIcon(id: workspace.id, icon: choice.symbol)
                        } label: {
                            Label(choice.label, systemImage: choice.symbol)
                        }
                    }
                }
                Divider()
                Button("Collapse Other Workspaces") {
                    workspaceStore.collapseOtherWorkspaces(except: workspace.id)
                }
                if allWorkspaces.count > 1 {
                    Divider()
                    Button("Delete Workspace", role: .destructive) {
                        workspaceStore.deleteWorkspace(id: workspace.id)
                    }
                }
            }

            if expanded {
                if docs.isEmpty {
                    Button {
                        workspaceStore.activeWorkspaceID = workspace.id
                        workspaceStore.onRequestOpenPanel?(workspace.id)
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "arrow.down.doc")
                                .font(.system(size: 10))
                            Text("Drop PDFs or EPUBs here or click +")
                                .font(.system(size: 11))
                        }
                        .foregroundStyle(p.textTertiary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(
                                    isDropTargeted ? p.accent.opacity(0.75) : p.divider,
                                    style: StrokeStyle(lineWidth: 0.8, dash: [4, 3])
                                )
                        )
                    }
                    .buttonStyle(.plain)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                } else {
                    ForEach(docs) { doc in
                        SidebarDocumentRowView(
                            doc: doc,
                            workspaceID: workspace.id,
                            isActive: activeDocumentID == doc.id,
                            isIndexing: indexingDocumentIDs.contains(doc.id),
                            isAvailable: workspaceStore.isDocumentAvailable(doc),
                            isRenaming: renamingDocKey == "\(workspace.id)::\(doc.id)",
                            renameDraft: $renameDocDraft,
                            renameFocused: renameDocFocused,
                            allWorkspaces: allWorkspaces,
                            palette: p,
                            workspaceStore: workspaceStore,
                            coverStore: coverStore,
                            onSelect: { workspaceStore.selectDocument(doc, inWorkspace: workspace.id) },
                            onBeginRename: { onBeginDocRename(doc) },
                            onCommitRename: onCommitDocRename,
                            onCancelRename: onCancelDocRename,
                            onRemove: { workspaceStore.removeDocument(id: doc.id, fromWorkspace: workspace.id) }
                        )
                    }
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 2)
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(isDropTargeted ? p.accent.opacity(0.72) : Color.clear, lineWidth: 1.2)
                .padding(.horizontal, 6)
        )
        .onDrop(of: SidebarDropHelper.acceptedTypes, isTargeted: $isDropTargeted) { providers in
            SidebarDropHelper.handleDrop(
                providers: providers,
                targetWorkspaceID: workspace.id,
                beforeDocID: nil,
                store: workspaceStore
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Editorial Book Row (56 pt fixed height, 30x40 Cover, New York Serif Title)
// ---------------------------------------------------------------------------

private struct SidebarDocumentRowView: View {
    let doc: LibraryDocument
    let workspaceID: String
    let isActive: Bool
    let isIndexing: Bool
    let isAvailable: Bool
    let isRenaming: Bool
    @Binding var renameDraft: String
    var renameFocused: FocusState<Bool>.Binding
    let allWorkspaces: [WorkspaceGroup]
    let palette: SidebarPaperPalette
    let workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let onSelect: () -> Void
    let onBeginRename: () -> Void
    let onCommitRename: () -> Void
    let onCancelRename: () -> Void
    let onRemove: () -> Void

    @State private var hovered = false
    @State private var isDropBefore = false

    var body: some View {
        let p = palette
        HStack(alignment: .center, spacing: 10) {
            BookCoverThumbnailView(
                doc: doc,
                coverStore: coverStore,
                darkMode: p.dark,
                isActive: isActive,
                isIndexing: isIndexing,
                isAvailable: isAvailable,
                boxSize: CGSize(width: 30, height: 40),
                palette: p
            )

            VStack(alignment: .leading, spacing: 3) {
                if isRenaming {
                    TextField(
                        "",
                        text: $renameDraft,
                        prompt: Text("Title").foregroundStyle(p.textTertiary)
                    )
                    .textFieldStyle(.plain)
                    .font(.system(size: 12.5, weight: .medium, design: .serif))
                    .foregroundStyle(p.textPrimary)
                    .focused(renameFocused)
                    .onSubmit { onCommitRename() }
                    .onExitCommand { onCancelRename() }
                } else {
                    Text(doc.title)
                        .font(.system(size: 12.5, weight: isActive ? .semibold : .regular, design: .serif))
                        .foregroundStyle(isActive ? p.textPrimary : (isAvailable ? p.textPrimary.opacity(0.86) : p.textTertiary))
                        .lineLimit(2)
                        .truncationMode(.tail)
                        .fixedSize(horizontal: false, vertical: true)
                }

                HStack(spacing: 4) {
                    Text(isIndexing ? "Indexing…" : doc.subtitleText(isAvailable: isAvailable))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(isActive ? p.textSecondary : p.textTertiary)
                        .lineLimit(1)

                    Spacer(minLength: 2)

                    if let pct = doc.progressPercentText, !isIndexing && isAvailable {
                        Text(pct)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(p.textTertiary)
                            .lineLimit(1)
                    }
                }

                if let frac = doc.progressFraction, !isIndexing && isAvailable {
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(p.divider)
                            Capsule()
                                .fill(isActive ? p.accent : p.textTertiary.opacity(0.5))
                                .frame(width: max(3, geo.size.width * frac))
                        }
                    }
                    .frame(height: 2)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            // Fixed 18x18 trailing slot: zero hover layout shift.
            Button(action: onRemove) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(p.textTertiary)
                    .frame(width: 18, height: 18)
                    .background(p.selectedFill, in: Circle())
            }
            .buttonStyle(.plain)
            .opacity(hovered && !isRenaming ? 1 : 0)
            .allowsHitTesting(hovered && !isRenaming)
            .help("Remove from workspace")
        }
        .padding(.horizontal, 6)
        .frame(height: 56)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(hovered ? p.hoverFill : Color.clear)
        )
        .overlay(alignment: .top) {
            if isDropBefore {
                Capsule()
                    .fill(p.accent)
                    .frame(height: 2)
                    .padding(.horizontal, 6)
            }
        }
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture {
            if !isRenaming { onSelect() }
        }
        .onDrag {
            SidebarDropHelper.makeProvider(docID: doc.id, sourceWorkspaceID: workspaceID)
        }
        .onDrop(of: SidebarDropHelper.acceptedTypes, isTargeted: $isDropBefore) { providers in
            SidebarDropHelper.handleDrop(
                providers: providers,
                targetWorkspaceID: workspaceID,
                beforeDocID: doc.id,
                store: workspaceStore
            )
        }
        .contextMenu {
            Button("Open") { onSelect() }
            Button("Rename Label…") { onBeginRename() }
            if let url = doc.preferredURL {
                Button("Reveal in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                }
            }
            Divider()
            let others = allWorkspaces.filter { $0.id != workspaceID }
            if !others.isEmpty {
                Menu("Move to Workspace") {
                    ForEach(others) { target in
                        Button(target.name) {
                            workspaceStore.moveDocument(id: doc.id, fromWorkspace: workspaceID, toWorkspace: target.id)
                        }
                    }
                }
                Menu("Also Add to Workspace") {
                    ForEach(others) { target in
                        Button(target.name) {
                            workspaceStore.addDocument(id: doc.id, toWorkspace: target.id)
                        }
                    }
                }
            }
            Divider()
            Button("Remove from Workspace", role: .destructive) {
                onRemove()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Deduplicated Recent Books Section (Accurate Count + Non-Destructive Hide)
// ---------------------------------------------------------------------------

private struct RecentsSectionView: View {
    let recents: [LibraryDocument]
    let totalCount: Int
    let isShowingAll: Bool
    let isCollapsed: Bool
    let activeDocumentID: String?
    let indexingDocumentIDs: Set<String>
    let allWorkspaces: [WorkspaceGroup]
    let palette: SidebarPaperPalette
    let workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    let onToggleCollapsed: () -> Void
    let onToggleShowAll: () -> Void

    @State private var headerHovered = false

    private var countLabel: String {
        totalCount > recents.count ? "\(recents.count)/\(totalCount)" : "\(recents.count)"
    }

    var body: some View {
        let p = palette
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 5) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(p.textTertiary)
                    .rotationEffect(.degrees(isCollapsed ? 0 : 90))
                    .frame(width: 11, height: 16)
                Text("RECENT")
                    .font(.system(size: 9.5, weight: .semibold))
                    .tracking(0.75)
                    .foregroundStyle(p.textTertiary)
                Spacer()
                Text(countLabel)
                    .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(p.textTertiary)
            }
            .padding(.horizontal, 6)
            .frame(height: 26)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(headerHovered ? p.hoverFill : Color.clear)
            )
            .contentShape(Rectangle())
            .onHover { headerHovered = $0 }
            .onTapGesture {
                withAnimation(.easeOut(duration: 0.15)) { onToggleCollapsed() }
            }

            if !isCollapsed {
                ForEach(recents) { doc in
                    RecentDocRowView(
                        doc: doc,
                        isActive: activeDocumentID == doc.id,
                        isIndexing: indexingDocumentIDs.contains(doc.id),
                        isAvailable: workspaceStore.isDocumentAvailable(doc),
                        inAnyWorkspace: workspaceStore.isDocumentInAnyWorkspace(doc.id),
                        allWorkspaces: allWorkspaces,
                        palette: p,
                        workspaceStore: workspaceStore,
                        coverStore: coverStore
                    )
                }

                if totalCount > recents.count || (isShowingAll && totalCount > 15) {
                    Button(action: onToggleShowAll) {
                        Text(isShowingAll ? "Show fewer" : "Show all \(totalCount) recent…")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(p.textSecondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.horizontal, 8)
    }
}

private struct RecentDocRowView: View {
    let doc: LibraryDocument
    let isActive: Bool
    let isIndexing: Bool
    let isAvailable: Bool
    let inAnyWorkspace: Bool
    let allWorkspaces: [WorkspaceGroup]
    let palette: SidebarPaperPalette
    let workspaceStore: WorkspaceStore
    let coverStore: CoverStore
    @State private var hovered = false

    var body: some View {
        let p = palette
        HStack(spacing: 9) {
            BookCoverThumbnailView(
                doc: doc,
                coverStore: coverStore,
                darkMode: p.dark,
                isActive: isActive,
                isIndexing: isIndexing,
                isAvailable: isAvailable,
                boxSize: CGSize(width: 24, height: 32),
                palette: p
            )

            VStack(alignment: .leading, spacing: 2) {
                Text(doc.title)
                    .font(.system(size: 12, weight: isActive ? .semibold : .regular, design: .serif))
                    .foregroundStyle(isActive ? p.textPrimary : (isAvailable ? p.textSecondary : p.textTertiary))
                    .lineLimit(1)
                    .truncationMode(.tail)

                Text(isIndexing ? "Indexing…" : doc.subtitleText(isAvailable: isAvailable))
                    .font(.system(size: 9.5, design: .monospaced))
                    .foregroundStyle(p.textTertiary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 6)
        .frame(height: 44)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(hovered ? p.hoverFill : Color.clear)
        )
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture {
            workspaceStore.selectDocument(doc, inWorkspace: nil)
        }
        .onDrag {
            SidebarDropHelper.makeProvider(docID: doc.id, sourceWorkspaceID: nil)
        }
        .contextMenu {
            Button("Open") {
                workspaceStore.selectDocument(doc, inWorkspace: nil)
            }
            if !allWorkspaces.isEmpty {
                Menu("Add to Workspace") {
                    ForEach(allWorkspaces) { ws in
                        Button(ws.name) {
                            workspaceStore.addDocument(id: doc.id, toWorkspace: ws.id)
                        }
                    }
                }
            }
            if let url = doc.preferredURL {
                Button("Reveal in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                }
            }
            Divider()
            if inAnyWorkspace {
                Button("Hide from Recent") {
                    workspaceStore.hideFromRecents(id: doc.id)
                }
            }
            Button("Remove from Library", role: .destructive) {
                workspaceStore.removeDocumentFromLibrary(id: doc.id)
            }
        }
    }
}
