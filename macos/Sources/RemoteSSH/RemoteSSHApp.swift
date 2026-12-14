import AppKit
import RemoteSSHCore
import SwiftUI

@main
struct RemoteSSHApp: App {
    @State private var model = AppModel()

    init() {
        // Needed when launched as a bare SwiftPM executable (outside the .app bundle).
        NSApplication.shared.setActivationPolicy(.regular)
    }

    var body: some Scene {
        WindowGroup("RemoteSSH") {
            MainView()
                .environment(model)
                .tint(Theme.accent)
                .frame(minWidth: 960, minHeight: 640)
                .onAppear {
                    NSApplication.shared.activate(ignoringOtherApps: true)
                    Theme.Appearance.apply(UserDefaults.standard.string(forKey: Theme.Appearance.key))
                    Updater.shared.start()
                }
        }
        .commands { commands }

        Settings {
            SettingsView().environment(model).tint(Theme.accent)
        }

        Window("About RemoteSSH", id: AboutView.windowID) {
            AboutView()
        }
        .windowResizability(.contentSize)
        .defaultPosition(.center)
        .restorationBehavior(.disabled)
    }

    @CommandsBuilder
    private var commands: some Commands {
        CommandGroup(replacing: .appInfo) {
            AboutMenuButton()
        }
        CommandGroup(after: .appInfo) {
            CheckForUpdatesButton("Check for Updates…")
        }
        CommandGroup(after: .newItem) {
            Button("Site Manager…", systemImage: "square.stack.3d.up") { model.showSiteManager = true }
                .keyboardShortcut("s", modifiers: .command)
            Divider()
            Button("Import from RemoteSSH…", systemImage: "square.and.arrow.down") { model.importSites() }
                .keyboardShortcut("i", modifiers: [.command, .shift])
            Button("Export Sites…", systemImage: "square.and.arrow.up") { model.exportSites() }
                .keyboardShortcut("e", modifiers: [.command, .shift])
                .disabled(model.sites.isEmpty)
        }
        CommandMenu("Server") {
            Button("Reconnect", systemImage: "arrow.triangle.2.circlepath") { model.reconnect() }
                .keyboardShortcut("r", modifiers: .command)
                .disabled(model.currentSite == nil)
            Button("Disconnect", systemImage: "eject") { model.disconnect() }
                .keyboardShortcut("d", modifiers: .command)
                .disabled(model.connection != .connected)
            Divider()
            Button("Refresh", systemImage: "arrow.clockwise") { model.refreshRemote(); model.refreshLocal() }
                .keyboardShortcut("r", modifiers: [.command, .shift])
            Button("Custom Command…", systemImage: "terminal") { model.customCommand() }
                .disabled(model.connection != .connected || model.currentSite?.serverProtocol != .ftp)
        }
        CommandMenu("Transfer") {
            Button(model.transfers.processing ? "Pause Queue" : "Resume Queue",
                   systemImage: model.transfers.processing ? "pause.circle" : "play.circle") { model.transfers.toggleProcessing() }
                .keyboardShortcut("p", modifiers: .command)
            Button("Stop All Transfers", systemImage: "stop.circle") { model.transfers.stopAll() }
                .keyboardShortcut(".", modifiers: .command)
            Divider()
            Button("Clear Completed", systemImage: "checkmark.circle") { model.transfers.clearFinished() }
        }
        CommandGroup(after: .toolbar) {
            Toggle("Activity", isOn: Binding(get: { model.dockOpen && model.dockPanel == .activity }, set: { _ in model.showDock(.activity, toggle: true) }))
                .keyboardShortcut("l", modifiers: [.command, .shift])
            // Not ⌥⌘Q: that is the system's "Quit and Keep Windows".
            Toggle("Transfers", isOn: Binding(get: { model.dockOpen && model.dockPanel == .transfers }, set: { _ in model.showDock(.transfers, toggle: true) }))
                .keyboardShortcut("t", modifiers: [.command, .shift])
            Divider()
            Toggle("Show Hidden Files", isOn: Binding(get: { model.settings.showHiddenFiles }, set: { model.settings.showHiddenFiles = $0 }))
                .keyboardShortcut("h", modifiers: [.command, .shift])
            Toggle("Directory Comparison", isOn: Binding(get: { model.compareDirectories }, set: { model.compareDirectories = $0 }))
                .keyboardShortcut("c", modifiers: [.command, .shift])
            Toggle("Synchronized Browsing", isOn: Binding(get: { model.synchronizedBrowsing }, set: { _ in model.toggleSynchronizedBrowsing() }))
                .keyboardShortcut("y", modifiers: [.command, .shift])
                .disabled(model.connection != .connected)
            Toggle("Terminal", isOn: Binding(get: { model.showTerminal }, set: { model.showTerminalTab($0) }))
                .keyboardShortcut("`", modifiers: .control)
            Divider()
        }
    }
}
