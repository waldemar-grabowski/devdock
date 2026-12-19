import AppKit
import SwiftUI
import DevDockBridge
import DevDockFFI

/// The last few minutes of CPU and memory, per project and in total, sampled whenever the store
/// publishes new stats (every 2 s while a window shows them).
@Observable @MainActor final class UsageHistory {
  static let capacity = 90  // 3 minutes at 2 s
  private(set) var cpu: [String: [Double]] = [:]
  private(set) var mem: [String: [Double]] = [:]
  static let total = "\u{0}total"

  func record(_ store: ProjectsStore) {
    func push(_ key: String, _ c: Double, _ m: UInt64) {
      cpu[key, default: []].append(c); mem[key, default: []].append(Double(m))
      if cpu[key]!.count > Self.capacity { cpu[key]!.removeFirst(); mem[key]!.removeFirst() }
    }
    for p in store.projects { if let u = store.usage(project: p) { push(p.name, u.cpuPercent, u.memoryBytes) } }
    if let t = store.totalUsage { push(Self.total, t.cpuPercent, t.memoryBytes) }
  }
}

extension ProjectInfo {
  var runState: RunState {
    if broken != nil { return .broken }
    if running == 0 { return .stopped }
    return Int(running) == containers.count ? .running : .partial
  }
}

// MARK: Sidebar

struct ProjectRow: View {
  let project: ProjectInfo
  let busy: Bool
  var body: some View {
    HStack(spacing: 10) {
      StatusDot(state: busy ? .busy : project.runState)
      VStack(alignment: .leading, spacing: 1) {
        Text(project.name).font(.system(size: 13, weight: .medium)).lineLimit(1)
        Text(project.broken != nil ? "Compose file missing" : "\(project.running) of \(project.containers.count) running")
          .font(.system(size: 11)).foregroundStyle(project.broken != nil ? Theme.danger : Theme.inkSoft)
      }
      Spacer(minLength: 4)
      if busy { ProgressView().controlSize(.mini) }
    }
    .padding(.vertical, 3)
  }
}

struct RecentRow: View {
  let recent: RecentProject
  let busy: Bool
  var issue: String? = nil
  var body: some View {
    HStack(spacing: 10) {
      Circle().strokeBorder(Theme.idle, lineWidth: 1.5).frame(width: 7, height: 7)
      VStack(alignment: .leading, spacing: 1) {
        Text(recent.name).font(.system(size: 13)).foregroundStyle(Theme.inkSoft).lineLimit(1)
        if let issue { Text("Compose file missing").font(.system(size: 11)).foregroundStyle(Theme.danger).help(issue) }
      }
      Spacer(minLength: 4)
      if busy { ProgressView().controlSize(.mini) }
    }
    .padding(.vertical, 2)
  }
}

/// Bottom of the sidebar: this Mac, the runtime and what is running right now.
struct MachineCard: View {
  let store: ProjectsStore
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if store.isStale, let t = store.lastSyncedAt {
        Label("Showing state from \(t.formatted(date: .omitted, time: .shortened)). The runtime is disconnected.", systemImage: "clock.badge.exclamationmark")
          .font(.system(size: 11)).foregroundStyle(Theme.partial)
      }
      if let issue = store.composeIssue {
        Label(issue, systemImage: "puzzlepiece.extension").font(.system(size: 11)).foregroundStyle(Theme.partial)
      }
      HStack(alignment: .top, spacing: 10) {
        VStack(alignment: .leading, spacing: 3) {
          ConnectionBadge(state: store.connection)
          Text(summary).font(.system(size: 11)).monospacedDigit().foregroundStyle(Theme.inkSoft)
        }
        Spacer(minLength: 0)
        Button { store.resyncNow() } label: { Image(systemName: "arrow.clockwise") }
          .buttonStyle(.borderless).help("Refresh now")
      }
    }
    .padding(10)
    .background(Theme.panel, in: .rect(cornerRadius: 10))
    .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.hairline))
    .padding(10)
  }

  var summary: String {
    var s = "\(store.runningContainers) running"
    if let t = store.totalUsage { s += ", CPU \(ProjectsStore.formatCPU(t.cpuPercent)), \(ProjectsStore.formatBytes(t.memoryBytes))" }
    return s
  }
}

// MARK: Detail

struct ProjectDetail: View {
  let project: ProjectInfo
  let store: ProjectsStore
  let history: UsageHistory
  @Binding var container: String?
  let logs: LogTail
  @State private var confirmDown = false
  @State private var cleaning = false
  @State private var workspace: WorkspaceInfo?

