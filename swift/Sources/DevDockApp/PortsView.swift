import AppKit
import SwiftUI
import DevDockBridge
import DevDockFFI

/// Every listening TCP port on the Mac: who holds it, and which compose service publishes it.
struct PortsView: View {
  let store: ProjectsStore
  @State private var filter = Filter.all
  @State private var search = ""

  enum Filter: String, CaseIterable, Identifiable {
    case all = "All", compose = "Compose", other = "Other processes"
    var id: Self { self }
  }

  var rows: [PortEntryInfo] {
    store.ports.filter { e in
      switch filter {
      case .all: true
      case .compose: e.project != nil
      case .other: e.project == nil
      }
    }.filter { e in
      search.isEmpty || "\(e.port) \(e.process ?? "") \(e.project ?? "") \(e.service ?? "")"
        .localizedCaseInsensitiveContains(search)
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        Picker("Show", selection: $filter) { ForEach(Filter.allCases) { Text($0.rawValue).tag($0) } }
          .pickerStyle(.segmented).fixedSize()
        Spacer()
        if let t = store.portsRefreshedAt {
          Text("Updated \(t.formatted(date: .omitted, time: .standard))").font(.caption).foregroundStyle(.secondary)
        }
      }
      Table(rows) {
        TableColumn("Port") { e in
          HStack(spacing: 4) {
            if e.conflict {
              Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).help(conflictText(e))
            }
            Text(String(e.port)).monospacedDigit()
          }
        }.width(min: 60, ideal: 70)
        TableColumn("Process") { e in
          Text(e.process.map { e.heldByRuntime ? "\($0) (container runtime)" : $0 } ?? "nothing listening")
            .foregroundStyle(e.process == nil ? .secondary : .primary)
        }
        TableColumn("PID") { e in Text(e.pid.map(String.init) ?? "").monospacedDigit() }.width(min: 50, ideal: 60)
        TableColumn("Project") { e in Text(e.project ?? "") }
        TableColumn("Service") { e in
          Text(e.service.map { s in e.containerPort.map { "\(s) :\($0)" } ?? s } ?? "")
        }
        TableColumn("Address") { e in Text(e.addresses.joined(separator: ", ")).foregroundStyle(.secondary) }
      }
      .contextMenu(forSelectionType: PortEntryInfo.ID.self) { ids in
        if let e = store.ports.first(where: { ids.contains($0.id) }) {
          Button("Open http://localhost:\(String(e.port))") { PortLink.open(e.port) }
          Button("Copy Port") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(String(e.port), forType: .string) }
          if let pid = e.pid {
            Button("Copy PID") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(String(pid), forType: .string) }
          }
        }
      }
      Text("Only your own processes are visible (no administrator access). UDP ports are not listed.")
        .font(.caption).foregroundStyle(.secondary)
    }
    .padding()
    .searchable(text: $search, prompt: "Port, process or project")
    .navigationTitle("Ports")
    .onAppear { store.portsViewerAppeared() }
    .onDisappear { store.portsViewerDisappeared() }
  }

  func conflictText(_ e: PortEntryInfo) -> String {
    let who = [e.project, e.service].compactMap { $0 }.joined(separator: "/")
    if let p = e.process { return "\(who) publishes \(e.port), but \(p) (pid \(e.pid.map(String.init) ?? "?")) holds it" }
    return "\(who) publishes \(e.port), but nothing listens on it"
  }
}

extension PortEntryInfo: Identifiable { public var id: UInt16 { port } }

enum PortLink {
  static func open(_ port: UInt16) {
    if let url = URL(string: "http://localhost:\(port)") { NSWorkspace.shared.open(url) }
  }
}

/// A container's published ports as small links that open http://localhost:<port>.
struct PortLinks: View {
  let container: ContainerInfo
  var body: some View {
    HStack(spacing: 6) {
      if container.ports.isEmpty { Text("–").foregroundStyle(.secondary) }
      ForEach(container.ports, id: \.hostPort) { b in
        Button(b.hostPort == b.containerPort ? "\(String(b.hostPort))" : "\(String(b.hostPort))→\(String(b.containerPort))") {
          PortLink.open(b.hostPort)
        }
        .buttonStyle(.link)
        .disabled(container.state != "running")
        .help("Open http://localhost:\(String(b.hostPort))")
      }
    }
    .monospacedDigit()
  }
}
