import AVFoundation
import CoreServices
import Darwin
import Foundation
import NaturalLanguage

// ---------------------------------------------------------------------------
// Local-First Bilingual Dictionary Engine (100% Offline, Zero Network)
//
// Reads macOS's built-in Oxford & Larousse dictionaries via CoreServices
// DictionaryServices (with defensive CFGetTypeID checks, a safe streaming
// XMLParser that rejects internal DTDs/entities & partial parses, and an
// automatic fallback to public DCSCopyTextDefinition).
// ---------------------------------------------------------------------------

enum DictionaryTabKind: String, CaseIterable, Identifiable, Equatable {
    case enToEs
    case enMono
    case synonyms
    case esMono
    case esToEn

    var id: String { rawValue }

    var label: String {
        switch self {
        case .enToEs: return "EN → ES"
        case .enMono: return "English"
        case .synonyms: return "Sinónimos"
        case .esMono: return "Español"
        case .esToEn: return "ES → EN"
        }
    }

    var sourceBadge: String {
        switch self {
        case .enToEs: return "Oxford EN-ES · Offline"
        case .enMono: return "Oxford English · Offline"
        case .synonyms: return "Oxford Thesaurus · Offline"
        case .esMono: return "Larousse Español · Offline"
        case .esToEn: return "Oxford ES-EN · Offline"
        }
    }

    var speechLanguageCode: String {
        switch self {
        case .esMono, .esToEn: return "es-ES"
        case .enToEs, .enMono, .synonyms: return "en-US"
        }
    }
}

enum DocumentLanguageHint: Equatable {
    case english
    case spanish
}

struct DictionaryExample: Equatable, Identifiable {
    let id: String
    let source: String
    let translation: String?
}

struct DictionarySense: Equatable, Identifiable {
    let id: String
    let context: String?
    let definitions: [String]
    let examples: [DictionaryExample]
}

struct DictionaryGramBlock: Equatable, Identifiable {
    let id: String
    let partOfSpeech: String
    let shortPOS: String
    let inflectionNote: String?
    let senses: [DictionarySense]
}

struct DictionaryEntry: Equatable, Identifiable {
    let id: String
    let tab: DictionaryTabKind
    let headword: String
    let matchedQuery: String
    let ipaUS: String?
    let ipaUK: String?
    let blocks: [DictionaryGramBlock]
    let synonyms: [String]
    let antonyms: [String]
    let isFallbackPlainText: Bool
    let matchedPhrasalVerb: Bool

    var primaryIPA: String? { ipaUS ?? ipaUK }

    var speakableText: String {
        let q = matchedQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        if !q.isEmpty { return q }
        return headword
    }

    var displaySummary: (shortPOS: String, text: String)? {
        summary(compactGender: false)
    }

    /// Ultra-clean 1-line strip summary (strips (m.)/(f.) gender clutter in the tight inline pill; full card preserves them).
    var inlineSummary: (shortPOS: String, text: String)? {
        summary(compactGender: true)
    }

    private func summary(compactGender: Bool) -> (shortPOS: String, text: String)? {
        if tab == .synonyms {
            let top = synonyms.prefix(5).joined(separator: ", ")
            return top.isEmpty ? nil : ("sin.", top)
        }
        var collected: [String] = []
        var seenBases: Set<String> = []
        var firstPOS = ""
        for block in blocks {
            if firstPOS.isEmpty {
                firstPOS = block.shortPOS
            } else if !block.shortPOS.isEmpty && block.shortPOS != firstPOS && !collected.isEmpty {
                break
            }
            for sense in block.senses {
                for def in sense.definitions {
                    let clean = Self.compactInlineDefinition(
                        def,
                        isBilingual: tab == .enToEs || tab == .esToEn,
                        stripGender: compactGender
                    )
                    let base = Self.dedupKey(clean)
                    if !clean.isEmpty && !base.isEmpty && !seenBases.contains(base) {
                        seenBases.insert(base)
                        collected.append(clean)
                    }
                    if collected.count >= 4 { break }
                }
                if collected.count >= 4 { break }
            }
            if collected.count >= 3 { break }
        }
        guard !collected.isEmpty else { return nil }
        let joined: String
        if tab == .enToEs || tab == .esToEn {
            joined = collected.prefix(4).joined(separator: ", ")
        } else {
            joined = collected.first ?? ""
        }
        return (firstPOS, joined)
    }

    private static func compactInlineDefinition(_ raw: String, isBilingual: Bool, stripGender: Bool) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if isBilingual {
            s = s.replacingOccurrences(
                of: #"\s*\((?:mainly|especially|British|American|US|UK|Latin|Southern|River|Spain|Mexico|Andes|Central|informal|formal|dated|humorous|figurative|literary)[^)]*\)"#,
                with: "",
                options: [.regularExpression, .caseInsensitive]
            )
            if stripGender {
                s = s.replacingOccurrences(
                    of: #"\s*\((?:m\.|f\.|m\./f\.|pl\.)\)"#,
                    with: "",
                    options: .regularExpression
                )
                // Collapse redundant slash pairs like "profesor particular / profesora particular" -> "profesor particular" in 1-line strip.
                if let slashIdx = s.range(of: " / "), s.count > 26 {
                    let left = String(s[..<slashIdx.lowerBound]).trimmingCharacters(in: .whitespaces)
                    if !left.isEmpty {
                        s = left
                    }
                }
            }
            while s.contains("  ") {
                s = s.replacingOccurrences(of: "  ", with: " ")
            }
        }
        return s.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: ",;")))
    }

    private static func dedupKey(_ s: String) -> String {
        let stripped = s.replacingOccurrences(
            of: #"\s*\([^)]*\)"#,
            with: "",
            options: .regularExpression
        )
        return stripped
            .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    func formattedNote(forSelectedWord selected: String) -> String? {
        guard let sum = inlineSummary else { return nil }
        let cleanSel = selected.trimmingCharacters(in: .whitespacesAndNewlines)
        let showsLemma = !headword.isEmpty
            && headword.compare(cleanSel, options: [.caseInsensitive, .diacriticInsensitive]) != .orderedSame
        let posPart = sum.shortPOS.isEmpty ? "" : "(\(sum.shortPOS)) "
        if showsLemma {
            return "\(headword) \(posPart)· \(sum.text)"
        }
        return posPart.isEmpty ? sum.text : "\(posPart)\(sum.text)"
    }
}

struct DictionaryLookupResult: Equatable {
    let rawSelection: String
    let normalizedQuery: String
    let languageHint: DocumentLanguageHint
    let entriesByTab: [DictionaryTabKind: DictionaryEntry]
    let orderedTabs: [DictionaryTabKind]
    let hasBilingualDictionaryInstalled: Bool
    let elapsedMs: Double

    var isEmpty: Bool { orderedTabs.isEmpty }

    var primaryTab: DictionaryTabKind? { orderedTabs.first }
    var primaryEntry: DictionaryEntry? {
        guard let t = primaryTab else { return nil }
        return entriesByTab[t]
    }

    var inlinePreview: (shortPOS: String, text: String, headword: String, tab: DictionaryTabKind)? {
        guard let entry = primaryEntry, let sum = entry.inlineSummary else { return nil }
        return (sum.shortPOS, sum.text, entry.headword, entry.tab)
    }

    func speakTarget(forTab tab: DictionaryTabKind?) -> (text: String, language: String) {
        if let t = tab, let entry = entriesByTab[t] {
            return (entry.speakableText, t.speechLanguageCode)
        }
        if let entry = primaryEntry {
            return (entry.speakableText, entry.tab.speechLanguageCode)
        }
        return (normalizedQuery, languageHint == .spanish ? "es-ES" : "en-US")
    }
}

// ---------------------------------------------------------------------------
// Offline Pronunciation via AVSpeechSynthesizer (Zero Network, TCC-Free)
// ---------------------------------------------------------------------------

final class LocalPronouncer: NSObject, ObservableObject, AVSpeechSynthesizerDelegate {
    static let shared = LocalPronouncer()

    @Published private(set) var isSpeaking: Bool = false

    private let synthesizer = AVSpeechSynthesizer()
    private var preferredEnVoiceID: String?
    private var preferredEsVoiceID: String?
    private var didResolveVoices = false

    private override init() {
        super.init()
        synthesizer.delegate = self
    }

