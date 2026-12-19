import AppKit
import SwiftUI
import UniformTypeIdentifiers
import DevDockBridge
import DevDockFFI

@main
struct DevDockApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
  @State private var store: ProjectsStore
  @AppStorage(Prefs.showMenuBarIcon) private var showMenuBarIcon = true
  private let engine = DevDockEngine()

  init() {
    // The store lives as long as the app (window and menu bar share it) and watches from launch,
    // so the menu bar is live even when the window was never opened.
    let store = ProjectsStore()
    store.startWatching()
    _store = State(initialValue: store)
  }

  var body: some Scene {
    // A single window: opening a folder or compose file must not spawn another window
    // (each would handle the open and run `compose up` twice).
    Window("DevDock", id: "main") {
      ProjectsView(store: store, engine: engine)
        .frame(minWidth: 900, minHeight: 600)
        .onAppear { delegate.onOpen = { url in Task { await store.up(path: url.path) } } }
    }
    .defaultSize(width: 1280, height: 820)
    Window("Ports", id: "ports") {
      PortsView(store: store).frame(minWidth: 640, minHeight: 320)
    }
    .keyboardShortcut("p", modifiers: [.command, .shift])
    Window("Disk Usage", id: "disk") {
      DiskView(store: store).frame(minWidth: 640, minHeight: 360)
    }
    MenuBarExtra(isInserted: $showMenuBarIcon) {
      MenuBarContent(store: store)
    } label: {
      MenuBarLabel(running: store.runningContainers, connected: store.isConnected)
        // The window may never open in menu-bar mode, so the label wires up "Open With" too.
        .onAppear { delegate.onOpen = { url in Task { await store.up(path: url.path) } } }
    }
    .menuBarExtraStyle(.window)
    Settings { SettingsView() }
  }
}

enum Prefs {
  static let showMenuBarIcon = "showMenuBarIcon"
  static let showDockIcon = "showDockIcon"
  static let appearance = "appearance"

  /// Hiding the Dock icon makes DevDock a menu-bar app (`.accessory`).
  @MainActor static func applyDockIcon(_ show: Bool) {
    guard Bundle.main.bundleIdentifier != nil else { return }  // bare `swift run` stays regular
    NSApplication.shared.setActivationPolicy(show ? .regular : .accessory)
  }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
  /// Set by the app once the store exists; opens that arrive earlier are queued.
  @MainActor var onOpen: ((URL) -> Void)? {
    didSet { if let onOpen { pending.forEach(onOpen); pending = [] } }
  }
  @MainActor private var pending: [URL] = []

  /// Finder "Open With", drag onto the Dock icon, or `open -a DevDock <folder|compose.yaml>`.
  @MainActor func application(_ application: NSApplication, open urls: [URL]) {
    for url in urls where url.isFileURL {
      if let onOpen { onOpen(url) } else { pending.append(url) }
    }
  }

  /// Closing the window keeps DevDock running in the menu bar.
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

  @MainActor func applicationDidFinishLaunching(_ notification: Notification) {
    (Appearance(rawValue: UserDefaults.standard.string(forKey: Prefs.appearance) ?? "") ?? .system).apply()
    Prefs.applyDockIcon(UserDefaults.standard.object(forKey: Prefs.showDockIcon) as? Bool ?? true)
    // A bare SwiftPM executable (`swift run`) has no bundle and starts as a background app.
    if Bundle.main.bundleIdentifier == nil {
      NSApplication.shared.setActivationPolicy(.regular)
      NSApplication.shared.activate()
    }
  }
}

struct ProjectsView: View {
  let store: ProjectsStore
  let engine: DevDockEngine
  @State private var selection: String?
  @State private var container: String?
  @State private var logs = LogTail()
  @State private var history = UsageHistory()
  @State private var importing = false
  @Environment(\.openWindow) private var openWindow

  /// Sidebar tags: a project name, or "recent:<path>" for an idle recent compose file.
  static func recentTag(_ r: RecentProject) -> String { "recent:" + r.path }

  var body: some View {
    split
      .tint(Theme.accent)
      .onAppear { store.statsViewerAppeared() }
      .onDisappear { store.statsViewerDisappeared() }
  }

