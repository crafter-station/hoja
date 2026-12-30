import Foundation
import Darwin

// ---------------------------------------------------------------------------
// Lazy Per-Page PDFium Character Boxes (Zero Changes to .hoja-board v1)
//
// Runs a persistent `hoja-board text-serve <pdf>` child process with SIGPIPE
// suppression, /dev/null stderr, poll-based read deadlines, and lock-free
// teardown so a stalled worker can never hang or crash the app.
// ---------------------------------------------------------------------------

struct TextCharBox {
    let scalar: UnicodeScalar
    let x0: Float
    let y0: Float
    let x1: Float
    let y1: Float

    var midX: Float { (x0 + x1) * 0.5 }
    var midY: Float { (y0 + y1) * 0.5 }
    var height: Float { max(y1 - y0, 0.002) }
    var isWhitespace: Bool { CharacterSet.whitespacesAndNewlines.contains(scalar) }

    var isWordChar: Bool {
        if CharacterSet.alphanumerics.contains(scalar) { return true }
        let v = scalar.value
        return v == 0x27 || v == 0x2019 || v == 0x2D || v == 0x5F
    }
}

struct PageTextLayer {
    let pageIndex: Int
    let chars: [TextCharBox]

    var isEmpty: Bool { chars.isEmpty }

    func textSample(maxChars: Int = 320) -> String {
        guard !chars.isEmpty else { return "" }
        var scalars = String.UnicodeScalarView()
        scalars.reserveCapacity(min(chars.count, maxChars))
        for c in chars {
            if scalars.count >= maxChars { break }
            if c.isWhitespace {
                if let last = scalars.last, last != " " {
                    scalars.append(" ")
                }
            } else {
                scalars.append(c.scalar)
            }
        }
        return String(scalars)
    }

    func charIndex(atNormPoint pt: CGPoint, maxDistX: Float = 0.012, maxDistY: Float = 0.014) -> Int? {
        guard !chars.isEmpty else { return nil }
        let px = Float(pt.x)
        let py = Float(pt.y)

        var bestIdx: Int? = nil
        var bestScore: Float = .infinity

        for i in 0..<chars.count {
            let c = chars[i]
            if c.isWhitespace { continue }
            let padX = max(0.0025, (c.x1 - c.x0) * 0.25)
            let padY = max(0.003, c.height * 0.28)
            if px >= c.x0 - padX && px <= c.x1 + padX &&
               py >= c.y0 - padY && py <= c.y1 + padY {
                let d = hypot(px - c.midX, py - c.midY)
                if d < bestScore {
                    bestScore = d
                    bestIdx = i
                }
            }
        }
        if bestIdx != nil { return bestIdx }

        var nearIdx: Int? = nil
        var nearDist: Float = .infinity
        for i in 0..<chars.count {
            let c = chars[i]
            if c.isWhitespace { continue }
            let dx = max(0, max(c.x0 - px, px - c.x1))
            let dy = max(0, max(c.y0 - py, py - c.y1))
            if dx <= maxDistX && dy <= maxDistY {
                let d = dx + dy * 1.4
                if d < nearDist {
                    nearDist = d
                    nearIdx = i
                }
            }
        }
        return nearIdx
    }

    func nearestCharIndex(forDragPoint pt: CGPoint) -> Int? {
        guard !chars.isEmpty else { return nil }
        let px = Float(pt.x)
        let py = Float(pt.y)

        var bestIdx = 0
        var bestCost: Float = .infinity
        for i in 0..<chars.count {
            let c = chars[i]
            if c.isWhitespace && (c.x1 - c.x0) < 0.0001 { continue }
            let dy = max(0, max(c.y0 - py, py - c.y1))
            let dx = max(0, max(c.x0 - px, px - c.x1))
            let yCenter = abs(py - c.midY)
            let xCenter = abs(px - c.midX)
            let cost = dy * 4.5 + yCenter * 1.6 + dx * 1.2 + xCenter * 0.25
            if cost < bestCost {
                bestCost = cost
                bestIdx = i
            }
        }
        return bestIdx
    }

