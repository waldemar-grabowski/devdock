import AppKit
import SwiftUI
import DevDockBridge
import DevDockFFI

/// Menu-bar label: a box and the number of running containers (dimmed when Docker is unreachable).
struct MenuBarLabel: View {
  let running: Int
  let connected: Bool
  var body: some View {
    let symbol = connected ? (running > 0 ? "shippingbox.fill" : "shippingbox") : "exclamationmark.triangle"
    if running > 0 {
      Label("\(running)", systemImage: symbol).labelStyle(.titleAndIcon)
    } else {
      Image(systemName: symbol)
    }
  }
}

struct MenuBarContent: View {
  let store: ProjectsStore
  @Environment(\.openWindow) private var openWindow
  @Environment(\.openSettings) private var openSettings

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      header
      Divider()
      ScrollView {
        VStack(alignment: .leading, spacing: 2) {
          if store.projects.isEmpty && store.idleRecents.isEmpty {
            Text(store.isConnected ? "No compose projects" : "Docker is not reachable")
              .foregroundStyle(.secondary).padding(8)
          }
          ForEach(store.projects, id: \.name) { p in
            MenuProjectRow(name: p.name, detail: detail(p),
                           running: p.running > 0, busy: store.busy.contains(p.name)) {
              if p.running > 0 {
                Button("Stop") { Task { await store.perform(.stop, on: p.name) } }
              } else {
                Button("Start") { Task { await store.perform(.start, on: p.name) } }
              }
            }
          }
          if !store.idleRecents.isEmpty {
            Text("Recent").font(.caption).foregroundStyle(.secondary).padding(.horizontal, 8).padding(.top, 6)
            ForEach(store.idleRecents) { r in
              MenuProjectRow(name: r.name, detail: "not running", running: false, busy: store.busy.contains(r.name)) {
                Button("Up") { Task { await store.up(path: r.path) } }
              }
            }
          }
        }
        .padding(6)
      }
      .frame(maxHeight: 360)
      if let err = store.lastError {
        Divider()
        HStack(alignment: .top) {
          Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
          Text(err).font(.caption).lineLimit(4).textSelection(.enabled)
          Spacer()
          Button { store.lastError = nil } label: { Image(systemName: "xmark") }.buttonStyle(.borderless)
        }
        .padding(8)
      }
      Divider()
      HStack {
        Button("Open DevDock") {
          openWindow(id: "main")
          NSApplication.shared.activate()
        }
        Button("Ports") {
          openWindow(id: "ports")
          NSApplication.shared.activate()
        }
        .help("Which process and project holds each port")
        Spacer()
        Button { openSettings(); NSApplication.shared.activate() } label: { Image(systemName: "gearshape") }
          .help("Settings")
        Button("Quit") { NSApplication.shared.terminate(nil) }
      }
      .padding(8)
    }
    .frame(width: 320)
    .onAppear { store.statsViewerAppeared() }
    .onDisappear { store.statsViewerDisappeared() }
  }

  func detail(_ p: ProjectInfo) -> String {
    var d = "\(p.running)/\(p.containers.count) running"
    let ports = ProjectsStore.publishedPorts(p)
    if !ports.isEmpty { d += " · :" + ports.map(String.init).joined(separator: " :") }
    if let u = store.usage(project: p) {
      d += " · \(ProjectsStore.formatCPU(u.cpuPercent)) CPU · \(ProjectsStore.formatBytes(u.memoryBytes))"
    }
    return d
  }

  var header: some View {
    HStack {
      Text("DevDock").font(.headline)
      if let t = store.totalUsage {
        Text("\(ProjectsStore.formatCPU(t.cpuPercent)) · \(ProjectsStore.formatBytes(t.memoryBytes))")
          .font(.caption).monospacedDigit().foregroundStyle(.secondary)
          .help("CPU (100% = one core) and memory of all running compose containers")
      }
      Spacer()
      switch store.connection {
      case .connected(_, let api): Text("API \(api)").font(.caption).foregroundStyle(.secondary)
      case .connecting: Text("Connecting…").font(.caption).foregroundStyle(.secondary)
      case .disconnected(_, let retry, let kind): Text(kind == .noRuntime ? "No runtime" : "Retry in \(max(1, retry / 1000)) s").font(.caption).foregroundStyle(.orange)
      }
    }
    .padding(8)
  }
}

struct MenuProjectRow<Actions: View>: View {
  let name: String
  let detail: String
  let running: Bool
  let busy: Bool
  @ViewBuilder let actions: () -> Actions
  var body: some View {
    HStack {
      Circle().fill(running ? Color.green : Color.secondary.opacity(0.5)).frame(width: 7, height: 7)
      VStack(alignment: .leading, spacing: 0) {
        Text(name).lineLimit(1)
        Text(detail).font(.caption2).foregroundStyle(.secondary)
      }
      Spacer()
      if busy { ProgressView().controlSize(.small) } else { actions().controlSize(.small) }
    }
    .padding(.horizontal, 6).padding(.vertical, 3)
  }
}

struct SettingsView: View {
  @AppStorage(Prefs.showDockIcon) private var showDockIcon = true
  @AppStorage(Prefs.showMenuBarIcon) private var showMenuBarIcon = true
  @AppStorage(Prefs.appearance) private var appearance = Appearance.system
  var body: some View {
    Form {
      Picker("Appearance", selection: $appearance) {
        ForEach(Appearance.allCases) { Text($0.label).tag($0) }
      }
      .pickerStyle(.segmented)
      Toggle("Show DevDock in the Dock", isOn: $showDockIcon)
        .disabled(!showMenuBarIcon)  // never hide both: the app would be unreachable
      Toggle("Show menu bar icon", isOn: $showMenuBarIcon)
        .disabled(!showDockIcon)
      Text("Closing the window keeps DevDock running in the menu bar.")
        .font(.caption).foregroundStyle(.secondary)
    }
    .padding(20)
    .frame(width: 380)
    .onChange(of: showDockIcon) { _, show in Prefs.applyDockIcon(show) }
    .onChange(of: appearance) { _, a in a.apply() }
  }
}
