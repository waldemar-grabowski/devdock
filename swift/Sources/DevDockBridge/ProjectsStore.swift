import AppKit
import Foundation
import Observation
import DevDockFFI

/// Main-actor state for the UI: connection, compose projects, in-flight actions.
/// Rust pushes full snapshots; the store keeps the latest and never diffs.
@MainActor @Observable
public final class ProjectsStore {
  public enum Action: Sendable { case start, stop, restart }

  public private(set) var connection: ConnectionState = .connecting
  public private(set) var projects: [ProjectInfo] = []
  public private(set) var busy: Set<String> = []
  public var lastError: String?

  /// Compose files opened in DevDock, most recent first (persisted).
  public private(set) var recents: [RecentProject] = []

  /// The Rust engine this store drives (views use it for one-off flows like cleanup).
  public let engine: DevDockEngine
  private let defaults: UserDefaults
  private var subscription: Subscription?
  private var pump: Task<Void, Never>?
  static let recentsKey = "recentComposeFiles"
  public static let recentsLimit = 10

  public init(engine: DevDockEngine = DevDockEngine(), defaults: UserDefaults = .standard) {
    self.engine = engine
    self.defaults = defaults
    if let data = defaults.data(forKey: Self.recentsKey),
       let r = try? JSONDecoder().decode([RecentProject].self, from: data) { recents = r }
  }

  /// The compose file most recently brought up with `up(path:)`; the window selects it.
  public private(set) var lastOpened: RecentProject?

  public var isConnected: Bool { if case .connected = connection { true } else { false } }

  /// DD-036: why the runtime is unavailable, when it is.
  public var failureKind: FailureKindInfo? { if case .disconnected(_, _, let k) = connection { k } else { nil } }

  /// F4: nil when `docker compose` is usable; otherwise why compose features are disabled.
  public private(set) var composeIssue: String?
  public private(set) var composeVersion: String?
  public func checkCompose() async {
    let engine = self.engine
    do { composeVersion = try await engine.composeSupport(); composeIssue = nil }
    catch { composeVersion = nil; composeIssue = Self.describe(error) }
  }

  /// F5: a recent whose compose file is gone is broken (not removed: the user may restore it).
  public func recentIssue(_ r: RecentProject) -> String? {
    FileManager.default.fileExists(atPath: r.path) ? nil : "compose file missing: \(r.path)"
  }

  /// Running containers across all projects (menu-bar badge).
  public var runningContainers: Int { projects.reduce(0) { $0 + Int($1.running) } }

  /// Recent compose files whose project has no containers right now (never up, or `down`).
  public var idleRecents: [RecentProject] {
    let live = Set(projects.map(\.name))
    return recents.filter { !live.contains($0.name) }
  }

  /// `compose up -d` for a compose file or a folder with one; remembers it in `recents`.
  /// Returns false and sets `lastError` on failure.
  @discardableResult
  public func up(path: String) async -> Bool {
    if let issue = composeIssue { lastError = issue; return false }
    let engine = self.engine
    do {
      let info = try await withRustCancellation { try await engine.inspectComposeFile(path: path, cancel: $0) }
      guard !busy.contains(info.name) else { return false }  // already being brought up or down
      busy.insert(info.name); defer { busy.remove(info.name) }
      remember(RecentProject(name: info.name, path: info.path))
      _ = try await withRustCancellation { try await engine.composeUp(path: info.path, cancel: $0) }
      lastOpened = RecentProject(name: info.name, path: info.path)
      return true
    } catch FfiError.Cancelled {
      return false
    } catch {
      lastError = Self.describe(error); return false
    }
  }

  /// `compose down`: removes the project's containers and networks; volumes are kept.
  public func down(project: String) async {
    busy.insert(project); defer { busy.remove(project) }
    let engine = self.engine
    do {
      try await withRustCancellation { try await engine.composeDown(name: project, cancel: $0) }
    } catch FfiError.Cancelled {
    } catch {
      lastError = Self.describe(error)
    }
  }

