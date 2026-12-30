import AppKit
import CoreGraphics
import Foundation
import IOKit
import simd

/// Isolated hardware bridge for Apple Silicon Ambient Light Sensor (Lux + CIE XYZ + CCT),
/// calibrated panel luminance (`AppleARMBacklight` `BrightnessMilliNits`), `CBTrueToneClient`
/// status, and optional reversible `DisplayServices` backlight sync.
///
/// Design rules:
/// - Every undocumented/private Apple symbol in Hoja.app lives exclusively in this file.
/// - Hardware discovery is strictly lazy: no HID, CoreBrightness, or DisplayServices handles
///   are touched until `start()` is invoked in an active non-benchmark Reader session.
/// - No HID device properties are ever mutated during discovery.
final class AmbientLightBridge {
    private typealias RawPtr = UnsafeMutableRawPointer

    private typealias CreateClientFn = @convention(c) (RawPtr?) -> RawPtr?
    private typealias CopyServicesFn = @convention(c) (RawPtr?) -> Unmanaged<CFArray>?
    private typealias CopyEventFn = @convention(c) (RawPtr?, Int64, Int32, Int64) -> RawPtr?
    private typealias GetFloatFn = @convention(c) (RawPtr?, Int32) -> Double

    private typealias DSGetLinearFn = @convention(c) (CGDirectDisplayID, UnsafeMutablePointer<Float>) -> Int32
    private typealias DSSetLinearFn = @convention(c) (CGDirectDisplayID, Float) -> Int32

    private struct PendingBrightnessRestore {
        let displayID: CGDirectDisplayID
        let original: Float
        var lastWritten: Float
    }

    private static let kIOHIDEventTypeALS: Int64 = 12

    private let lock = NSLock()
    private let pollQueue = DispatchQueue(label: "run.crafter.hoja.als-bridge", qos: .utility)
    private var timer: DispatchSourceTimer?
    private var isPolling = false
    private var symbolsLoaded = false
    private var pollGeneration: UInt64 = 0

    // Private IOKit HID EventSystem function handles (resolved lazily on first start).
    private var ioKitHandle: RawPtr?
    private var fnCreateClient: CreateClientFn?
    private var fnCopyServices: CopyServicesFn?
    private var fnCopyEvent: CopyEventFn?
    private var fnGetFloat: GetFloatFn?

    // Retained HID client + matched ALS service pointer (owned by retained CFArray).
    private var hidClient: RawPtr?
    private var hidServicesArray: CFArray?
    private var alsService: RawPtr?

    // Private DisplayServices + CoreBrightness handles.
    private var dsHandle: RawPtr?
    private var fnDSGetLinear: DSGetLinearFn?
    private var fnDSSetLinear: DSSetLinearFn?
    private var cbHandle: RawPtr?
    private var trueToneClient: NSObject?

    // Log-lux EMA smoothing state (eliminates flicker when moving near a lamp).
    private var smoothedLogLux: Double?
    private var smoothedXYZ: SIMD3<Double>?
    private var smoothedCCT: Double?

    // Reversible hardware backlight sync state (tracked per exact displayID written).
    private var pendingRestore: PendingBrightnessRestore?
    private var hardwareSyncPausedByManualNudge: Bool = false

    // Latest snapshot + main-thread screen metadata pushed from UI thread.
    private var currentSnapshot = AmbientSnapshot()
    private var trackedDisplayID: CGDirectDisplayID = CGMainDisplayID()
    private var trackedEdrHeadroom: Double = 1.0
    private var isAppActive: Bool = true

    var onSnapshotUpdated: ((AmbientSnapshot) -> Void)?

    init() {}

    deinit {
        stop()
        restoreHardwareBrightnessIfNeeded()
        releaseHIDHandles()
        // Release ObjC client BEFORE unloading CoreBrightness.framework.
        trueToneClient = nil
        if let h = dsHandle { dlclose(h); dsHandle = nil }
        if let h = cbHandle { dlclose(h); cbHandle = nil }
        if let h = ioKitHandle { dlclose(h); ioKitHandle = nil }
    }