  var body: some View {
    let busy = store.busy.contains(project.name)
    VStack(alignment: .leading, spacing: Theme.gap) {
      header(busy: busy)
      metrics
      containers
      LogView(logs: logs, container: project.containers.first { $0.id == container })
    }
    .padding(18)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    .background(Theme.canvas)
    .task(id: project.workingDir) {
      workspace = nil
      guard let dir = project.workingDir else { return }
      let engine = store.engine
      workspace = try? await withRustCancellation { try await engine.inspectWorkspace(dir: dir, cancel: $0) }
    }
  }

  func header(busy: Bool) -> some View {
    HStack(alignment: .top, spacing: 14) {
      ZStack {
        RoundedRectangle(cornerRadius: 11).fill(Theme.accentWash)
        Image(systemName: "shippingbox.fill").font(.system(size: 20)).foregroundStyle(Theme.accent)
      }
      .frame(width: 44, height: 44)
      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 10) {
          Text(project.name).font(.system(size: 22, weight: .bold)).foregroundStyle(Theme.ink)
            .lineLimit(1).truncationMode(.middle)
          StatusPill(state: busy ? .busy : project.runState)
        }
        HStack(spacing: 12) {
          if let wd = project.workingDir {
            Text(Self.abbreviate(wd)).textSelection(.enabled).help(wd)
          }
          if !project.configFiles.isEmpty {
            Label(project.configFiles.map { URL(fileURLWithPath: $0).lastPathComponent }.joined(separator: " + "), systemImage: "doc.text")
              .help(project.configFiles.joined(separator: "\n"))
          }
          if let w = workspace { WorkspaceLine(info: w) }
        }
        .font(.system(size: 12)).foregroundStyle(Theme.inkSoft).lineLimit(1)
      }
      Spacer(minLength: 12)
      HStack(spacing: 6) {
        Button { Task { await store.perform(.start, on: project.name) } } label: { Label("Start", systemImage: "play.fill") }
          .disabled(busy || Int(project.running) == project.containers.count)
        Button { Task { await store.perform(.stop, on: project.name) } } label: { Label("Stop", systemImage: "stop.fill") }
          .disabled(busy || project.running == 0)
        Button { Task { await store.perform(.restart, on: project.name) } } label: { Label("Restart", systemImage: "arrow.clockwise") }
          .disabled(busy)
        Menu {
          Button("Clean Up…") { cleaning = true }
            .help("Remove this project's stopped containers and what only they use, after a preview")
          if let wd = project.workingDir {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: wd)]) }
          }
          Divider()
          Button("Down…", role: .destructive) { confirmDown = true }
        } label: { Image(systemName: "ellipsis") }
          .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
          .padding(.horizontal, 8).frame(height: 26)
          .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.hairline))
          .disabled(busy)
      }
      .buttonStyle(.chrome).fixedSize()
      .sheet(isPresented: $cleaning) { CleanupView(model: CleanupModel(project: project.name, engine: store.engine)) }
      .confirmationDialog("Run docker compose down for \(project.name)?", isPresented: $confirmDown) {
        Button("Down", role: .destructive) { Task { await store.down(project: project.name) } }
      } message: {
        Text("Removes its containers and networks. Volumes are kept. It stays under Recent if you opened it in DevDock.")
      }
    }
  }

  var metrics: some View {
    let u = store.usage(project: project)
    let limit = project.containers.compactMap { store.usage[$0.id]?.memoryLimitBytes }.max()
    let ports = ProjectsStore.publishedPorts(project)
    return HStack(spacing: Theme.gap) {
      Metric(label: "Containers", value: "\(project.running) / \(project.containers.count)",
             footnote: project.running == 0 ? "None running" : "\(project.running) running",
             footColor: project.running == 0 ? Theme.inkSoft : Theme.running)
      Metric(label: "CPU", value: u.map { ProjectsStore.formatCPU($0.cpuPercent) } ?? "–",
             footnote: "Sum of all containers", series: history.cpu[project.name] ?? [], color: Theme.running)
      Metric(label: "Memory", value: u.map { ProjectsStore.formatBytes($0.memoryBytes) } ?? "–",
             footnote: limit.map { "Limit \(ProjectsStore.formatBytes($0))" },
             series: history.mem[project.name] ?? [], color: Theme.accent)
      Metric(label: "Published ports", value: "\(ports.count)",
             footnote: ports.isEmpty ? "None" : ports.prefix(4).map(String.init).joined(separator: ", ") + (ports.count > 4 ? "…" : ""))
    }
  }

  var containers: some View {
    Panel(title: "Containers", systemImage: "cube", count: project.containers.count) {
      VStack(spacing: 0) {
        ForEach(project.containers) { c in
          ContainerRow(container: c, usage: store.usage[c.id], selected: container == c.id, store: store)
            .contentShape(Rectangle())
            .onTapGesture { container = container == c.id ? nil : c.id }
            .contextMenu { ContainerActions(container: c, store: store, style: .menu) }
          if c.id != project.containers.last?.id { Divider().overlay(Theme.hairline).padding(.leading, 14) }
        }
      }
      .padding(.bottom, 6)
    }
  }

  static func abbreviate(_ path: String) -> String {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    return path.hasPrefix(home) ? "~" + path.dropFirst(home.count) : path
  }
}

