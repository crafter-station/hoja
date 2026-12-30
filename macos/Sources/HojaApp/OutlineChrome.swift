import AppKit
import SwiftUI

// ---------------------------------------------------------------------------
// Sidebar Index Tab ("Hoja índice" Option C Editorial Outline + Bookmarks)
// Anchored to the active book, mirroring SidebarNotesTabView's paper rhythm.
// ---------------------------------------------------------------------------

struct SidebarIndexTabView: View {
    @ObservedObject var outlineStore: DocumentOutlineStore
    @ObservedObject var workspaceStore: WorkspaceStore
    @ObservedObject var sidebarState: SidebarChromeState
    @ObservedObject var coverStore: CoverStore
    let activeDocument: LibraryDocument?
    let palette: SidebarPaperPalette

    @State private var bookmarksCollapsed: Bool = false
    @State private var clickedNodeID: String? = nil
    @State private var clickedNodeTargetPage: Int? = nil
    @State private var clickedNodeArrived: Bool = false
    @State private var pendingScrollTargetID: String? = nil
    @State private var renamingBookmarkID: String? = nil
    @State private var renameBookmarkDraft: String = ""

    @FocusState private var indexFilterFocused: Bool
    @FocusState private var renameBookmarkFocused: Bool

    private var currentPageIndex: Int {
        max(0, sidebarState.currentPageIndex)
    }

    private var effectivePageCount: Int {
        if sidebarState.activePageCount > 0 { return sidebarState.activePageCount }
        return activeDocument?.pageCount ?? 0
    }

    private var displayPage1: Int {
        let safe = currentPageIndex < Int.max ? currentPageIndex + 1 : Int.max
        if effectivePageCount > 0 {
            return min(safe, effectivePageCount)
        }
        return safe
    }

    private var summaryText: String {
        if outlineStore.isLoading {
            return "Reading index…"
        }
        if outlineStore.totalNodeCount > 0 {
            let unit = outlineStore.totalNodeCount == 1 ? "section" : "sections"
            let suffix = outlineStore.wasTruncated ? "+" : ""
            return "\(outlineStore.totalNodeCount)\(suffix) \(unit)"
        }
        if effectivePageCount > 0 {
            return "p. \(displayPage1) / \(effectivePageCount)"
        }
        return "p. \(displayPage1)"
    }