    func wordRange(around index: Int) -> ClosedRange<Int>? {
        guard index >= 0 && index < chars.count else { return nil }
        var anchor = index
        if !chars[anchor].isWordChar {
            if anchor > 0 && chars[anchor - 1].isWordChar {
                anchor -= 1
            } else if anchor + 1 < chars.count && chars[anchor + 1].isWordChar {
                anchor += 1
            } else {
                return anchor...anchor
            }
        }
        var lo = anchor
        var hi = anchor
        while lo > 0 && chars[lo - 1].isWordChar && sameLine(chars[lo - 1], chars[lo]) {
            lo -= 1
        }
        while hi + 1 < chars.count && chars[hi + 1].isWordChar && sameLine(chars[hi], chars[hi + 1]) {
            hi += 1
        }
        return lo...hi
    }

    func lineRange(around index: Int) -> ClosedRange<Int>? {
        guard index >= 0 && index < chars.count else { return nil }
        var lo = index
        var hi = index
        while lo > 0 && sameLine(chars[lo - 1], chars[lo]) {
            lo -= 1
        }
        while hi + 1 < chars.count && sameLine(chars[hi], chars[hi + 1]) {
            hi += 1
        }
        while lo < hi && chars[lo].isWhitespace { lo += 1 }
        while hi > lo && chars[hi].isWhitespace { hi -= 1 }
        return lo...hi
    }

    private func sameLine(_ a: TextCharBox, _ b: TextCharBox) -> Bool {
        let h = max(a.height, b.height)
        return abs(a.midY - b.midY) <= max(h * 0.72, 0.008)
    }