  /// User-facing text for an FFI error (no Swift enum dump).
  public static func describe(_ error: any Error) -> String {
    switch error {
    case FfiError.Docker(let m): return m
    case FfiError.Failure(_, let m): return m
    case FfiError.Internal(let m): return "Internal error: \(m)"
    case FfiError.Cancelled: return "Cancelled"
    default: return error.localizedDescription
    }
  }

  public func forget(_ recent: RecentProject) {
    recents.removeAll { $0 == recent }
    save()
  }

  func remember(_ r: RecentProject) {
    recents.removeAll { $0.path == r.path || $0.name == r.name }
    recents.insert(r, at: 0)
    if recents.count > Self.recentsLimit { recents.removeLast(recents.count - Self.recentsLimit) }
    save()
  }

  private func save() {
    if let data = try? JSONEncoder().encode(recents) { defaults.set(data, forKey: Self.recentsKey) }
  }

  public var isWatching: Bool { subscription != nil }

  // MARK: Reconciliation (DD-080)

  /// When the project list was last confirmed against the runtime (any relist, changed or not).
  public private(set) var lastSyncedAt: Date?
  /// Changes found by a drift check or wake resync that no event announced.
  public private(set) var driftCount = 0
  public private(set) var lastResyncSource: String?
  /// The list is from before the connection dropped: show it, but marked as possibly out of date.
  public var isStale: Bool { !isConnected && lastSyncedAt != nil }
  private var wakeObserver: NSObjectProtocol?

  /// Relist now (also reconnects at once if the connection died).
  public func resyncNow() { try? engine.resyncNow() }

