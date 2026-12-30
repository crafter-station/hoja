import Foundation
import Metal
import simd

enum ReadingTheme: String, CaseIterable, Equatable, Codable {
    case paperLight = "paper_light"
    case silverDark = "silver_dark"
    case einkCarta = "eink_carta"
    case einkKaleido = "eink_kaleido"

    var isDarkChrome: Bool {
        self == .silverDark
    }

    var isEInk: Bool {
        self == .einkCarta || self == .einkKaleido
    }

    var recolorModeValue: Float {
        switch self {
        case .paperLight: return 0.0
        case .silverDark: return 1.0
        case .einkCarta: return 2.0
        case .einkKaleido: return 3.0
        }
    }

    var shortLabel: String {
        switch self {
        case .paperLight: return "Warm"
        case .silverDark: return "Dark"
        case .einkCarta: return "Carta"
        case .einkKaleido: return "Kaleido"
        }
    }

    var displayName: String {
        switch self {
        case .paperLight: return "Warm Paper"
        case .silverDark: return "Silver Point Dark"
        case .einkCarta: return "E Ink Carta 1300"
        case .einkKaleido: return "E Ink Kaleido Color"
        }
    }

    var symbolName: String {
        switch self {
        case .paperLight: return "sun.max"
        case .silverDark: return "moon"
        case .einkCarta: return "book.pages"
        case .einkKaleido: return "paintpalette"
        }
    }

    var nextTheme: ReadingTheme {
        switch self {
        case .paperLight: return .silverDark
        case .silverDark: return .einkCarta
        case .einkCarta: return .einkKaleido
        case .einkKaleido: return .paperLight
        }
    }
}

enum PanelSurfaceFinish: String, CaseIterable, Equatable, Codable {
    case glossy = "glossy"
    case nanoTexture = "nano_texture"

    /// Effective diffuse/veiling surface reflectance fraction subtracted from emitted light.
    /// Glossy Liquid Retina XDR AR glass (~2.2% veiling indoor), etched nano-texture (~1.1%).
    var glassReflectance: Double {
        switch self {
        case .glossy: return 0.022
        case .nanoTexture: return 0.011
        }
    }

    var displayName: String {
        switch self {
        case .glossy: return "Glossy"
        case .nanoTexture: return "Nano-Texture"
        }
    }
}

enum ReflectanceRegime: String, Equatable {
    case manual = "Manual"
    case frontlight = "Frontlight"
    case paper = "Virtual Paper"
    case sunlightEDR = "Sunlight EDR"
}

struct EInkSettings: Equatable, Codable {
    var adaptiveReflectance: Bool = true
    /// Virtual Kindle Paperwhite frontlight contribution in dim rooms (nits; ~level 11 = 36 nits).
    var frontlightNits: Double = 36.0
    /// Target physical ink contrast ratio (E Ink Carta 1300 lab range: 15:1 - 23:1).
    var contrastRatio: Double = 20.0
    /// Stationary page-space microcapsule/paper fiber grain intensity [0..1].
    var paperGrain: Double = 0.55
    /// Enable 16-level blue-noise dithering exclusively on smooth Pass 2.5 raster photos/figures.
    var photoDither16: Bool = true
    /// OKLab chroma retention for Kaleido Color mode [0.10..0.70].
    var kaleidoChroma: Double = 0.34
    /// Physical Mac display glass finish (default: glossy, no nano-texture).
    var surfaceFinish: PanelSurfaceFinish = .glossy
    /// Opt-in: drive built-in mini-LED hardware brightness via DisplayServices to match target paper nits.
    var syncHardwareBacklight: Bool = false

    static let defaultsKey = "run.crafter.hoja.einkSettings.v1"
    static let themeDefaultsKey = "run.crafter.hoja.readingTheme.v1"
    static let lastEInkThemeDefaultsKey = "run.crafter.hoja.lastEInkTheme.v1"