    func selectionGeometry(range: ClosedRange<Int>) -> (quote: String, rects: [[Float]], unionRect: [Float])? {
        let lo = max(0, range.lowerBound)
        let hi = min(chars.count - 1, range.upperBound)
        guard lo <= hi else { return nil }

        var quoteScalars = String.UnicodeScalarView()
        var lineRects: [[Float]] = []
        var cur: [Float]? = nil
        var prevVisual: TextCharBox? = nil

        for i in lo...hi {
            let c = chars[i]
            if c.scalar == "\r" || c.scalar == "\n" {
                if let last = quoteScalars.last, last != " " {
                    quoteScalars.append(" ")
                }
                if let r = cur {
                    lineRects.append(r)
                    cur = nil
                }
                prevVisual = nil
                continue
            }

            if let pv = prevVisual, !c.isWhitespace {
                let onSameLine = sameLine(pv, c)
                if !onSameLine {
                    if let last = quoteScalars.last, last != " " {
                        quoteScalars.append(" ")
                    }
                    if let r = cur {
                        lineRects.append(r)
                        cur = nil
                    }
                } else {
                    let gap = c.x0 - pv.x1
                    if gap > max(pv.height * 0.24, 0.0045) {
                        if let last = quoteScalars.last, last != " " {
                            quoteScalars.append(" ")
                        }
                    }
                }
            }

            if c.isWhitespace {
                if let last = quoteScalars.last, last != " " {
                    quoteScalars.append(" ")
                }
                continue
            }

            quoteScalars.append(c.scalar)
            let padX: Float = 0.0012
            let padY: Float = max(c.height * 0.08, 0.001)
            let rx0 = max(0, c.x0 - padX)
            let ry0 = max(0, c.y0 - padY)
            let rx1 = min(1, c.x1 + padX)
            let ry1 = min(1, c.y1 + padY)
            if var r = cur {
                r[0] = min(r[0], rx0)
                r[1] = min(r[1], ry0)
                r[2] = max(r[2], rx1)
                r[3] = max(r[3], ry1)
                cur = r
            } else {
                cur = [rx0, ry0, rx1, ry1]
            }
            prevVisual = c
        }
        if let r = cur {
            lineRects.append(r)
        }
        guard !lineRects.isEmpty else { return nil }

        var ux0: Float = 1, uy0: Float = 1, ux1: Float = 0, uy1: Float = 0
        for r in lineRects {
            ux0 = min(ux0, r[0])
            uy0 = min(uy0, r[1])
            ux1 = max(ux1, r[2])
            uy1 = max(uy1, r[3])
        }
        let quote = String(quoteScalars)
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "  +", with: " ", options: .regularExpression)
        return (quote, lineRects, [ux0, uy0, ux1, uy1])
    }

    /// Finds the normalized `[x0, y0, x1, y1]` line rects for an outline heading on this page.
    /// Scores candidates by character height (headings are taller than body text), standalone line
    /// boundaries, and proximity to the PDF destination's `hintYFrac`.
    func matchHeadingRects(forTitle rawTitle: String, hintYFrac: Double? = nil) -> [[Float]]? {
        guard !chars.isEmpty else { return nil }
        let fullQuery = Self.normalizeForHeadingMatch(rawTitle)
        guard fullQuery.count >= 2 else { return nil }

        var queries: [(text: String, isFull: Bool)] = [(fullQuery, true)]
        if let stripped = Self.stripLeadingHeadingPrefix(fullQuery), stripped != fullQuery, stripped.count >= 3 {
            queries.append((stripped, false))
        }

        // Build normalized page text + parallel index map back to `self.chars`.
        var normUnits: [Character] = []
        var origMap: [Int] = []
        normUnits.reserveCapacity(chars.count)
        origMap.reserveCapacity(chars.count)

        var heights: [Float] = []
        heights.reserveCapacity(min(chars.count, 512))
        var prevSpace = true

        for i in 0..<chars.count {
            let c = chars[i]
            if !c.isWhitespace {
                if heights.count < 512 { heights.append(c.height) }
            }
            let folded = String(c.scalar)
                .precomposedStringWithCompatibilityMapping
                .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            for ch in folded {
                if ch.isLetter || ch.isNumber {
                    normUnits.append(ch)
                    origMap.append(i)
                    prevSpace = false
                } else if !prevSpace {
                    normUnits.append(" ")
                    origMap.append(i)
                    prevSpace = true
                }
            }
        }
        while normUnits.last == " " {
            normUnits.removeLast()
            origMap.removeLast()
        }
        guard !normUnits.isEmpty else { return nil }

        heights.sort()
        let medianHeight: Float = heights.isEmpty ? 0.012 : max(heights[heights.count / 2], 0.004)
        let normString = String(normUnits)

        var bestScore: Double = -Double.infinity
        var bestRects: [[Float]]? = nil

        for (q, isFull) in queries {
            let qLen = q.count
            var searchStart = normString.startIndex
            while searchStart < normString.endIndex,
                  let range = normString.range(of: q, range: searchStart..<normString.endIndex),
                  range.upperBound > searchStart {
                searchStart = range.upperBound

                // Enforce word boundaries so e.g. "Index" never matches inside "indexing".
                let leftOK = (range.lowerBound == normString.startIndex)
                    || (normString[normString.index(before: range.lowerBound)] == " ")
                let rightOK = (range.upperBound == normString.endIndex)
                    || (normString[range.upperBound] == " ")
                guard leftOK && rightOK else { continue }

                let loUnit = normString.distance(from: normString.startIndex, to: range.lowerBound)
                let hiUnit = loUnit + qLen - 1
                guard loUnit >= 0, hiUnit < origMap.count, loUnit <= hiUnit else { continue }

                let origLo = origMap[loUnit]
                let origHi = origMap[hiUnit]
                guard origLo <= origHi,
                      let geom = selectionGeometry(range: origLo...origHi) else { continue }

                // Average height of non-whitespace chars in the match.
                var hSum: Float = 0
                var hCount: Int = 0
                for k in origLo...origHi where !chars[k].isWhitespace {
                    hSum += chars[k].height
                    hCount += 1
                }
                let avgH = hCount > 0 ? (hSum / Float(hCount)) : medianHeight
                let heightRatio = Double(avgH / medianHeight)

                // Check whether match begins/ends its own visual line.
                var startsLine = true
                if origLo > 0 {
                    var p = origLo - 1
                    while p >= 0 && chars[p].isWhitespace { p -= 1 }
                    if p >= 0 && sameLine(chars[p], chars[origLo]) {
                        startsLine = false
                    }
                }
                var endsLine = true
                if origHi + 1 < chars.count {
                    var n = origHi + 1
                    while n < chars.count && chars[n].isWhitespace { n += 1 }
                    if n < chars.count && sameLine(chars[origHi], chars[n]) {
                        endsLine = false
                    }
                }

                var score = min(heightRatio, 3.0) * 42.0
                if startsLine { score += 22.0 }
                if endsLine { score += 18.0 }
                if isFull { score += 14.0 }
                if let hintY = hintYFrac {
                    let dist = abs(Double(geom.unionRect[1]) - hintY)
                    score += max(0.0, 1.0 - dist * 3.5) * 38.0
                } else {
                    // Slight preference for earlier headings on the page when no destination Y exists.
                    score += max(0.0, 1.0 - Double(geom.unionRect[1])) * 4.0
                }

                if score > bestScore {
                    bestScore = score
                    bestRects = geom.rects.map { r in
                        let h = max(r[3] - r[1], 0.008)
                        let px: Float = 0.0065
                        let py: Float = max(h * 0.16, 0.0028)
                        return [
                            max(0, r[0] - px),
                            max(0, r[1] - py),
                            min(1, r[2] + px),
                            min(1, r[3] + py)
                        ]
                    }
                }
            }
        }
        return bestRects
    }

    private static func normalizeForHeadingMatch(_ raw: String) -> String {
        let folded = raw
            .precomposedStringWithCompatibilityMapping
            .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
        var out: [Character] = []
        var prevSpace = true
        for ch in folded {
            if ch.isLetter || ch.isNumber {
                out.append(ch)
                prevSpace = false
            } else if !prevSpace {
                out.append(" ")
                prevSpace = true
            }
        }
        while out.last == " " { out.removeLast() }
        return String(out)
    }

    private static func stripLeadingHeadingPrefix(_ normalized: String) -> String? {
        let tokens = normalized.split(separator: " ")
        guard tokens.count >= 2 else { return nil }
        var idx = 0
        if tokens[idx] == "chapter" || tokens[idx] == "capitulo" || tokens[idx] == "part" || tokens[idx] == "parte" || tokens[idx] == "section" {
            idx += 1
        }
        var consumedNumber = false
        while idx < tokens.count && tokens[idx].allSatisfy({ $0.isNumber }) {
            idx += 1
            consumedNumber = true
        }
        if !consumedNumber && idx == 0 {
            // Roman numeral prefix like "i", "ii", "iii", "iv"
            let first = tokens[0]
            if first.count <= 4 && first.allSatisfy({ $0 == "i" || $0 == "v" || $0 == "x" }) {
                idx = 1
            }
        }
        guard idx > 0 && idx < tokens.count else { return nil }
        return tokens[idx...].joined(separator: " ")
    }
}