  /// Starts the Rust watcher (reconnects and resyncs on its own). Idempotent.
  public func startWatching() {
    guard subscription == nil else { return }
    Task { await checkCompose() }
    // Snapshots are full state, so dropping all but the newest under load is safe.
    let (stream, cont) = AsyncStream<WatchEvent>.makeStream(bufferingPolicy: .bufferingNewest(32))
    do {
      subscription = try engine.watchProjects(listener: WatchListener(cont))
    } catch {
      lastError = Self.describe(error); cont.finish(); return
    }
    wakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
      forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [engine] _ in try? engine.resyncNow() }
    pump = Task { [weak self] in
      for await e in stream {
        guard let self else { return }
        switch e {
        case .connection(let c): self.connection = c
        case .projects(let p): self.projects = p
        case .resync(let source, let drift):
          self.lastSyncedAt = Date()
          if drift { self.driftCount += 1 }
          self.lastResyncSource = source
        }
      }
    }
  }

  public func stopWatching() {
    if let o = wakeObserver { NSWorkspace.shared.notificationCenter.removeObserver(o); wakeObserver = nil }
    try? subscription?.cancel()
    subscription = nil
    pump?.cancel(); pump = nil
    stopStats()
  }

  // MARK: Resource usage

  /// Latest CPU/memory per running container id. Empty until the first sample (about one interval).
  public private(set) var usage: [String: ContainerUsage] = [:]
  private var statsSubscription: Subscription?
  private var statsPump: Task<Void, Never>?

  public var isSamplingStats: Bool { statsSubscription != nil }

  /// Views that show usage call these on appear/disappear; sampling runs while at least one is visible.
  private var statsViewers = 0
  public func statsViewerAppeared() { statsViewers += 1; if statsViewers == 1 { startStats() } }
  public func statsViewerDisappeared() { statsViewers = max(0, statsViewers - 1); if statsViewers == 0 { stopStats() } }

  /// Samples usage every `intervalMs`. Separate from `startWatching` so the app can sample
  /// only while someone is looking (a window or the menu is open). Idempotent.
  public func startStats(intervalMs: UInt32 = 2000) {
    guard statsSubscription == nil else { return }
    let (stream, cont) = AsyncStream<[ContainerUsage]>.makeStream(bufferingPolicy: .bufferingNewest(1))
    do {
      statsSubscription = try engine.watchStats(intervalMs: intervalMs, listener: StatsStreamListener(cont))
    } catch {
      lastError = Self.describe(error); cont.finish(); return
    }
    statsPump = Task { [weak self] in
      for await batch in stream {
        guard let self else { return }
        self.usage = Dictionary(batch.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
      }
    }
  }

  public func stopStats() {
    try? statsSubscription?.cancel(); statsSubscription = nil
    statsPump?.cancel(); statsPump = nil
    usage = [:]
  }

  /// Sum over a project's running containers, nil when nothing was sampled for it.
  public func usage(project: ProjectInfo) -> (cpuPercent: Double, memoryBytes: UInt64)? {
    let us = project.containers.compactMap { usage[$0.id] }
    guard !us.isEmpty else { return nil }
    return (us.reduce(0) { $0 + $1.cpuPercent }, us.reduce(0) { $0 + $1.memoryBytes })
  }

  /// Sum over every running compose container.
  public var totalUsage: (cpuPercent: Double, memoryBytes: UInt64)? {
    guard !usage.isEmpty else { return nil }
    return (usage.values.reduce(0) { $0 + $1.cpuPercent }, usage.values.reduce(0) { $0 + $1.memoryBytes })
  }

  public static func formatCPU(_ p: Double) -> String { p < 10 ? String(format: "%.1f%%", p) : String(format: "%.0f%%", p) }
  public static func formatBytes(_ b: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: b), countStyle: .memory)
  }

  // MARK: Disk usage

  /// Last disk-usage scan (read-only), nil before the first one.
  public private(set) var disk: DiskReportInfo?
  public private(set) var diskScannedAt: Date?
  private var diskTask: Task<Void, Never>?
  public var isScanningDisk: Bool { diskTask != nil }

  /// Scans disk usage per project. A scan already running is kept, not restarted.
  public func scanDisk() {
    guard diskTask == nil else { return }
    let engine = self.engine
    let scan = UUID(); diskScan = scan
    diskTask = Task { [weak self] in
      do {
        let r = try await withRustCancellation { try await engine.diskUsage(cancel: $0) }
        self?.disk = r; self?.diskScannedAt = Date()
      } catch FfiError.Cancelled {
      } catch is CancellationError {
      } catch {
        self?.lastError = Self.describe(error)
      }
      if self?.diskScan == scan { self?.diskTask = nil }
    }
  }
  private var diskScan: UUID?

  /// Cancels a running scan; the previous result stays.
  public func cancelDiskScan() { diskTask?.cancel(); diskTask = nil }

  /// Waits for the running scan (tests).
  public func waitForDiskScan() async { await diskTask?.value }

  // MARK: Ports

  /// Listening TCP ports on the Mac, attributed to compose services where they publish them.
  public private(set) var ports: [PortEntryInfo] = []
  public private(set) var portsRefreshedAt: Date?
  private var portsTask: Task<Void, Never>?
  private var portsViewers = 0

  /// The Ports window counts itself in and out; ports refresh every `interval` while it is open.
  public func portsViewerAppeared(interval: Duration = .seconds(3)) {
    portsViewers += 1
    guard portsViewers == 1 else { return }
    portsTask = Task { [weak self] in
      while !Task.isCancelled {
        await self?.refreshPorts()
        try? await Task.sleep(for: interval)
      }
    }
  }
  public func portsViewerDisappeared() {
    portsViewers = max(0, portsViewers - 1)
    if portsViewers == 0 { portsTask?.cancel(); portsTask = nil }
  }
  public var isRefreshingPorts: Bool { portsTask != nil }

  /// One `lsof` + container list. Errors go to `lastError`.
  public func refreshPorts() async {
    let engine = self.engine
    do {
      ports = try await withRustCancellation { try await engine.listPorts(cancel: $0) }
      portsRefreshedAt = Date()
    } catch FfiError.Cancelled {
    } catch {
      lastError = Self.describe(error)
    }
  }

  /// Published host ports of a project's containers, sorted (from the live project list).
  public static func publishedPorts(_ project: ProjectInfo) -> [UInt16] {
    Array(Set(project.containers.flatMap { $0.ports.map(\.hostPort) })).sorted()
  }

  /// Text for a container's published ports: "8080→80, 5432".
  public static func formatPorts(_ c: ContainerInfo) -> String {
    c.ports.map { $0.hostPort == $0.containerPort ? "\($0.hostPort)" : "\($0.hostPort)→\($0.containerPort)" }
      .joined(separator: ", ")
  }

  /// Container ids with an action in flight.
  public private(set) var busyContainers: Set<String> = []

  /// Start, stop or restart one container (by id).
  public func perform(_ action: Action, container id: String) async {
    guard !busyContainers.contains(id) else { return }
    busyContainers.insert(id); defer { busyContainers.remove(id) }
    let engine = self.engine
    do {
      try await withRustCancellation { token in
        switch action {
        case .start: try await engine.startContainer(id: id, cancel: token)
        case .stop: try await engine.stopContainer(id: id, cancel: token)
        case .restart: try await engine.restartContainer(id: id, cancel: token)
        }
      }
    } catch FfiError.Cancelled {
    } catch {
      lastError = Self.describe(error)
    }
  }

  /// Opens Terminal with an interactive shell in the container (bash if present, else sh).
  /// Writes a one-off `.command` file and hands it to the system, so no Automation permission is needed.
  public func openShell(container id: String, name: String) {
    do {
      let cmd = try engine.shellCommand(containerId: id)
      let dir = FileManager.default.temporaryDirectory.appendingPathComponent("DevDockShells", isDirectory: true)
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
      let safe = name.filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
      let file = dir.appendingPathComponent("\(safe.isEmpty ? "container" : safe).command")
      try "#!/bin/sh\nclear\necho \"DevDock: shell in \(safe)\"\nexec \(cmd)\n".write(to: file, atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: file.path)
      lastShellFile = file
      if !Self.openInTerminal(file) { lastError = "Could not open Terminal for \(file.path)" }
    } catch {
      lastError = Self.describe(error)
    }
  }

  /// The last `.command` file written by `openShell` (tests read it).
  public private(set) var lastShellFile: URL?
  /// Replaced in tests so no Terminal window opens.
  public static var openInTerminal: @MainActor (URL) -> Bool = { NSWorkspace.shared.open($0) }

  public func perform(_ action: Action, on project: String) async {
    busy.insert(project); defer { busy.remove(project) }
    let engine = self.engine
    do {
      try await withRustCancellation { token in
        switch action {
        case .start: try await engine.startProject(name: project, cancel: token)
        case .stop: try await engine.stopProject(name: project, cancel: token)
        case .restart: try await engine.restartProject(name: project, cancel: token)
        }
      }
    } catch FfiError.Cancelled {
    } catch {
      lastError = Self.describe(error)
    }
  }
}