    static func loadFromDefaults() -> EInkSettings {
        guard let data = UserDefaults.standard.data(forKey: defaultsKey),
              let decoded = try? JSONDecoder().decode(EInkSettings.self, from: data) else {
            return EInkSettings()
        }
        return decoded.sanitized()
    }

    func saveToDefaults() {
        if let data = try? JSONEncoder().encode(sanitized()) {
            UserDefaults.standard.set(data, forKey: Self.defaultsKey)
        }
    }

    func sanitized() -> EInkSettings {
        var copy = self
        copy.frontlightNits = min(max(frontlightNits.isFinite ? frontlightNits : 36.0, 0.0), 80.0)
        copy.contrastRatio = min(max(contrastRatio.isFinite ? contrastRatio : 20.0, 10.0), 30.0)
        copy.paperGrain = min(max(paperGrain.isFinite ? paperGrain : 0.55, 0.0), 1.0)
        copy.kaleidoChroma = min(max(kaleidoChroma.isFinite ? kaleidoChroma : 0.34, 0.10), 0.70)
        return copy
    }
}

struct AmbientSnapshot: Equatable {
    var lux: Double = 250.0
    var cieXYZ: SIMD3<Double> = SIMD3<Double>(0.95047, 1.0, 1.08883)
    var cctKelvin: Double = 5500.0
    var panelSdrWhiteNits: Double = 140.0
    var edrHeadroom: Double = 1.0
    var trueToneEnabled: Bool = true
    var sensorLive: Bool = false
    var isBuiltInDisplay: Bool = true
    var hardwareSyncPausedByManualNudge: Bool = false
    var timestamp: Double = 0
}

struct EInkRenderState: Equatable {
    var theme: ReadingTheme
    var recolorMode: Float
    var paperColor: SIMD4<Float>
    var inkColor: SIMD4<Float>
    var deskClearColor: SIMD4<Float>
    var deskTintScale: SIMD4<Float>
    var einkTintScale: SIMD4<Float> // xyz = linear RGB tint * luminanceScale, w = relative black floor [0..0.18]
    var einkParams: SIMD4<Float>    // x = kaleido chroma, y = photoDither16 (0/1), z = desk scale, w = contrast exp
    var einkGrain: Float
    var gammaInv: Float

    // Physical optical telemetry for Paper Lab & Dev HUD
    var targetWhiteNits: Double
    var targetBlackNits: Double
    var glassReflectedNits: Double
    var effectiveContrast: Double
    var ambientWhiteRatio: Double
    var adaptationD: Double
    var luminanceScale: Double
    var regime: ReflectanceRegime
    var desiredHardwareLinearBrightness: Float?
}

enum PaperReflectanceModel {
    /// Measured E Ink Carta 1300 diffuse white reflectance (Kindle Paperwhite 2024: ~39.6% - 44%).
    static let cartaWhiteReflectance: Double = 0.41
    /// Intrinsic Carta 1300 TiO2 microcapsule + front-plane laminate reflectance tint (linear sRGB, Y ~= 1.0).
    /// Slightly warm alabaster-stone relative to D65 without drifting into sepia.
    static let cartaSubstrateTint = SIMD3<Double>(0.976, 0.968, 0.916)
    /// Kaleido 3 color filter array sits above TiO2 and is marginally cooler/dimmer in white reflectance (~35%).
    static let kaleidoWhiteReflectance: Double = 0.36
    static let kaleidoSubstrateTint = SIMD3<Double>(0.964, 0.966, 0.932)

    /// CIE 248:2022 CAT16 cone-like transform matrix M16 (row-major -> column-major simd_double3x3).
    private static let m16 = simd_double3x3(rows: [
        SIMD3<Double>( 0.401288,  0.650173, -0.051461),
        SIMD3<Double>(-0.250268,  1.204414,  0.045854),
        SIMD3<Double>(-0.002079,  0.048952,  0.953127)
    ])
    private static let m16Inv = m16.inverse

