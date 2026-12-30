import AppKit
import SwiftUI

// ---------------------------------------------------------------------------
// Shared Floating Geometry + Graphite Selection Toolbar
// ---------------------------------------------------------------------------

enum AnnotationChromeLayout {
    static let toolbarBaseWidth: CGFloat = 248
    static let toolbarWithDefineWidth: CGFloat = 280
    static let toolbarHeight: CGFloat = 36
    static let toolbarExpandedHeight: CGFloat = 68

    static func selectionToolbarFrame(
        anchor: CGPoint,
        paneSize: CGSize,
        canDefine: Bool = false,
        hasInlineDictionary: Bool = false
    ) -> CGRect {
        let w: CGFloat
        let h: CGFloat
        if hasInlineDictionary {
            w = min(330, max(toolbarWithDefineWidth, paneSize.width - 28))
            h = toolbarExpandedHeight
        } else {
            w = canDefine ? toolbarWithDefineWidth : toolbarBaseWidth
            h = toolbarHeight
        }
        let halfW = w * 0.5
        let halfH = h * 0.5
        let cx = min(max(halfW + 12, anchor.x), max(halfW + 12, paneSize.width - halfW - 12))
        let preferredCy = anchor.y - halfH - 10
        let cy = (preferredCy - halfH < 52)
            ? min(paneSize.height - 86 - halfH, anchor.y + halfH + 26)
            : preferredCy
        return CGRect(x: cx - halfW, y: cy - halfH, width: w, height: h)
    }

    static func dictionaryCardFrame(topAnchor: CGPoint, bottomAnchor: CGPoint, paneSize: CGSize) -> CGRect {
        let cardW: CGFloat = min(352, max(268, paneSize.width - 28))
        let cardH: CGFloat = min(344, max(224, paneSize.height - 156))
        let halfW = cardW * 0.5
        let halfH = cardH * 0.5
        let cx = min(max(halfW + 14, bottomAnchor.x), max(halfW + 14, paneSize.width - halfW - 14))
        let belowCy = bottomAnchor.y + halfH + 12
        let aboveCy = topAnchor.y - halfH - 12
        let maxBottom = paneSize.height - 78
        let minTop: CGFloat = 54
        let cy: CGFloat
        if belowCy + halfH <= maxBottom {
            cy = belowCy
        } else if aboveCy - halfH >= minTop {
            cy = aboveCy
        } else {
            // Clamp inside safe vertical corridor if window is very short.
            cy = min(max(minTop + halfH, belowCy), max(minTop + halfH, maxBottom - halfH))
        }
        return CGRect(x: cx - halfW, y: cy - halfH, width: cardW, height: cardH)
    }

    static func inspectorCardFrame(anchor: CGPoint, paneSize: CGSize, isAgent: Bool) -> CGRect {
        let cardW: CGFloat = min(312, max(240, paneSize.width - 28))
        let cardH: CGFloat = isAgent ? 132 : 154
        let halfW = cardW * 0.5
        let halfH = cardH * 0.5
        let cx = min(max(halfW + 14, anchor.x), max(halfW + 14, paneSize.width - halfW - 14))
        let belowY = anchor.y + halfH + 18
        let aboveY = anchor.y - halfH - 18
        let cy = (belowY + halfH <= paneSize.height - 76)
            ? belowY
            : max(halfH + 56, aboveY)
        return CGRect(x: cx - halfW, y: cy - halfH, width: cardW, height: cardH)
    }
}

struct SelectionToolbarOverlayView: View {
    @ObservedObject var vm: BoardViewModel
    @ObservedObject private var pronouncer = LocalPronouncer.shared
    let selection: ActiveTextSelection
    let anchorScreenPoint: CGPoint // Top-down SwiftUI coordinates inside contentPane
    let paneSize: CGSize

    @State private var inlineHovered = false

    private var canDefine: Bool {
        LocalDictionaryService.isEligibleSelection(selection.quote)
    }