    private func resolveVoicesIfNeeded() {
        guard !didResolveVoices else { return }
        didResolveVoices = true
        let voices = AVSpeechSynthesisVoice.speechVoices()
        preferredEnVoiceID = pickBestVoice(in: voices, preferredLangs: ["en-US", "en-GB"], fallbackPrefix: "en-")
        preferredEsVoiceID = pickBestVoice(in: voices, preferredLangs: ["es-MX", "es-ES", "es-419"], fallbackPrefix: "es-")
    }

    private func pickBestVoice(in voices: [AVSpeechSynthesisVoice], preferredLangs: [String], fallbackPrefix: String) -> String? {
        let matching = voices.filter { $0.language.lowercased().hasPrefix(fallbackPrefix) }
        guard !matching.isEmpty else { return nil }
        return matching.max { voiceScore($0, preferredLangs: preferredLangs) < voiceScore($1, preferredLangs: preferredLangs) }?.identifier
    }

    private func voiceScore(_ v: AVSpeechSynthesisVoice, preferredLangs: [String]) -> Int {
        var score = 0
        if v.quality == .premium { score += 300 }
        else if v.quality == .enhanced { score += 200 }
        else { score += 100 }

        let idLower = v.identifier.lowercased()
        if idLower.contains("eloquence") || idLower.contains("novelty") || idLower.contains("speech.synthesis.voice") {
            score -= 80
        }
        if let idx = preferredLangs.firstIndex(where: { $0.caseInsensitiveCompare(v.language) == .orderedSame }) {
            score += (preferredLangs.count - idx) * 20
        }
        if ["Samantha", "Ava", "Allison", "Paulina", "Mónica"].contains(where: { $0.caseInsensitiveCompare(v.name) == .orderedSame }) {
            score += 15
        }
        return score
    }

    func speak(_ text: String, language: String = "en-US") {
        let clean = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        DispatchQueue.main.async {
            self.resolveVoicesIfNeeded()
            if self.synthesizer.isSpeaking {
                self.synthesizer.stopSpeaking(at: .immediate)
            }
            let utterance = AVSpeechUtterance(string: clean)
            let voiceID = language.lowercased().hasPrefix("es") ? self.preferredEsVoiceID : self.preferredEnVoiceID
            if let vid = voiceID, let voice = AVSpeechSynthesisVoice(identifier: vid) {
                utterance.voice = voice
            } else {
                utterance.voice = AVSpeechSynthesisVoice(language: language)
            }
            utterance.rate = 0.45
            utterance.pitchMultiplier = 1.0
            utterance.volume = 0.95
            self.isSpeaking = true
            self.synthesizer.speak(utterance)
        }
    }