    var body: some View {
        let p = palette
        let trimmedQuery = sidebarState.indexFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        let isFiltering = !trimmedQuery.isEmpty
        let filterResult = outlineStore.visibleEntries(filterQuery: sidebarState.indexFilterQuery)
        let preferredID: String? = (clickedNodeID != nil && clickedNodeTargetPage == currentPageIndex) ? clickedNodeID : nil
        let activeID = outlineStore.activeNodeID(forPage: currentPageIndex, preferredID: preferredID)
        let activeAncestors = outlineStore.activeAncestorSet(forActiveID: activeID)

        let docID = activeDocument?.id
        let allBookmarks = docID.map { workspaceStore.bookmarks(forDocumentID: $0) } ?? []
        let shownBookmarks: [PersonalBookmark] = isFiltering
            ? allBookmarks.filter { DocumentOutlineStore.matches(title: $0.title, pageIndex: $0.pageIndex, query: trimmedQuery) }
            : allBookmarks
        let bookmarkedPages = Set(allBookmarks.map(\.pageIndex))
        let isCurrentBookmarked = bookmarkedPages.contains(currentPageIndex)
        let readOnly = workspaceStore.isPersistenceReadOnly

        VStack(alignment: .leading, spacing: 0) {
            // Anchored Book Header with Locate + Personal Bookmark quick actions
            if let doc = activeDocument {
                HStack(spacing: 9) {
                    BookCoverThumbnailView(
                        doc: doc,
                        coverStore: coverStore,
                        darkMode: p.dark,
                        isActive: false,
                        isIndexing: false,
                        isAvailable: true,
                        boxSize: CGSize(width: 22, height: 30),
                        palette: p
                    )

                    VStack(alignment: .leading, spacing: 2) {
                        Text(doc.title)
                            .font(.system(size: 11.5, weight: .semibold, design: .serif))
                            .foregroundStyle(p.textPrimary)
                            .lineLimit(1)
                            .truncationMode(.tail)

                        Text(summaryText)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(p.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }

                    Spacer(minLength: 4)

                    HStack(spacing: 4) {
                        Button {
                            sidebarState.locateCurrentOutlineTick &+= 1
                        } label: {
                            Image(systemName: "scope")
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(activeID != nil ? p.textSecondary : p.textTertiary.opacity(0.45))
                                .frame(width: 22, height: 22)
                                .background(p.inputFill, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(activeID == nil)
                        .help("Find current section")

                        Button {
                            sidebarState.onToggleBookmark?(doc.id, currentPageIndex)
                        } label: {
                            Image(systemName: isCurrentBookmarked ? "bookmark.fill" : "bookmark")
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(
                                    readOnly
                                        ? p.textTertiary.opacity(0.45)
                                        : (isCurrentBookmarked ? p.accent : p.textSecondary)
                                )
                                .frame(width: 22, height: 22)
                                .background(
                                    isCurrentBookmarked ? p.accent.opacity(p.dark ? 0.16 : 0.12) : p.inputFill,
                                    in: RoundedRectangle(cornerRadius: 5, style: .continuous)
                                )
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(readOnly)
                        .help(
                            readOnly
                                ? "Library persistence is read-only"
                                : (isCurrentBookmarked
                                    ? "Remove bookmark on page \(displayPage1) (⌘D)"
                                    : "Bookmark page \(displayPage1) (⌘D)")
                        )
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(p.anchorFill)
                .overlay(alignment: .top) { Rectangle().fill(p.divider).frame(height: 0.5) }
                .overlay(alignment: .bottom) { Rectangle().fill(p.divider).frame(height: 0.5) }
            } else {
                Rectangle().fill(p.divider).frame(height: 0.5).padding(.horizontal, 12)
            }

            // Dedicated Index Filter (independent from Library & Notes filters)
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(p.textTertiary)

                TextField(
                    "",
                    text: $sidebarState.indexFilterQuery,
                    prompt: Text("Filter index…").foregroundStyle(p.textTertiary)
                )
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .foregroundStyle(p.textPrimary)
                .focused($indexFilterFocused)
                .onExitCommand {
                    sidebarState.indexFilterQuery = ""
                    indexFilterFocused = false
                }

                if isFiltering {
                    let totalHits = filterResult.matchCount + shownBookmarks.count
                    Text("\(totalHits)")
                        .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(totalHits > 0 ? p.accent : p.textTertiary)

                    Button {
                        sidebarState.indexFilterQuery = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 10.5))
                            .foregroundStyle(p.textTertiary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 8)
            .frame(height: 25)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(p.inputFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(p.divider, lineWidth: 0.5)
            )
            .padding(.horizontal, 12)
            .padding(.top, 8)
            .padding(.bottom, 7)

            Rectangle()
                .fill(p.divider)
                .frame(height: 0.5)
                .padding(.horizontal, 12)

            // Main Tree + Optional Personal Bookmarks inside a stable ScrollViewReader container
            ScrollViewReader { proxy in
                Group {
                    if outlineStore.isLoading && filterResult.entries.isEmpty && allBookmarks.isEmpty {
                        VStack(spacing: 8) {
                            Spacer(minLength: 42)
                            ProgressView()
                                .controlSize(.small)
                            Text("Loading table of contents…")
                                .font(.system(size: 11))
                                .foregroundStyle(p.textTertiary)
                            Spacer()
                        }
                        .frame(maxWidth: .infinity)
                    } else if filterResult.entries.isEmpty && shownBookmarks.isEmpty {
                        emptyIndexState(
                            isFiltering: isFiltering,
                            hasDocument: activeDocument != nil,
                            readOnly: readOnly,
                            palette: p
                        )
                    } else {
                        ScrollView(.vertical, showsIndicators: false) {
                            LazyVStack(alignment: .leading, spacing: 1) {
                                if let activeDocID = docID, !shownBookmarks.isEmpty {
                                    bookmarksSection(
                                        docID: activeDocID,
                                        bookmarks: shownBookmarks,
                                        isFiltering: isFiltering,
                                        query: trimmedQuery,
                                        readOnly: readOnly,
                                        palette: p
                                    )

                                    if !filterResult.entries.isEmpty {
                                        HStack(spacing: 6) {
                                            Text("CONTENTS")
                                                .font(.system(size: 9.5, weight: .semibold))
                                                .tracking(0.6)
                                                .foregroundStyle(p.textTertiary)
                                            Spacer(minLength: 0)
                                            Text("\(outlineStore.totalNodeCount)")
                                                .font(.system(size: 9.5, design: .monospaced))
                                                .foregroundStyle(p.textTertiary.opacity(0.8))
                                        }
                                        .padding(.horizontal, 8)
                                        .padding(.top, 10)
                                        .padding(.bottom, 4)
                                    }
                                }

                                ForEach(Array(filterResult.entries.enumerated()), id: \.element.id) { idx, entry in
                                    let node = entry.node
                                    let isActive = (node.id == activeID)
                                    let isExpanded = isFiltering
                                        ? entry.isAutoExpandedForFilter
                                        : outlineStore.expandedIDs.contains(node.id)
                                    let hasActiveDescendant = activeAncestors.contains(node.id)
                                    let isBookmarkedPage = node.effectivePageIndex.map { bookmarkedPages.contains($0) } ?? false
                                    let prevNode = idx > 0 ? filterResult.entries[idx - 1].node : nil
                                    let needsBackMatterAir = !isFiltering
                                        && node.depth == 0
                                        && !node.hasChildren
                                        && !node.isPartDivider
                                        && prevNode != nil
                                        && (prevNode!.depth > 0 || prevNode!.hasChildren)

                                    OutlineRowView(
                                        node: node,
                                        isFirstRow: idx == 0,
                                        needsBackMatterAir: needsBackMatterAir,
                                        isActive: isActive,
                                        isExpanded: isExpanded,
                                        hasActiveDescendant: hasActiveDescendant,
                                        isFiltering: isFiltering,
                                        isDirectMatch: entry.isDirectMatch,
                                        filterQuery: trimmedQuery,
                                        wrapLongTitles: outlineStore.wrapLongTitles,
                                        isPageBookmarked: isBookmarkedPage,
                                        readOnlyBookmarks: readOnly,
                                        palette: p,
                                        onToggleExpand: {
                                            guard !isFiltering else { return }
                                            outlineStore.toggleExpand(node.id)
                                        },
                                        onSelect: {
                                            if let targetPage = node.effectivePageIndex {
                                                clickedNodeID = node.id
                                                clickedNodeTargetPage = targetPage
                                                clickedNodeArrived = (targetPage == currentPageIndex)
                                                sidebarState.onCloseOverlays?()
                                                sidebarState.onJumpToOutlinePage?(targetPage, node.yFrac, node.title)
                                            } else if node.hasChildren && !isFiltering {
                                                outlineStore.toggleExpand(node.id)
                                            }
                                        },
                                        onToggleBookmarkPage: { page in
                                            guard let dID = docID else { return }
                                            workspaceStore.toggleBookmark(
                                                pageIndex: page,
                                                defaultTitle: node.title,
                                                inDocumentID: dID
                                            )
                                        },
                                        onExpandAll: { outlineStore.expandAll() },
                                        onCollapseAll: { outlineStore.collapseAll() }
                                    )
                                    .id(node.id)
                                }
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 8)
                        }
                        .onAppear {
                            let target = pendingScrollTargetID ?? (!isFiltering ? activeID : nil)
                            if let targetID = target {
                                pendingScrollTargetID = nil
                                outlineStore.expandAncestors(of: targetID)
                                DispatchQueue.main.async {
                                    proxy.scrollTo(targetID, anchor: .center)
                                }
                            }
                        }
                    }
                }
                .onChange(of: sidebarState.locateCurrentOutlineTick) { _, _ in
                    locateCurrent(
                        proxy: proxy,
                        targetCurrentlyVisible: activeID.map { id in filterResult.entries.contains { $0.id == id } } ?? false
                    )
                }
                .onChange(of: sidebarState.indexFilterQuery) { _, newQuery in
                    if newQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                       let targetID = pendingScrollTargetID {
                        pendingScrollTargetID = nil
                        outlineStore.expandAncestors(of: targetID)
                        DispatchQueue.main.async {
                            withAnimation(.easeOut(duration: 0.20)) {
                                proxy.scrollTo(targetID, anchor: .center)
                            }
                        }
                    }
                }
                .onChange(of: outlineStore.revision) { _, _ in
                    // Scroll automatically once async PDF outline extraction finishes for the active book.
                    let queryEmpty = sidebarState.indexFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    guard queryEmpty else { return }
                    let pref = (clickedNodeTargetPage == currentPageIndex) ? clickedNodeID : nil
                    if let targetID = outlineStore.activeNodeID(forPage: currentPageIndex, preferredID: pref) {
                        outlineStore.expandAncestors(of: targetID)
                        DispatchQueue.main.async {
                            proxy.scrollTo(targetID, anchor: .center)
                        }
                    }
                }
                .onChange(of: sidebarState.currentPageIndex) { _, newPage in
                    if let target = clickedNodeTargetPage {
                        if newPage == target {
                            clickedNodeArrived = true
                        } else if clickedNodeArrived {
                            clickedNodeID = nil
                            clickedNodeTargetPage = nil
                            clickedNodeArrived = false
                        }
                    }
                    if sidebarState.indexFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                       let targetID = outlineStore.activeNodeID(forPage: newPage) {
                        outlineStore.expandAncestors(of: targetID)
                    }
                }
            }
        }
        .onChange(of: sidebarState.focusIndexFilterTick) { _, _ in
            DispatchQueue.main.async { indexFilterFocused = true }
        }
        .onChange(of: activeDocument?.id) { _, _ in
            clickedNodeID = nil
            clickedNodeTargetPage = nil
            clickedNodeArrived = false
            pendingScrollTargetID = nil
            renamingBookmarkID = nil
        }
    }

    private func locateCurrent(proxy: ScrollViewProxy, targetCurrentlyVisible: Bool) {
        let hadFilter = !sidebarState.indexFilterQuery.isEmpty
        let pref = (clickedNodeTargetPage == currentPageIndex) ? clickedNodeID : nil
        guard let targetID = outlineStore.activeNodeID(forPage: currentPageIndex, preferredID: pref) else { return }
        outlineStore.expandAncestors(of: targetID)
        if hadFilter {
            // Queue scroll to run once clearing the filter renders the full outline tree.
            pendingScrollTargetID = targetID
            sidebarState.indexFilterQuery = ""
            return
        }
        if !targetCurrentlyVisible {
            pendingScrollTargetID = targetID
        }
        DispatchQueue.main.async {
            pendingScrollTargetID = nil
            withAnimation(.easeOut(duration: 0.20)) {
                proxy.scrollTo(targetID, anchor: .center)
            }
        }
    }

    @ViewBuilder
    private func bookmarksSection(
        docID: String,
        bookmarks: [PersonalBookmark],
        isFiltering: Bool,
        query: String,
        readOnly: Bool,
        palette p: SidebarPaperPalette
    ) -> some View {
        Button {
            bookmarksCollapsed.toggle()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(p.textTertiary)
                    .rotationEffect(.degrees((bookmarksCollapsed && !isFiltering) ? 0 : 90))
                    .frame(width: 10)
                Text("BOOKMARKS")
                    .font(.system(size: 9.5, weight: .semibold))
                    .tracking(0.6)
                    .foregroundStyle(p.textTertiary)
                Spacer(minLength: 0)
                Text("\(bookmarks.count)")
                    .font(.system(size: 9.5, design: .monospaced))
                    .foregroundStyle(p.textTertiary.opacity(0.8))
            }
            .padding(.horizontal, 8)
            .frame(height: 22)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)

        if !bookmarksCollapsed || isFiltering {
            ForEach(bookmarks) { bm in
                let isOutOfRange = effectivePageCount > 0 && bm.pageIndex >= effectivePageCount
                if renamingBookmarkID == bm.id && !readOnly {
                    HStack(spacing: 6) {
                        Image(systemName: "bookmark.fill")
                            .font(.system(size: 9.5))
                            .foregroundStyle(p.accent)
                            .frame(width: 14)

                        TextField("", text: $renameBookmarkDraft)
                            .textFieldStyle(.plain)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(p.textPrimary)
                            .focused($renameBookmarkFocused)
                            .onSubmit { commitBookmarkRename(docID: docID) }
                            .onExitCommand { renamingBookmarkID = nil }

                        Button {
                            commitBookmarkRename(docID: docID)
                        } label: {
                            Image(systemName: "checkmark")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(p.accent)
                        }
                        .buttonStyle(.plain)
                    }
                    .padding(.horizontal, 8)
                    .frame(height: 28)
                    .background(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(p.selectedFill)
                    )
                } else {
                    PersonalBookmarkRowView(
                        bookmark: bm,
                        isCurrentPage: !isOutOfRange && bm.pageIndex == currentPageIndex,
                        isOutOfRange: isOutOfRange,
                        readOnly: readOnly,
                        filterQuery: query,
                        palette: p,
                        onSelect: {
                            guard !isOutOfRange else { return }
                            sidebarState.onCloseOverlays?()
                            sidebarState.onJumpToOutlinePage?(bm.pageIndex, nil, bm.title)
                        },
                        onStartRename: {
                            guard !readOnly else { return }
                            renamingBookmarkID = bm.id
                            renameBookmarkDraft = bm.title
                            DispatchQueue.main.async { renameBookmarkFocused = true }
                        },
                        onDelete: {
                            guard !readOnly else { return }
                            workspaceStore.removeBookmark(id: bm.id, inDocumentID: docID)
                        }
                    )
                }
            }
        }
    }

    private func commitBookmarkRename(docID: String) {
        if let id = renamingBookmarkID {
            workspaceStore.renameBookmark(id: id, to: renameBookmarkDraft, inDocumentID: docID)
        }
        renamingBookmarkID = nil
    }

    @ViewBuilder
    private func emptyIndexState(
        isFiltering: Bool,
        hasDocument: Bool,
        readOnly: Bool,
        palette p: SidebarPaperPalette
    ) -> some View {
        VStack(spacing: 9) {
            Spacer(minLength: 42)
            Image(systemName: isFiltering ? "magnifyingglass" : "list.bullet.indent")
                .font(.system(size: 18, weight: .light))
                .foregroundStyle(p.textTertiary.opacity(0.65))

            Text(isFiltering ? "No matching sections" : "No embedded index")
                .font(.system(size: 12, weight: .semibold, design: .serif))
                .foregroundStyle(p.textPrimary)

            Text(
                isFiltering
                    ? "Try a different keyword or page number."
                    : "This document has no table of contents. Press ⌘D to bookmark pages or ⌘K to search."
            )
            .font(.system(size: 10.5))
            .foregroundStyle(p.textTertiary)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 20)

            if !isFiltering && hasDocument && !readOnly, let docID = activeDocument?.id {
                Button {
                    sidebarState.onToggleBookmark?(docID, currentPageIndex)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "bookmark")
                            .font(.system(size: 10, weight: .medium))
                        Text("Bookmark page \(displayPage1)")
                            .font(.system(size: 10.5, weight: .medium))
                    }
                    .foregroundStyle(p.textPrimary)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(p.inputFill, in: Capsule())
                    .overlay(Capsule().strokeBorder(p.divider, lineWidth: 0.6))
                }
                .buttonStyle(.plain)
                .padding(.top, 2)
            }
            Spacer()
        }
        .frame(maxWidth: .infinity)
    }
}

// ---------------------------------------------------------------------------
// Individual Outline Row (M2 "Silencioso" + H3 "Wash Cálido" — Minimal Editorial)
// Flush left typographic axis, uppercase Part dividers, right-edge bare chevron
// for expandable branches, calm softer ink for leaves, warm tint active wash.
// ---------------------------------------------------------------------------

private struct OutlineRowView: View {
    let node: OutlineNode
    let isFirstRow: Bool
    let needsBackMatterAir: Bool
    let isActive: Bool
    let isExpanded: Bool
    let hasActiveDescendant: Bool
    let isFiltering: Bool
    let isDirectMatch: Bool
    let filterQuery: String
    let wrapLongTitles: Bool
    let isPageBookmarked: Bool
    let readOnlyBookmarks: Bool
    let palette: SidebarPaperPalette
    let onToggleExpand: () -> Void
    let onSelect: () -> Void
    let onToggleBookmarkPage: (Int) -> Void
    let onExpandAll: () -> Void
    let onCollapseAll: () -> Void

    @State private var hovered: Bool = false

    private var clampedDepth: Int {
        min(max(node.depth, 0), 5)
    }

    private var indentStep: CGFloat { 14.0 }

    private var activeAccentInk: Color { palette.activeAccentInk }
    private var activeWarmWash: Color { palette.activeWarmWash }

    private var leafInk: Color {
        palette.dark
            ? Color.white.opacity(0.56)
            : Color(red: 0.36, green: 0.35, blue: 0.33)
    }

    private var faintInk: Color {
        palette.dark
            ? Color.white.opacity(0.38)
            : Color(red: 0.52, green: 0.51, blue: 0.48)
    }

    private var titleFont: Font {
        // Keep font weight strictly invariant with `isActive` so selecting a row never causes
        // a 1-line -> 2-line wrap jump (0.0 pt layout shift).
        if node.depth == 0 {
            return .system(size: 11.8, weight: node.hasChildren ? .semibold : .regular, design: .serif)
        }
        if node.depth == 1 {
            return .system(size: 11.2, weight: node.hasChildren ? .medium : .regular)
        }
        return .system(size: 10.8, weight: node.hasChildren ? .medium : .regular)
    }

    private var baseTitleColor: Color {
        if isActive {
            return activeAccentInk
        }
        if isFiltering && !isDirectMatch {
            return palette.textTertiary
        }
        if node.hasChildren {
            return palette.textPrimary
        }
        return leafInk
    }

    var body: some View {
        let p = palette
        if node.isPartDivider {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                highlightedTitleText(
                    title: node.title.uppercased(),
                    query: isFiltering ? filterQuery : "",
                    baseColor: isActive ? activeAccentInk : p.textTertiary,
                    accentColor: activeAccentInk
                )
                .font(.system(size: 9.0, weight: .medium))
                .tracking(0.85)
                .lineLimit(2)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)

                if let pIdx = node.effectivePageIndex, pIdx >= 0, pIdx < Int.max {
                    Text("\(pIdx + 1)")
                        .font(.system(size: 8.8, weight: .regular, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(isActive ? activeAccentInk : faintInk)
                        .fixedSize(horizontal: true, vertical: false)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isActive ? activeWarmWash : (hovered ? p.hoverFill : Color.clear))
            )
            .padding(.top, isFirstRow ? 2 : 9)
            .padding(.bottom, 2)
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .onTapGesture { onSelect() }
            .contextMenu { rowContextMenu }
        } else {
            ZStack(alignment: .leading) {
                if clampedDepth > 0 {
                    ForEach(0..<clampedDepth, id: \.self) { level in
                        Rectangle()
                            .fill(p.divider)
                            .frame(width: 0.5)
                            .padding(.vertical, 1)
                            .offset(x: 12.0 + CGFloat(level) * indentStep)
                    }
                }

                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    highlightedTitleText(
                        title: node.title,
                        query: isFiltering ? filterQuery : "",
                        baseColor: baseTitleColor,
                        accentColor: activeAccentInk
                    )
                    .font(titleFont)
                    .lineLimit(wrapLongTitles ? 2 : 1)
                    .truncationMode(.tail)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)

                    if node.hasChildren {
                        Button(action: onToggleExpand) {
                            Image(systemName: "chevron.right")
                                .font(.system(size: 8.0, weight: .semibold))
                                .foregroundStyle(
                                    (hasActiveDescendant && !isExpanded)
                                        ? activeAccentInk
                                        : (isActive ? activeAccentInk : (isExpanded ? p.textPrimary.opacity(0.76) : p.textTertiary))
                                )
                                .rotationEffect(.degrees(isExpanded ? 90 : 0))
                                .animation(.easeOut(duration: 0.13), value: isExpanded)
                                .frame(width: 18, height: 18)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(isFiltering)
                    }

                    if let pIdx = node.effectivePageIndex, pIdx >= 0, pIdx < Int.max {
                        Text("\(pIdx + 1)")
                            .font(.system(size: 9.2, weight: .regular, design: .monospaced))
                            .monospacedDigit()
                            .foregroundStyle(isActive ? activeAccentInk : faintInk)
                            .frame(minWidth: 20, alignment: .trailing)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
                .padding(.leading, 10.0 + CGFloat(clampedDepth) * indentStep)
                .padding(.trailing, 8)
                .padding(.vertical, node.depth == 0 ? 5.0 : 4.3)
            }
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isActive ? activeWarmWash : (hovered ? p.hoverFill : Color.clear))
            )
            .padding(.top, needsBackMatterAir ? 6 : 0)
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .onTapGesture { onSelect() }
            .contextMenu { rowContextMenu }
        }
    }

    @ViewBuilder
    private var rowContextMenu: some View {
        if let pIdx = node.effectivePageIndex, pIdx >= 0, pIdx < Int.max {
            Button {
                onSelect()
            } label: {
                Label("Jump to Page \(pIdx + 1)", systemImage: "arrow.right.to.line")
            }

            if !readOnlyBookmarks {
                Button {
                    onToggleBookmarkPage(pIdx)
                } label: {
                    Label(
                        isPageBookmarked ? "Remove Bookmark on Page \(pIdx + 1)" : "Bookmark Page \(pIdx + 1)",
                        systemImage: isPageBookmarked ? "bookmark.slash" : "bookmark"
                    )
                }
            }
        }

        if node.hasChildren && !isFiltering {
            Button {
                onToggleExpand()
            } label: {
                Label(isExpanded ? "Collapse Section" : "Expand Section", systemImage: isExpanded ? "chevron.up" : "chevron.down")
            }
        }

        Divider()

        Button("Expand All", action: onExpandAll)
        Button("Collapse All", action: onCollapseAll)
    }
}

// ---------------------------------------------------------------------------
// Personal Bookmark Row (Zero Layout Shift on Hover, H3 Warm Wash, Overflow-Safe)
// ---------------------------------------------------------------------------

private struct PersonalBookmarkRowView: View {
    let bookmark: PersonalBookmark
    let isCurrentPage: Bool
    let isOutOfRange: Bool
    let readOnly: Bool
    let filterQuery: String
    let palette: SidebarPaperPalette
    let onSelect: () -> Void
    let onStartRename: () -> Void
    let onDelete: () -> Void