final class PageTextCache {
    private let pdfURL: URL?
    private let helperPath: String
    private let cacheLock = NSLock()
    private var cache: [Int: PageTextLayer] = [:]
    private var lruOrder: [Int] = []
    private var inFlight: [Int: [(PageTextLayer?) -> Void]] = [:]
    private let maxCachedPages = 24

    // Worker process protected independently from workerQueue so invalidate() can kill a wedged child immediately.
    private let workerQueue = DispatchQueue(label: "run.crafter.hoja.textCache", qos: .userInitiated)
    private let procLock = NSLock()
    private var workerProcess: Process?
    private var workerStdin: FileHandle?
    private var workerStdout: FileHandle?
    private var invalidated = false
    private let replyTimeoutMs: Int32 = 3000

    init(pdfURL: URL?, helperPath: String) {
        self.pdfURL = pdfURL
        self.helperPath = helperPath
    }

    deinit {
        invalidate()
    }

    func invalidate() {
        procLock.lock()
        invalidated = true
        let proc = workerProcess
        let sin = workerStdin
        let sout = workerStdout
        workerProcess = nil
        workerStdin = nil
        workerStdout = nil
        procLock.unlock()

        try? sin?.close()
        try? sout?.close()
        if let p = proc, p.isRunning {
            p.terminate()
        }

        cacheLock.lock()
        let pending = inFlight
        inFlight.removeAll()
        cache.removeAll()
        lruOrder.removeAll()
        cacheLock.unlock()

        for (_, callbacks) in pending {
            for cb in callbacks {
                DispatchQueue.main.async { cb(nil) }
            }
        }
    }

