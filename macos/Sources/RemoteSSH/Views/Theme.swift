import AppKit
import SwiftUI

/// "Workbench" design tokens. Mirrors the CSS variables in electron/src/renderer/styles.css.
enum Theme {
    /// Muted professional blue: white text on it is 5.7:1 (light); light blue on dark surfaces 8.3:1.
    static let accent = adaptive(light: 0x2F5FD0, dark: 0x8AB4FF)
    static let accentSoft = adaptive(light: 0x2F5FD0, dark: 0x8AB4FF, alpha: 0.12)
    static let folder = adaptive(light: 0x3B82F6, dark: 0x60A5FA)
    static let success = adaptive(light: 0x15803D, dark: 0x4ADE80)
    static let warning = adaptive(light: 0xEA580C, dark: 0xFB923C)
    /// --c-yellow: comparison mark for files that exist only in one pane.
    static let caution = adaptive(light: 0xCA8A04, dark: 0xFACC15)
    static let danger = adaptive(light: 0xB91C1C, dark: 0xF87171)
    /// Text on a filled danger surface (white on the dark-mode red would be 2.8:1).
    static let onDanger = adaptive(light: 0xFFFFFF, dark: 0x0B1220)
    static let upload = adaptive(light: 0x2563EB, dark: 0x60A5FA)
    static let download = success

    /// Corner radii: --radius-sm / --radius / --radius-lg / --radius-xl.
    enum Radius {
        static let small: CGFloat = 4
        static let control: CGFloat = 6
        static let card: CGFloat = 10
        static let sheet: CGFloat = 12
    }

    /// Critically damped spring (damping ratio 1, response 0.35 s), as `--spring` in CSS. Nil under Reduce Motion,
    /// so callers fall back to an instant change.
    static func spring(reduceMotion: Bool) -> Animation? {
        reduceMotion ? nil : .spring(response: 0.35, dampingFraction: 1)
    }

    /// The terminal is always ink (the icon's ">_" surface), in both appearances. Mirrors the --term-* CSS variables.
    enum Terminal {
        static let background = rgb(0x0A1019)
        static let foreground = rgb(0xE6EDF3)
        static let cursor = rgb(0x8AB4FF)
        static let selection = rgb(0x8AB4FF, alpha: 0.3)
        /// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white, then the bright variants.
        static let ansi: [UInt32] = [
            0x484F58, 0xF87171, 0x4ADE80, 0xFACC15, 0x60A5FA, 0xA78BFA, 0x67C4DD, 0xC9D1D9,
            0x8D9AA9, 0xF87171, 0x4ADE80, 0xFACC15, 0x60A5FA, 0xA78BFA, 0x67C4DD, 0xF0F6FC,
        ]
    }

    /// The About brand panel: the icon's ink into the accent blue, in both appearances. Mirrors --brand-* in CSS.
    enum Brand {
        static let ink = Color(nsColor: rgb(0x0E1117))
        static let ink2 = Color(nsColor: rgb(0x1D2430))
        static let blue = Color(nsColor: rgb(0x2F5FD0))
        static let light = Color(nsColor: rgb(0x8AB4FF))
        static let onBrandMuted = Color.white.opacity(0.74)
    }

    /// Light, dark, or follow the system. Kept in UserDefaults (not AppSettings, whose synthesized
    /// Codable would drop older saved settings when a key is added).
    enum Appearance: String, CaseIterable, Identifiable {
        case system, light, dark
        static let key = "RemoteSSH.appearance"
        var id: String { rawValue }
        var title: String { rawValue.capitalized }

        static func apply(_ raw: String?) {
            switch Appearance(rawValue: raw ?? "") ?? .system {
            case .system: NSApp.appearance = nil
            case .light: NSApp.appearance = NSAppearance(named: .aqua)
            case .dark: NSApp.appearance = NSAppearance(named: .darkAqua)
            }
        }
    }

    static func rgb(_ hex: UInt32, alpha: CGFloat = 1) -> NSColor {
        NSColor(srgbRed: CGFloat(hex >> 16 & 0xff) / 255, green: CGFloat(hex >> 8 & 0xff) / 255,
                blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
    }

    static func adaptive(light: UInt32, dark: UInt32, alpha: CGFloat = 1) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            rgb(appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light, alpha: alpha)
        })
    }
}

/// Pane header title ("Local" / "Remote"): accent icon, semibold text.
struct PaneTitleStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 6) {
            configuration.icon.foregroundStyle(Theme.accent)
            configuration.title.fontWeight(.semibold)
        }
        .fixedSize()
    }
}

/// Press feedback that lands on mouse-down (shrink at once, spring back on release), as in the Electron app.
struct PressableStyle: ButtonStyle {
    var scale: CGFloat = 0.9
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1)
            .animation(configuration.isPressed ? .linear(duration: 0.06) : Theme.spring(reduceMotion: reduceMotion), value: configuration.isPressed)
    }
}

/// Connection state dot; always paired with a text label so state is not colour-only.
struct StatusDot: View {
    let color: Color
    var pulsing = false
    @State private var dim = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .background(Circle().fill(color.opacity(0.25)).frame(width: 14, height: 14))
            .opacity(dim ? 0.35 : 1)
            .accessibilityHidden(true)
            .onAppear {
                guard pulsing, !reduceMotion else { return }
                withAnimation(.easeInOut(duration: 0.6).repeatForever()) { dim = true }
            }
    }
}
