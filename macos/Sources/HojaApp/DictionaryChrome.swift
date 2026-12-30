import AppKit
import SwiftUI

// ---------------------------------------------------------------------------
// Local-First Bilingual Dictionary Popover Card (Graphite Editorial Instrument)
// ---------------------------------------------------------------------------

struct DictionaryPopoverView: View {
    @ObservedObject var vm: BoardViewModel
    @ObservedObject private var pronouncer = LocalPronouncer.shared

    let topAnchor: CGPoint
    let bottomAnchor: CGPoint
    let paneSize: CGSize

    @State private var historyStack: [DictionaryLookupResult] = []
    @State private var drilldownResult: DictionaryLookupResult? = nil
    @State private var isDrilldownLoading: Bool = false
    @State private var drilldownGeneration: Int = 0
    @State private var isSavingNote: Bool = false
    @State private var didSaveNote: Bool = false
    @State private var saveError: String? = nil
    @State private var didCopy: Bool = false

    private var displayedResult: DictionaryLookupResult? {
        drilldownResult ?? vm.activeDictionaryResult
    }

    private var isInDrilldown: Bool {
        drilldownResult != nil
    }

    private var activeTab: DictionaryTabKind {
        guard let res = displayedResult else { return vm.activeDictionaryTab }
        if res.entriesByTab[vm.activeDictionaryTab] != nil {
            return vm.activeDictionaryTab
        }
        return res.primaryTab ?? .enToEs
    }

    private var activeEntry: DictionaryEntry? {
        displayedResult?.entriesByTab[activeTab]
    }

    private var queryHeading: String {
        if let e = activeEntry, !e.headword.isEmpty {
            return e.headword
        }
        if let res = displayedResult, !res.normalizedQuery.isEmpty {
            return res.normalizedQuery
        }
        return vm.dictionaryTargetQuote
    }

    private var lemmaBadgeText: String? {
        guard let res = displayedResult, let e = activeEntry else { return nil }
        let q = res.normalizedQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty,
              !e.headword.isEmpty,
              q.compare(e.headword, options: [.caseInsensitive, .diacriticInsensitive]) != .orderedSame else {
            return nil
        }
        return "\(q) → \(e.headword)"
    }

    private var canSaveToNotes: Bool {
        guard !isInDrilldown,
              vm.store?.sourcePdfURL != nil,
              let entry = activeEntry,
              entry.formattedNote(forSelectedWord: vm.dictionaryTargetQuote) != nil else {
            return false
        }
        if let rec = vm.dictionaryAnnotationRecord, rec.isAgent {
            return false
        }
        return vm.activeSelection != nil || vm.dictionaryAnnotationRecord != nil
    }