    func cachedPage(_ pageIndex: Int) -> PageTextLayer? {
        cacheLock.lock()
        defer { cacheLock.unlock() }
        return cache[pageIndex]
    }

    func prefetch(pageIndex: Int) {
        guard pageIndex >= 0, pdfURL != nil else { return }
        requestPage(pageIndex) { _ in }
    }

    func requestPage(_ pageIndex: Int, completion: @escaping (PageTextLayer?) -> Void) {
        guard pageIndex >= 0, pdfURL != nil else {
            DispatchQueue.main.async { completion(nil) }
            return
        }

        cacheLock.lock()
        if let hit = cache[pageIndex] {
            if let idx = lruOrder.firstIndex(of: pageIndex) {
                lruOrder.remove(at: idx)
            }
            lruOrder.append(pageIndex)
            cacheLock.unlock()
            DispatchQueue.main.async { completion(hit) }
            return
        }
        if var waiting = inFlight[pageIndex] {
            waiting.append(completion)
            inFlight[pageIndex] = waiting
            cacheLock.unlock()
            return
        }
        inFlight[pageIndex] = [completion]
        cacheLock.unlock()

        workerQueue.async { [weak self] in
            guard let self = self else { return }
            let layer = self.fetchFromWorker(pageIndex: pageIndex)

            self.cacheLock.lock()
            if let layer = layer {
                self.cache[pageIndex] = layer
                if let idx = self.lruOrder.firstIndex(of: pageIndex) {
                    self.lruOrder.remove(at: idx)
                }
                self.lruOrder.append(pageIndex)
                while self.lruOrder.count > self.maxCachedPages {
                    let evict = self.lruOrder.removeFirst()
                    self.cache.removeValue(forKey: evict)
                }
            }
            let callbacks = self.inFlight.removeValue(forKey: pageIndex) ?? []
            self.cacheLock.unlock()

            DispatchQueue.main.async {
                for cb in callbacks {
                    cb(layer)
                }
            }
        }
    }

    private func teardownCurrentWorker() {
        procLock.lock()
        let proc = workerProcess
        let sin = workerStdin
        let sout = workerStdout
        workerProcess = nil
        workerStdin = nil
        workerStdout = nil
        procLock.unlock()

        try? sin?.close()
        try? sout?.close()
        if let p = proc, p.isRunning {
            p.terminate()
        }
    }

    private func ensureWorker() -> (FileHandle, FileHandle)? {
        procLock.lock()
        if invalidated {
            procLock.unlock()
            return nil
        }
        if let proc = workerProcess, proc.isRunning, let sin = workerStdin, let sout = workerStdout {
            procLock.unlock()
            return (sin, sout)
        }
        procLock.unlock()

        teardownCurrentWorker()

        guard let pdfURL = pdfURL, FileManager.default.isExecutableFile(atPath: helperPath) else {
            return nil
        }

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: helperPath)
        proc.arguments = ["text-serve", pdfURL.path]
        let inPipe = Pipe()
        let outPipe = Pipe()
        proc.standardInput = inPipe
        proc.standardOutput = outPipe
        proc.standardError = FileHandle.nullDevice

        do {
            try proc.run()
        } catch {
            return nil
        }

        let sin = inPipe.fileHandleForWriting
        let sout = outPipe.fileHandleForReading
        // Prevent SIGPIPE from killing the host app if the worker exits mid-write.
        _ = fcntl(sin.fileDescriptor, F_SETNOSIGPIPE, 1)