struct ContainerRow: View {
  let container: ContainerInfo
  let usage: ContainerUsage?
  let selected: Bool
  let store: ProjectsStore
  @State private var hover = false

  var body: some View {
    let state = store.busyContainers.contains(container.id) ? RunState.busy : RunState.of(container: container.state)
    HStack(spacing: 12) {
      StatusDot(state: state)
      VStack(alignment: .leading, spacing: 1) {
        Text(container.service).font(.system(size: 13, weight: .medium)).foregroundStyle(Theme.ink)
        Text(container.name).font(.system(size: 11)).foregroundStyle(Theme.inkFaint).lineLimit(1)
      }
      .frame(minWidth: 120, maxWidth: .infinity, alignment: .leading)
        .layoutPriority(1)
      StatusPill(state: state, text: state == .busy ? nil : container.state.capitalized)
        .help(container.status)
        .frame(width: 100, alignment: .leading)
      figure("CPU", usage.map { ProjectsStore.formatCPU($0.cpuPercent) })
      figure("Memory", usage.map { ProjectsStore.formatBytes($0.memoryBytes) })
      VStack(alignment: .leading, spacing: 1) {
        Text("Ports").font(.system(size: 10)).foregroundStyle(Theme.inkFaint)
        PortLinks(container: container).font(.system(size: 12)).lineLimit(1)
      }
      .frame(width: 110, alignment: .leading)
      HStack(spacing: 4) { ContainerActions(container: container, store: store, style: .buttons) }
        .buttonStyle(.chrome).controlSize(.small).fixedSize()
        .opacity(hover || selected ? 1 : 0)
        .allowsHitTesting(hover || selected)
    }
    .padding(.horizontal, 14).padding(.vertical, 8)
    .background(selected ? Theme.accentWash : (hover ? Theme.panelRaised : .clear))
    .overlay(alignment: .leading) { if selected { Rectangle().fill(Theme.accent).frame(width: 2) } }
    .onHover { hover = $0 }
    .accessibilityElement(children: .contain)
    .accessibilityAddTraits(selected ? .isSelected : [])
  }

  func figure(_ label: String, _ value: String?) -> some View {
    VStack(alignment: .leading, spacing: 1) {
      Text(label).font(.system(size: 10)).foregroundStyle(Theme.inkFaint)
      Text(value ?? "–").font(.system(size: 12, weight: .medium)).monospacedDigit().foregroundStyle(Theme.ink)
    }
    .frame(width: 66, alignment: .leading)
  }
}

struct RecentDetail: View {
  let recent: RecentProject
  let busy: Bool
  let up: () -> Void
  let forget: () -> Void
  var body: some View {
    VStack(spacing: 16) {
      ZStack {
        RoundedRectangle(cornerRadius: 16).fill(Theme.idleWash)
        Image(systemName: "shippingbox").font(.system(size: 30)).foregroundStyle(Theme.inkSoft)
      }
      .frame(width: 72, height: 72)
      VStack(spacing: 4) {
        Text(recent.name).font(.system(size: 22, weight: .bold)).foregroundStyle(Theme.ink)
        Text(ProjectDetail.abbreviate(recent.path)).font(.system(size: 12)).foregroundStyle(Theme.inkSoft).textSelection(.enabled)
      }
      Text("Not running. Start it with docker compose up in its folder.")
        .font(.system(size: 13)).foregroundStyle(Theme.inkSoft)
      HStack(spacing: 8) {
        Button(action: up) { Label("Start project", systemImage: "play.fill") }
          .buttonStyle(.chromeProminent).keyboardShortcut(.defaultAction).disabled(busy)
        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: recent.path)]) }
          .buttonStyle(.chrome)
        Button("Remove from Recent", role: .destructive, action: forget).buttonStyle(.chrome)
      }
      if busy { ProgressView().controlSize(.small) }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(Theme.canvas)
  }
}

/// "main ↑2 ↓1, 3 changed, 1 untracked, Node and Rust"
struct WorkspaceLine: View {
  let info: WorkspaceInfo
  var body: some View {
    HStack(spacing: 10) {
      if let g = info.git {
        Label(g.branch ?? "detached", systemImage: "arrow.triangle.branch")
        if g.upstream != nil, g.ahead + g.behind > 0 { Text("↑\(g.ahead) ↓\(g.behind)").monospacedDigit() }
        if g.conflicts > 0 { Text("\(g.conflicts) conflicts").foregroundStyle(Theme.danger) }
        if g.changed > 0 { Text("\(g.changed) changed").foregroundStyle(Theme.partial) }
        if g.untracked > 0 { Text("\(g.untracked) untracked") }
      }
      if !info.manifests.isEmpty {
        Text(Array(NSOrderedSet(array: info.manifests.map(\.kind))).compactMap { $0 as? String }.joined(separator: ", "))
          .padding(.horizontal, 6).padding(.vertical, 1)
          .background(Theme.panelRaised, in: .capsule)
          .help(info.manifests.map(\.file).joined(separator: ", "))
      }
    }
  }
}

