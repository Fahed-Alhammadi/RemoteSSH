import Combine
import Sparkle
import SwiftUI

/// App updates with Sparkle, the standard updater for Mac apps outside the App Store.
///
/// Sparkle reads the release feed (`SUFeedURL` in Info.plist: `appcast.xml` of the newest GitHub release), checks
/// once a day, shows its own update window with the release notes, and installs an update only when its EdDSA
/// signature matches `SUPublicEDKey` and it is signed by the same Developer ID. The release workflow signs the
/// download and writes the feed (`.github/workflows/release.yml`).
///
/// Both Info.plist keys are written by `scripts/build-app.sh`, so a bare `swift run` build has no updater.
@MainActor
final class Updater: ObservableObject {
    static let shared = Updater()

    /// The setting of the updater this one replaced (versions up to 1.0.15); carried over once, then removed.
    private static let legacyAutoCheckKey = "RemoteSSH.checkForUpdates"

    private let controller: SPUStandardUpdaterController?
    private var observers: Set<AnyCancellable> = []

    /// False while a check is running, and always for a build without the feed keys.
    @Published private(set) var canCheckForUpdates = false

    /// Whether this build can update itself (the packaged RemoteSSH.app).
    var isAvailable: Bool { controller != nil }

    private init() {
        let info = Bundle.main.infoDictionary ?? [:]
        guard info["SUFeedURL"] is String, info["SUPublicEDKey"] is String else {
            controller = nil
            return
        }
        controller = SPUStandardUpdaterController(startingUpdater: false, updaterDelegate: nil, userDriverDelegate: nil)
    }

    /// Starts the daily check. Called once the main window is on screen; later calls do nothing.
    func start() {
        guard let controller, observers.isEmpty else { return }
        let updater = controller.updater
        let defaults = UserDefaults.standard
        if let old = defaults.object(forKey: Self.legacyAutoCheckKey) as? Bool {
            if !old { updater.automaticallyChecksForUpdates = false }
            defaults.removeObject(forKey: Self.legacyAutoCheckKey)
        }
        updater.publisher(for: \.canCheckForUpdates)
            .receive(on: RunLoop.main)
            .sink { [weak self] in self?.canCheckForUpdates = $0 }
            .store(in: &observers)
        controller.startUpdater()
    }

    /// A check the user asked for: Sparkle reports the result either way.
    func checkForUpdates() {
        controller?.checkForUpdates(nil)
    }

    /// Sparkle keeps both settings itself (in the app's defaults); they are only written when the user changes them.
    var checksAutomatically: Bool {
        get { controller?.updater.automaticallyChecksForUpdates ?? false }
        set {
            objectWillChange.send()
            controller?.updater.automaticallyChecksForUpdates = newValue
        }
    }

    var downloadsAutomatically: Bool {
        get { controller?.updater.automaticallyDownloadsUpdates ?? false }
        set {
            objectWillChange.send()
            controller?.updater.automaticallyDownloadsUpdates = newValue
        }
    }
}

/// "Check for Updates…" for the app menu and Settings; disabled while a check is running.
struct CheckForUpdatesButton: View {
    @ObservedObject private var updater = Updater.shared
    private let title: String

    init(_ title: String) { self.title = title }

    var body: some View {
        Button(title, systemImage: "arrow.down.circle") { updater.checkForUpdates() }
            .disabled(!updater.canCheckForUpdates)
    }
}