    func latestSnapshot() -> AmbientSnapshot {
        lock.lock()
        let snap = currentSnapshot
        lock.unlock()
        return snap
    }

    func updateScreenContext(screen: NSScreen?, appActive: Bool) {
        let dispID: CGDirectDisplayID
        if let num = screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
            dispID = CGDirectDisplayID(num.uint32Value)
        } else {
            dispID = CGMainDisplayID()
        }
        let edr = Double(screen?.maximumExtendedDynamicRangeColorComponentValue ?? 1.0)
        let safeEdr = max(1.0, edr.isFinite ? edr : 1.0)

        lock.lock()
        let prevDisp = trackedDisplayID
        let hadPendingOnOtherDisplay = (pendingRestore != nil && pendingRestore?.displayID != dispID)
        let displayChanged = (prevDisp != dispID)
        if displayChanged {
            pollGeneration &+= 1
        }
        trackedDisplayID = dispID
        trackedEdrHeadroom = safeEdr
        isAppActive = appActive
        currentSnapshot.edrHeadroom = safeEdr
        currentSnapshot.isBuiltInDisplay = (CGDisplayIsBuiltin(dispID) != 0)
        let updatedSnap = currentSnapshot
        let gen = pollGeneration
        lock.unlock()

        // Restore the OLD display's brightness before handing off to another screen or resigning active.
        if hadPendingOnOtherDisplay || !appActive {
            restoreHardwareBrightnessIfNeeded()
        }
        if displayChanged {
            publish(updatedSnap, expectedGeneration: gen)
        }
    }

    func start(intervalSeconds: Double = 0.75) {
        lock.lock()
        guard !isPolling else {
            lock.unlock()
            return
        }
        isPolling = true
        pollGeneration &+= 1
        let gen = pollGeneration
        lock.unlock()

        let t = DispatchSource.makeTimerSource(queue: pollQueue)
        t.schedule(deadline: .now(), repeating: intervalSeconds, leeway: .milliseconds(100))
        t.setEventHandler { [weak self] in
            self?.pollOnce(generation: gen)
        }
        timer = t
        t.resume()
    }

    func stop() {
        lock.lock()
        isPolling = false
        pollGeneration &+= 1
        lock.unlock()
        timer?.cancel()
        timer = nil
    }

    /// Retries any deferred brightness restore (for example after display wake from sleep).
    func retryPendingRestoreIfNeeded() {
        restoreHardwareBrightnessIfNeeded()
    }

    /// Optionally adjusts built-in display hardware linear brightness when user opts into
    /// "Sync Hardware Backlight". Automatically yields if user manually nudges brightness keys.
    func reconcileHardwareBrightness(desiredLinear: Float?, active: Bool) {
        guard active, let target = desiredLinear else {
            restoreHardwareBrightnessIfNeeded()
            return
        }

        ensurePrivateSymbolsLoaded()

        lock.lock()
        let dispID = trackedDisplayID
        let appActive = isAppActive
        let paused = hardwareSyncPausedByManualNudge
        let existingPending = pendingRestore
        let getFn = fnDSGetLinear
        let setFn = fnDSSetLinear
        let gen = pollGeneration
        lock.unlock()

        // If we somehow held a restore on a different display, flush it first.
        if let p = existingPending, p.displayID != dispID {
            restoreHardwareBrightnessIfNeeded()
        }

        guard appActive, !paused,
              CGDisplayIsBuiltin(dispID) != 0,
              CGDisplayIsAsleep(dispID) == 0,
              let getFn = getFn,
              let setFn = setFn else {
            return
        }

        var current: Float = 0
        guard getFn(dispID, &current) == 0, current.isFinite else { return }

        // Detect manual user brightness key adjustment (> 3.5% divergence from our last write).
        if let p = existingPending, p.displayID == dispID, abs(current - p.lastWritten) > 0.035 {
            lock.lock()
            hardwareSyncPausedByManualNudge = true
            pendingRestore = nil
            currentSnapshot.hardwareSyncPausedByManualNudge = true
            let snap = currentSnapshot
            lock.unlock()
            publish(snap, expectedGeneration: gen)
            return
        }

        let clampedTarget = min(max(target, 0.025), 1.0)
        // Deadband avoids micro-stepping the mini-LED controller.
        guard abs(clampedTarget - current) > 0.012 else { return }

        // Smooth easing step (at most 35% of remaining delta per tick).
        let stepped = current + (clampedTarget - current) * 0.35
        if setFn(dispID, stepped) == 0 {
            lock.lock()
            if var p = pendingRestore, p.displayID == dispID {
                p.lastWritten = stepped
                pendingRestore = p
            } else {
                pendingRestore = PendingBrightnessRestore(displayID: dispID, original: current, lastWritten: stepped)
            }
            lock.unlock()
        }
    }

    func resetManualNudgePause() {
        lock.lock()
        hardwareSyncPausedByManualNudge = false
        currentSnapshot.hardwareSyncPausedByManualNudge = false
        let snap = currentSnapshot
        let gen = pollGeneration
        lock.unlock()
        publish(snap, expectedGeneration: gen)
    }

    func restoreHardwareBrightnessIfNeeded() {
        lock.lock()
        guard let pending = pendingRestore else {
            hardwareSyncPausedByManualNudge = false
            currentSnapshot.hardwareSyncPausedByManualNudge = false
            lock.unlock()
            return
        }
        let getFn = fnDSGetLinear
        let setFn = fnDSSetLinear
        lock.unlock()

        // If display is asleep or no longer built-in, keep `pendingRestore` for wake retry.
        guard CGDisplayIsBuiltin(pending.displayID) != 0,
              let setFn = setFn else {
            lock.lock()
            pendingRestore = nil
            lock.unlock()
            return
        }
        guard CGDisplayIsAsleep(pending.displayID) == 0 else {
            return
        }

        // Re-read current brightness so a last-second manual F1/F2 user nudge always wins.
        if let getFn = getFn {
            var live: Float = 0
            if getFn(pending.displayID, &live) == 0, live.isFinite,
               abs(live - pending.lastWritten) > 0.035 {
                lock.lock()
                pendingRestore = nil
                hardwareSyncPausedByManualNudge = false
                currentSnapshot.hardwareSyncPausedByManualNudge = false
                lock.unlock()
                return
            }
        }

        let rc = setFn(pending.displayID, min(max(pending.original, 0.02), 1.0))
        if rc == 0 {
            lock.lock()
            if pendingRestore?.displayID == pending.displayID {
                pendingRestore = nil
            }
            hardwareSyncPausedByManualNudge = false
            currentSnapshot.hardwareSyncPausedByManualNudge = false
            lock.unlock()
        }
        // If `rc != 0`, retain `pendingRestore` so a later wake/poll retries cleanly.
    }

    // -----------------------------------------------------------------------
    // Private Hardware Probes (Lazy)
    // -----------------------------------------------------------------------

    private func ensurePrivateSymbolsLoaded() {
        lock.lock()
        if symbolsLoaded {
            lock.unlock()
            return
        }
        symbolsLoaded = true
        lock.unlock()

        var ioH: RawPtr?
        var cClient: CreateClientFn?
        var cServ: CopyServicesFn?
        var cEv: CopyEventFn?
        var gFlt: GetFloatFn?
        if let h = dlopen("/System/Library/Frameworks/IOKit.framework/IOKit", RTLD_NOW) {
            ioH = h
            if let s = dlsym(h, "IOHIDEventSystemClientCreate") {
                cClient = unsafeBitCast(s, to: CreateClientFn.self)
            }
            if let s = dlsym(h, "IOHIDEventSystemClientCopyServices") {
                cServ = unsafeBitCast(s, to: CopyServicesFn.self)
            }
            if let s = dlsym(h, "IOHIDServiceClientCopyEvent") {
                cEv = unsafeBitCast(s, to: CopyEventFn.self)
            }
            if let s = dlsym(h, "IOHIDEventGetFloatValue") {
                gFlt = unsafeBitCast(s, to: GetFloatFn.self)
            }
        }

        var dH: RawPtr?
        var dsGet: DSGetLinearFn?
        var dsSet: DSSetLinearFn?
        if let ds = dlopen("/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices", RTLD_NOW) {
            dH = ds
            if let s = dlsym(ds, "DisplayServicesGetLinearBrightness") {
                dsGet = unsafeBitCast(s, to: DSGetLinearFn.self)
            }
            if let s = dlsym(ds, "DisplayServicesSetLinearBrightness") {
                dsSet = unsafeBitCast(s, to: DSSetLinearFn.self)
            }
        }

        var cH: RawPtr?
        var ttClient: NSObject?
        if let cb = dlopen("/System/Library/PrivateFrameworks/CoreBrightness.framework/CoreBrightness", RTLD_NOW) {
            cH = cb
            if let cls = NSClassFromString("CBTrueToneClient") as? NSObject.Type {
                ttClient = cls.init()
            }
        }

        lock.lock()
        ioKitHandle = ioH
        fnCreateClient = cClient
        fnCopyServices = cServ
        fnCopyEvent = cEv
        fnGetFloat = gFlt
        dsHandle = dH
        fnDSGetLinear = dsGet
        fnDSSetLinear = dsSet
        cbHandle = cH
        trueToneClient = ttClient
        lock.unlock()
    }

    private func discoverALSSensor() {
        releaseHIDHandles()
        lock.lock()
        let create = fnCreateClient
        let copyServices = fnCopyServices
        let copyEvent = fnCopyEvent
        let getFloat = fnGetFloat
        lock.unlock()

        guard let create = create,
              let copyServices = copyServices,
              let copyEvent = copyEvent,
              let getFloat = getFloat,
              let client = create(nil) else {
            return
        }
        guard let arr = copyServices(client)?.takeRetainedValue() else {
            Unmanaged<AnyObject>.fromOpaque(client).release()
            return
        }

        var fallbackService: RawPtr? = nil
        var colorService: RawPtr? = nil
        let count = CFArrayGetCount(arr)
        for i in 0..<count {
            guard let raw = CFArrayGetValueAtIndex(arr, i) else { continue }
            let svc = RawPtr(mutating: raw)
            // Pure read-only probe: never mutate properties on arbitrary HID devices.
            if let ev = copyEvent(svc, Self.kIOHIDEventTypeALS, 0, 0) {
                let x = getFloat(ev, Self.alsField(7))
                let y = getFloat(ev, Self.alsField(8))
                let z = getFloat(ev, Self.alsField(9))
                Unmanaged<AnyObject>.fromOpaque(ev).release()
                if fallbackService == nil { fallbackService = svc }
                if (x + y + z) > 0 {
                    colorService = svc
                    break
                }
            }
        }

        if let chosen = colorService ?? fallbackService {
            lock.lock()
            hidClient = client
            hidServicesArray = arr
            alsService = chosen
            lock.unlock()
        } else {
            Unmanaged<AnyObject>.fromOpaque(client).release()
        }
    }

    private func releaseHIDHandles() {
        lock.lock()
        alsService = nil
        hidServicesArray = nil
        let oldClient = hidClient
        hidClient = nil
        lock.unlock()
        if let c = oldClient {
            Unmanaged<AnyObject>.fromOpaque(c).release()
        }
    }

    private static func alsField(_ index: Int32) -> Int32 {
        Int32(kIOHIDEventTypeALS << 16) | index
    }

    private func pollOnce(generation: UInt64) {
        ensurePrivateSymbolsLoaded()

        lock.lock()
        guard isPolling && pollGeneration == generation else {
            lock.unlock()
            return
        }
        let dispID = trackedDisplayID
        let edr = trackedEdrHeadroom
        let paused = hardwareSyncPausedByManualNudge
        let hasPendingRestore = (pendingRestore != nil)
        let appActive = isAppActive
        let currentALS = alsService
        let copyEvent = fnCopyEvent
        let getFloat = fnGetFloat
        lock.unlock()

        let isBuiltIn = (CGDisplayIsBuiltin(dispID) != 0)
        // Skip polling while display is asleep / lid closed so clamshell never pins lux to 0.
        if CGDisplayIsAsleep(dispID) != 0 {
            return
        }

        // If a restore was deferred while asleep, complete it now that the display is awake.
        if hasPendingRestore && !appActive {
            restoreHardwareBrightnessIfNeeded()
        }

        var svc = currentALS
        if svc == nil {
            discoverALSSensor()
            lock.lock()
            svc = alsService
            lock.unlock()
        }

        var rawLux: Double? = nil
        var rawXYZ: SIMD3<Double>? = nil
        var rawCCT: Double? = nil

        if let svc = svc,
           let copyEvent = copyEvent,
           let getFloat = getFloat,
           let ev = copyEvent(svc, Self.kIOHIDEventTypeALS, 0, 0) {
            let lux = getFloat(ev, Self.alsField(0))
            let x = getFloat(ev, Self.alsField(7))
            let y = getFloat(ev, Self.alsField(8))
            let z = getFloat(ev, Self.alsField(9))
            let cct = getFloat(ev, Self.alsField(10))
            Unmanaged<AnyObject>.fromOpaque(ev).release()

            if lux.isFinite && lux >= 0.0 && lux <= 120_000.0 {
                rawLux = lux
            }
            if x.isFinite && y.isFinite && z.isFinite && (x + y + z) > 0.01 {
                rawXYZ = SIMD3<Double>(x, y, z)
            }
            if cct.isFinite && cct >= 1800.0 && cct <= 18_000.0 {
                rawCCT = cct
            }
        }

        // Fallback lux from AppleCLCD2 / IOMobileFramebuffer `AmbientBrightness` (16.16 fixed-point).
        if rawLux == nil {
            rawLux = readFallbackAmbientLux()
        }

        let panelNits = readPanelSdrWhiteNits(displayID: dispID, isBuiltIn: isBuiltIn)
        let trueTone = readTrueToneEnabled()

        // Smooth lux in log-lux space (perceptual Weber-Fechner response, prevents lamp jitter).
        let sensorLive = (rawLux != nil)
        let finalLux: Double
        if let rl = rawLux {
            let logVal = log(max(rl, 0.25))
            if let prev = smoothedLogLux {
                let alpha = (logVal > prev) ? 0.34 : 0.22
                let next = prev + (logVal - prev) * alpha
                smoothedLogLux = next
                finalLux = exp(next)
            } else {
                smoothedLogLux = logVal
                finalLux = rl
            }
        } else {
            finalLux = 250.0
        }

        let finalXYZ: SIMD3<Double>
        if let rxyz = rawXYZ {
            if let prev = smoothedXYZ {
                let next = prev + (rxyz - prev) * 0.25
                smoothedXYZ = next
                finalXYZ = next
            } else {
                smoothedXYZ = rxyz
                finalXYZ = rxyz
            }
        } else {
            finalXYZ = smoothedXYZ ?? SIMD3<Double>(0.95047, 1.0, 1.08883)
        }

        let finalCCT: Double
        if let rcct = rawCCT {
            if let prev = smoothedCCT {
                let next = prev + (rcct - prev) * 0.25
                smoothedCCT = next
                finalCCT = next
            } else {
                smoothedCCT = rcct
                finalCCT = rcct
            }
        } else {
            finalCCT = smoothedCCT ?? 5500.0
        }

        let snap = AmbientSnapshot(
            lux: finalLux,
            cieXYZ: finalXYZ,
            cctKelvin: finalCCT,
            panelSdrWhiteNits: panelNits,
            edrHeadroom: edr,
            trueToneEnabled: trueTone,
            sensorLive: sensorLive,
            isBuiltInDisplay: isBuiltIn,
            hardwareSyncPausedByManualNudge: paused,
            timestamp: CFAbsoluteTimeGetCurrent()
        )

        lock.lock()
        guard isPolling && pollGeneration == generation else {
            lock.unlock()
            return
        }
        currentSnapshot = snap
        lock.unlock()
        publish(snap, expectedGeneration: generation)
    }

    private func publish(_ snap: AmbientSnapshot, expectedGeneration: UInt64) {
        let cb = onSnapshotUpdated
        if let cb = cb {
            DispatchQueue.main.async { [weak self] in
                guard let self = self else { return }
                self.lock.lock()
                let valid = (self.pollGeneration == expectedGeneration)
                self.lock.unlock()
                if valid {
                    cb(snap)
                }
            }
        }
    }

    private func readPanelSdrWhiteNits(displayID: CGDirectDisplayID, isBuiltIn: Bool) -> Double {
        guard isBuiltIn else {
            return 200.0
        }

        // Primary: AppleARMBacklight IODisplayParameters.BrightnessMilliNits.uncalMilliNits
        let dict = [kIOPropertyExistsMatchKey: "IODisplayParameters"] as CFDictionary
        var iter: io_iterator_t = 0
        if IOServiceGetMatchingServices(kIOMainPortDefault, dict, &iter) == KERN_SUCCESS {
            defer { IOObjectRelease(iter) }
            while case let svc = IOIteratorNext(iter), svc != 0 {
                defer { IOObjectRelease(svc) }
                if let prop = IORegistryEntryCreateCFProperty(svc, "IODisplayParameters" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? [String: Any],
                   let mn = prop["BrightnessMilliNits"] as? [String: Any] {
                    if let uncal = (mn["uncalMilliNits"] as? NSNumber)?.doubleValue, uncal >= 1_000.0, uncal <= 1_600_000.0 {
                        return uncal / 1000.0
                    }
                    if let val = (mn["value"] as? NSNumber)?.doubleValue, val >= 1_000.0, val <= 1_600_000.0 {
                        return min(val / 1000.0, 600.0)
                    }
                }
            }
        }

        // Secondary fallback: DisplayServicesGetLinearBrightness * 600 nits (Liquid Retina XDR SDR peak).
        lock.lock()
        let getFn = fnDSGetLinear
        lock.unlock()
        if let getFn = getFn {
            var lin: Float = 0
            if getFn(displayID, &lin) == 0, lin.isFinite, lin > 0.002 {
                return Double(lin) * 600.0
            }
        }

        return 140.0
    }

    private func readFallbackAmbientLux() -> Double? {
        let dict = [kIOPropertyExistsMatchKey: "AmbientBrightness"] as CFDictionary
        var iter: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, dict, &iter) == KERN_SUCCESS else {
            return nil
        }
        defer { IOObjectRelease(iter) }
        while case let svc = IOIteratorNext(iter), svc != 0 {
            defer { IOObjectRelease(svc) }
            if let num = IORegistryEntryCreateCFProperty(svc, "AmbientBrightness" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? NSNumber {
                let raw = num.doubleValue
                if raw != 65536.0 && raw > 0.0 {
                    return min(max(raw / 65536.0, 0.0), 100_000.0)
                }
            }
        }
        return nil
    }

    private func readTrueToneEnabled() -> Bool {
        lock.lock()
        let client = trueToneClient
        lock.unlock()
        guard let client = client else { return false }
        let sel = NSSelectorFromString("enabled")
        guard client.responds(to: sel), let imp = client.method(for: sel) else { return false }
        typealias BoolGetter = @convention(c) (AnyObject, Selector) -> ObjCBool
        let fn = unsafeBitCast(imp, to: BoolGetter.self)
        return fn(client, sel).boolValue
    }
}