    private static let xyzToLinearSRGB = simd_double3x3(rows: [
        SIMD3<Double>( 3.2404542, -1.5371385, -0.4985314),
        SIMD3<Double>(-0.9692660,  1.8760108,  0.0415560),
        SIMD3<Double>( 0.0556434, -0.2040259,  1.0572252)
    ])
    private static let linearSRGBToXYZ = simd_double3x3(rows: [
        SIMD3<Double>(0.4124564, 0.3575761, 0.1804375),
        SIMD3<Double>(0.2126729, 0.7151522, 0.0721750),
        SIMD3<Double>(0.0193339, 0.1191920, 0.9503041)
    ])

    private static let d65XYZ = SIMD3<Double>(0.95047, 1.0, 1.08883)

    static func evaluate(
        theme: ReadingTheme,
        settings rawSettings: EInkSettings,
        ambient: AmbientSnapshot
    ) -> EInkRenderState {
        let settings = rawSettings.sanitized()
        switch theme {
        case .paperLight:
            return EInkRenderState(
                theme: .paperLight,
                recolorMode: 0.0,
                paperColor: SIMD4<Float>(0.964, 0.956, 0.922, 1.0),
                inkColor: SIMD4<Float>(0.012, 0.012, 0.011, 1.0),
                deskClearColor: SIMD4<Float>(0.825, 0.818, 0.785, 1.0),
                deskTintScale: SIMD4<Float>(1, 1, 1, 1),
                einkTintScale: SIMD4<Float>(1, 1, 1, 0),
                einkParams: SIMD4<Float>(0, 0, 1, 1),
                einkGrain: 0.0,
                gammaInv: 1.0 / 1.45,
                targetWhiteNits: ambient.panelSdrWhiteNits,
                targetBlackNits: 0.0,
                glassReflectedNits: 0.0,
                effectiveContrast: 1000.0,
                ambientWhiteRatio: 1.0,
                adaptationD: 0.0,
                luminanceScale: 1.0,
                regime: .manual,
                desiredHardwareLinearBrightness: nil
            )

        case .silverDark:
            return EInkRenderState(
                theme: .silverDark,
                recolorMode: 1.0,
                paperColor: SIMD4<Float>(0.0155, 0.0155, 0.016, 1.0),
                inkColor: SIMD4<Float>(0.68, 0.68, 0.67, 1.0),
                deskClearColor: SIMD4<Float>(0.011, 0.011, 0.012, 1.0),
                deskTintScale: SIMD4<Float>(1, 1, 1, 1),
                einkTintScale: SIMD4<Float>(1, 1, 1, 0),
                einkParams: SIMD4<Float>(0, 0, 1, 1),
                einkGrain: 0.0,
                gammaInv: 1.0,
                targetWhiteNits: ambient.panelSdrWhiteNits * 0.0155,
                targetBlackNits: 0.0,
                glassReflectedNits: 0.0,
                effectiveContrast: 44.0,
                ambientWhiteRatio: 1.0,
                adaptationD: 0.0,
                luminanceScale: 1.0,
                regime: .manual,
                desiredHardwareLinearBrightness: nil
            )

        case .einkCarta, .einkKaleido:
            return evaluateEInk(theme: theme, settings: settings, ambient: ambient)
        }
    }

