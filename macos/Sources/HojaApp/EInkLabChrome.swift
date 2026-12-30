import SwiftUI

// ---------------------------------------------------------------------------
// Floating Graphite E Ink Paper Lab Popover (Top-Right under Utility Pill)
// ---------------------------------------------------------------------------

struct EInkLabPopoverView: View {
    @ObservedObject var vm: BoardViewModel
    var maxHeight: CGFloat = 560

    private var isEInk: Bool { vm.readingTheme.isEInk }
    private var isKaleido: Bool { vm.readingTheme == .einkKaleido }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            // Header
            HStack(spacing: 8) {
                Image(systemName: isKaleido ? "paintpalette" : "book.pages")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(isEInk ? ContactSheetStyle.accentOrange : ContactSheetStyle.textPrimary)

                Text("Paper & E Ink Lab")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(ContactSheetStyle.textPrimary)

                Spacer()

                Text(vm.einkState.regime.rawValue)
                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                    .foregroundStyle(isEInk ? ContactSheetStyle.accentOrange : ContactSheetStyle.textSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        Capsule()
                            .fill(isEInk ? ContactSheetStyle.accentOrange.opacity(0.18) : ContactSheetStyle.hoverFill)
                    )

                Button {
                    vm.showEInkLab = false
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .frame(width: 20, height: 20)
                        .background(ContactSheetStyle.hoverFill, in: Circle())
                }
                .buttonStyle(.plain)
                .help("Close (Esc / ⇧E)")
            }

