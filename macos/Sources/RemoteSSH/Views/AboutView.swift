import AppKit
import SwiftUI

/// About RemoteSSH: brand panel, then Support, Project and Legal, then the copyright (global About design,
/// 2026-12-14). Shown in its own window; the license texts are bundled by scripts/build-app.sh so they work offline.
struct AboutView: View {
    static let windowID = "about"
    static let repository = URL(string: "https://github.com/Fahed-Alhammadi/RemoteSSH")!
    static let website = URL(string: "https://fahed-alhammadi.github.io/RemoteSSH/")!

    /// Version number only (no build number), read from the bundle at runtime.
    static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    enum Page: Hashable { case license, notices }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    BrandPanel()
                    AboutSection(title: "Support") {
                        AboutRow(symbol: "book", title: "Help and documentation", link: URL(string: "\(Self.repository.absoluteString)#readme")!)
                        AboutRow(symbol: "bubble.left", title: "Send feedback", link: Self.repository.appending(path: "issues"))
                    }
                    AboutSection(title: "Project") {
                        AboutRow(symbol: "globe", title: "Official website", link: Self.website)
                        AboutRow(symbol: "chevron.left.forwardslash.chevron.right", title: "Source code", link: Self.repository)
                        AboutRow(symbol: "megaphone", title: "What's new", link: Self.repository.appending(path: "releases/tag/v\(Self.version)"))
                    }
                    AboutSection(title: "Legal") {
                        AboutRow(symbol: "hand.raised", title: "Privacy policy", link: Self.website.appending(path: "privacy.html"))
                        if Licenses.app != nil {
                            AboutRow(symbol: "building.columns", title: "Software license", detail: "MIT", page: .license)
                        }
                        if !Licenses.thirdParty.isEmpty {
                            AboutRow(symbol: "books.vertical", title: "Third-party licenses", page: .notices)
                        }
                    }
                    Text("© 2026 Fahed Alhammadi")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                .padding(20)
            }
            .navigationDestination(for: Page.self) { page in
                switch page {
                case .license: LicensePage(entries: [("", Licenses.app ?? "")], intro: nil).navigationTitle("Software license")
                case .notices:
                    LicensePage(entries: Licenses.thirdParty, intro: "RemoteSSH includes the following open-source software.")
                        .navigationTitle("Third-party licenses")
                }
            }
        }
        .frame(width: 460)
        .frame(minHeight: 740)
        .tint(Theme.accent)
    }
}

/// Opens the About window from the app menu.
struct AboutMenuButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("About RemoteSSH") {
            openWindow(id: AboutView.windowID)
            NSApp.activate(ignoringOtherApps: true)
        }
    }
}

/// The license texts that build-app.sh copies into Contents/Resources (absent when run as a bare SwiftPM binary,
/// in which case the rows are hidden rather than left dead).
enum Licenses {
    static let app: String? = Bundle.main.url(forResource: "LICENSE", withExtension: "txt").flatMap { try? String(contentsOf: $0, encoding: .utf8) }

    static let thirdParty: [(String, String)] = {
        guard let dir = Bundle.main.resourceURL?.appending(path: "Licenses"),
              let files = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else { return [] }
        return files.filter { $0.pathExtension == "txt" }
            .compactMap { url in (try? String(contentsOf: url, encoding: .utf8)).map { (url.deletingPathExtension().lastPathComponent, $0) } }
            .sorted { $0.0.localizedCaseInsensitiveCompare($1.0) == .orderedAscending }
    }()
}

private struct BrandPanel: View {
    @State private var copied = false
    @State private var resetTask: Task<Void, Never>?