    private static func evaluateEInk(
        theme: ReadingTheme,
        settings: EInkSettings,
        ambient: AmbientSnapshot
    ) -> EInkRenderState {
        let isKaleido = (theme == .einkKaleido)
        let rhoWhite = isKaleido ? kaleidoWhiteReflectance : cartaWhiteReflectance
        let rhoGlass = settings.surfaceFinish.glassReflectance
        let substrate = isKaleido ? kaleidoSubstrateTint : cartaSubstrateTint

        let panelSdrNits = max(ambient.panelSdrWhiteNits.isFinite ? ambient.panelSdrWhiteNits : 140.0, 5.0)
        let edrCap = max(1.0, min(ambient.edrHeadroom.isFinite ? ambient.edrHeadroom : 1.0, 2.6))
        let lux = max(ambient.lux.isFinite ? ambient.lux : 250.0, 0.0)

        let regime: ReflectanceRegime
        let targetWhiteTotal: Double
        let targetBlackTotal: Double
        let glassReflNits: Double
        let emitWhiteNits: Double
        let luminanceScale: Double

        if settings.adaptiveReflectance && ambient.sensorLive {
            // 3-regime model grounded in Apple US10867578B2 + Hertel (2018) + Li & Luo (2025).
            if lux < 10.0 {
                regime = .frontlight
            } else if lux <= 1200.0 {
                regime = .paper
            } else {
                regime = .sunlightEDR
            }

            let passiveWhite = (lux * rhoWhite) / Double.pi
            glassReflNits = (lux * rhoGlass) / Double.pi

            // Virtual Kindle Paperwhite frontlight smoothly tapers as room daylight rises.
            let taper = 1.0 - smoothstep(edge0: 20.0, edge1: 650.0, x: lux)
            let effFrontlight = settings.frontlightNits * (0.12 + 0.88 * taper) * (1.0 - smoothstep(edge0: 700.0, edge1: 1400.0, x: lux))

            // Enforce readable floor in Lamp/Frontlight regime (never drops below 5.5 nits)
            // and derive black strictly from targetWhiteTotal / contrastRatio so black can never exceed white.
            let rawWhiteTotal = passiveWhite + effFrontlight
            targetWhiteTotal = max(rawWhiteTotal, 5.5)
            targetBlackTotal = targetWhiteTotal / settings.contrastRatio

            // Core virtual reflectance equation: subtract light already reflected off the Mac glass.
            emitWhiteNits = max(4.5, targetWhiteTotal - glassReflNits)

            // Smooth continuous EDR headroom ramp across 600..1600 lux (zero discontinuity at 1200 lux).
            let rawScale = emitWhiteNits / panelSdrNits
            let edrBlend = smoothstep(edge0: 600.0, edge1: 1600.0, x: lux)
            let maxAllowedScale = min(edrCap, 1.0 + (edrCap - 1.0) * edrBlend)
            luminanceScale = min(max(rawScale, 0.055), maxAllowedScale)
        } else {
            // Manual paper studio mode: Mac brightness keys control absolute nits; shader delivers
            // calibrated Carta/Kaleido surface reflectance, finite ink contrast, grain, and dither.
            regime = .manual
            glassReflNits = 0.0
            let manualScale = 0.78
            luminanceScale = manualScale
            emitWhiteNits = panelSdrNits * manualScale
            targetWhiteTotal = emitWhiteNits
            targetBlackTotal = emitWhiteNits / settings.contrastRatio
        }

        let actualEmitWhite = panelSdrNits * luminanceScale
        let totalEyeWhite = actualEmitWhite + glassReflNits
        // Compute black emission against ACTUAL eye white so configured Carta contrast (e.g. 20:1)
        // stays exact even when luminanceScale clamps at minScale (dark room) or edrCap (bright sun).
        let desiredEyeBlack = totalEyeWhite / settings.contrastRatio
        let actualEmitBlack = max(0.0, desiredEyeBlack - glassReflNits)
        let relBlackFloor = Float(min(max(actualEmitBlack / max(actualEmitWhite, 0.5), 0.0), 0.16))
        let totalEyeBlack = (actualEmitWhite * Double(relBlackFloor)) + glassReflNits
        let effectiveCR = totalEyeWhite / max(totalEyeBlack, 0.05)

        // Ambient White Ratio vs. physical Carta screen beside the Mac (~1.00 when locked in range).
        let wr = targetWhiteTotal / max(totalEyeWhite, 0.1)

        // Chromatic adaptation with True Tone double-adaptation guard + Peng/Luo incomplete D.
        let (adaptRGB, adaptD) = chromaticAdaptationRGB(
            ambient: ambient,
            adaptive: settings.adaptiveReflectance,
            regime: regime
        )

        // Combine substrate reflectance + chromatic adaptation, normalized to unit luminance Y=1
        // so `luminanceScale` controls absolute physical nits without drift.
        var combinedTint = SIMD3<Double>(
            substrate.x * adaptRGB.x,
            substrate.y * adaptRGB.y,
            substrate.z * adaptRGB.z
        )
        let lumY = max(0.2126 * combinedTint.x + 0.7152 * combinedTint.y + 0.0722 * combinedTint.z, 1e-4)
        combinedTint /= lumY

        let finalRGB = SIMD3<Float>(
            Float(combinedTint.x * luminanceScale),
            Float(combinedTint.y * luminanceScale),
            Float(combinedTint.z * luminanceScale)
        )

        // Calm matte archival bezel surround (0.56x linear -> ~0.77x perceptual) so simultaneous contrast
        // (CIECAM16 Bartleson-Breneman) makes the E Ink sheet read immediately as crisp matte white paper.
        let deskFactor: Float = 0.56
        let deskRGB = finalRGB * deskFactor
        let inkRGB = finalRGB * max(relBlackFloor, 0.025)

        // Desired built-in hardware linear brightness (600 nits nominal SDR max on Liquid Retina XDR).
        let desiredHW: Float?
        if settings.syncHardwareBacklight && settings.adaptiveReflectance && ambient.sensorLive && ambient.isBuiltInDisplay {
            let lin = Float(min(max(emitWhiteNits / 600.0, 0.02), 1.0))
            desiredHW = lin
        } else {
            desiredHW = nil
        }

        // Slightly firmer ink weight on Carta/Kaleido matching 300 PPI press ink without blurring curves.
        let gammaInv: Float = 1.0 / 1.32
        let contrastExp: Float = isKaleido ? 1.06 : 1.08

        return EInkRenderState(
            theme: theme,
            recolorMode: theme.recolorModeValue,
            paperColor: SIMD4<Float>(finalRGB.x, finalRGB.y, finalRGB.z, 1.0),
            inkColor: SIMD4<Float>(inkRGB.x, inkRGB.y, inkRGB.z, 1.0),
            deskClearColor: SIMD4<Float>(deskRGB.x, deskRGB.y, deskRGB.z, 1.0),
            deskTintScale: SIMD4<Float>(finalRGB.x, finalRGB.y, finalRGB.z, 1.0),
            einkTintScale: SIMD4<Float>(finalRGB.x, finalRGB.y, finalRGB.z, relBlackFloor),
            einkParams: SIMD4<Float>(
                Float(isKaleido ? settings.kaleidoChroma : 0.0),
                settings.photoDither16 ? 1.0 : 0.0,
                deskFactor,
                contrastExp
            ),
            einkGrain: Float(settings.paperGrain),
            gammaInv: gammaInv,
            targetWhiteNits: targetWhiteTotal,
            targetBlackNits: targetBlackTotal,
            glassReflectedNits: glassReflNits,
            effectiveContrast: effectiveCR,
            ambientWhiteRatio: wr,
            adaptationD: adaptD,
            luminanceScale: luminanceScale,
            regime: regime,
            desiredHardwareLinearBrightness: desiredHW
        )
    }