        procLock.lock()
        if invalidated {
            procLock.unlock()
            try? sin.close()
            try? sout.close()
            proc.terminate()
            return nil
        }
        workerProcess = proc
        workerStdin = sin
        workerStdout = sout
        procLock.unlock()
        return (sin, sout)
    }

    private func fetchFromWorker(pageIndex: Int) -> PageTextLayer? {
        for attempt in 0..<2 {
            guard let (sin, sout) = ensureWorker() else { return nil }
            let cmd = "\(pageIndex)\n"
            guard writeAllNoSigPipe(fd: sin.fileDescriptor, bytes: Array(cmd.utf8)) else {
                teardownCurrentWorker()
                if attempt == 0 { continue }
                return nil
            }
            guard let header = readExactWithDeadline(fd: sout.fileDescriptor, count: 8, timeoutMs: replyTimeoutMs),
                  header.count == 8,
                  header[0] == 0x48, header[1] == 0x4A, header[2] == 0x54, header[3] == 0x58 else {
                teardownCurrentWorker()
                if attempt == 0 { continue }
                return nil
            }
            let count = header.withUnsafeBytes { raw -> Int in
                Int(raw.load(fromByteOffset: 4, as: UInt32.self).littleEndian)
            }
            if count > 500_000 {
                teardownCurrentWorker()
                return nil
            }
            let bodyBytes = count * 20
            let body: Data
            if bodyBytes == 0 {
                body = Data()
            } else {
                guard let b = readExactWithDeadline(fd: sout.fileDescriptor, count: bodyBytes, timeoutMs: replyTimeoutMs),
                      b.count == bodyBytes else {
                    teardownCurrentWorker()
                    if attempt == 0 { continue }
                    return nil
                }
                body = b
            }

            var chars: [TextCharBox] = []
            chars.reserveCapacity(count)
            body.withUnsafeBytes { raw in
                guard let base = raw.baseAddress else { return }
                for i in 0..<count {
                    let off = i * 20
                    let cp = base.loadUnaligned(fromByteOffset: off, as: UInt32.self).littleEndian
                    guard let scalar = UnicodeScalar(cp) else { continue }
                    let x0 = Float(bitPattern: base.loadUnaligned(fromByteOffset: off + 4, as: UInt32.self).littleEndian)
                    let y0 = Float(bitPattern: base.loadUnaligned(fromByteOffset: off + 8, as: UInt32.self).littleEndian)
                    let x1 = Float(bitPattern: base.loadUnaligned(fromByteOffset: off + 12, as: UInt32.self).littleEndian)
                    let y1 = Float(bitPattern: base.loadUnaligned(fromByteOffset: off + 16, as: UInt32.self).littleEndian)
                    if x0.isFinite && y0.isFinite && x1.isFinite && y1.isFinite {
                        chars.append(TextCharBox(scalar: scalar, x0: x0, y0: y0, x1: x1, y1: y1))
                    }
                }
            }
            return PageTextLayer(pageIndex: pageIndex, chars: chars)
        }
        return nil
    }

    private func writeAllNoSigPipe(fd: Int32, bytes: [UInt8]) -> Bool {
        var sent = 0
        return bytes.withUnsafeBytes { raw -> Bool in
            guard let base = raw.baseAddress else { return false }
            while sent < bytes.count {
                let n = Darwin.write(fd, base.advanced(by: sent), bytes.count - sent)
                if n > 0 {
                    sent += n
                } else if n < 0 && errno == EINTR {
                    continue
                } else {
                    return false
                }
            }
            return true
        }
    }

    private func readExactWithDeadline(fd: Int32, count: Int, timeoutMs: Int32) -> Data? {
        guard count > 0 else { return Data() }
        var out = Data(count: count)
        var got = 0
        let deadline = CFAbsoluteTimeGetCurrent() + Double(timeoutMs) / 1000.0
        let ok = out.withUnsafeMutableBytes { raw -> Bool in
            guard let base = raw.baseAddress else { return false }
            while got < count {
                let remainingMs = Int32(max(1.0, (deadline - CFAbsoluteTimeGetCurrent()) * 1000.0))
                if CFAbsoluteTimeGetCurrent() >= deadline { return false }
                var pfd = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
                let pr = Darwin.poll(&pfd, 1, remainingMs)
                if pr == 0 {
                    return false // Timed out: worker stalled
                }
                if pr < 0 {
                    if errno == EINTR { continue }
                    return false
                }
                if (pfd.revents & Int16(POLLERR | POLLNVAL)) != 0 {
                    return false
                }
                let n = Darwin.read(fd, base.advanced(by: got), count - got)
                if n > 0 {
                    got += n
                } else if n == 0 {
                    return false
                } else if errno == EINTR {
                    continue
                } else {
                    return false
                }
            }
            return true
        }
        return ok ? out : nil
    }
}
