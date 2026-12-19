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
        .frame(minWidth: 760, minHeight: 440)
        .onAppear { delegate.onOpen = { url in Task { await store.up(path: url.path) } } }
    }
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
  @State private var importing = false
  @Environment(\.openWindow) private var openWindow

  /// Sidebar tags: a project name, or "recent:<path>" for an idle recent compose file.
  static func recentTag(_ r: RecentProject) -> String { "recent:" + r.path }

  var body: some View {
    split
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
      .opacity(store.isStale ? 0.55 : 1)
      .safeAreaInset(edge: .bottom) {
        VStack(alignment: .leading, spacing: 4) {
          if store.isStale, let t = store.lastSyncedAt {
            Label("Runtime disconnected. Showing state from \(t.formatted(date: .omitted, time: .shortened)); it may be out of date.", systemImage: "clock.badge.exclamationmark")
              .font(.caption).foregroundStyle(.orange)
          }
          if let issue = store.composeIssue {
            Label(issue, systemImage: "puzzlepiece.extension").font(.caption).foregroundStyle(.orange)
          }
          HStack {
            ConnectionBadge(state: store.connection)
            Button { store.resyncNow() } label: { Image(systemName: "arrow.clockwise") }
              .buttonStyle(.borderless).help("Refresh now")
          }
        }.padding(8)
      }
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
        ProjectDetail(project: p, store: store, container: $container, logs: logs)
      } else if let r = store.idleRecents.first(where: { Self.recentTag($0) == selection }) {
        RecentDetail(recent: r, busy: store.busy.contains(r.name), up: { up(r.path) }, forget: { store.forget(r) })
      } else {
        ContentUnavailableView("Select a project", systemImage: "sidebar.left")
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

struct RecentRow: View {
  let recent: RecentProject
  let busy: Bool
  var issue: String? = nil
  var body: some View {
    HStack {
      Circle().strokeBorder(.secondary).frame(width: 8, height: 8)
      VStack(alignment: .leading) {
        Text(recent.name).font(.headline)
        if let issue { Text("broken").font(.caption).foregroundStyle(.red).help(issue) }
        else { Text("not running").font(.caption).foregroundStyle(.secondary) }
      }
      Spacer()
      if busy { ProgressView().controlSize(.small) }
    }
  }
}

struct RecentDetail: View {
  let recent: RecentProject
  let busy: Bool
  let up: () -> Void
  let forget: () -> Void
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        VStack(alignment: .leading) {
          Text(recent.name).font(.title2.bold())
          Text(recent.path).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
        }
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        Button("Up", action: up).keyboardShortcut(.defaultAction).disabled(busy)
      }
      Text("No containers. **Up** runs `docker compose up -d` in the file's folder.")
        .foregroundStyle(.secondary)
      HStack {
        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: recent.path)]) }
        Button("Remove from Recent", role: .destructive, action: forget)
      }
      Spacer()
    }
    .padding()
  }
}

struct ProjectRow: View {
  let project: ProjectInfo
  let busy: Bool
  var body: some View {
    HStack {
      Circle().fill(color).frame(width: 8, height: 8)
      VStack(alignment: .leading) {
        Text(project.name).font(.headline)
        Text("\(project.running)/\(project.containers.count) running").font(.caption).foregroundStyle(.secondary)
        if project.broken != nil { Text("broken: compose file missing").font(.caption).foregroundStyle(.red) }
      }
      Spacer()
      if busy { ProgressView().controlSize(.small) }
    }
  }
  var color: Color {
    project.running == 0 ? .secondary : (Int(project.running) == project.containers.count ? .green : .orange)
  }
}

struct ProjectDetail: View {
  let project: ProjectInfo
  let store: ProjectsStore
  @Binding var container: String?
  let logs: LogTail
  @State private var confirmDown = false
  @State private var cleaning = false
  @State private var workspace: WorkspaceInfo?

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        VStack(alignment: .leading) {
          Text(project.name).font(.title2.bold())
          if let wd = project.workingDir { Text(wd).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
          if !project.configFiles.isEmpty {
            Text(project.configFiles.map { URL(fileURLWithPath: $0).lastPathComponent }.joined(separator: " + "))
              .font(.caption).foregroundStyle(.secondary)
              .help(project.configFiles.joined(separator: "\n"))
          }
          if let w = workspace { WorkspaceLine(info: w) }
        }
        Spacer()
        let busy = store.busy.contains(project.name)
        Button("Start") { Task { await store.perform(.start, on: project.name) } }
          .disabled(busy || Int(project.running) == project.containers.count)
        Button("Stop") { Task { await store.perform(.stop, on: project.name) } }
          .disabled(busy || project.running == 0)
        Button("Restart") { Task { await store.perform(.restart, on: project.name) } }
          .disabled(busy)
        Button("Clean Up…") { cleaning = true }
          .disabled(busy)
          .help("Remove this project's stopped containers and what only they use, after a preview")
          .sheet(isPresented: $cleaning) { CleanupView(model: CleanupModel(project: project.name, engine: store.engine)) }
        Button("Down…") { confirmDown = true }
          .disabled(busy)
          .confirmationDialog("Run docker compose down for \(project.name)?", isPresented: $confirmDown) {
            Button("Down", role: .destructive) { Task { await store.down(project: project.name) } }
          } message: {
            Text("Removes its containers and networks. Volumes are kept. It stays under Recent if you opened it in DevDock.")
          }
      }
      Table(project.containers, selection: $container) {
        TableColumn("Service", value: \.service)
        TableColumn("Container", value: \.name)
        TableColumn("State", value: \.state)
        TableColumn("Status", value: \.status)
        TableColumn("Ports") { c in PortLinks(container: c) }.width(min: 60, ideal: 90)
        TableColumn("CPU") { c in
          Text(store.usage[c.id].map { ProjectsStore.formatCPU($0.cpuPercent) } ?? "–").monospacedDigit()
        }.width(min: 50, ideal: 60)
        TableColumn("Memory") { c in
          Text(store.usage[c.id].map { ProjectsStore.formatBytes($0.memoryBytes) } ?? "–").monospacedDigit()
            .help(store.usage[c.id].map { "Limit \(ProjectsStore.formatBytes($0.memoryLimitBytes))" } ?? "")
        }.width(min: 60, ideal: 80)
      }
      .frame(minHeight: 120, maxHeight: 200)
      .contextMenu(forSelectionType: String.self) { ids in
        if let c = project.containers.first(where: { ids.contains($0.id) }) {
          ContainerActions(container: c, store: store, style: .menu)
        }
      }
      if let c = project.containers.first(where: { $0.id == container }) {
        HStack {
          Text(c.name).font(.subheadline.bold())
          Text(c.state).font(.caption).foregroundStyle(.secondary)
          Spacer()
          ContainerActions(container: c, store: store, style: .buttons)
        }
      }
      LogView(logs: logs, hasSelection: container != nil)
    }
    .padding()
    .task(id: project.workingDir) {
      workspace = nil
      guard let dir = project.workingDir else { return }
      let engine = store.engine
      workspace = try? await withRustCancellation { try await engine.inspectWorkspace(dir: dir, cancel: $0) }
    }
  }
}