    func stop() {
        DispatchQueue.main.async {
            if self.synthesizer.isSpeaking {
                self.synthesizer.stopSpeaking(at: .immediate)
            }
            self.isSpeaking = false
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        DispatchQueue.main.async {
            if !synthesizer.isSpeaking {
                self.isSpeaking = false
            }
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        DispatchQueue.main.async {
            if !synthesizer.isSpeaking {
                self.isSpeaking = false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// CoreServices DictionaryServices Bridge + LRU Lookup Service
// ---------------------------------------------------------------------------

final class LocalDictionaryService {
    static let shared = LocalDictionaryService()

    // Verified Darwin arm64 CoreServices DictionaryServices C ABI signatures.
    private typealias DCSCopyAvailableDictionariesFn = @convention(c) () -> Unmanaged<CFTypeRef>?
    private typealias DCSDictionaryGetURLFn = @convention(c) (AnyObject) -> Unmanaged<CFTypeRef>?
    private typealias DCSDictionaryGetNameFn = @convention(c) (AnyObject) -> Unmanaged<CFTypeRef>?
    private typealias DCSCopyRecordsForSearchStringFn = @convention(c) (AnyObject, CFString, Int, Int) -> Unmanaged<CFTypeRef>?
    private typealias DCSRecordCopyDataFn = @convention(c) (AnyObject) -> Unmanaged<CFTypeRef>?

    private let lookupQueue = DispatchQueue(label: "run.crafter.hoja.dictionary", qos: .userInitiated)
    private let cacheLock = NSLock()
    private var cache: [String: DictionaryLookupResult] = [:]
    private var cacheOrder: [String] = []
    private let maxCacheEntries = 128

    // Serial-queue-only state (strictly confined to `lookupQueue`).
    private var didBootstrap = false
    private var dlsymHandle: UnsafeMutableRawPointer?
    private var copyAvailableFn: DCSCopyAvailableDictionariesFn?
    private var getURLFn: DCSDictionaryGetURLFn?
    private var getNameFn: DCSDictionaryGetNameFn?
    private var copyRecordsFn: DCSCopyRecordsForSearchStringFn?
    private var copyDataFn: DCSRecordCopyDataFn?
    private var enEsDict: AnyObject?
    private var enMonoDict: AnyObject?
    private var esMonoDict: AnyObject?
    private var thesaurusDict: AnyObject?
    private var sourceFingerprint: String = ""
    private var lemmaTagger: NLTagger?

    private init() {}

    func warmUp() {
        lookupQueue.async { [weak self] in
            self?.bootstrapIfNeeded()
        }
    }

    /// Re-scans locally installed macOS dictionaries (e.g. after user enables Spanish - English in Dictionary.app)
    /// and invalidates cached lookup results if available sources changed (or unconditionally on explicit retry).
    func refreshDictionaries(forceClearCache: Bool = true, completion: (() -> Void)? = nil) {
        lookupQueue.async { [weak self] in
            guard let self = self else { return }
            self.bootstrapIfNeeded()
            let changed = self.discoverDictionaries()
            if forceClearCache || changed {
                self.clearCache()
            }
            if let cb = completion {
                DispatchQueue.main.async { cb() }
            }
        }
    }

    private func clearCache() {
        cacheLock.lock()
        cache.removeAll()
        cacheOrder.removeAll()
        cacheLock.unlock()
    }

    static func isEligibleSelection(_ raw: String) -> Bool {
        guard let norm = normalizeSelection(raw) else { return false }
        return !norm.isEmpty
    }

    static func normalizeSelection(_ raw: String) -> String? {
        let compat = raw.precomposedStringWithCompatibilityMapping
            .replacingOccurrences(of: "\u{2019}", with: "'")
            .replacingOccurrences(of: "\u{2018}", with: "'")
            .replacingOccurrences(of: "\u{02BC}", with: "'")
            .replacingOccurrences(of: "\u{2010}", with: "-")
            .replacingOccurrences(of: "\u{2011}", with: "-")
            .replacingOccurrences(of: "\u{00AD}", with: "")

        let trimSet = CharacterSet.whitespacesAndNewlines
            .union(CharacterSet.punctuationCharacters.subtracting(CharacterSet(charactersIn: "'-")))
            .union(CharacterSet.symbols)
        var cleaned = compat.trimmingCharacters(in: trimSet)
        cleaned = cleaned.trimmingCharacters(in: CharacterSet(charactersIn: "'-"))

        let tokens = cleaned.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        guard !tokens.isEmpty, tokens.count <= 3 else { return nil }
        let joined = tokens.joined(separator: " ")
        guard joined.count >= 2 && joined.count <= 48 else { return nil }
        guard joined.unicodeScalars.contains(where: { CharacterSet.letters.contains($0) }) else { return nil }
        if joined.unicodeScalars.contains(where: { CharacterSet.decimalDigits.contains($0) }) { return nil }
        return joined
    }

    static func detectLanguageHint(sampleText: String) -> DocumentLanguageHint {
        let trimmed = sampleText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 40 else { return .english }
        let recognizer = NLLanguageRecognizer()
        recognizer.languageConstraints = [.english, .spanish]
        recognizer.processString(String(trimmed.prefix(400)))
        let hyps = recognizer.languageHypotheses(withMaximum: 2)
        let es = hyps[.spanish] ?? 0
        let en = hyps[.english] ?? 0
        if es >= 0.78 && es > en + 0.25 {
            return .spanish
        }
        return .english
    }

    func lookup(
        rawSelection: String,
        languageHint: DocumentLanguageHint = .english,
        bypassCache: Bool = false,
        completion: @escaping (DictionaryLookupResult?) -> Void
    ) {
        guard let normalized = Self.normalizeSelection(rawSelection) else {
            DispatchQueue.main.async { completion(nil) }
            return
        }
        let cacheKey = "\(languageHint == .spanish ? "es" : "en")|\(normalized.lowercased())"
        if !bypassCache {
            cacheLock.lock()
            if let hit = cache[cacheKey], hit.hasBilingualDictionaryInstalled {
                if let idx = cacheOrder.firstIndex(of: cacheKey) {
                    cacheOrder.remove(at: idx)
                }
                cacheOrder.append(cacheKey)
                cacheLock.unlock()
                DispatchQueue.main.async { completion(hit) }
                return
            }
            cacheLock.unlock()
        }

        lookupQueue.async { [weak self] in
            guard let self = self else { return }
            let result = self.performLookupSync(
                rawSelection: rawSelection,
                normalized: normalized,
                languageHint: languageHint
            )
            self.cacheLock.lock()
            self.cache[cacheKey] = result
            if let idx = self.cacheOrder.firstIndex(of: cacheKey) {
                self.cacheOrder.remove(at: idx)
            }
            self.cacheOrder.append(cacheKey)
            while self.cacheOrder.count > self.maxCacheEntries {
                let oldest = self.cacheOrder.removeFirst()
                self.cache.removeValue(forKey: oldest)
            }
            self.cacheLock.unlock()

            DispatchQueue.main.async {
                completion(result)
            }
        }
    }

    func lookupSync(rawSelection: String, languageHint: DocumentLanguageHint = .english) -> DictionaryLookupResult? {
        guard let normalized = Self.normalizeSelection(rawSelection) else { return nil }
        return lookupQueue.sync {
            performLookupSync(rawSelection: rawSelection, normalized: normalized, languageHint: languageHint)
        }
    }

    private func bootstrapIfNeeded() {
        guard !didBootstrap else { return }
        didBootstrap = true
        lemmaTagger = NLTagger(tagSchemes: [.lemma, .lexicalClass])

        let path = "/System/Library/Frameworks/CoreServices.framework/Frameworks/DictionaryServices.framework/DictionaryServices"
        guard let handle = dlopen(path, RTLD_LAZY) else { return }
        self.dlsymHandle = handle

        func resolve<T>(_ symbol: String) -> T? {
            guard let ptr = dlsym(handle, symbol) else { return nil }
            return unsafeBitCast(ptr, to: T.self)
        }

        self.copyAvailableFn = resolve("DCSCopyAvailableDictionaries")
        self.getURLFn = resolve("DCSDictionaryGetURL")
        self.getNameFn = resolve("DCSDictionaryGetName")
        self.copyRecordsFn = resolve("DCSCopyRecordsForSearchString")
        self.copyDataFn = resolve("DCSRecordCopyData")

        _ = discoverDictionaries()
    }

    @discardableResult
    private func discoverDictionaries() -> Bool {
        guard let copyAvail = copyAvailableFn,
              let getURL = getURLFn,
              let getName = getNameFn else {
            return false
        }

        var nextEnEs: AnyObject?
        var nextEnMono: AnyObject?
        var nextEsMono: AnyObject?
        var nextThes: AnyObject?
        var foundNames: [String] = []

        if let rawSet = copyAvail()?.takeRetainedValue(), CFGetTypeID(rawSet) == CFSetGetTypeID() {
            let dicts = (rawSet as! NSSet).allObjects as [AnyObject]
            for d in dicts {
                var fileName = ""
                if let rawURL = getURL(d)?.takeUnretainedValue(), CFGetTypeID(rawURL) == CFURLGetTypeID() {
                    fileName = (rawURL as! URL).lastPathComponent
                }
                if fileName.isEmpty { continue }

                var name = ""
                if let rawName = getName(d)?.takeUnretainedValue(), CFGetTypeID(rawName) == CFStringGetTypeID() {
                    name = rawName as! String
                }
                foundNames.append(fileName)

                if fileName == "Spanish - English.dictionary"
                    || (nextEnEs == nil && name.localizedCaseInsensitiveContains("Español-Inglés")) {
                    nextEnEs = d
                } else if fileName == "New Oxford American Dictionary.dictionary" {
                    nextEnMono = d
                } else if nextEnMono == nil && fileName == "Oxford Dictionary of English.dictionary" {
                    nextEnMono = d
                } else if fileName == "Spanish.dictionary"
                    || (nextEsMono == nil && name.localizedCaseInsensitiveContains("Lengua Española")) {
                    nextEsMono = d
                } else if fileName == "Oxford American Writer's Thesaurus.dictionary" {
                    nextThes = d
                } else if nextThes == nil && fileName == "Oxford Thesaurus of English.dictionary" {
                    nextThes = d
                }
            }
        }

        let newFP = foundNames.sorted().joined(separator: "|")
        let changed = (newFP != sourceFingerprint)
        sourceFingerprint = newFP
        enEsDict = nextEnEs
        enMonoDict = nextEnMono
        esMonoDict = nextEsMono
        thesaurusDict = nextThes
        return changed
    }

    private func buildCandidates(for normalized: String, languageHint: DocumentLanguageHint) -> [String] {
        var out: [String] = []
        func appendUnique(_ s: String) {
            let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
            guard t.count >= 2 else { return }
            if !out.contains(where: { $0.caseInsensitiveCompare(t) == .orderedSame }) {
                out.append(t)
            }
        }

        appendUnique(normalized)
        let lower = normalized.lowercased()
        appendUnique(lower)

        if lower.hasSuffix("'s") && lower.count >= 4 {
            appendUnique(String(lower.dropLast(2)))
        }

        if let lemma = lemmatize(lower, language: languageHint == .spanish ? .spanish : .english) {
            appendUnique(lemma)
        }
        if languageHint == .spanish, let enLemma = lemmatize(lower, language: .english) {
            appendUnique(enLemma)
        }

        if lower.contains("-") {
            appendUnique(lower.replacingOccurrences(of: "-", with: " "))
            appendUnique(lower.replacingOccurrences(of: "-", with: ""))
        }

        return out
    }

    private func lemmatize(_ text: String, language: NLLanguage) -> String? {
        guard let tagger = lemmaTagger else { return nil }
        tagger.string = text
        tagger.setLanguage(language, range: text.startIndex..<text.endIndex)
        var parts: [String] = []
        tagger.enumerateTags(
            in: text.startIndex..<text.endIndex,
            unit: .word,
            scheme: .lemma,
            options: [.omitWhitespace, .omitPunctuation]
        ) { tag, range in
            if let val = tag?.rawValue, !val.isEmpty {
                parts.append(val)
            } else {
                parts.append(String(text[range]))
            }
            return true
        }
        let joined = parts.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
        return joined.isEmpty ? nil : joined
    }

    private func preferredVerbHint(for normalized: String, lemma: String?) -> Bool {
        let lower = normalized.lowercased()
        guard !lower.contains(" "), let l = lemma?.lowercased(), l != lower else { return false }
        if lower.hasSuffix("ing") || lower.hasSuffix("ed") {
            return true
        }
        guard let tagger = lemmaTagger else { return false }
        tagger.string = lower
        tagger.setLanguage(.english, range: lower.startIndex..<lower.endIndex)
        let (tag, _) = tagger.tag(at: lower.startIndex, unit: .word, scheme: .lexicalClass)
        return tag == .verb
    }

    private func fetchXMLRecords(from dict: AnyObject, query: String) -> [String] {
        guard let copyRecs = copyRecordsFn, let copyData = copyDataFn else { return [] }
        guard let rawArr = copyRecs(dict, query as CFString, 0, 0)?.takeRetainedValue(),
              CFGetTypeID(rawArr) == CFArrayGetTypeID() else {
            return []
        }
        let recs = (rawArr as! NSArray) as [AnyObject]
        var xmls: [String] = []
        xmls.reserveCapacity(min(recs.count, 8))
        for r in recs.prefix(8) {
            if let rawStr = copyData(r)?.takeRetainedValue(),
               CFGetTypeID(rawStr) == CFStringGetTypeID() {
                let s = rawStr as! String
                if !s.isEmpty && s.utf8.count <= 512 * 1024 {
                    xmls.append(s)
                }
            }
        }
        return xmls
    }

    private func performLookupSync(
        rawSelection: String,
        normalized: String,
        languageHint: DocumentLanguageHint
    ) -> DictionaryLookupResult {
        let t0 = CFAbsoluteTimeGetCurrent()
        bootstrapIfNeeded()
        // If bilingual dictionary was missing at launch, re-check once in case user installed/enabled it.
        if enEsDict == nil {
            if discoverDictionaries() {
                clearCache()
            }
        }

        let candidates = buildCandidates(for: normalized, languageHint: languageHint)
        let primaryLemma = lemmatize(normalized.lowercased(), language: .english)?.lowercased()
        let esLemma = lemmatize(normalized.lowercased(), language: .spanish)?.lowercased()
        let isMultiWord = normalized.contains(" ")
        let preferVerb = preferredVerbHint(for: normalized, lemma: primaryLemma)

        var entries: [DictionaryTabKind: DictionaryEntry] = [:]

        if let dict = enEsDict {
            if let enEsEntry = lookupBilingual(
                dict: dict,
                candidates: candidates,
                targetPrefix: "e_b-en-es",
                tab: .enToEs,
                originalQuery: normalized,
                lemma: primaryLemma,
                isMultiWord: isMultiWord,
                preferVerb: preferVerb
            ) {
                entries[.enToEs] = enEsEntry
            }
            if let esEnEntry = lookupBilingual(
                dict: dict,
                candidates: candidates,
                targetPrefix: "s_b-es-en",
                tab: .esToEn,
                originalQuery: normalized,
                lemma: esLemma,
                isMultiWord: isMultiWord,
                preferVerb: false
            ) {
                entries[.esToEn] = esEnEntry
            }
        }

        if let dict = enMonoDict {
            if let enEntry = lookupMonolingual(
                dict: dict,
                candidates: candidates,
                tab: .enMono,
                originalQuery: normalized,
                lemma: primaryLemma,
                isMultiWord: isMultiWord,
                preferVerb: preferVerb
            ) {
                entries[.enMono] = enEntry
            }
        }

        if let dict = esMonoDict {
            let needSpanishMono = (languageHint == .spanish) || (entries[.enToEs] == nil && entries[.enMono] == nil)
            if needSpanishMono,
               let esEntry = lookupMonolingual(
                   dict: dict,
                   candidates: candidates,
                   tab: .esMono,
                   originalQuery: normalized,
                   lemma: esLemma,
                   isMultiWord: isMultiWord,
                   preferVerb: false
               ) {
                entries[.esMono] = esEntry
            }
        }

        if let dict = thesaurusDict, (entries[.enToEs] != nil || entries[.enMono] != nil) {
            if let synEntry = lookupThesaurus(
                dict: dict,
                candidates: candidates,
                originalQuery: normalized,
                lemma: primaryLemma
            ) {
                entries[.synonyms] = synEntry
            }
        }

        if entries.isEmpty {
            for cand in candidates {
                let cf = cand as CFString
                if let text = DCSCopyTextDefinition(nil, cf, CFRangeMake(0, cand.utf16.count))?.takeRetainedValue() as String?,
                   !text.isEmpty {
                    entries[.enMono] = parsePlainTextFallback(text, query: normalized, matched: cand)
                    break
                }
            }
        }

        let desiredOrder: [DictionaryTabKind]
        if languageHint == .spanish && (entries[.esMono] != nil || entries[.esToEn] != nil) {
            desiredOrder = [.esMono, .esToEn, .enToEs, .enMono, .synonyms]
        } else {
            desiredOrder = [.enToEs, .enMono, .synonyms, .esMono, .esToEn]
        }
        let orderedTabs = desiredOrder.filter { entries[$0] != nil }
        let elapsedMs = (CFAbsoluteTimeGetCurrent() - t0) * 1000.0

        return DictionaryLookupResult(
            rawSelection: rawSelection,
            normalizedQuery: normalized,
            languageHint: languageHint,
            entriesByTab: entries,
            orderedTabs: orderedTabs,
            hasBilingualDictionaryInstalled: enEsDict != nil,
            elapsedMs: elapsedMs
        )
    }

    private func lookupBilingual(
        dict: AnyObject,
        candidates: [String],
        targetPrefix: String,
        tab: DictionaryTabKind,
        originalQuery: String,
        lemma: String?,
        isMultiWord: Bool,
        preferVerb: Bool
    ) -> DictionaryEntry? {
        var bestByID: [String: (entry: DictionaryEntry, score: Int)] = [:]
        var stubIPAUS: String?
        var stubIPAUK: String?

        // Evaluate across all candidates so a later lemma candidate (e.g. "woke up" -> "wake up")
        // can beat a weak fallback match from an earlier candidate.
        for (candIdx, cand) in candidates.enumerated() {
            let xmls = fetchXMLRecords(from: dict, query: cand)
            guard !xmls.isEmpty else { continue }

            for xml in xmls {
                guard let parsed = OxfordXMLParser.parseBilingual(
                    xml: xml,
                    requiredIDPrefix: targetPrefix,
                    tab: tab,
                    query: originalQuery,
                    phrasalTarget: isMultiWord ? cand : nil
                ) else { continue }

                if parsed.blocks.isEmpty {
                    if parsed.headword.caseInsensitiveCompare(originalQuery) == .orderedSame {
                        stubIPAUS = stubIPAUS ?? parsed.ipaUS
                        stubIPAUK = stubIPAUK ?? parsed.ipaUK
                    }
                    continue
                }

                // For multi-word queries, require either an actual phrasal verb match or a multi-word headword match.
                if isMultiWord && !parsed.matchedPhrasalVerb {
                    let hw = parsed.headword.lowercased()
                    if hw != originalQuery.lowercased() && hw != cand.lowercased() && hw != lemma {
                        continue
                    }
                }

                let score = rankEntry(
                    parsed,
                    originalQuery: originalQuery,
                    candidate: cand,
                    lemma: lemma,
                    candidatePenalty: candIdx * 2
                )
                if let existing = bestByID[parsed.id] {
                    if score > existing.score {
                        bestByID[parsed.id] = (parsed, score)
                    }
                } else {
                    bestByID[parsed.id] = (parsed, score)
                }
            }
        }

        guard let top = bestByID.values.max(by: { $0.score < $1.score })?.entry else {
            return nil
        }

        let orderedBlocks = reorderBlocks(top.blocks, preferVerb: preferVerb)
        let finalUS = (top.headword.caseInsensitiveCompare(originalQuery) != .orderedSame) ? (stubIPAUS ?? top.ipaUS) : top.ipaUS
        let finalUK = (top.headword.caseInsensitiveCompare(originalQuery) != .orderedSame) ? (stubIPAUK ?? top.ipaUK) : top.ipaUK

        return DictionaryEntry(
            id: top.id,
            tab: top.tab,
            headword: top.headword,
            matchedQuery: originalQuery,
            ipaUS: finalUS,
            ipaUK: finalUK,
            blocks: orderedBlocks,
            synonyms: top.synonyms,
            antonyms: top.antonyms,
            isFallbackPlainText: false,
            matchedPhrasalVerb: top.matchedPhrasalVerb
        )
    }

    private func lookupMonolingual(
        dict: AnyObject,
        candidates: [String],
        tab: DictionaryTabKind,
        originalQuery: String,
        lemma: String?,
        isMultiWord: Bool,
        preferVerb: Bool
    ) -> DictionaryEntry? {
        var best: (entry: DictionaryEntry, score: Int)?
        for (candIdx, cand) in candidates.enumerated() {
            let xmls = fetchXMLRecords(from: dict, query: cand)
            guard !xmls.isEmpty else { continue }
            for xml in xmls {
                guard let parsed = OxfordXMLParser.parseMonolingual(xml: xml, tab: tab, query: originalQuery),
                      !parsed.blocks.isEmpty else { continue }
                if isMultiWord {
                    let hw = parsed.headword.lowercased()
                    if hw != originalQuery.lowercased() && hw != cand.lowercased() && hw != lemma {
                        continue
                    }
                }
                let score = rankEntry(
                    parsed,
                    originalQuery: originalQuery,
                    candidate: cand,
                    lemma: lemma,
                    candidatePenalty: candIdx * 2
                )
                if best == nil || score > best!.score {
                    best = (parsed, score)
                }
            }
            if let b = best, b.score >= 120 { break }
        }
        guard let hit = best?.entry else { return nil }
        let orderedBlocks = reorderBlocks(hit.blocks, preferVerb: preferVerb)
        return DictionaryEntry(
            id: hit.id,
            tab: hit.tab,
            headword: hit.headword,
            matchedQuery: originalQuery,
            ipaUS: hit.ipaUS,
            ipaUK: hit.ipaUK,
            blocks: orderedBlocks,
            synonyms: [],
            antonyms: [],
            isFallbackPlainText: false,
            matchedPhrasalVerb: false
        )
    }

    private func lookupThesaurus(
        dict: AnyObject,
        candidates: [String],
        originalQuery: String,
        lemma: String?
    ) -> DictionaryEntry? {
        let origLower = originalQuery.lowercased()
        let allowed = Set([origLower, lemma].compactMap { $0 } + candidates.map { $0.lowercased() })
        for cand in candidates {
            let xmls = fetchXMLRecords(from: dict, query: cand)
            guard !xmls.isEmpty else { continue }
            for xml in xmls {
                guard let parsed = OxfordXMLParser.parseThesaurus(xml: xml, query: originalQuery),
                      !parsed.synonyms.isEmpty else { continue }
                let hw = parsed.headword.lowercased()
                if hw.hasPrefix("-") || hw.hasSuffix("-") { continue }
                // Require an actual headword match to the selected word or its lemma.
                if allowed.contains(hw) {
                    return parsed
                }
            }
        }
        return nil
    }

    /// When user selects a verb inflection like "tutoring" or "speckled" whose lemma ("tutor", "speckle")
    /// lists a noun block before its verb block, hoist the verb block first while keeping all blocks visible.
    private func reorderBlocks(_ blocks: [DictionaryGramBlock], preferVerb: Bool) -> [DictionaryGramBlock] {
        guard preferVerb, blocks.count > 1 else { return blocks }
        let verbs = blocks.filter { $0.shortPOS == "v." || $0.shortPOS == "v. fr." }
        guard !verbs.isEmpty else { return blocks }
        let others = blocks.filter { $0.shortPOS != "v." && $0.shortPOS != "v. fr." }
        return verbs + others
    }

    private func rankEntry(
        _ entry: DictionaryEntry,
        originalQuery: String,
        candidate: String,
        lemma: String?,
        candidatePenalty: Int
    ) -> Int {
        let hw = entry.headword.lowercased()
        let orig = originalQuery.lowercased()
        let cand = candidate.lowercased()
        var score = -candidatePenalty

        if hw.hasPrefix("-") || hw.hasSuffix("-") { score -= 500 }
        if entry.matchedPhrasalVerb { score += 180 }

        if hw == orig { score += 120 }
        else if hw == cand { score += 105 }
        else if let l = lemma, hw == l { score += 110 }

        let senseCount = entry.blocks.reduce(0) { $0 + $1.senses.count }
        score += min(senseCount * 6, 36)
        if entry.ipaUS != nil || entry.ipaUK != nil { score += 5 }
        return score
    }

    private func parsePlainTextFallback(_ text: String, query: String, matched: String) -> DictionaryEntry {
        let parts = text.components(separatedBy: "|")
        let hw = parts.first?.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: " ").first.map(String.init) ?? matched
        let pron: String? = parts.count >= 3 ? parts[1].trimmingCharacters(in: .whitespacesAndNewlines) : nil
        let body: String = parts.count >= 3
            ? parts.dropFirst(2).joined(separator: " | ").trimmingCharacters(in: .whitespacesAndNewlines)
            : text.trimmingCharacters(in: .whitespacesAndNewlines)

        let sense = DictionarySense(
            id: "fallback-0",
            context: nil,
            definitions: [String(body.prefix(420))],
            examples: []
        )
        let block = DictionaryGramBlock(
            id: "fallback-blk",
            partOfSpeech: "",
            shortPOS: "",
            inflectionNote: nil,
            senses: [sense]
        )
        return DictionaryEntry(
            id: "fallback-\(hw)",
            tab: .enMono,
            headword: hw,
            matchedQuery: query,
            ipaUS: pron,
            ipaUK: nil,
            blocks: [block],
            synonyms: [],
            antonyms: [],
            isFallbackPlainText: true,
            matchedPhrasalVerb: false
        )
    }
}

// ---------------------------------------------------------------------------
// Safe Streaming Oxford / Apple Dictionary XHTML Parser
//   - Rejects <!ENTITY and internal DTD subsets (<!DOCTYPE ... [) before parse
//   - Sets externalEntityResolvingPolicy = .never & shouldResolveExternalEntities = false
//   - Requires XMLParser.parse() == true (never publishes partial/truncated XML)
//   - Bounds nesting depth (<= 96) and text buffer size (<= 8192 chars)
// ---------------------------------------------------------------------------

private enum OxfordXMLParser {
    static let maxNestingDepth = 96
    static let maxTextBufferChars = 8192

    static func makeSafeParser(xml: String, delegate: XMLParserDelegate) -> XMLParser? {
        guard xml.utf8.count <= 512 * 1024 else { return nil }
        // Block custom entity definitions & internal DTD subsets while allowing stock Apple XHTML PUBLIC DOCTYPE.
        if xml.range(of: "<!ENTITY", options: .caseInsensitive) != nil { return nil }
        if xml.range(of: #"<!DOCTYPE[^>]*\["#, options: [.regularExpression, .caseInsensitive]) != nil { return nil }
        guard let data = xml.data(using: .utf8) else { return nil }
        let parser = XMLParser(data: data)
        parser.shouldResolveExternalEntities = false
        parser.externalEntityResolvingPolicy = .never
        parser.shouldProcessNamespaces = false
        parser.shouldReportNamespacePrefixes = false
        parser.delegate = delegate
        return parser
    }

    static func parseBilingual(
        xml: String,
        requiredIDPrefix: String,
        tab: DictionaryTabKind,
        query: String,
        phrasalTarget: String?
    ) -> DictionaryEntry? {
        let delegate = BilingualXMLDelegate(
            requiredIDPrefix: requiredIDPrefix,
            tab: tab,
            query: query,
            phrasalTarget: phrasalTarget
        )
        guard let parser = makeSafeParser(xml: xml, delegate: delegate) else { return nil }
        guard parser.parse() else { return nil }
        return delegate.buildEntry()
    }

    static func parseMonolingual(xml: String, tab: DictionaryTabKind, query: String) -> DictionaryEntry? {
        let delegate = MonolingualXMLDelegate(tab: tab, query: query)
        guard let parser = makeSafeParser(xml: xml, delegate: delegate) else { return nil }
        guard parser.parse() else { return nil }
        return delegate.buildEntry()
    }

    static func parseThesaurus(xml: String, query: String) -> DictionaryEntry? {
        let delegate = ThesaurusXMLDelegate(query: query)
        guard let parser = makeSafeParser(xml: xml, delegate: delegate) else { return nil }
        guard parser.parse() else { return nil }
        return delegate.buildEntry()
    }

    static func cleanText(_ raw: String) -> String {
        var s = raw
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\t", with: " ")
        while s.contains("  ") {
            s = s.replacingOccurrences(of: "  ", with: " ")
        }
        for p in [" ,", " .", " ;", " :", " !", " ?", " )", " ›"] {
            s = s.replacingOccurrences(of: p, with: String(p.dropFirst()))
        }
        s = s.replacingOccurrences(of: "( ", with: "(")
        s = s.replacingOccurrences(of: "‹ ", with: "‹")
        s = s.replacingOccurrences(of: "(masculine and feminine)", with: "(m./f.)")
        s = s.replacingOccurrences(of: "(feminine)", with: "(f.)")
        s = s.replacingOccurrences(of: "(masculine)", with: "(m.)")
        s = s.replacingOccurrences(of: "(plural)", with: "(pl.)")
        s = s.replacingOccurrences(of: " or ", with: " / ")
        return s.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: ",;")))
    }

    static func localizePOS(_ raw: String, toSpanish: Bool) -> (full: String, short: String) {
        let lower = cleanText(raw).lowercased()
        guard !lower.isEmpty else { return ("", "") }
        if !toSpanish {
            if lower.contains("phrasal verb") { return ("phrasal verb", "phr. v.") }
            if lower.contains("adverb") { return ("adverb", "adv.") }
            if lower.contains("adjective") { return ("adjective", "adj.") }
            if lower.contains("intransitive verb") { return ("intransitive verb", "v.") }
            if lower.contains("transitive verb") { return ("transitive verb", "v.") }
            if lower.contains("verb") { return (lower, "v.") }
            if lower.contains("noun") || lower.contains("nombre") { return (lower, "n.") }
            if lower.contains("preposition") { return ("preposition", "prep.") }
            if lower.contains("conjunction") { return ("conjunction", "conj.") }
            if lower.contains("pronoun") { return ("pronoun", "pron.") }
            if lower.contains("interjection") { return ("interjection", "interj.") }
            if lower.contains("contraction") { return ("contraction", "contr.") }
            return (lower, String(lower.prefix(4)) + ".")
        }
        if lower.contains("phrasal verb") { return ("verbo frasal", "v. fr.") }
        if lower.contains("adverbio") || lower.contains("adverb") { return ("adverbio", "adv.") }
        if lower.contains("adjetivo") || lower.contains("adjective") { return ("adjetivo", "adj.") }
        if lower.contains("intransitive verb") { return ("verbo intransitivo", "v.") }
        if lower.contains("transitive verb") { return ("verbo transitivo", "v.") }
        if lower.contains("auxiliary verb") { return ("verbo auxiliar", "v.") }
        if lower.contains("modal verb") { return ("verbo modal", "v.") }
        if lower.contains("verbo") || lower.contains("verb") { return ("verbo", "v.") }
        if lower.contains("nombre") || lower.contains("sustantivo") || lower.contains("noun") { return ("sustantivo", "s.") }
        if lower.contains("preposición") || lower.contains("preposition") { return ("preposición", "prep.") }
        if lower.contains("conjunción") || lower.contains("conjunction") { return ("conjunción", "conj.") }
        if lower.contains("pronombre") || lower.contains("pronoun") { return ("pronombre", "pron.") }
        if lower.contains("interjección") || lower.contains("interjection") || lower.contains("exclamation") { return ("interjección", "interj.") }
        if lower.contains("determinante") || lower.contains("determiner") { return ("determinante", "det.") }
        if lower.contains("contraction") || lower.contains("contracción") { return ("contracción", "contr.") }
        if lower.contains("past tense") || lower.contains("past participle") { return ("forma verbal", "v.") }
        return (lower, String(lower.prefix(4)) + ".")
    }
}

// ---------------------------------------------------------------------------
// 1. Bilingual Oxford XML Delegate (Depth-Scoped Sense Stack)
// ---------------------------------------------------------------------------

private final class BilingualXMLDelegate: NSObject, XMLParserDelegate {
    private let requiredIDPrefix: String
    private let tab: DictionaryTabKind
    private let query: String
    private let phrasalTarget: String?

    private var entryID: String = ""
    private var entryTitle: String = ""
    private var sawExpectedEntry = false
    private var rejectedEntry = false

    private var headword: String = ""
    private var ipaUS: String?
    private var ipaUK: String?

    private struct MutableBlock {
        var pos: String = ""
        var inflections: [String] = []
        var senses: [MutableSense] = []
        var pvHeadword: String?
    }
    private struct MutableSense {
        var contexts: [String] = []
        var translations: [String] = []
        var examples: [(en: String, tr: String)] = []
    }

    private var mainBlocks: [MutableBlock] = []
    private var phrasalBlocks: [MutableBlock] = []
    private var currentBlock: MutableBlock?
    private var senseStack: [(depth: Int, sense: MutableSense)] = []
    private var currentExampleEN: String = ""
    private var currentExampleTR: String = ""

    private var classStack: [Set<String>] = []
    private var textBuffer: String = ""
    private var captureKind: CaptureKind = .none
    private var captureDepth: Int = -1
    private var currentDialect: String = ""
    private var currentPVHeadword: String?
    private var pvDepth: Int = -1
    private var ignoreDepth: Int = -1
    private var grambDepth: Int = -1
    private var exgDepth: Int = -1

    private enum CaptureKind {
        case none, headword, ipa, pos, inflection, context, trans, exampleSource, exampleTrans, pvHeadword
    }

    init(requiredIDPrefix: String, tab: DictionaryTabKind, query: String, phrasalTarget: String?) {
        self.requiredIDPrefix = requiredIDPrefix
        self.tab = tab
        self.query = query
        self.phrasalTarget = phrasalTarget?.lowercased()
    }

    func parser(
        _ parser: XMLParser,
        didStartElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?,
        attributes attributeDict: [String: String] = [:]
    ) {
        if rejectedEntry { return }
        if classStack.count >= OxfordXMLParser.maxNestingDepth {
            rejectedEntry = true
            parser.abortParsing()
            return
        }

        let classes = Set((attributeDict["class"] ?? "").split(separator: " ").map(String.init))
        classStack.append(classes)
        let depth = classStack.count

        if elementName == "d:entry" {
            entryID = attributeDict["id"] ?? ""
            entryTitle = attributeDict["d:title"] ?? ""
            if !entryID.hasPrefix(requiredIDPrefix) {
                rejectedEntry = true
                parser.abortParsing()
                return
            }
            sawExpectedEntry = true
            return
        }

        if ignoreDepth >= 0 { return }

        if classes.contains("idms") || classes.contains("xrg") || classes.contains("note") || classes.contains("usage") {
            ignoreDepth = depth
            return
        }

        if classes.contains("pvsec") {
            if phrasalTarget == nil {
                ignoreDepth = depth
                return
            }
            pvDepth = depth
            currentPVHeadword = nil
            return
        }
        if pvDepth >= 0 && classes.contains("pv") && captureKind == .none {
            beginCapture(.pvHeadword, depth: depth)
            return
        }

        if classes.contains("hw") && headword.isEmpty && captureKind == .none {
            beginCapture(.headword, depth: depth)
            return
        }
        if captureKind == .headword && classes.contains("ty_hom") {
            ignoreDepth = depth
            return
        }
        if classes.contains("ph") && classes.contains("ty_IPA") && captureKind == .none {
            currentDialect = attributeDict["dialect"] ?? ""
            beginCapture(.ipa, depth: depth)
            return
        }

        if classes.contains("gramb") && grambDepth < 0 {
            grambDepth = depth
            currentBlock = MutableBlock(pvHeadword: currentPVHeadword)
            return
        }
        if grambDepth >= 0 && classes.contains("ps") && currentBlock?.pos.isEmpty == true && captureKind == .none {
            beginCapture(.pos, depth: depth)
            return
        }
        if grambDepth >= 0 && senseStack.isEmpty && classes.contains("infg") && captureKind == .none {
            beginCapture(.inflection, depth: depth)
            return
        }

        // Depth-scoped sense stack: preserves parent sense across nested child .semb nodes!
        if grambDepth >= 0 && classes.contains("semb") {
            senseStack.append((depth: depth, sense: MutableSense()))
            return
        }

        if grambDepth >= 0 && !senseStack.isEmpty {
            if classes.contains("exg") && exgDepth < 0 {
                exgDepth = depth
                currentExampleEN = ""
                currentExampleTR = ""
                return
            }
            if exgDepth >= 0 {
                if classes.contains("ex") && captureKind == .none {
                    beginCapture(.exampleSource, depth: depth)
                    return
                }
                if classes.contains("trans") && captureKind == .none {
                    beginCapture(.exampleTrans, depth: depth)
                    return
                }
            } else {
                if (classes.contains("ind") || classes.contains("co") || classes.contains("reg") || classes.contains("sj"))
                    && captureKind == .none {
                    beginCapture(.context, depth: depth)
                    return
                }
                if classes.contains("trans") && captureKind == .none {
                    beginCapture(.trans, depth: depth)
                    return
                }
            }
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        if rejectedEntry || ignoreDepth >= 0 || captureKind == .none { return }
        if textBuffer.count < OxfordXMLParser.maxTextBufferChars {
            textBuffer.append(string)
        }
    }

    func parser(
        _ parser: XMLParser,
        didEndElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?
    ) {
        guard !rejectedEntry, !classStack.isEmpty else { return }
        let depth = classStack.count
        let closingClasses = classStack.removeLast()

        if ignoreDepth == depth {
            ignoreDepth = -1
            return
        }
        if ignoreDepth >= 0 { return }

        if captureKind == .exampleSource && closingClasses.contains("rf") {
            if let last = textBuffer.last, !last.isWhitespace {
                textBuffer.append(" ")
            }
        }

        if captureDepth == depth {
            let text = OxfordXMLParser.cleanText(textBuffer)
            switch captureKind {
            case .headword:
                if !text.isEmpty { headword = text }
            case .ipa:
                if !text.isEmpty {
                    if currentDialect == "AmE" && ipaUS == nil { ipaUS = text }
                    else if currentDialect == "BrE" && ipaUK == nil { ipaUK = text }
                    else if ipaUS == nil { ipaUS = text }
                }
            case .pos:
                if !text.isEmpty { currentBlock?.pos = text }
            case .inflection:
                if !text.isEmpty, (currentBlock?.inflections.count ?? 0) < 2 {
                    currentBlock?.inflections.append(text)
                }
            case .context:
                if !text.isEmpty, !senseStack.isEmpty, senseStack[senseStack.count - 1].sense.contexts.count < 3 {
                    let stripped = text.trimmingCharacters(in: CharacterSet(charactersIn: "()‹› "))
                    if !stripped.isEmpty { senseStack[senseStack.count - 1].sense.contexts.append(stripped) }
                }
            case .trans:
                if !text.isEmpty, !senseStack.isEmpty {
                    senseStack[senseStack.count - 1].sense.translations.append(text)
                }
            case .exampleSource:
                if !text.isEmpty && currentExampleEN.isEmpty {
                    currentExampleEN = text
                }
            case .exampleTrans:
                if !text.isEmpty && currentExampleTR.isEmpty {
                    currentExampleTR = text
                }
            case .pvHeadword:
                if !text.isEmpty { currentPVHeadword = text }
            case .none:
                break
            }
            captureKind = .none
            captureDepth = -1
            textBuffer = ""
        }

        if exgDepth == depth {
            exgDepth = -1
            if !currentExampleEN.isEmpty && !currentExampleTR.isEmpty,
               !senseStack.isEmpty,
               senseStack[senseStack.count - 1].sense.examples.count < 2 {
                senseStack[senseStack.count - 1].sense.examples.append((currentExampleEN, currentExampleTR))
            }
            currentExampleEN = ""
            currentExampleTR = ""
        }

        if let top = senseStack.last, top.depth == depth {
            let finished = senseStack.removeLast().sense
            if !finished.translations.isEmpty {
                currentBlock?.senses.append(finished)
            }
        }

        if grambDepth == depth {
            grambDepth = -1
            while let remaining = senseStack.popLast()?.sense {
                if !remaining.translations.isEmpty {
                    currentBlock?.senses.append(remaining)
                }
            }
            if let blk = currentBlock, !blk.senses.isEmpty {
                if pvDepth >= 0 {
                    phrasalBlocks.append(blk)
                } else {
                    mainBlocks.append(blk)
                }
            }
            currentBlock = nil
        }

        if pvDepth == depth {
            pvDepth = -1
            currentPVHeadword = nil
        }
    }

    private func beginCapture(_ kind: CaptureKind, depth: Int) {
        captureKind = kind
        captureDepth = depth
        textBuffer = ""
    }

    func buildEntry() -> DictionaryEntry? {
        guard !rejectedEntry, sawExpectedEntry else { return nil }
        let finalHW = headword.isEmpty ? entryTitle : headword
        guard !finalHW.isEmpty else { return nil }

        var chosenBlocks = mainBlocks
        var effectiveHeadword = finalHW
        var matchedPV = false
        if let target = phrasalTarget {
            let matchingPV = phrasalBlocks.filter { blk in
                guard let pv = blk.pvHeadword?.lowercased() else { return false }
                return pv == target
            }
            if !matchingPV.isEmpty {
                chosenBlocks = matchingPV
                matchedPV = true
                if let pvName = matchingPV.first?.pvHeadword, !pvName.isEmpty {
                    effectiveHeadword = pvName
                }
            }
        }

        let toSpanishPOS = (tab == .enToEs)
        var builtBlocks: [DictionaryGramBlock] = []
        for (bi, blk) in chosenBlocks.prefix(4).enumerated() {
            let (fullPOS, shortPOS) = OxfordXMLParser.localizePOS(blk.pos, toSpanish: toSpanishPOS)
            var builtSenses: [DictionarySense] = []
            for (si, s) in blk.senses.prefix(5).enumerated() {
                let ctx = s.contexts.isEmpty ? nil : s.contexts.joined(separator: ", ")
                let exs = s.examples.prefix(2).enumerated().map { ei, ex in
                    DictionaryExample(id: "\(entryID)-b\(bi)-s\(si)-e\(ei)", source: ex.en, translation: ex.tr)
                }
                builtSenses.append(
                    DictionarySense(
                        id: "\(entryID)-b\(bi)-s\(si)",
                        context: ctx,
                        definitions: Array(s.translations.prefix(5)),
                        examples: exs
                    )
                )
            }
            guard !builtSenses.isEmpty else { continue }
            let infNote = blk.inflections.isEmpty ? nil : blk.inflections.joined(separator: " ")
            builtBlocks.append(
                DictionaryGramBlock(
                    id: "\(entryID)-b\(bi)",
                    partOfSpeech: fullPOS,
                    shortPOS: shortPOS,
                    inflectionNote: infNote,
                    senses: builtSenses
                )
            )
        }

        return DictionaryEntry(
            id: "\(tab.rawValue)-\(entryID)",
            tab: tab,
            headword: effectiveHeadword,
            matchedQuery: query,
            ipaUS: ipaUS,
            ipaUK: ipaUK,
            blocks: builtBlocks,
            synonyms: [],
            antonyms: [],
            isFallbackPlainText: false,
            matchedPhrasalVerb: matchedPV
        )
    }
}

// ---------------------------------------------------------------------------
// 2. Monolingual XML Delegate (Depth-Scoped Sense Stack)
// ---------------------------------------------------------------------------

private final class MonolingualXMLDelegate: NSObject, XMLParserDelegate {
    private let tab: DictionaryTabKind
    private let query: String

    private var entryID: String = ""
    private var entryTitle: String = ""
    private var sawEntry = false
    private var aborted = false
    private var headword: String = ""
    private var ipa: String?

    private struct MutableBlock {
        var pos: String = ""
        var senses: [MutableSense] = []
    }
    private struct MutableSense {
        var contexts: [String] = []
        var defs: [String] = []
        var examples: [String] = []
    }

    private var blocks: [MutableBlock] = []
    private var currentBlock: MutableBlock?
    private var msStack: [(depth: Int, sense: MutableSense)] = []

    private var classStack: [Set<String>] = []
    private var ignoreDepth: Int = -1
    private var se1Depth: Int = -1
    private var captureKind: CaptureKind = .none
    private var captureDepth: Int = -1
    private var textBuffer: String = ""

    private enum CaptureKind {
        case none, headword, ipa, pos, context, definition, example
    }

    init(tab: DictionaryTabKind, query: String) {
        self.tab = tab
        self.query = query
    }

    func parser(
        _ parser: XMLParser,
        didStartElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?,
        attributes attributeDict: [String: String] = [:]
    ) {
        if aborted { return }
        if classStack.count >= OxfordXMLParser.maxNestingDepth {
            aborted = true
            parser.abortParsing()
            return
        }

        let classes = Set((attributeDict["class"] ?? "").split(separator: " ").map(String.init))
        classStack.append(classes)
        let depth = classStack.count

        if elementName == "d:entry" {
            entryID = attributeDict["id"] ?? ""
            entryTitle = attributeDict["d:title"] ?? ""
            sawEntry = true
            return
        }

        if ignoreDepth >= 0 { return }

        if classes.contains("subEntryBlock") || classes.contains("etym") || classes.contains("ety") || classes.contains("note") {
            ignoreDepth = depth
            return
        }

        if classes.contains("hw") && headword.isEmpty && captureKind == .none {
            beginCapture(.headword, depth: depth)
            return
        }
        if captureKind == .headword && (classes.contains("ty_hom") || classes.contains("hsb")) {
            ignoreDepth = depth
            return
        }
        if classes.contains("ph") && ipa == nil && se1Depth < 0 && captureKind == .none {
            beginCapture(.ipa, depth: depth)
            return
        }

        if classes.contains("se1") && se1Depth < 0 {
            se1Depth = depth
            currentBlock = MutableBlock()
            return
        }
        if se1Depth >= 0 && classes.contains("pos") && currentBlock?.pos.isEmpty == true && captureKind == .none {
            beginCapture(.pos, depth: depth)
            return
        }
        if se1Depth >= 0 && classes.contains("msDict") {
            msStack.append((depth: depth, sense: MutableSense()))
            return
        }
        if !msStack.isEmpty && captureKind == .none {
            if classes.contains("df") {
                beginCapture(.definition, depth: depth)
            } else if classes.contains("ex") {
                beginCapture(.example, depth: depth)
            } else if classes.contains("reg") || classes.contains("sj") {
                beginCapture(.context, depth: depth)
            }
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        if aborted || ignoreDepth >= 0 || captureKind == .none { return }
        if textBuffer.count < OxfordXMLParser.maxTextBufferChars {
            textBuffer.append(string)
        }
    }

    func parser(
        _ parser: XMLParser,
        didEndElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?
    ) {
        guard !aborted, !classStack.isEmpty else { return }
        let depth = classStack.count
        _ = classStack.removeLast()

        if ignoreDepth == depth {
            ignoreDepth = -1
            return
        }
        if ignoreDepth >= 0 { return }

        if captureDepth == depth {
            let text = OxfordXMLParser.cleanText(textBuffer)
            switch captureKind {
            case .headword:
                if !text.isEmpty { headword = text }
            case .ipa:
                if !text.isEmpty { ipa = text }
            case .pos:
                if !text.isEmpty { currentBlock?.pos = text }
            case .context:
                if !text.isEmpty, !msStack.isEmpty, msStack[msStack.count - 1].sense.contexts.count < 2 {
                    msStack[msStack.count - 1].sense.contexts.append(text)
                }
            case .definition:
                if !text.isEmpty, !msStack.isEmpty, msStack[msStack.count - 1].sense.defs.count < 3 {
                    msStack[msStack.count - 1].sense.defs.append(text)
                }
            case .example:
                if !text.isEmpty, !msStack.isEmpty, msStack[msStack.count - 1].sense.examples.count < 2 {
                    msStack[msStack.count - 1].sense.examples.append(text)
                }
            case .none:
                break
            }
            captureKind = .none
            captureDepth = -1
            textBuffer = ""
        }

        if let top = msStack.last, top.depth == depth {
            let finished = msStack.removeLast().sense
            if !finished.defs.isEmpty {
                currentBlock?.senses.append(finished)
            }
        }

        if se1Depth == depth {
            se1Depth = -1
            while let remaining = msStack.popLast()?.sense {
                if !remaining.defs.isEmpty {
                    currentBlock?.senses.append(remaining)
                }
            }
            if let blk = currentBlock, !blk.senses.isEmpty {
                blocks.append(blk)
            }
            currentBlock = nil
        }
    }

    private func beginCapture(_ kind: CaptureKind, depth: Int) {
        captureKind = kind
        captureDepth = depth
        textBuffer = ""
    }

    func buildEntry() -> DictionaryEntry? {
        guard !aborted, sawEntry else { return nil }
        let finalHW = headword.isEmpty ? entryTitle : headword
        guard !finalHW.isEmpty else { return nil }
        let toSpanish = (tab == .esMono)
        var builtBlocks: [DictionaryGramBlock] = []
        for (bi, blk) in blocks.prefix(4).enumerated() {
            let (fullPOS, shortPOS) = OxfordXMLParser.localizePOS(blk.pos, toSpanish: toSpanish)
            let senses: [DictionarySense] = blk.senses.prefix(4).enumerated().map { si, s in
                let ctx = s.contexts.isEmpty ? nil : s.contexts.joined(separator: ", ")
                let exs = s.examples.prefix(2).enumerated().map { ei, ex in
                    DictionaryExample(id: "\(entryID)-b\(bi)-s\(si)-e\(ei)", source: ex, translation: nil)
                }
                return DictionarySense(
                    id: "\(entryID)-b\(bi)-s\(si)",
                    context: ctx,
                    definitions: s.defs,
                    examples: exs
                )
            }
            guard !senses.isEmpty else { continue }
            builtBlocks.append(
                DictionaryGramBlock(
                    id: "\(entryID)-b\(bi)",
                    partOfSpeech: fullPOS,
                    shortPOS: shortPOS,
                    inflectionNote: nil,
                    senses: senses
                )
            )
        }
        return DictionaryEntry(
            id: "\(tab.rawValue)-\(entryID)",
            tab: tab,
            headword: finalHW,
            matchedQuery: query,
            ipaUS: ipa,
            ipaUK: nil,
            blocks: builtBlocks,
            synonyms: [],
            antonyms: [],
            isFallbackPlainText: false,
            matchedPhrasalVerb: false
        )
    }
}

// ---------------------------------------------------------------------------
// 3. Thesaurus XML Delegate
// ---------------------------------------------------------------------------

private final class ThesaurusXMLDelegate: NSObject, XMLParserDelegate {
    private let query: String

    private var entryID: String = ""
    private var entryTitle: String = ""
    private var sawEntry = false
    private var aborted = false
    private var headword: String = ""
    private var synonyms: [String] = []
    private var antonyms: [String] = []

    private var classStack: [Set<String>] = []
    private var captureKind: CaptureKind = .none
    private var captureDepth: Int = -1
    private var ignoreDepth: Int = -1
    private var textBuffer: String = ""

    private enum CaptureKind {
        case none, headword, syn, ant
    }

    init(query: String) {
        self.query = query
    }

    func parser(
        _ parser: XMLParser,
        didStartElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?,
        attributes attributeDict: [String: String] = [:]
    ) {
        if aborted { return }
        if classStack.count >= OxfordXMLParser.maxNestingDepth {
            aborted = true
            parser.abortParsing()
            return
        }

        let classes = Set((attributeDict["class"] ?? "").split(separator: " ").map(String.init))
        classStack.append(classes)
        let depth = classStack.count

        if elementName == "d:entry" {
            entryID = attributeDict["id"] ?? ""
            entryTitle = attributeDict["d:title"] ?? ""
            sawEntry = true
            return
        }
        if ignoreDepth >= 0 { return }

        if classes.contains("hw") && headword.isEmpty && captureKind == .none {
            captureKind = .headword
            captureDepth = depth
            textBuffer = ""
            return
        }
        if captureKind == .headword && classes.contains("ty_hom") {
            ignoreDepth = depth
            return
        }
        if classes.contains("syn") && synonyms.count < 24 && captureKind == .none {
            captureKind = .syn
            captureDepth = depth
            textBuffer = ""
            return
        }
        if classes.contains("ant") && antonyms.count < 8 && captureKind == .none {
            captureKind = .ant
            captureDepth = depth
            textBuffer = ""
            return
        }
        if (captureKind == .syn || captureKind == .ant) && classes.contains("gp") {
            ignoreDepth = depth
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        if aborted || ignoreDepth >= 0 || captureKind == .none { return }
        if textBuffer.count < OxfordXMLParser.maxTextBufferChars {
            textBuffer.append(string)
        }
    }

    func parser(
        _ parser: XMLParser,
        didEndElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?
    ) {
        guard !aborted, !classStack.isEmpty else { return }
        let depth = classStack.count
        _ = classStack.removeLast()

        if ignoreDepth == depth {
            ignoreDepth = -1
            return
        }
        if ignoreDepth >= 0 { return }

        if captureDepth == depth {
            let text = OxfordXMLParser.cleanText(textBuffer)
            if !text.isEmpty {
                switch captureKind {
                case .headword:
                    headword = text
                case .syn:
                    if !synonyms.contains(where: { $0.caseInsensitiveCompare(text) == .orderedSame }) {
                        synonyms.append(text)
                    }
                case .ant:
                    if !antonyms.contains(where: { $0.caseInsensitiveCompare(text) == .orderedSame }) {
                        antonyms.append(text)
                    }
                case .none:
                    break
                }
            }
            captureKind = .none
            captureDepth = -1
            textBuffer = ""
        }
    }

    func buildEntry() -> DictionaryEntry? {
        guard !aborted, sawEntry else { return nil }
        let finalHW = headword.isEmpty ? entryTitle : headword
        guard !finalHW.isEmpty, !synonyms.isEmpty else { return nil }
        return DictionaryEntry(
            id: "syn-\(entryID)",
            tab: .synonyms,
            headword: finalHW,
            matchedQuery: query,
            ipaUS: nil,
            ipaUK: nil,
            blocks: [],
            synonyms: synonyms,
            antonyms: antonyms,
            isFallbackPlainText: false,
            matchedPhrasalVerb: false
        )
    }
}