    private var saveButtonTitle: String {
        if didSaveNote { return "Guardado" }
        if isSavingNote { return "…" }
        if let rec = vm.dictionaryAnnotationRecord {
            let hasSaved = !rec.note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            let hasDraft = !(vm.inspectorNoteDrafts[rec.compositeID]?.draft ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            if hasSaved || hasDraft {
                return "Agregar a nota"
            }
        }
        return "Guardar en notas"
    }

    var body: some View {
        let frame = AnnotationChromeLayout.dictionaryCardFrame(
            topAnchor: topAnchor,
            bottomAnchor: bottomAnchor,
            paneSize: paneSize
        )

        VStack(alignment: .leading, spacing: 0) {
            headerSection
                .padding(.horizontal, 14)
                .padding(.top, 12)
                .padding(.bottom, 9)

            if let res = displayedResult, res.orderedTabs.count > 1 {
                tabStrip(res)
                    .padding(.horizontal, 14)
                    .padding(.bottom, 9)
            }

            if let res = displayedResult, !res.hasBilingualDictionaryInstalled, !res.isEmpty {
                HStack(spacing: 6) {
                    Text("Sin diccionario EN-ES activo")
                        .font(.system(size: 10))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Button {
                        retryCurrentLookup()
                    } label: {
                        Label("Reintentar", systemImage: "arrow.clockwise")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.accentAmber)
                    }
                    .buttonStyle(.plain)
                    .help("Activa “Español - Inglés” en Diccionario.app y pulsa Reintentar")
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 7)
            }

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(height: 0.5)

            bodySection
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(height: 0.5)

            footerSection
                .padding(.horizontal, 14)
                .padding(.vertical, 9)
        }
        .frame(width: frame.width, height: frame.height, alignment: .topLeading)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 26, y: 10)
        .preferredColorScheme(.dark)
        .position(x: frame.midX, y: frame.midY)
        .onAppear {
            syncDefaultTab()
        }
        .onChange(of: vm.dictionarySessionID) { _, _ in
            drilldownGeneration &+= 1
            drilldownResult = nil
            historyStack = []
            isDrilldownLoading = false
            isSavingNote = false
            didSaveNote = false
            saveError = nil
            didCopy = false
            syncDefaultTab()
        }
        .onChange(of: vm.activeDictionaryResult?.normalizedQuery) { _, _ in
            if drilldownResult == nil {
                syncDefaultTab()
            }
        }
    }

    private func syncDefaultTab() {
        let tabs = displayedResult?.orderedTabs ?? []
        vm.displayedDictionaryTabs = tabs
        if let primary = tabs.first {
            vm.activeDictionaryTab = primary
        }
    }

    // -----------------------------------------------------------------------
    // Header: Back (if synonym drilldown) + Headword + IPA + Speak + Close
    // -----------------------------------------------------------------------

    private var headerSection: some View {
        HStack(alignment: .top, spacing: 8) {
            if isInDrilldown {
                Button {
                    popDrilldown()
                } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 24, height: 24)
                        .background(ContactSheetStyle.hoverFill, in: Circle())
                }
                .buttonStyle(.plain)
                .help("Volver")
                .padding(.top, 1)
            }

            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 7) {
                    Text(queryHeading)
                        .font(.system(size: 18, weight: .semibold, design: .serif))
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    if let lemma = lemmaBadgeText {
                        Text(lemma)
                            .font(.system(size: 10, weight: .medium, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.accentAmber)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1.5)
                            .background(ContactSheetStyle.accentAmber.opacity(0.14), in: Capsule())
                            .lineLimit(1)
                    }
                }

                HStack(spacing: 7) {
                    if let ipaLine = formattedIPALine(for: activeEntry) {
                        Text(ipaLine)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(ContactSheetStyle.textSecondary)
                            .lineLimit(1)
                    }

                    if let res = displayedResult, !res.normalizedQuery.isEmpty {
                        Button {
                            let target = res.speakTarget(forTab: activeTab)
                            pronouncer.speak(target.text, language: target.language)
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: pronouncer.isSpeaking ? "speaker.wave.3.fill" : "speaker.wave.2")
                                    .font(.system(size: 10.5, weight: .medium))
                                Text("Escuchar")
                                    .font(.system(size: 10, weight: .medium))
                            }
                            .foregroundStyle(pronouncer.isSpeaking ? ContactSheetStyle.accentOrange : ContactSheetStyle.textSecondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2.5)
                            .background(
                                Capsule().fill(
                                    pronouncer.isSpeaking
                                        ? ContactSheetStyle.accentOrange.opacity(0.18)
                                        : ContactSheetStyle.hoverFill
                                )
                            )
                        }
                        .buttonStyle(.plain)
                        .help("Pronunciar offline")
                    }
                }
            }

            Spacer(minLength: 4)

            Button {
                vm.closeDictionaryPopover()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
                    .frame(width: 22, height: 22)
                    .background(ContactSheetStyle.hoverFill, in: Circle())
            }
            .buttonStyle(.plain)
            .help("Cerrar (Esc)")
        }
    }

    private func formattedIPALine(for entry: DictionaryEntry?) -> String? {
        guard let e = entry else { return nil }
        if let us = e.ipaUS, let uk = e.ipaUK, us != uk {
            return "/\(us)/ · UK /\(uk)/"
        }
        if let primary = e.primaryIPA {
            return "/\(primary)/"
        }
        return nil
    }

    // -----------------------------------------------------------------------
    // Source Tabs: EN -> ES | English | Sinonimos
    // -----------------------------------------------------------------------

    private func tabStrip(_ res: DictionaryLookupResult) -> some View {
        HStack(spacing: 5) {
            ForEach(res.orderedTabs) { tab in
                let isSel = activeTab == tab
                Button {
                    vm.activeDictionaryTab = tab
                } label: {
                    Text(tab.label)
                        .font(.system(size: 10.5, weight: isSel ? .semibold : .medium))
                        .foregroundStyle(isSel ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(
                            Capsule().fill(isSel ? ContactSheetStyle.activeFill : Color.white.opacity(0.04))
                        )
                        .overlay(
                            Capsule().strokeBorder(
                                isSel ? Color.white.opacity(0.16) : Color.clear,
                                lineWidth: 0.6
                            )
                        )
                }
                .buttonStyle(.plain)
            }
            Spacer(minLength: 0)
        }
    }

    // -----------------------------------------------------------------------
    // Scrollable Definitions / Synonyms Body
    // -----------------------------------------------------------------------

    @ViewBuilder
    private var bodySection: some View {
        if vm.isDictionaryLoading || isDrilldownLoading {
            VStack(spacing: 8) {
                Spacer()
                ProgressView()
                    .controlSize(.small)
                    .tint(.white.opacity(0.6))
                Text("Buscando en diccionario local…")
                    .font(.system(size: 11))
                    .foregroundStyle(ContactSheetStyle.textTertiary)
                Spacer()
            }
            .frame(maxWidth: .infinity)
        } else if let entry = activeEntry {
            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 12) {
                    if entry.tab == .synonyms {
                        synonymsBody(entry)
                    } else {
                        definitionsBody(entry)
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 11)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                Spacer(minLength: 10)
                HStack(spacing: 7) {
                    Image(systemName: "book.closed")
                        .font(.system(size: 14, weight: .light))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                    Text("Sin definición local para “\(queryHeading)”")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                }
                if displayedResult?.hasBilingualDictionaryInstalled == false {
                    Text("Abre Diccionario.app → Ajustes y activa “Español - Inglés” para traducciones offline.")
                        .font(.system(size: 11))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                        .fixedSize(horizontal: false, vertical: true)

                    Button {
                        retryCurrentLookup()
                    } label: {
                        Label("Reintentar tras activar", systemImage: "arrow.clockwise")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(ContactSheetStyle.hoverFill, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .padding(.top, 2)
                } else {
                    Text("Prueba seleccionando una sola palabra o un verbo frasal corto.")
                        .font(.system(size: 11))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
            }
            .padding(.horizontal, 14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder
    private func definitionsBody(_ entry: DictionaryEntry) -> some View {
        let isBilingual = (entry.tab == .enToEs || entry.tab == .esToEn)
        ForEach(entry.blocks) { block in
            VStack(alignment: .leading, spacing: 6) {
                if !block.partOfSpeech.isEmpty {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(block.partOfSpeech.uppercased())
                            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                            .tracking(0.6)
                            .foregroundStyle(ContactSheetStyle.accentAmber)

                        if let inf = block.inflectionNote, !inf.isEmpty {
                            Text(inf)
                                .font(.system(size: 10))
                                .foregroundStyle(ContactSheetStyle.textTertiary)
                                .lineLimit(1)
                        }
                    }
                }

                ForEach(Array(block.senses.enumerated()), id: \.element.id) { idx, sense in
                    HStack(alignment: .top, spacing: 7) {
                        if block.senses.count > 1 {
                            Text("\(idx + 1)")
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .foregroundStyle(ContactSheetStyle.textTertiary)
                                .frame(width: 12, alignment: .trailing)
                                .padding(.top, 2)
                        }

                        VStack(alignment: .leading, spacing: 4) {
                            if let ctx = sense.context, !ctx.isEmpty {
                                Text(ctx)
                                    .font(.system(size: 10.5))
                                    .italic()
                                    .foregroundStyle(ContactSheetStyle.textSecondary)
                            }

                            if isBilingual {
                                Text(sense.definitions.joined(separator: ", "))
                                    .font(.system(size: 13, weight: .semibold))
                                    .foregroundStyle(ContactSheetStyle.textPrimary)
                                    .fixedSize(horizontal: false, vertical: true)
                            } else {
                                Text(sense.definitions.joined(separator: "; "))
                                    .font(.system(size: 12.2, weight: .regular))
                                    .foregroundStyle(ContactSheetStyle.textPrimary)
                                    .fixedSize(horizontal: false, vertical: true)
                            }

                            if !sense.examples.isEmpty {
                                VStack(alignment: .leading, spacing: 4) {
                                    ForEach(sense.examples) { ex in
                                        HStack(alignment: .top, spacing: 7) {
                                            RoundedRectangle(cornerRadius: 1)
                                                .fill(ContactSheetStyle.accentOrange.opacity(0.45))
                                                .frame(width: 1.5)
                                                .padding(.vertical, 2)

                                            VStack(alignment: .leading, spacing: 1.5) {
                                                Text(ex.source)
                                                    .font(.system(size: 11))
                                                    .italic()
                                                    .foregroundStyle(ContactSheetStyle.textSecondary)
                                                    .fixedSize(horizontal: false, vertical: true)

                                                if let tr = ex.translation, !tr.isEmpty {
                                                    Text(tr)
                                                        .font(.system(size: 11))
                                                        .foregroundStyle(ContactSheetStyle.textPrimary.opacity(0.80))
                                                        .fixedSize(horizontal: false, vertical: true)
                                                }
                                            }
                                        }
                                    }
                                }
                                .padding(.top, 2)
                            }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func synonymsBody(_ entry: DictionaryEntry) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("SINÓNIMOS")
                .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                .tracking(0.6)
                .foregroundStyle(ContactSheetStyle.accentMint)

            DictionaryChipFlowLayout(spacing: 6) {
                ForEach(entry.synonyms, id: \.self) { syn in
                    SynonymChipButton(word: syn) {
                        drillIntoWord(syn)
                    }
                }
            }

            if !entry.antonyms.isEmpty {
                Text("ANTÓNIMOS")
                    .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                    .tracking(0.6)
                    .foregroundStyle(Color(red: 0.96, green: 0.48, blue: 0.56))
                    .padding(.top, 4)

                DictionaryChipFlowLayout(spacing: 6) {
                    ForEach(entry.antonyms, id: \.self) { ant in
                        SynonymChipButton(word: ant) {
                            drillIntoWord(ant)
                        }
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Footer: Local Source Badge + Copy + Save to Notes
    // -----------------------------------------------------------------------

    private var footerSection: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                HStack(spacing: 4) {
                    Circle()
                        .fill(ContactSheetStyle.accentMint.opacity(0.85))
                        .frame(width: 5.5, height: 5.5)
                    Text(activeEntry?.tab.sourceBadge ?? "Diccionario local · Offline")
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(ContactSheetStyle.textTertiary)
                        .lineLimit(1)
                }

                Spacer(minLength: 4)

                if let entry = activeEntry,
                   let note = entry.formattedNote(forSelectedWord: queryHeading) {
                    Button {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString("\(queryHeading): \(note)", forType: .string)
                        didCopy = true
                        let sid = vm.dictionarySessionID
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) {
                            if vm.dictionarySessionID == sid { didCopy = false }
                        }
                    } label: {
                        Image(systemName: didCopy ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(didCopy ? ContactSheetStyle.accentMint : ContactSheetStyle.textSecondary)
                            .frame(width: 24, height: 24)
                            .background(ContactSheetStyle.hoverFill, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Copiar definición")
                }

                if canSaveToNotes, let entry = activeEntry,
                   let noteStr = entry.formattedNote(forSelectedWord: vm.dictionaryTargetQuote) {
                    Button {
                        let sid = vm.dictionarySessionID
                        saveError = nil
                        isSavingNote = true
                        vm.saveDictionaryDefinitionToNotes(sessionID: sid, noteText: noteStr) { res in
                            guard vm.dictionarySessionID == sid else { return }
                            isSavingNote = false
                            switch res {
                            case .success:
                                didSaveNote = true
                                DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
                                    guard vm.dictionarySessionID == sid else { return }
                                    vm.closeDictionaryPopover()
                                }
                            case .failure(let err):
                                saveError = err.localizedDescription
                            }
                        }
                    } label: {
                        HStack(spacing: 4.5) {
                            Image(systemName: didSaveNote ? "checkmark" : "bookmark.fill")
                                .font(.system(size: 9.5, weight: .semibold))
                            Text(saveButtonTitle)
                                .font(.system(size: 10.5, weight: .semibold))
                        }
                        .foregroundStyle(ContactSheetStyle.textPrimary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4.5)
                        .background(
                            Capsule().fill(
                                didSaveNote
                                    ? ContactSheetStyle.accentMint.opacity(0.80)
                                    : ContactSheetStyle.accentOrange.opacity(0.86)
                            )
                        )
                    }
                    .buttonStyle(.plain)
                    .disabled(isSavingNote || didSaveNote)
                }
            }

            if let err = saveError {
                Text(err)
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(Color(red: 0.98, green: 0.44, blue: 0.52))
                    .lineLimit(1)
            }
        }
    }

    // -----------------------------------------------------------------------
    // Synonym Exploration Stack (pushes history only after lookup succeeds)
    // -----------------------------------------------------------------------

    private func retryCurrentLookup() {
        if let drill = drilldownResult {
            let sid = vm.dictionarySessionID
            drilldownGeneration &+= 1
            let gen = drilldownGeneration
            isDrilldownLoading = true
            LocalDictionaryService.shared.refreshDictionaries(forceClearCache: true) {
                guard self.drilldownGeneration == gen, vm.dictionarySessionID == sid else { return }
                LocalDictionaryService.shared.lookup(
                    rawSelection: drill.normalizedQuery,
                    languageHint: drill.languageHint,
                    bypassCache: true
                ) { res in
                    guard self.drilldownGeneration == gen, vm.dictionarySessionID == sid else { return }
                    self.isDrilldownLoading = false
                    if let res = res {
                        self.drilldownResult = res
                        vm.displayedDictionaryTabs = res.orderedTabs
                        if let primary = res.primaryTab {
                            vm.activeDictionaryTab = primary
                        }
                    }
                }
            }
        } else {
            vm.retryDictionaryLookupAfterRefresh()
        }
    }

    private func drillIntoWord(_ word: String) {
        let prev = displayedResult
        let sid = vm.dictionarySessionID
        drilldownGeneration &+= 1
        let gen = drilldownGeneration
        isDrilldownLoading = true
        LocalDictionaryService.shared.lookup(rawSelection: word, languageHint: .english) { res in
            guard self.drilldownGeneration == gen, vm.dictionarySessionID == sid else { return }
            self.isDrilldownLoading = false
            guard let res = res, !res.isEmpty else { return }
            if let p = prev {
                self.historyStack.append(p)
            }
            self.drilldownResult = res
            vm.displayedDictionaryTabs = res.orderedTabs
            if let primary = res.primaryTab {
                vm.activeDictionaryTab = primary
            }
        }
    }

    private func popDrilldown() {
        drilldownGeneration &+= 1
        isDrilldownLoading = false
        guard let prev = historyStack.popLast() else {
            drilldownResult = nil
            syncDefaultTab()
            return
        }
        if historyStack.isEmpty && prev == vm.activeDictionaryResult {
            drilldownResult = nil
        } else {
            drilldownResult = prev
        }
        vm.displayedDictionaryTabs = prev.orderedTabs
        if let primary = prev.primaryTab {
            vm.activeDictionaryTab = primary
        }
    }
}

private struct SynonymChipButton: View {
    let word: String
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            Text(word)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(hovered ? ContactSheetStyle.textPrimary : ContactSheetStyle.textPrimary.opacity(0.85))
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(
                    Capsule().fill(hovered ? ContactSheetStyle.accentMint.opacity(0.22) : Color.white.opacity(0.07))
                )
                .overlay(
                    Capsule().strokeBorder(
                        hovered ? ContactSheetStyle.accentMint.opacity(0.45) : Color.white.opacity(0.08),
                        lineWidth: 0.5
                    )
                )
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help("Definir “\(word)”")
    }
}

private struct DictionaryChipFlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxW = proposal.width ?? 300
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