    var body: some View {
        VStack(spacing: 4) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 72, height: 72)
                .padding(.bottom, 4)
                .accessibilityHidden(true)
            Text("RemoteSSH")
                .font(.system(size: 22, weight: .bold))
                .foregroundStyle(.white)
            Text("SFTP, FTP and FTPS file transfer")
                .font(.caption)
                .foregroundStyle(Theme.Brand.onBrandMuted)
            Button(action: copy) {
                Text(copied ? "Copied" : "Version \(AboutView.version)")
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Theme.Brand.ink)
                    .frame(minWidth: 80)
                    .padding(.horizontal, 12)
                    .frame(height: 24)
                    .background(Capsule().fill(Theme.Brand.light))
            }
            .buttonStyle(PressableStyle(scale: 0.96))
            .help("Copy version")
            .accessibilityLabel("Version \(AboutView.version)")
            .accessibilityHint("Copies the version number")
            .padding(.vertical, 6)
            Text("Developed by Fahed Alhammadi")
                .font(.caption)
                .foregroundStyle(Theme.Brand.onBrandMuted)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 16)
        .padding(.top, 20)
        .padding(.bottom, 18)
        .background {
            LinearGradient(stops: [.init(color: Theme.Brand.ink, location: 0), .init(color: Theme.Brand.ink2, location: 0.58),
                                   .init(color: Theme.Brand.blue.mix(with: Theme.Brand.ink2, by: 0.3), location: 1.3)],
                           startPoint: .topLeading, endPoint: .bottomTrailing)
                .overlay(alignment: .trailing) { HandoffMotif().offset(x: 24) }
        }
        .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(AboutView.version, forType: .string)
        copied = true
        AccessibilityNotification.Announcement("Version copied").post()
        resetTask?.cancel()
        resetTask = Task { try? await Task.sleep(for: .seconds(1.6)); if !Task.isCancelled { copied = false } }
    }
}

/// The icon's handoff chevron, large and faint behind the brand panel.
private struct HandoffMotif: View {
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        Canvas { context, size in
            let s = size.width / 100
            var path = Path()
            path.move(to: CGPoint(x: 30 * s, y: 18 * s)); path.addLine(to: CGPoint(x: 62 * s, y: 50 * s)); path.addLine(to: CGPoint(x: 30 * s, y: 82 * s))
            path.move(to: CGPoint(x: 58 * s, y: 4 * s)); path.addLine(to: CGPoint(x: 104 * s, y: 50 * s)); path.addLine(to: CGPoint(x: 58 * s, y: 96 * s))
            context.stroke(path, with: .color(.white), style: StrokeStyle(lineWidth: 9 * s, lineCap: .round, lineJoin: .round))
        }
        .frame(width: 200, height: 200)
        .opacity(contrast == .increased ? 0 : 0.04)
        .accessibilityHidden(true)
    }
}

private struct AboutSection<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.leading, 4)
                .accessibilityAddTraits(.isHeader)
            VStack(spacing: 0) {
                Group(subviews: content) { rows in
                    ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                        if index > 0 { Divider().padding(.leading, 40) }
                        row
                    }
                }
            }
            .background(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous).fill(.quinary))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous).strokeBorder(.separator))
        }
    }
}

/// A row: accent symbol, title, optional grey detail, then ↗ (opens the browser) or › (a page in the window).
private struct AboutRow: View {
    let symbol: String
    let title: String
    var detail: String?
    var link: URL?
    var page: AboutView.Page?
    @Environment(\.openURL) private var openURL
    @State private var hovering = false

    var body: some View {
        Group {
            if let page {
                NavigationLink(value: page) { label }
            } else {
                Button { if let link { openURL(link) } } label: { label }
                    .accessibilityHint("Opens in your browser")
            }
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }

    private var label: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .foregroundStyle(Theme.accent)
                .frame(width: 18)
                .accessibilityHidden(true)
            Text(title)
            Spacer(minLength: 8)
            if let detail { Text(detail).foregroundStyle(.secondary) }
            Image(systemName: link != nil ? "arrow.up.right" : "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 40)
        .contentShape(Rectangle())
        .background(hovering ? Color.primary.opacity(0.05) : .clear)
    }
}

/// License text with its hard line breaks joined, so it wraps to the window; blank lines stay paragraph breaks.
private struct LicensePage: View {
    let entries: [(String, String)]
    let intro: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                if let intro { Text(intro).foregroundStyle(.secondary) }
                ForEach(entries, id: \.0) { name, text in
                    VStack(alignment: .leading, spacing: 6) {
                        if !name.isEmpty { Text(name).font(.headline).accessibilityAddTraits(.isHeader) }
                        VStack(alignment: .leading, spacing: 8) {
                            ForEach(Array(Self.paragraphs(text).enumerated()), id: \.offset) { Text($0.element) }
                        }
                        .font(.callout)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .background(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous).fill(.quinary))
                    }
                }
            }
            .padding(20)
        }
    }

    static func paragraphs(_ text: String) -> [String] {
        text.replacingOccurrences(of: "\r\n", with: "\n")
            .split(separator: try! Regex(#"\n[ \t]*\n"#))
            .map { $0.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
            .filter { !$0.isEmpty }
    }
}