public struct RecentProject: Codable, Hashable, Sendable, Identifiable {
  public let name: String
  /// Absolute path of the compose file.
  public let path: String
  public var id: String { path }
  public init(name: String, path: String) { self.name = name; self.path = path }
}

enum WatchEvent: Sendable { case connection(ConnectionState), projects([ProjectInfo]), resync(source: String, drift: Bool) }

final class WatchListener: ProjectsListener {
  let continuation: AsyncStream<WatchEvent>.Continuation
  init(_ c: AsyncStream<WatchEvent>.Continuation) { continuation = c }
  func onConnection(state: ConnectionState) { continuation.yield(.connection(state)) }
  func onProjects(projects: [ProjectInfo]) { continuation.yield(.projects(projects)) }
  func onResync(source: String, changed: Bool, drift: Bool) { continuation.yield(.resync(source: source, drift: drift)) }
}

final class StatsStreamListener: StatsListener {
  let continuation: AsyncStream<[ContainerUsage]>.Continuation
  init(_ c: AsyncStream<[ContainerUsage]>.Continuation) { continuation = c }
  func onStats(usage: [ContainerUsage]) { continuation.yield(usage) }
}

/// Follows one container's logs; keeps the last `limit` lines (100k by default).
/// Rust sends batches (DD-078); if the main actor falls behind, whole batches are dropped and
/// counted in `droppedLines` instead of silently lost.
@MainActor @Observable
public final class LogTail {
  public private(set) var lines: [String] = []
  public private(set) var ended: String??  // nil = running, .some(nil) = clean end, .some(msg) = error
  public let limit: Int
  /// Lines lost because the UI could not keep up (shown to the user).
  public private(set) var droppedLines = 0
  /// Lines that fell off the front because of `limit`.
  public private(set) var trimmedLines = 0
  /// Case-insensitive filter; empty shows everything.
  public var search = ""
  private var subscription: Subscription?
  private var pump: Task<Void, Never>?