    @State private var hovered: Bool = false

    private var safePage1: Int {
        bookmark.pageIndex < Int.max ? bookmark.pageIndex + 1 : Int.max
    }

    private var activeAccentInk: Color { palette.activeAccentInk }

    var body: some View {
        let p = palette
        let activeWarmWash = p.activeWarmWash
        HStack(spacing: 6) {
            Image(systemName: "bookmark.fill")
                .font(.system(size: 9.5))
                .foregroundStyle(isOutOfRange ? p.textTertiary : activeAccentInk)
                .frame(width: 14)

            highlightedTitleText(
                title: bookmark.title,
                query: filterQuery,
                baseColor: isOutOfRange ? p.textTertiary : (isCurrentPage ? activeAccentInk : p.textPrimary),
                accentColor: activeAccentInk
            )
            .font(.system(size: 11.5, weight: .medium))
            .lineLimit(1)
            .truncationMode(.tail)
            .frame(maxWidth: .infinity, alignment: .leading)

            Text(isOutOfRange ? "p.\(safePage1)?" : "\(safePage1)")
                .font(.system(size: 9.5, weight: .regular, design: .monospaced))
                .monospacedDigit()
                .foregroundStyle(isCurrentPage ? activeAccentInk : p.textTertiary)
                .fixedSize(horizontal: true, vertical: false)

            if !readOnly {
                Button(action: onDelete) {
                    Image(systemName: "xmark")
                        .font(.system(size: 8.5, weight: .semibold))
                        .foregroundStyle(p.textTertiary)
                        .frame(width: 16, height: 16)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .opacity(hovered ? 1 : 0)
                .allowsHitTesting(hovered)
                .help("Remove bookmark")
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: 5, style: .continuous)
                .fill(isCurrentPage ? activeWarmWash : (hovered && !isOutOfRange ? p.hoverFill : Color.clear))
        )
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture {
            if !isOutOfRange { onSelect() }
        }
        .help(isOutOfRange ? "Page \(safePage1) is outside this document's current page count" : "Jump to page \(safePage1)")
        .contextMenu {
            if !isOutOfRange {
                Button("Jump to Page \(safePage1)", action: onSelect)
            }
            if !readOnly {
                Button("Rename Bookmark…", action: onStartRename)
                Divider()
                Button("Remove Bookmark", role: .destructive, action: onDelete)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Highlighted Substring Helper (Diacritic & Case Insensitive)
// ---------------------------------------------------------------------------

private func highlightedTitleText(
    title: String,
    query: String,
    baseColor: Color,
    accentColor: Color
) -> Text {
    guard !query.isEmpty else {
        return Text(title).foregroundStyle(baseColor)
    }
    var attributed = AttributedString(title)
    attributed.foregroundColor = baseColor

    var searchStart = title.startIndex
    while searchStart < title.endIndex,
          let range = title.range(
            of: query,
            options: [.caseInsensitive, .diacriticInsensitive],
            range: searchStart..<title.endIndex
          ),
          range.upperBound > searchStart {
        if let attrRange = Range(range, in: attributed) {
            attributed[attrRange].foregroundColor = accentColor
            attributed[attrRange].underlineStyle = .single
        }
        searchStart = range.upperBound
    }
    return Text(attributed)
}