/// "⎇ main ↑2 ↓1 · 3 changed · 1 untracked · Node, Rust"
struct WorkspaceLine: View {
  let info: WorkspaceInfo
  var body: some View {
    HStack(spacing: 6) {
      if let g = info.git {
        Label(g.branch ?? "detached", systemImage: "arrow.triangle.branch")
        if g.upstream != nil, g.ahead + g.behind > 0 { Text("↑\(g.ahead) ↓\(g.behind)").monospacedDigit() }
        if g.conflicts > 0 { Text("\(g.conflicts) conflicts").foregroundStyle(.red) }
        if g.changed > 0 { Text("\(g.changed) changed") }
        if g.untracked > 0 { Text("\(g.untracked) untracked") }
        if g.changed + g.untracked + g.conflicts == 0 { Text("clean") }
      }
      if !info.manifests.isEmpty {
        Text(Array(NSOrderedSet(array: info.manifests.map(\.kind))).compactMap { $0 as? String }.joined(separator: ", "))
          .help(info.manifests.map(\.file).joined(separator: ", "))
      }
    }
    .font(.caption).foregroundStyle(.secondary)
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

struct LogView: View {
  @Bindable var logs: LogTail
  let hasSelection: Bool
  @State private var follow = true

  var body: some View {
    let visible = logs.visibleLines
    VStack(alignment: .leading, spacing: 4) {
      if hasSelection {
        HStack(spacing: 8) {
          TextField("Search logs", text: $logs.search).textFieldStyle(.roundedBorder).frame(maxWidth: 240)
          Toggle("Follow", isOn: $follow).toggleStyle(.checkbox).help("Keep scrolling to the newest line")
          Button("Copy") { copy(visible) }
            .help(logs.search.isEmpty ? "Copy all lines" : "Copy matching lines")
          Spacer()
          Text(logs.search.isEmpty ? "\(logs.lines.count) lines" : "\(visible.count) of \(logs.lines.count)")
            .font(.caption).monospacedDigit().foregroundStyle(.secondary)
          if logs.droppedLines > 0 {
            Label("\(logs.droppedLines) dropped", systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
              .help("The container logged faster than the window could show; these lines were skipped")
          }
          if logs.trimmedLines > 0 {
            Text("oldest \(logs.trimmedLines) trimmed").font(.caption).foregroundStyle(.secondary)
              .help("Only the newest \(logs.limit) lines are kept")
          }
        }
        .controlSize(.small)
      }
      ScrollViewReader { proxy in
        ScrollView {
          LazyVStack(alignment: .leading, spacing: 0) {
            if !hasSelection { Text("Select a container to follow its logs.").foregroundStyle(.secondary) }
            ForEach(visible.indices, id: \.self) { i in
              Text(visible[i]).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
            }
            if case .some(let err) = logs.ended {
              Text(err.map { "log stream error: \($0)" } ?? "log stream ended").font(.caption).foregroundStyle(.secondary).id("end")
            }
            Color.clear.frame(height: 1).id("bottom")
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: logs.lines.count) { _, _ in if follow { proxy.scrollTo("bottom", anchor: .bottom) } }
        .onChange(of: follow) { _, f in if f { proxy.scrollTo("bottom", anchor: .bottom) } }
      }
      .padding(6)
      .background(.background.secondary, in: .rect(cornerRadius: 6))
    }
  }

  func copy(_ ls: [String]) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(logs.text(of: ls), forType: .string)
  }
}

struct ConnectionBadge: View {
  let state: ConnectionState
  var body: some View {
    HStack(spacing: 6) {
      switch state {
      case .connecting: ProgressView().controlSize(.mini); Text("Connecting…")
      case .connected(let socket, let api):
        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        Text("API \(api)").help(socket)
      case .disconnected(let reason, let retry, let kind):
        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        Text("\(Self.title(kind)) · retry in \(retry / 1000 == 0 ? "<1" : String(retry / 1000)) s").help(reason)
      }
      Spacer()
    }
    .font(.caption)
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