  public init(limit: Int = 100_000) { self.limit = limit }

  public private(set) var containerId: String?
  /// Where the stream got to (F6): resuming continues after it, without gaps or repeats.
  public private(set) var position: (ts: String, count: UInt32)?

  /// Lines matching `search` (all lines when it is empty).
  public var visibleLines: [String] {
    search.isEmpty ? lines : lines.filter { $0.localizedCaseInsensitiveContains(search) }
  }

  public func text(of ls: [String]) -> String { ls.joined(separator: "\n") }

  /// Starts following `containerId`. With `keepLines` (resuming the same container after its
  /// stream ended or dropped, F6) old lines stay and the stream continues from `position`.
  public func follow(containerId: String, engine: DevDockEngine, tail: UInt32 = 200, keepLines: Bool = false) {
    stop()
    if !keepLines || self.containerId != containerId { lines = []; droppedLines = 0; trimmedLines = 0; position = nil }
    let resume = position
    ended = nil
    self.containerId = containerId
    let (stream, cont) = AsyncStream<LogEvent>.makeStream(bufferingPolicy: .unbounded)
    let listener = LogStreamListener(cont)
    do {
      subscription = try engine.followLogs(containerId: containerId, tail: resume == nil ? tail : 0,
                                           resumeTs: resume?.ts, resumeCount: resume?.count ?? 0, listener: listener)
    }
    catch { ended = .some("\(error)"); return }
    pump = Task { [weak self] in
      for await e in stream {
        guard let self else { return }
        var consumed = 0
        switch e {
        case .lines(let ls): self.append(ls); consumed = ls.count
        case .position(let ts, let n): self.position = (ts, n)
        case .end(let err): self.ended = .some(err)
        }
        self.droppedLines += listener.consumed(consumed)
      }
    }
  }

  /// Appends, trimming in chunks (10% slack) so a full buffer does not shift 100k items per batch.
  func append(_ ls: [String]) {
    lines.append(contentsOf: ls)
    if lines.count > limit + limit / 10 {
      let n = lines.count - limit
      lines.removeFirst(n); trimmedLines += n
    }
  }

  public func stop() {
    try? subscription?.cancel(); subscription = nil
    pump?.cancel(); pump = nil
  }

  /// Stops and forgets everything (the container is gone or deselected).
  public func clear() { stop(); lines = []; ended = nil; containerId = nil; droppedLines = 0; trimmedLines = 0; position = nil }
}

enum LogEvent: Sendable { case lines([String]), position(String, UInt32), end(String?) }

/// Backpressure: at most `maxQueuedLines` lines wait for the main actor; beyond that a batch is
/// dropped and counted, so memory stays bounded however fast a container logs.
final class LogStreamListener: LogListener, @unchecked Sendable {
  let continuation: AsyncStream<LogEvent>.Continuation
  static let maxQueuedLines = 200_000
  private let lock = NSLock()
  private var queued = 0
  private var dropped = 0
  init(_ c: AsyncStream<LogEvent>.Continuation) { continuation = c }
  func onLines(lines: [String]) {
    lock.lock()
    if queued + lines.count > Self.maxQueuedLines { dropped += lines.count; lock.unlock(); return }
    queued += lines.count
    lock.unlock()
    continuation.yield(.lines(lines))
  }
  func onPosition(ts: String, sameTsCount: UInt32) { continuation.yield(.position(ts, sameTsCount)) }
  func onEnd(error: String?) { continuation.yield(.end(error)); continuation.finish() }
  /// Called by the consumer after each event with the lines it handled; returns new drops.
  func consumed(_ n: Int) -> Int {
    lock.lock(); defer { lock.unlock() }
    queued = max(0, queued - n)
    let d = dropped; dropped = 0; return d
  }
}