// MARK: Logs

struct LogView: View {
  @Bindable var logs: LogTail
  let container: ContainerInfo?
  @State private var follow = true

  var body: some View {
    let visible = logs.visibleLines
    Panel(title: container.map { "Logs · \($0.service)" } ?? "Logs", systemImage: "text.alignleft") {
      if container != nil {
        HStack(spacing: 8) {
          if logs.droppedLines > 0 {
            Label("\(logs.droppedLines) skipped", systemImage: "exclamationmark.triangle").foregroundStyle(Theme.partial)
              .help("The container logged faster than the window could show, so these lines were skipped")
          }
          Text(logs.search.isEmpty ? "\(logs.lines.count) lines" : "\(visible.count) of \(logs.lines.count)")
            .monospacedDigit().foregroundStyle(Theme.inkSoft).fixedSize()
            .help(logs.trimmedLines > 0 ? "Only the newest \(logs.limit) lines are kept" : "")
          TextField("Search logs", text: $logs.search).textFieldStyle(.roundedBorder).frame(width: 180)
          Toggle(isOn: $follow) { Image(systemName: "arrow.down.to.line") }
            .toggleStyle(.button).help("Keep scrolling to the newest line")
          Button { copy(visible) } label: { Image(systemName: "doc.on.doc") }
            .buttonStyle(.chrome).help(logs.search.isEmpty ? "Copy all lines" : "Copy matching lines")
        }
        .font(.system(size: 11)).controlSize(.small)
      }
    } content: {
      ScrollViewReader { proxy in
        ScrollView {
          LazyVStack(alignment: .leading, spacing: 1) {
            if container == nil {
              Text("Select a container above to follow its logs.").foregroundStyle(Color.white.opacity(0.45)).padding(.vertical, 4)
            }
            ForEach(visible.indices, id: \.self) { i in LogLine(text: visible[i]) }
            if case .some(let err) = logs.ended {
              Text(err.map { "Log stream stopped: \($0)" } ?? "Log stream ended").foregroundStyle(Color.white.opacity(0.45)).id("end")
            }
            Color.clear.frame(height: 1).id("bottom")
          }
          .font(.system(size: 11.5, design: .monospaced))
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(10)
        }
        .onChange(of: logs.lines.count) { _, _ in if follow { proxy.scrollTo("bottom", anchor: .bottom) } }
        .onChange(of: follow) { _, f in if f { proxy.scrollTo("bottom", anchor: .bottom) } }
      }
      .background(Theme.logWell, in: .rect(cornerRadius: 8))
      .environment(\.colorScheme, .dark)
      .padding([.horizontal, .bottom], 10)
      .frame(minHeight: 160, maxHeight: .infinity)
    }
  }

  func copy(_ ls: [String]) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(logs.text(of: ls), forType: .string)
  }
}

struct LogLine: View {
  let text: String
  var body: some View {
    let (ts, rest) = Self.split(text)
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      if let ts { Text(ts).foregroundStyle(Color.white.opacity(0.38)) }
      let level = LogLevel.of(rest[...])
      if let level { LevelBadge(level: level) }
      Text(level.map { Self.dropLevel(rest, $0) } ?? rest).foregroundStyle(Color.white.opacity(0.88)).textSelection(.enabled)
    }
  }

  /// "INFO  job done" → "job done" when the badge already says INFO.
  static func dropLevel(_ s: String, _ l: LogLevel) -> String {
    let t = s.drop { $0 == " " || $0 == "[" }
    for w in [l.rawValue, "WARNING", "FATAL", "NOTICE", "TRACE"] where t.uppercased().hasPrefix(w) {
      return String(t.dropFirst(w.count).drop { " ]:|-".contains($0) })
    }
    return s
  }

  /// A leading clock time ("10:24:31" or an ISO timestamp) is shown dimmed in its own column.
  static func split(_ s: String) -> (String?, String) {
    guard let space = s.firstIndex(of: " ") else { return (nil, s) }
    let head = s[..<space]
    let looksLikeTime = head.count >= 8 && head.count <= 35 && head.contains(":") && head.first?.isNumber == true
    guard looksLikeTime else { return (nil, s) }
    let short = head.count > 12 ? String(head.split(separator: "T").last?.prefix(12) ?? head) : String(head)
    return (short, String(s[s.index(after: space)...]))
  }
}