  var split: some View {
    NavigationSplitView {
      List(selection: $selection) {
        Section("Projects") {
          ForEach(store.projects, id: \.name) { p in
            ProjectRow(project: p, busy: store.busy.contains(p.name)).tag(p.name)
              .help(p.broken ?? "")
          }
        }
        if !store.idleRecents.isEmpty {
          Section("Recent") {
            ForEach(store.idleRecents) { r in
              RecentRow(recent: r, busy: store.busy.contains(r.name), issue: store.recentIssue(r))
                .tag(Self.recentTag(r))
                .contextMenu {
                  Button("Up") { up(r.path) }
                  Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: r.path)]) }
                  Divider()
                  Button("Remove from Recent") { store.forget(r) }
                }
            }
          }
        }
      }
      .navigationTitle("Projects")
      .listStyle(.sidebar)
      .navigationSplitViewColumnWidth(min: 220, ideal: 250)
      .opacity(store.isStale ? 0.55 : 1)
      .safeAreaInset(edge: .bottom) { MachineCard(store: store) }
      .overlay {
        if store.projects.isEmpty, case .disconnected(let reason, _, let kind) = store.connection, kind == .noRuntime || kind == .permissionDenied {
          RuntimeOnboarding(kind: kind, reason: reason)
        } else if store.projects.isEmpty, store.idleRecents.isEmpty, case .connected = store.connection {
          ContentUnavailableView("No compose projects", systemImage: "shippingbox",
                                 description: Text("Open a compose file or folder, or drop one here."))
        }
      }
    } detail: {
      if let p = store.projects.first(where: { $0.name == selection }) {
        ProjectDetail(project: p, store: store, history: history, container: $container, logs: logs)
      } else if let r = store.idleRecents.first(where: { Self.recentTag($0) == selection }) {
        RecentDetail(recent: r, busy: store.busy.contains(r.name), up: { up(r.path) }, forget: { store.forget(r) })
      } else {
        ContentUnavailableView("Select a project", systemImage: "sidebar.left",
                               description: Text("Pick one on the left, or drop a compose file here to start it."))
          .frame(maxWidth: .infinity, maxHeight: .infinity).background(Theme.canvas)
      }
    }
    .toolbar {
      ToolbarItem {
        Button { openWindow(id: "disk") } label: { Label("Disk Usage", systemImage: "internaldrive") }
          .help("Disk used by each project's containers, images and volumes")
      }
      ToolbarItem {
        Button { openWindow(id: "ports") } label: { Label("Ports", systemImage: "network") }
          .help("Which process and project holds each port on this Mac (⇧⌘P)")
      }
      ToolbarItem {
        Button { importing = true } label: { Label("Open Compose File…", systemImage: "plus") }
          .help(store.composeIssue ?? "Open a compose file or a folder with one, and run docker compose up")
          .disabled(store.composeIssue != nil)
      }
    }
    .fileImporter(isPresented: $importing, allowedContentTypes: [.folder, .yaml]) { result in
      if case .success(let url) = result { up(url.path) }
    }
    .onChange(of: store.lastOpened) { _, r in if let r { selection = r.name } }
    .dropDestination(for: URL.self) { urls, _ in
      guard let url = urls.first, url.isFileURL else { return false }
      up(url.path); return true
    }
    .onChange(of: container) { _, id in
      if let id { logs.follow(containerId: id, engine: engine) } else { logs.clear() }
    }
    .onChange(of: store.projects) { _, projects in
      guard let id = container else { return }
      guard let c = projects.lazy.flatMap(\.containers).first(where: { $0.id == id }) else {
        container = nil  // removed (compose down): drop its stale logs
        return
      }
      // A restart ends the log stream; resume once the same container runs again.
      if c.state == "running", logs.ended != nil, logs.containerId == id {
        logs.follow(containerId: id, engine: engine, tail: 0, keepLines: true)
      }
    }
    .onChange(of: selection) { _, _ in container = nil }
    .onChange(of: store.usage) { _, _ in history.record(store) }
    .task {
      // DEVDOCK_SELECT=project[/service] preselects a project (used for README screenshots).
      guard let pick = ProcessInfo.processInfo.environment["DEVDOCK_SELECT"] else { return }
      let parts = pick.split(separator: "/").map(String.init)
      for _ in 0..<50 where selection == nil {
        if let p = store.projects.first(where: { $0.name == parts[0] }) {
          selection = p.name
          try? await Task.sleep(for: .milliseconds(300))
          if parts.count > 1 { container = p.containers.first { $0.service == parts[1] }?.id }
        }
        try? await Task.sleep(for: .milliseconds(200))
      }
    }
    .onChange(of: store.projects.map(\.name)) { _, names in
      // A recent that just came up moves from "Recent" to "Projects": keep it selected.
      if let sel = selection, sel.hasPrefix("recent:"),
         let r = store.recents.first(where: { Self.recentTag($0) == sel }), names.contains(r.name) {
        selection = r.name
      } else if let sel = selection, !sel.hasPrefix("recent:"), !names.contains(sel),
                let r = store.recents.first(where: { $0.name == sel }) {
        selection = Self.recentTag(r)  // went down: follow it into "Recent"
      }
    }
    .alert("Docker error", isPresented: Binding(get: { store.lastError != nil }, set: { if !$0 { store.lastError = nil } })) {
      Button("OK") { store.lastError = nil }
    } message: { Text(store.lastError ?? "") }
  }
}