            // 4-Way Theme Selector (Warm | Dark | Carta | Kaleido)
            HStack(spacing: 4) {
                ForEach(ReadingTheme.allCases, id: \.self) { mode in
                    let active = (vm.readingTheme == mode)
                    Button {
                        vm.setReadingTheme(mode)
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: mode.symbolName)
                                .font(.system(size: 10, weight: .medium))
                            Text(mode.shortLabel)
                                .font(.system(size: 11, weight: active ? .semibold : .medium))
                        }
                        .foregroundStyle(active ? Color.white : ContactSheetStyle.textSecondary)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 6)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(active ? ContactSheetStyle.accentOrange.opacity(0.88) : ContactSheetStyle.hoverFill)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(mode.displayName)
                }
            }

            // Live Physical ALS & Virtual Reflectance Telemetry Strip
            liveSensorStrip

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(height: 0.5)

            // Controls (scrollable on compact windows down to 720x480)
            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 9) {
                    toggleRow(
                        title: "Adaptive ALS Reflectance",
                        subtitle: "Closed-loop E·ρ/π − L_glass",
                        isOn: Binding(
                            get: { vm.einkSettings.adaptiveReflectance },
                            set: { val in vm.updateEInkSettings { $0.adaptiveReflectance = val } }
                        )
                    )

                    sliderRow(
                        title: "Virtual Frontlight",
                        valueText: String(format: "%.0f nits", vm.einkSettings.frontlightNits),
                        value: Binding(
                            get: { vm.einkSettings.frontlightNits },
                            set: { val in vm.updateEInkSettings { $0.frontlightNits = val } }
                        ),
                        range: 0...80,
                        step: 1
                    )
                    .opacity(vm.einkSettings.adaptiveReflectance ? 1.0 : 0.45)

                    sliderRow(
                        title: "Ink Contrast (Carta)",
                        valueText: String(format: "%.0f:1", vm.einkSettings.contrastRatio),
                        value: Binding(
                            get: { vm.einkSettings.contrastRatio },
                            set: { val in vm.updateEInkSettings { $0.contrastRatio = val } }
                        ),
                        range: 12...26,
                        step: 1
                    )

                    sliderRow(
                        title: "Page-Space Grain",
                        valueText: String(format: "%.0f%%", vm.einkSettings.paperGrain * 100),
                        value: Binding(
                            get: { vm.einkSettings.paperGrain },
                            set: { val in vm.updateEInkSettings { $0.paperGrain = val } }
                        ),
                        range: 0...1,
                        step: 0.05
                    )

                    if isKaleido {
                        sliderRow(
                            title: "Kaleido Pigment Chroma",
                            valueText: String(format: "%.0f%%", vm.einkSettings.kaleidoChroma * 100),
                            value: Binding(
                                get: { vm.einkSettings.kaleidoChroma },
                                set: { val in vm.updateEInkSettings { $0.kaleidoChroma = val } }
                            ),
                            range: 0.12...0.65,
                            step: 0.02
                        )
                    }

                    toggleRow(
                        title: "16-Level Photo Dither",
                        subtitle: "Blue-noise on smooth photos; text stays sharp",
                        isOn: Binding(
                            get: { vm.einkSettings.photoDither16 },
                            set: { val in vm.updateEInkSettings { $0.photoDither16 = val } }
                        )
                    )

                    // Glass Finish (Glossy vs Nano-Texture)
                    HStack(spacing: 8) {
                        Text("Display Glass")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(ContactSheetStyle.textPrimary)
                        Spacer()
                        HStack(spacing: 3) {
                            ForEach(PanelSurfaceFinish.allCases, id: \.self) { finish in
                                let selected = (vm.einkSettings.surfaceFinish == finish)
                                Button {
                                    vm.updateEInkSettings { $0.surfaceFinish = finish }
                                } label: {
                                    Text(finish.displayName)
                                        .font(.system(size: 10.5, weight: selected ? .semibold : .regular))
                                        .foregroundStyle(selected ? ContactSheetStyle.textPrimary : ContactSheetStyle.textSecondary)
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 3.5)
                                        .background(
                                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                                .fill(selected ? ContactSheetStyle.activeFill : Color.clear)
                                        )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(2)
                        .background(ContactSheetStyle.hoverFill, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    toggleRow(
                        title: "Sync Mac Backlight",
                        subtitle: vm.ambientSnapshot.hardwareSyncPausedByManualNudge
                            ? "Paused after manual brightness key (toggle to resume)"
                            : "Drives mini-LED to target nits (restores on exit)",
                        isOn: Binding(
                            get: { vm.einkSettings.syncHardwareBacklight },
                            set: { val in vm.setSyncHardwareBacklight(val) }
                        )
                    )
                }
            }
            .frame(maxHeight: max(140, maxHeight - 175))

            Rectangle()
                .fill(ContactSheetStyle.divider)
                .frame(height: 0.5)

            HStack {
                Text("E toggle · T cycle · ⇧E lab")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textTertiary)
                Spacer()
                Button("Reset") {
                    vm.resetEInkSettings()
                }
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(ContactSheetStyle.textSecondary)
                .buttonStyle(.plain)
            }
        }
        .padding(13)
        .frame(width: 312)
        .fixedSize(horizontal: false, vertical: true)
        .background(
            GeometryReader { g in
                Color.clear
                    .onAppear { vm.einkLabCardSize = g.size }
                    .onChange(of: g.size) { _, newSize in vm.einkLabCardSize = newSize }
            }
        )
        .background(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .fill(ContactSheetStyle.cardFill(dark: vm.darkMode))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(ContactSheetStyle.stroke(dark: vm.darkMode), lineWidth: 0.7)
        )
        .shadow(color: ContactSheetStyle.shadow(dark: vm.darkMode), radius: 26, y: 10)
    }

    private var liveSensorStrip: some View {
        let snap = vm.ambientSnapshot
        let st = vm.einkState
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Circle()
                    .fill(snap.sensorLive ? Color.green : Color.orange)
                    .frame(width: 6, height: 6)
                Text(snap.sensorLive
                     ? String(format: "%.0f lx · %.0f K", snap.lux, snap.cctKelvin)
                     : "ALS unavailable (manual)")
                    .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Spacer()
                if snap.trueToneEnabled {
                    Text("True Tone")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(ContactSheetStyle.textSecondary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1.5)
                        .background(ContactSheetStyle.hoverFill, in: Capsule())
                }
            }
            HStack(spacing: 8) {
                Text(String(format: "Paper %.1f nits", st.targetWhiteNits))
                Text(String(format: "Panel %.0f", snap.panelSdrWhiteNits))
                Text(String(format: "WR %.2f", st.ambientWhiteRatio))
                if snap.edrHeadroom > 1.05 {
                    Text(String(format: "EDR %.1fx", snap.edrHeadroom))
                        .foregroundStyle(ContactSheetStyle.accentOrange)
                }
            }
            .font(.system(size: 10, design: .monospaced))
            .foregroundStyle(ContactSheetStyle.textSecondary)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(Color.white.opacity(0.06))
        )
    }

    private func toggleRow(title: String, subtitle: String, isOn: Binding<Bool>) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Text(subtitle)
                    .font(.system(size: 9.8))
                    .foregroundStyle(ContactSheetStyle.textTertiary)
                    .lineLimit(1)
            }
            Spacer()
            Toggle("", isOn: isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.mini)
        }
    }

    private func sliderRow(
        title: String,
        valueText: String,
        value: Binding<Double>,
        range: ClosedRange<Double>,
        step: Double
    ) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(ContactSheetStyle.textPrimary)
                Spacer()
                Text(valueText)
                    .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(ContactSheetStyle.textSecondary)
            }
            Slider(value: value, in: range, step: step)
                .controlSize(.mini)
                .tint(ContactSheetStyle.accentOrange)
        }
    }
}