    /// Computes CIE 248:2022 CAT16 partial chromatic adaptation RGB gains.
    /// Guards against double adaptation when macOS True Tone is active, and clamps CCT >= 3400K
    /// (Xie et al. 2024 showed 2800K increases visual fatigue).
    static func chromaticAdaptationRGB(
        ambient: AmbientSnapshot,
        adaptive: Bool,
        regime: ReflectanceRegime
    ) -> (SIMD3<Double>, Double) {
        guard adaptive && ambient.sensorLive else {
            return (SIMD3<Double>(1.0, 1.0, 1.0), 0.0)
        }

        let cct = min(max(ambient.cctKelvin.isFinite ? ambient.cctKelvin : 5500.0, 3400.0), 7500.0)
        let lux = max(ambient.lux.isFinite ? ambient.lux : 250.0, 1.0)

        // Peng, Luo & Cao (2019) incomplete adaptation factor D(CCT, lux).
        let baseD = 1.0 - 0.72 * exp(-(cct - 2800.0) / 1450.0)
        let luxFactor = min(max(log(lux + 1.0) / log(501.0), 0.45), 1.10)
        let fullD = min(max(baseD * luxFactor, 0.18), 0.88)

        // True Tone already shifts the physical display white point toward the room illuminant.
        // Apply only a gentle residual (~15%) in Frontlight/dim mode so we never double-yellow.
        if ambient.trueToneEnabled {
            if regime == .frontlight {
                return (SIMD3<Double>(1.015, 1.000, 0.962), fullD * 0.15)
            }
            return (SIMD3<Double>(1.0, 1.0, 1.0), 0.0)
        }

        // Normalize sensor CIE XYZ to Y = 1 and clamp chromaticity (x, y) near natural illuminants
        // so colored reflections near the notch cannot produce unnatural green/magenta page tints.
        let sumXYZ = ambient.cieXYZ.x + ambient.cieXYZ.y + ambient.cieXYZ.z
        let dstXYZ: SIMD3<Double>
        if sumXYZ > 0.05 && ambient.cieXYZ.y > 0.01 {
            let rawX = ambient.cieXYZ.x / sumXYZ
            let rawY = ambient.cieXYZ.y / sumXYZ
            let cx = min(max(rawX, 0.285), 0.415)
            let cy = min(max(rawY, 0.295), 0.405)
            dstXYZ = SIMD3<Double>(cx / cy, 1.0, (1.0 - cx - cy) / cy)
        } else {
            dstXYZ = approxPlanckianXYZ(cct: cct)
        }

        // CAT16 von Kries transform from D65 reference white to ambient illuminant with incomplete D.
        let srcCone = m16 * d65XYZ
        let dstCone = m16 * dstXYZ
        let gainCone = SIMD3<Double>(
            fullD * (dstCone.x / max(srcCone.x, 1e-5)) + (1.0 - fullD),
            fullD * (dstCone.y / max(srcCone.y, 1e-5)) + (1.0 - fullD),
            fullD * (dstCone.z / max(srcCone.z, 1e-5)) + (1.0 - fullD)
        )

        // Transform D65 white through CAT16 and convert back to linear sRGB gains.
        let adaptedWhiteXYZ = m16Inv * (gainCone * srcCone)
        let rgb = xyzToLinearSRGB * adaptedWhiteXYZ
        let safeRGB = SIMD3<Double>(
            min(max(rgb.x, 0.72), 1.25),
            min(max(rgb.y, 0.78), 1.18),
            min(max(rgb.z, 0.58), 1.25)
        )
        return (safeRGB, fullD)
    }

    private static func approxPlanckianXYZ(cct: Double) -> SIMD3<Double> {
        // Kang et al. CIE daylight/Planckian approximation for 3000K..8000K.
        let t = min(max(cct, 3000.0), 8000.0)
        let x: Double
        if t <= 4000.0 {
            x = -0.2661239e9 / (t * t * t) - 0.2343589e6 / (t * t) + 0.8776956e3 / t + 0.179910
        } else {
            x = -3.0258469e9 / (t * t * t) + 2.1070379e6 / (t * t) + 0.2226347e3 / t + 0.240390
        }
        let y: Double
        if t <= 4000.0 {
            y = -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
        } else {
            y = 3.0817580 * x * x * x - 5.87338670 * x * x + 3.75112997 * x - 0.37001483
        }
        let safeY = max(y, 0.25)
        return SIMD3<Double>(x / safeY, 1.0, (1.0 - x - safeY) / safeY)
    }

    private static func smoothstep(edge0: Double, edge1: Double, x: Double) -> Double {
        let t = min(max((x - edge0) / max(edge1 - edge0, 1e-6), 0.0), 1.0)
        return t * t * (3.0 - 2.0 * t)
    }
}