    private var inlinePreview: (shortPOS: String, text: String, headword: String, tab: DictionaryTabKind)? {
        guard canDefine, let res = vm.activeDictionaryResult else { return nil }
        return res.inlinePreview
    }

    var body: some View {
        let hasInline = inlinePreview != nil
        let frame = AnnotationChromeLayout.selectionToolbarFrame(
            anchor: anchorScreenPoint,
            paneSize: paneSize,
            canDefine: canDefine,
            hasInlineDictionary: hasInline
        )

        VStack(spacing: 0) {
            HStack(spacing: 5) {
                // 4 semantic highlight colors (exact CLI parity: amber, mint, sky, rose).
                ForEach(AnnotationColor.allCases) { color in
                    Button {
                        vm.commitSelectionHighlight(color: color, style: .highlight, openNoteEditor: false)
                    } label: {
                        Circle()
                            .fill(color.swiftUIColor)
                            .frame(width: 15, height: 15)
                            .overlay(
                                Circle()
                                    .strokeBorder(
                                        vm.annotationStore.activeColor == color ? Color.white.opacity(0.95) : Color.black.opacity(0.25),
                                        lineWidth: vm.annotationStore.activeColor == color ? 1.8 : 0.6
                                    )
                            )
                            .frame(width: 22, height: 22)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Highlight \(color.label)")
                }

                Rectangle()
                    .fill(ContactSheetStyle.divider)
                    .frame(width: 0.6, height: 16)
                    .padding(.horizontal, 2)

                if canDefine {
                    ToolbarActionPillButton(systemName: "book.closed", helpText: "Definir palabra (D / ⌘⌃D)") {
                        vm.openDictionaryForSelection()
                    }
                }

                ToolbarActionPillButton(systemName: "underline", helpText: "Underline (U)") {
                    vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .underline, openNoteEditor: false)
                }

                ToolbarActionPillButton(systemName: "note.text.badge.plus", helpText: "Highlight + Note (N)") {
                    vm.commitSelectionHighlight(color: vm.annotationStore.activeColor, style: .highlight, openNoteEditor: true)
                }

                ToolbarActionPillButton(systemName: "doc.on.doc", helpText: "Copy text (⌘C)") {
                    vm.copyActiveSelection()
                }
            }
            .padding(.horizontal, 8)
            .frame(height: AnnotationChromeLayout.toolbarHeight)

            if let prev = inlinePreview, let res = vm.activeDictionaryResult {
                Rectangle()
                    .fill(ContactSheetStyle.divider)
                    .frame(height: 0.5)
                    .padding(.horizontal, 10)

                HStack(spacing: 6) {
                    Button {
                        vm.openDictionaryForSelection()
                    } label: {
                        HStack(spacing: 5.5) {
                            if !prev.shortPOS.isEmpty {
                                Text(prev.shortPOS)
                                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(ContactSheetStyle.accentAmber)
                                    .padding(.horizontal, 4.5)
                                    .padding(.vertical, 1)
                                    .background(ContactSheetStyle.accentAmber.opacity(0.14), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                            }

                            Text(prev.text)
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(ContactSheetStyle.textPrimary)
                                .lineLimit(1)
                                .truncationMode(.tail)

                            Spacer(minLength: 2)

                            Image(systemName: "chevron.down")
                                .font(.system(size: 9, weight: .semibold))
                                .foregroundStyle(inlineHovered ? ContactSheetStyle.textPrimary : ContactSheetStyle.textTertiary)
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .onHover { inlineHovered = $0 }
                    .help("Abrir diccionario completo (D)")

                    Button {
                        let target = res.speakTarget(forTab: prev.tab)
                        pronouncer.speak(target.text, language: target.language)
                    } label: {
                        Image(systemName: pronouncer.isSpeaking ? "speaker.wave.3.fill" : "speaker.wave.2")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(pronouncer.isSpeaking ? ContactSheetStyle.accentOrange : ContactSheetStyle.textSecondary)
                            .frame(width: 22, height: 22)
                            .background(ContactSheetStyle.hoverFill, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Escuchar pronunciación offline")
                }
                .padding(.horizontal, 10)
                .frame(height: AnnotationChromeLayout.toolbarExpandedHeight - AnnotationChromeLayout.toolbarHeight - 0.5)
            }
        }
        .frame(width: frame.width, height: frame.height)
        .background(
            Group {
                if hasInline {
                    RoundedRectangle(cornerRadius: 13, style: .continuous)
                        .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
                } else {
                    Capsule()
                        .fill(ContactSheetStyle.pillFill(dark: vm.darkMode))
                }
            }
        )
        .overlay(
            Group {
                if hasInline {
                    RoundedRectangle(cornerRadius: 13, style: .continuous)
                        .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
                } else {
                    Capsule()
                        .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
                }
            }
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 18, y: 6)
        .preferredColorScheme(.dark)
        .position(x: frame.midX, y: frame.midY)
    }
}

private struct ToolbarActionPillButton: View {
    let systemName: String
    let helpText: String
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(hovered ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                .frame(width: 26, height: 26)
                .background(
                    Circle()
                        .fill(hovered ? ContactSheetStyle.hoverFill : Color.clear)
                )
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(helpText)
    }
}

// ---------------------------------------------------------------------------
// Floating Annotation Inspector & Inline Note Editor Popover
// ---------------------------------------------------------------------------

struct AnnotationInspectorPopoverView: View {
    @ObservedObject var vm: BoardViewModel
    let record: AnnotationRecord
    let anchorScreenPoint: CGPoint
    let paneSize: CGSize

    @State private var noteDraft: String = ""
    @State private var saveError: String? = nil
    @State private var isSaving: Bool = false
    @FocusState private var noteFocused: Bool

    var body: some View {
        let frame = AnnotationChromeLayout.inspectorCardFrame(anchor: anchorScreenPoint, paneSize: paneSize, isAgent: record.isAgent)

        VStack(alignment: .leading, spacing: 8) {
            // Header: quote preview + page/author badge + close
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 2)
                    .fill(record.parsedColor.swiftUIColor)
                    .frame(width: 3, height: 28)

                VStack(alignment: .leading, spacing: 2) {
                    Text(record.quote.isEmpty ? "Page \(record.page + 1) mark" : "\"\(record.quote)\"")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .lineLimit(2)

                    HStack(spacing: 6) {
                        Text("p. \(record.page + 1)")
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textTertiary)
                        if record.isAgent {
                            Text("by \(record.author)")
                                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                                .foregroundStyle(ContactSheetStyle.accentMint)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(ContactSheetStyle.accentMint.opacity(0.16), in: Capsule())
                        }
                    }
                }

                Spacer(minLength: 4)

                Button {
                    saveNoteAndDismiss(dismissIfUnchanged: true)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 22, height: 22)
                        .background(ContactSheetStyle.hoverFill, in: Circle())
                }
                .buttonStyle(.plain)
            }

            if !record.isAgent {
                // Color + style + delete row
                HStack(spacing: 6) {
                    ForEach(AnnotationColor.allCases) { c in
                        Button {
                            vm.annotationStore.activeColor = c
                            saveError = nil
                            vm.annotationStore.updateMark(id: record.id, color: c) { res in
                                switch res {
                                case .success(let updated):
                                    vm.inspectedAnnotation = updated
                                    vm.renderer?.syncInspectedSnapshot(updated)
                                case .failure(let err):
                                    saveError = err.localizedDescription
                                }
                            }
                        } label: {
                            Circle()
                                .fill(c.swiftUIColor)
                                .frame(width: 14, height: 14)
                                .overlay(
                                    Circle()
                                        .strokeBorder(
                                            record.parsedColor == c ? Color.white : Color.clear,
                                            lineWidth: 1.6
                                        )
                                )
                                .frame(width: 20, height: 20)
                        }
                        .buttonStyle(.plain)
                    }

                    Rectangle().fill(ContactSheetStyle.divider).frame(width: 0.5, height: 14)

                    Button {
                        let next: AnnotationStyle = record.parsedStyle == .highlight ? .underline : .highlight
                        saveError = nil
                        vm.annotationStore.updateMark(id: record.id, style: next) { res in
                            switch res {
                            case .success(let updated):
                                vm.inspectedAnnotation = updated
                                vm.renderer?.syncInspectedSnapshot(updated)
                            case .failure(let err):
                                saveError = err.localizedDescription
                            }
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: record.parsedStyle == .highlight ? "underline" : "highlighter")
                                .font(.system(size: 10.5))
                            Text(record.parsedStyle == .highlight ? "Underline" : "Highlight")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3.5)
                        .background(ContactSheetStyle.hoverFill, in: Capsule())
                    }
                    .buttonStyle(.plain)

                    Spacer()

                    if LocalDictionaryService.isEligibleSelection(record.quote) {
                        Button {
                            vm.openDictionary(forAnnotation: record)
                        } label: {
                            Image(systemName: "book.closed")
                                .font(.system(size: 11))
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                                .frame(width: 24, height: 24)
                                .background(ContactSheetStyle.hoverFill, in: Circle())
                        }
                        .buttonStyle(.plain)
                        .help("Definir palabra (⌘⌃D)")
                    }

                    Button {
                        saveError = nil
                        vm.annotationStore.deleteMark(record: record) { res in
                            switch res {
                            case .success:
                                vm.dismissInspector()
                            case .failure(let err):
                                saveError = err.localizedDescription
                            }
                        }
                    } label: {
                        Image(systemName: "trash")
                            .font(.system(size: 11))
                            .foregroundStyle(Color(red: 0.98, green: 0.44, blue: 0.52))
                            .frame(width: 24, height: 24)
                            .background(ContactSheetStyle.hoverFill, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Delete annotation")
                }

                // Inline Note Field
                HStack(spacing: 6) {
                    TextField("Add a note or translation…", text: $noteDraft)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .focused($noteFocused)
                        .onSubmit {
                            saveNoteAndDismiss(dismissIfUnchanged: true)
                        }
                        .onExitCommand {
                            vm.dismissInspector()
                        }

                    Button {
                        saveNoteAndDismiss(dismissIfUnchanged: true)
                    } label: {
                        Text(isSaving ? "…" : "Save")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3.5)
                            .background(ContactSheetStyle.accentOrange.opacity(0.85), in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(isSaving)
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 6.5)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Color.white.opacity(0.07))
                )
            } else {
                // Agent annotation (read-only layer with safe two-lock Keep / Promote to Human)
                if !record.note.isEmpty {
                    Text(record.note)
                        .font(.system(size: 12))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .lineLimit(3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                HStack {
                    Button {
                        saveError = nil
                        isSaving = true
                        vm.annotationStore.promoteAgentAnnotation(record) { res in
                            isSaving = false
                            switch res {
                            case .success:
                                vm.dismissInspector()
                            case .failure(let err):
                                saveError = err.localizedDescription
                            }
                        }
                    } label: {
                        Label(isSaving ? "Saving…" : "Keep in My Notes", systemImage: "checkmark.circle")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(ContactSheetStyle.accentMint.opacity(0.28), in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(isSaving)

                    Spacer()

                    if LocalDictionaryService.isEligibleSelection(record.quote) {
                        Button {
                            vm.openDictionary(forAnnotation: record)
                        } label: {
                            Image(systemName: "book.closed")
                                .font(.system(size: 11))
                                .foregroundStyle(ContactSheetStyle.textSecondary)
                                .frame(width: 24, height: 24)
                                .background(ContactSheetStyle.hoverFill, in: Circle())
                        }
                        .buttonStyle(.plain)
                        .help("Definir palabra (⌘⌃D)")
                    }

                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(record.quote, forType: .string)
                    } label: {
                        Label("Copy", systemImage: "doc.on.doc")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                    }
                    .buttonStyle(.plain)
                }
            }

            if let err = saveError {
                Text(err)
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(Color(red: 0.98, green: 0.44, blue: 0.52))
                    .lineLimit(1)
            }
        }
        .padding(12)
        .frame(width: frame.width, height: frame.height, alignment: .topLeading)
        .background(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 24, y: 10)
        .position(x: frame.midX, y: frame.midY)
        .onAppear {
            noteDraft = vm.inspectorNoteDrafts[record.compositeID]?.draft ?? record.note
            saveError = nil
            if !record.isAgent && vm.shouldFocusNoteEditor {
                vm.shouldFocusNoteEditor = false
                DispatchQueue.main.async { noteFocused = true }
            }
        }
        .onChange(of: record.compositeID) { _, _ in
            noteDraft = vm.inspectorNoteDrafts[record.compositeID]?.draft ?? record.note
            saveError = nil
        }
        .onChange(of: noteDraft) { _, newValue in
            guard !record.isAgent else { return }
            let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed == record.note.trimmingCharacters(in: .whitespacesAndNewlines) {
                vm.inspectorNoteDrafts.removeValue(forKey: record.compositeID)
            } else {
                _ = vm.setInspectorNoteDraft(for: record.compositeID, draft: newValue, baseline: record.note)
            }
        }
    }

    private func saveNoteAndDismiss(dismissIfUnchanged: Bool) {
        guard !record.isAgent else {
            vm.dismissInspector()
            return
        }
        let trimmed = noteDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        let savedRev = vm.inspectorNoteDrafts[record.compositeID]?.revision
        if trimmed == record.note {
            if let rev = savedRev {
                vm.clearInspectorNoteDraftIfMatching(for: record.compositeID, revision: rev)
            }
            if dismissIfUnchanged { vm.dismissInspector() }
            return
        }
        saveError = nil
        isSaving = true
        vm.annotationStore.updateMark(id: record.id, note: trimmed) { res in
            isSaving = false
            switch res {
            case .success:
                if let rev = savedRev {
                    vm.clearInspectorNoteDraftIfMatching(for: record.compositeID, revision: rev)
                }
                vm.dismissInspector()
            case .failure(let err):
                // Keep editor AND draft open on failure so user never loses typed text!
                saveError = err.localizedDescription
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sidebar Notes & Vocabulary Tab (Book-Anchored Option C Paper Layout)
// ---------------------------------------------------------------------------

struct SidebarNotesTabView: View {
    @ObservedObject var annotationStore: DocumentAnnotationStore
    @ObservedObject var sidebarState: SidebarChromeState
    @ObservedObject var coverStore: CoverStore
    let activeDocument: LibraryDocument?
    let palette: SidebarPaperPalette

    @State private var selectedColor: AnnotationColor? = nil
    @FocusState private var notesFilterFocused: Bool

    private var filteredItems: [AnnotationRecord] {
        let q = sidebarState.notesFilterQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        return annotationStore.allVisibleItems.filter { item in
            if let c = selectedColor, item.parsedColor != c { return false }
            if !q.isEmpty {
                let hit = item.quote.localizedCaseInsensitiveContains(q)
                    || item.note.localizedCaseInsensitiveContains(q)
                    || item.author.localizedCaseInsensitiveContains(q)
                if !hit { return false }
            }
            return true
        }
    }

    private var marksSummaryText: String {
        let human = annotationStore.humanItems.count
        let agent = annotationStore.agentItems.count
        let total = annotationStore.allVisibleItems.count
        if total == 0 { return "No marks in this book" }
        if agent > 0 {
            return "\(total) marks · \(human) yours · \(agent) agent"
        }
        return total == 1 ? "1 mark in this book" : "\(total) marks in this book"
    }

    var body: some View {
        let p = palette
        let items = filteredItems
        VStack(alignment: .leading, spacing: 0) {
            // Anchored Book Header (clarifies that Notes belong to the open book)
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

                        Text(marksSummaryText)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(p.textTertiary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(p.anchorFill)
                .overlay(alignment: .top) { Rectangle().fill(p.divider).frame(height: 0.5) }
                .overlay(alignment: .bottom) { Rectangle().fill(p.divider).frame(height: 0.5) }
            } else {
                Rectangle().fill(p.divider).frame(height: 0.5).padding(.horizontal, 12)
            }

            // Dedicated Notes filter (completely independent from Library filter)
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(p.textTertiary)

                TextField(
                    "",
                    text: $sidebarState.notesFilterQuery,
                    prompt: Text("Filter notes…").foregroundStyle(p.textTertiary)
                )
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .foregroundStyle(p.textPrimary)
                .focused($notesFilterFocused)
                .onExitCommand {
                    sidebarState.notesFilterQuery = ""
                    notesFilterFocused = false
                }

                if !sidebarState.notesFilterQuery.isEmpty {
                    Button {
                        sidebarState.notesFilterQuery = ""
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
            .padding(.bottom, 6)

            // Filter chips: All + 4 colors + agent layer toggle
            HStack(spacing: 5) {
                Button {
                    selectedColor = nil
                } label: {
                    Text("All")
                        .font(.system(size: 10, weight: selectedColor == nil ? .semibold : .medium))
                        .foregroundStyle(selectedColor == nil ? p.textPrimary : p.textTertiary)
                        .padding(.horizontal, 7)
                        .frame(height: 20)
                        .background(
                            Capsule().fill(selectedColor == nil ? p.selectedFill : Color.clear)
                        )
                }
                .buttonStyle(.plain)

                ForEach(AnnotationColor.allCases) { c in
                    Button {
                        selectedColor = (selectedColor == c) ? nil : c
                    } label: {
                        Circle()
                            .fill(c.swiftUIColor)
                            .frame(width: 9.5, height: 9.5)
                            .overlay(
                                Circle()
                                    .strokeBorder(selectedColor == c ? p.textPrimary : Color.clear, lineWidth: 1.4)
                            )
                            .frame(width: 18, height: 18)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Filter \(c.label)")
                }

                Spacer(minLength: 2)

                if !annotationStore.agentItems.isEmpty {
                    Button {
                        annotationStore.showAgentLayers.toggle()
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "sparkles")
                                .font(.system(size: 9.5, weight: .semibold))
                            Text("agent")
                                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                        }
                        .foregroundStyle(annotationStore.showAgentLayers ? p.mint : p.textTertiary)
                        .padding(.horizontal, 6)
                        .frame(height: 20)
                        .background(
                            Capsule().fill(annotationStore.showAgentLayers ? p.mint.opacity(0.15) : Color.clear)
                        )
                    }
                    .buttonStyle(.plain)
                    .help(annotationStore.showAgentLayers ? "Hide agent annotations" : "Show agent annotations")
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 7)

            Rectangle()
                .fill(p.divider)
                .frame(height: 0.5)
                .padding(.horizontal, 12)

            if items.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Image(systemName: "highlighter")
                        .font(.system(size: 17, weight: .light))
                        .foregroundStyle(p.textTertiary)
                    Text(annotationStore.allVisibleItems.isEmpty ? "No highlights yet" : "No matching highlights")
                        .font(.system(size: 12.5, weight: .semibold, design: .serif))
                        .foregroundStyle(p.textSecondary)
                    Text("Double-click any word or drag across text while reading to highlight, underline, or add a note. Press ⇧H for 1-click highlighter mode.")
                        .font(.system(size: 11))
                        .foregroundStyle(p.textTertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(14)
                Spacer()
            } else {
                ScrollView(.vertical, showsIndicators: false) {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(items, id: \.compositeID) { item in
                            SidebarAnnotationRowView(
                                record: item,
                                isSelected: sidebarState.inspectedAnnotationID == item.compositeID,
                                palette: p,
                                onSelect: {
                                    sidebarState.onJumpToAnnotation?(item)
                                },
                                onDeleteOrKeep: {
                                    if item.isAgent {
                                        annotationStore.promoteAgentAnnotation(item) { _ in }
                                    } else {
                                        annotationStore.deleteMark(record: item) { res in
                                            if case .success = res,
                                               sidebarState.inspectedAnnotationID == item.compositeID {
                                                sidebarState.onDismissInspector?()
                                            }
                                        }
                                    }
                                }
                            )
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 8)
                }
            }
        }
        .onChange(of: sidebarState.focusNotesFilterTick) { _, _ in
            DispatchQueue.main.async { notesFilterFocused = true }
        }
    }
}

private struct SidebarAnnotationRowView: View {
    let record: AnnotationRecord
    let isSelected: Bool
    let palette: SidebarPaperPalette
    let onSelect: () -> Void
    let onDeleteOrKeep: () -> Void
    @State private var hovered = false

    var body: some View {
        let p = palette
        HStack(alignment: .top, spacing: 7) {
            // Margin page number column (editorial 2-column rhythm)
            Text("p.\(record.page + 1)")
                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(p.textTertiary)
                .frame(width: 34, alignment: .leading)
                .padding(.top, 2)

            VStack(alignment: .leading, spacing: 3.5) {
                HStack(alignment: .top, spacing: 4) {
                    VStack(alignment: .leading, spacing: 2.5) {
                        if !record.quote.isEmpty {
                            Text(record.quote)
                                .font(.system(size: 11.5, weight: .regular, design: .serif))
                                .foregroundStyle(p.textPrimary)
                                .lineLimit(3)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        // Color semantic rule (solid for human, dotted for agent)
                        Group {
                            if record.isAgent {
                                Rectangle()
                                    .fill(Color.clear)
                                    .frame(height: 1.8)
                                    .overlay(
                                        LineDashShape()
                                            .stroke(
                                                record.parsedColor.swiftUIColor,
                                                style: StrokeStyle(lineWidth: 1.8, lineCap: .round, dash: [2.5, 3])
                                            )
                                    )
                            } else {
                                Capsule()
                                    .fill(record.parsedColor.swiftUIColor.opacity(0.88))
                                    .frame(height: 1.8)
                            }
                        }
                        .frame(maxWidth: 44, alignment: .leading)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)

                    // Fixed 18x18 trailing slot: zero hover layout shift.
                    Button(action: onDeleteOrKeep) {
                        Image(systemName: record.isAgent ? "checkmark" : "xmark")
                            .font(.system(size: 8.5, weight: .semibold))
                            .foregroundStyle(record.isAgent ? p.mint : p.textTertiary)
                            .frame(width: 18, height: 18)
                            .background(p.selectedFill, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .opacity(hovered ? 1 : 0)
                    .allowsHitTesting(hovered)
                    .help(record.isAgent ? "Keep in my notes" : "Delete highlight")
                }

                if record.isAgent {
                    Text(record.author)
                        .font(.system(size: 8.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(p.mint)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(p.mint.opacity(0.15), in: Capsule())
                }

                if !record.note.isEmpty {
                    Text(record.note)
                        .font(.system(size: 10.5))
                        .foregroundStyle(p.textSecondary)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(isSelected ? p.selectedFill : (hovered ? p.hoverFill : Color.clear))
        )
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture { onSelect() }
    }
}

private struct LineDashShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.midY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
        return path
    }
}