extension ProjectsView {
  func up(_ path: String) {
    Task { await store.up(path: path) }  // selection follows via store.lastOpened
  }
}

/// Start/Stop/Restart and Open Shell for one container, as buttons or menu items.
struct ContainerActions: View {
  enum Style { case buttons, menu }
  let container: ContainerInfo
  let store: ProjectsStore
  let style: Style

  var body: some View {
    let busy = store.busyContainers.contains(container.id)
    let running = container.state == "running"
    if style == .buttons, busy { ProgressView().controlSize(.small) }
    Group {
      if running {
        Button("Stop") { act(.stop) }
        Button("Restart") { act(.restart) }
        Button("Open Shell") { store.openShell(container: container.id, name: container.name) }
          .help("Opens Terminal with docker exec into \(container.name)")
      } else {
        Button("Start") { act(.start) }
      }
    }
    .disabled(busy)
    .controlSize(.small)
  }

  func act(_ a: ProjectsStore.Action) { Task { await store.perform(a, container: container.id) } }
}

struct ConnectionBadge: View {
  let state: ConnectionState
  var body: some View {
    HStack(spacing: 6) {
      switch state {
      case .connecting: ProgressView().controlSize(.mini); Text("Connecting…")
      case .connected(let socket, let api):
        Circle().fill(Theme.running).frame(width: 7, height: 7)
        Text("Runtime connected").foregroundStyle(Theme.ink).help("\(socket), API \(api)")
      case .disconnected(let reason, let retry, let kind):
        Circle().fill(Theme.partial).frame(width: 7, height: 7)
        Text("\(Self.title(kind)) · retry in \(retry / 1000 == 0 ? "<1" : String(retry / 1000)) s").help(reason)
      }
    }
    .font(.system(size: 12, weight: .medium))
  }
}

extension ConnectionBadge {
  static func title(_ k: FailureKindInfo) -> String {
    switch k {
    case .noRuntime: "No runtime"
    case .permissionDenied: "Permission denied"
    case .unreachable: "Runtime disconnected"
    default: "Disconnected"
    }
  }
}

/// F1/F3: shown instead of the project list when there is no usable runtime.
struct RuntimeOnboarding: View {
  let kind: FailureKindInfo
  let reason: String
  var body: some View {
    switch kind {
    case .noRuntime:
      ContentUnavailableView {
        Label("No container runtime found", systemImage: "shippingbox")
      } description: {
        Text("DevDock needs Docker Desktop, OrbStack or Colima running on this Mac. Install one and start it; DevDock connects on its own. A custom socket works through DOCKER_HOST.")
      } actions: {
        Link("Get Docker Desktop", destination: URL(string: "https://www.docker.com/products/docker-desktop/")!)
        Link("Get OrbStack", destination: URL(string: "https://orbstack.dev")!)
      }
    case .permissionDenied:
      ContentUnavailableView("Can't open the Docker socket", systemImage: "lock.fill", description: Text(reason))
    default:
      EmptyView()
    }
  }
}

extension ContainerInfo: Identifiable {}
