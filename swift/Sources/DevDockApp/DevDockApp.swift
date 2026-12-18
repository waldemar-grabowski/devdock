import AppKit
import SwiftUI
import DevDockBridge
import DevDockFFI

@main
struct DevDockApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
  @State private var store = ProjectsStore()
  private let engine = DevDockEngine()

  var body: some Scene {
    WindowGroup("DevDock") {
      ProjectsView(store: store, engine: engine)
        .frame(minWidth: 760, minHeight: 440)
        .task { store.startWatching() }
    }
  }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
  func applicationDidFinishLaunching(_ notification: Notification) {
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

  var body: some View {
    NavigationSplitView {
      List(store.projects, id: \.name, selection: $selection) { p in
        ProjectRow(project: p, busy: store.busy.contains(p.name))
      }
      .navigationTitle("Projects")
      .safeAreaInset(edge: .bottom) { ConnectionBadge(state: store.connection).padding(8) }
      .overlay {
        if store.projects.isEmpty, case .connected = store.connection {
          ContentUnavailableView("No compose projects", systemImage: "shippingbox", description: Text("Run `docker compose up` in a project."))
        }
      }
    } detail: {
      if let p = store.projects.first(where: { $0.name == selection }) {
        ProjectDetail(project: p, store: store, container: $container, logs: logs)
      } else {
        ContentUnavailableView("Select a project", systemImage: "sidebar.left")
      }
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
    .alert("Docker error", isPresented: Binding(get: { store.lastError != nil }, set: { if !$0 { store.lastError = nil } })) {
      Button("OK") { store.lastError = nil }
    } message: { Text(store.lastError ?? "") }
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

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        VStack(alignment: .leading) {
          Text(project.name).font(.title2.bold())
          if let wd = project.workingDir { Text(wd).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
        }
        Spacer()
        let busy = store.busy.contains(project.name)
        Button("Start") { Task { await store.perform(.start, on: project.name) } }
          .disabled(busy || Int(project.running) == project.containers.count)
        Button("Stop") { Task { await store.perform(.stop, on: project.name) } }
          .disabled(busy || project.running == 0)
        Button("Restart") { Task { await store.perform(.restart, on: project.name) } }
          .disabled(busy)
      }
      Table(project.containers, selection: $container) {
        TableColumn("Service", value: \.service)
        TableColumn("Container", value: \.name)
        TableColumn("State", value: \.state)
        TableColumn("Status", value: \.status)
      }
      .frame(minHeight: 120, maxHeight: 200)
      LogView(logs: logs, hasSelection: container != nil)
    }
    .padding()
  }
}

struct LogView: View {
  let logs: LogTail
  let hasSelection: Bool
  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 0) {
          if !hasSelection { Text("Select a container to follow its logs.").foregroundStyle(.secondary) }
          ForEach(Array(logs.lines.enumerated()), id: \.offset) { i, l in
            Text(l).font(.system(.caption, design: .monospaced)).textSelection(.enabled).id(i)
          }
          if case .some(let err) = logs.ended {
            Text(err.map { "log stream error: \($0)" } ?? "log stream ended").font(.caption).foregroundStyle(.secondary).id("end")
          }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .onChange(of: logs.lines.count) { _, n in proxy.scrollTo(n - 1, anchor: .bottom) }
      .onChange(of: logs.ended == nil) { _, _ in proxy.scrollTo("end", anchor: .bottom) }
    }
    .padding(6)
    .background(.background.secondary, in: .rect(cornerRadius: 6))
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
      case .disconnected(let reason, let retry):
        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        Text("Retry in \(retry / 1000 == 0 ? "<1" : String(retry / 1000)) s").help(reason)
      }
      Spacer()
    }
    .font(.caption)
  }
}

extension ContainerInfo: Identifiable {}
