import Foundation
import Testing
import DevDockFFI
import DevDockBridge

/// Needs Docker and `docker compose -f spikes/sample-compose/compose.yaml up -d`.
/// Run with DEVDOCK_LIVE=1 swift test --filter ProjectsStoreLive
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["DEVDOCK_LIVE"] == "1"))
@MainActor struct ProjectsStoreLiveTests {
  func waitFor(_ what: String, timeout: Duration = .seconds(20), _ cond: () -> Bool) async throws -> Duration {
    let start = ContinuousClock.now
    while !cond() {
      if ContinuousClock.now - start > timeout { Issue.record("timeout waiting for \(what)"); return timeout }
      try await Task.sleep(for: .milliseconds(10))
    }
    return ContinuousClock.now - start
  }

  func running(_ s: ProjectsStore) -> UInt32? { s.projects.first { $0.name == "sample-compose" }?.running }

  @Test func watchStopStartLogs() async throws {
    let engine = DevDockEngine()
    let store = ProjectsStore(engine: engine)
    store.startWatching()
    let t0 = try await waitFor("connected + snapshot") {
      if case .connected = store.connection { return running(store) == 1 } else { return false }
    }
    print("STORE: connected with snapshot after \(t0)")

    await store.perform(.stop, on: "sample-compose")
    #expect(store.lastError == nil)
    print("STORE: stop reflected \(try await waitFor("running == 0") { running(store) == 0 }) after the action returned")
    await store.perform(.start, on: "sample-compose")
    print("STORE: start reflected \(try await waitFor("running == 1") { running(store) == 1 }) after the action returned")

    await store.perform(.stop, on: "no-such-project-devdock")
    print("STORE: unknown project -> \(store.lastError ?? "no error")")
    #expect(store.lastError?.contains("no compose project named") == true)
    store.lastError = nil

    let id = try #require(store.projects.first { $0.name == "sample-compose" }?.containers.first?.id)
    let logs = LogTail()
    logs.follow(containerId: id, engine: engine, tail: 3)
    _ = try await waitFor("3 log lines") { logs.lines.count >= 3 }
    #expect(logs.lines.allSatisfy { $0 == "tick" })
    logs.stop()

    store.stopWatching()
    #expect(!store.isWatching)
  }

  @Test func upDownAndRecents() async throws {
    let suite = "devdock-test-\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("devdock-swift-up-\(ProcessInfo.processInfo.processIdentifier)")
    try? FileManager.default.removeItem(at: dir)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    try "services:\n  web:\n    image: busybox:1.36\n    command: [\"sleep\", \"3600\"]\n    init: true\n"
      .write(to: dir.appendingPathComponent("compose.yaml"), atomically: true, encoding: .utf8)
    let name = dir.lastPathComponent

    let store = ProjectsStore(engine: DevDockEngine(), defaults: defaults)
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("connected") { if case .connected = store.connection { return true } else { return false } }

    #expect(await store.up(path: dir.path))  // a folder, not the file
    #expect(store.recents.map(\.name) == [name])
    #expect(store.recents.first?.path.hasSuffix("/compose.yaml") == true)
    print("STORE: up reflected \(try await waitFor("running") { store.projects.first { $0.name == name }?.running == 1 })")
    #expect(store.idleRecents.isEmpty)
    #expect(store.lastOpened?.name == name)
    #expect(store.isConnected)
    #expect(store.runningContainers == store.projects.reduce(0) { $0 + Int($1.running) })
    #expect(store.runningContainers >= 1)

    await store.down(project: name)
    #expect(store.lastError == nil)
    print("STORE: down reflected \(try await waitFor("gone") { !store.projects.contains { $0.name == name } })")
    #expect(store.idleRecents.map(\.name) == [name])

    // persisted across launches
    let reloaded = ProjectsStore(engine: DevDockEngine(), defaults: defaults)
    #expect(reloaded.recents == store.recents)

    // errors surface, and a failed open is not remembered
    #expect(await store.up(path: "/nonexistent/devdock") == false)
    print("STORE: bad path -> \(store.lastError ?? "nil")")
    #expect(store.lastError?.contains("no compose file") == true)
    #expect(store.recents.count == 1)

    store.forget(store.recents[0])
    #expect(store.recents.isEmpty)
    try? FileManager.default.removeItem(at: dir)
  }

  @Test func containerActionsAndShell() async throws {
    let store = ProjectsStore(engine: DevDockEngine())
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("sample running") { running(store) == 1 }
    let c = try #require(store.projects.first { $0.name == "sample-compose" }?.containers.first)
    func state() -> String? { store.projects.flatMap(\.containers).first { $0.id == c.id }?.state }

    await store.perform(.stop, container: c.id)
    #expect(store.lastError == nil)
    print("STORE: container stop reflected \(try await waitFor("exited", timeout: .seconds(30)) { state() == "exited" })")
    await store.perform(.start, container: c.id)
    print("STORE: container start reflected \(try await waitFor("running") { state() == "running" })")
    await store.perform(.stop, container: "deadbeef")
    #expect(store.lastError?.contains("no compose container") == true)
    store.lastError = nil

    var opened: URL?
    let original = ProjectsStore.openInTerminal
    ProjectsStore.openInTerminal = { opened = $0; return true }
    defer { ProjectsStore.openInTerminal = original }
    store.openShell(container: c.id, name: c.name)
    let file = try #require(opened)
    let script = try String(contentsOf: file, encoding: .utf8)
    print("STORE: shell file \(file.lastPathComponent)")
    #expect(file.pathExtension == "command")
    #expect(script.contains("exec -it '\(c.id)'"))
    #expect(FileManager.default.isExecutableFile(atPath: file.path))
  }

  @Test func statsSampling() async throws {
    let store = ProjectsStore(engine: DevDockEngine())
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("sample running") { running(store) == 1 }
    let project = try #require(store.projects.first { $0.name == "sample-compose" })
    let id = try #require(project.containers.first?.id)
    store.startStats(intervalMs: 500)
    let t = try await waitFor("usage", timeout: .seconds(10)) { store.usage[id] != nil }
    let u = try #require(store.usage[id])
    print("STORE: first stats after \(t), cpu \(ProjectsStore.formatCPU(u.cpuPercent)) mem \(ProjectsStore.formatBytes(u.memoryBytes))")
    #expect(u.memoryBytes > 0 && u.memoryLimitBytes >= u.memoryBytes)
    #expect(store.usage(project: project) != nil)
    #expect(store.totalUsage != nil)
    store.stopStats()
    #expect(store.usage.isEmpty && !store.isSamplingStats)
  }

  /// Brings up spikes/ports-compose (publishes 18080) and takes it down again.
  @Test func portsAttribution() async throws {
    let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appendingPathComponent("../../../spikes/ports-compose").standardized.path
    let store = ProjectsStore(engine: DevDockEngine(), defaults: try #require(UserDefaults(suiteName: "devdock-ports-\(UUID())")))
    store.startWatching()
    defer { store.stopWatching() }
    #expect(await store.up(path: dir))
    // the first snapshot can come while the container is still being created (no ports yet)
    _ = try await waitFor("ports project running") { store.projects.contains { $0.name == "devdock-ports-test" && $0.running == 1 } }
    let p = try #require(store.projects.first { $0.name == "devdock-ports-test" })
    #expect(ProjectsStore.publishedPorts(p) == [18080])
    #expect(ProjectsStore.formatPorts(p.containers[0]) == "18080→80")

    store.portsViewerAppeared(interval: .milliseconds(300))
    #expect(store.isRefreshingPorts)
    _ = try await waitFor("18080 attributed") { store.ports.contains { $0.port == 18080 && $0.project == "devdock-ports-test" } }
    let e = try #require(store.ports.first { $0.port == 18080 })
    print("STORE: 18080 -> \(e.process ?? "-") pid \(e.pid.map(String.init) ?? "-"), \(store.ports.count) ports")
    #expect(e.heldByRuntime && !e.conflict && e.service == "web" && e.containerPort == 80)
    store.portsViewerDisappeared()
    #expect(!store.isRefreshingPorts)

    await store.down(project: "devdock-ports-test")
    #expect(store.lastError == nil)
  }

  @Test func diskUsageScanAndCancel() async throws {
    let store = ProjectsStore(engine: DevDockEngine(), defaults: try #require(UserDefaults(suiteName: "devdock-disk-\(UUID())")))
    store.scanDisk()
    #expect(store.isScanningDisk)
    store.cancelDiskScan()
    #expect(!store.isScanningDisk && store.disk == nil)
    store.scanDisk()
    await store.waitForDiskScan()
    let r = try #require(store.disk)
    print("STORE: disk \(r.projects.count) projects, images \(ProjectsStore.formatBytes(r.imagesTotalBytes))")
    #expect(r.imagesTotalBytes > 0 && !store.isScanningDisk && store.lastError == nil)
    #expect(r.projects.allSatisfy { $0.totalBytes == $0.containersBytes + $0.imagesExclusiveBytes + $0.volumesBytes })
  }

  /// spikes/cleanup-compose only: preview, refusal without typed volume, confirmed run, audit.
  @Test func cleanupPreviewConfirmResult() async throws {
    let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appendingPathComponent("../../../spikes/cleanup-compose").standardized.path
    let engine = DevDockEngine()
    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("devdock-cleanup-\(UUID())")
    try engine.setStorePath(path: tmp.appendingPathComponent("t.sqlite").path)
    defer { try? FileManager.default.removeItem(at: tmp) }
    let store = ProjectsStore(engine: engine, defaults: try #require(UserDefaults(suiteName: "devdock-clean-\(UUID())")))
    #expect(await store.up(path: dir))
    await store.perform(.stop, on: "devdock-cleanup-test")

    let m = CleanupModel(project: "devdock-cleanup-test", engine: engine)
    m.volumes = true
    m.loadPreview()
    _ = try await waitFor("preview") { m.phase == .ready }
    let p = try #require(m.preview)
    print("STORE: cleanup preview \(p.items.map(\.name)) \(ProjectsStore.formatBytes(p.totalBytes))")
    #expect(p.items.contains { $0.kind == .container } && m.volumeItems.count == 1)
    #expect(!m.canConfirm)  // volume not typed
    m.typed["devdock-cleanup-test_data"] = "devdock-cleanup-test_dat"
    #expect(!m.canConfirm)
    m.typed["devdock-cleanup-test_data"] = "devdock-cleanup-test_data"
    #expect(m.canConfirm)
    await m.confirm()
    let r = try #require(m.report)
    print("STORE: cleanup \(r.outcome), freed \(ProjectsStore.formatBytes(r.freedBytes))")
    #expect(m.phase == .done && r.outcome == "ok" && r.refused == nil)
    let log = try await engine.auditLog(action: "cleanup.execute", limit: 10)
    #expect(log.first?.target == "devdock-cleanup-test" && log.first?.outcome == "ok")
    let after = try await engine.previewCleanup(project: "devdock-cleanup-test", images: true, volumes: true, buildCache: false, cancel: nil)
    #expect(after.items.isEmpty)
  }

  @Test func workspaceOfThisRepo() async throws {
    let swiftDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../..").standardized.path
    let w = try await DevDockEngine().inspectWorkspace(dir: swiftDir, cancel: nil)
    print("STORE: workspace \(w.git?.branch ?? "-") changed \(w.git?.changed ?? 0), \(w.manifests.map(\.kind))")
    #expect(w.git?.branch != nil)
    #expect(w.manifests.contains { $0.file == "Package.swift" })
    let none = try await DevDockEngine().inspectWorkspace(dir: "/", cancel: nil)
    #expect(none.git == nil)
  }

  @Test func resyncNowAndStaleFlag() async throws {
    let store = ProjectsStore(engine: DevDockEngine(), defaults: try #require(UserDefaults(suiteName: "devdock-resync-\(UUID())")))
    #expect(!store.isStale)
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("first sync") { store.lastSyncedAt != nil }
    #expect(store.lastResyncSource == "connect" && !store.isStale)
    let t = try #require(store.lastSyncedAt)
    store.resyncNow()
    let d = try await waitFor("nudge") { store.lastResyncSource == "nudge" }
    print("STORE: resync after nudge in \(d)")
    #expect(store.lastSyncedAt! > t && store.driftCount == 0)
  }

  /// DD-078 soak through the bridge: spikes/logs-compose prints 1...100000.
  @Test func logSoak100k() async throws {
    let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appendingPathComponent("../../../spikes/logs-compose").standardized.path
    let engine = DevDockEngine()
    let store = ProjectsStore(engine: engine, defaults: try #require(UserDefaults(suiteName: "devdock-logs-\(UUID())")))
    #expect(await store.up(path: dir))
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("logs project") { store.projects.contains { $0.name == "devdock-logs-test" } }
    let id = try #require(store.projects.first { $0.name == "devdock-logs-test" }?.containers.first?.id)
    try await Task.sleep(for: .seconds(2))

    let all = LogTail()
    let t = try await waitFor("100k lines", timeout: .seconds(30)) { () -> Bool in
      if all.containerId == nil { all.follow(containerId: id, engine: engine, tail: 200_000) }
      return all.lines.count >= 100_000
    }
    print("STORE: 100k lines in \(t), dropped \(all.droppedLines)")
    #expect(all.lines.count == 100_000 && all.lines.first == "1" && all.lines.last == "100000" && all.droppedLines == 0)
    all.search = "9999"
    #expect(all.visibleLines.count == 19)  // numbers in 1...100000 containing "9999"
    all.stop()

    let small = LogTail(limit: 10_000)
    small.follow(containerId: id, engine: engine, tail: 200_000)
    _ = try await waitFor("last line", timeout: .seconds(30)) { small.lines.last == "100000" }
    #expect(small.lines.count <= 11_000 && small.lines.count >= 10_000)
    #expect(small.trimmedLines + small.lines.count == 100_000)
    small.stop()
    await store.down(project: "devdock-logs-test")
  }

  /// DD-036 through the bridge: F4 version, F5 kind and message, F6 log resume without gaps or repeats.
  @Test func failuresThroughBridge() async throws {
    let engine = DevDockEngine()
    let v = try await engine.composeSupport()
    print("STORE: compose \(v)")
    do {
      _ = try await engine.inspectComposeFile(path: "/nonexistent/devdock", cancel: nil)
      Issue.record("expected an error")
    } catch FfiError.Failure(let kind, let message) {
      print("STORE: F5 \(kind): \(message)")
      #expect(kind == .projectBroken && message.contains("/nonexistent/devdock"))
    }
    let store = ProjectsStore(engine: engine, defaults: try #require(UserDefaults(suiteName: "devdock-f-\(UUID())")))
    #expect(store.recentIssue(RecentProject(name: "x", path: "/nonexistent/compose.yaml")) != nil)

    let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appendingPathComponent("../../../spikes/logs-compose").standardized.path
    #expect(await store.up(path: dir))
    store.startWatching()
    defer { store.stopWatching() }
    _ = try await waitFor("counter") { store.projects.first { $0.name == "devdock-logs-test" }?.containers.contains { $0.service == "counter" } == true }
    let id = try #require(store.projects.first { $0.name == "devdock-logs-test" }?.containers.first { $0.service == "counter" }?.id)
    let logs = LogTail()
    logs.follow(containerId: id, engine: engine, tail: 1_000_000)
    _ = try await waitFor("lines") { logs.lines.count > 100 && logs.position != nil }
    logs.stop()                                   // the stream drops
    try await Task.sleep(for: .milliseconds(800)) // lines keep coming meanwhile
    logs.follow(containerId: id, engine: engine, keepLines: true)
    let n = logs.lines.count
    _ = try await waitFor("more lines") { logs.lines.count > n + 100 }
    logs.stop()
    let expect = (1...).lazy.flatMap { [String($0), "\($0)-b"] }.prefix(logs.lines.count)
    print("STORE: F6 \(logs.lines.count) lines across a reconnect")
    #expect(Array(expect) == logs.lines)
    await store.down(project: "devdock-logs-test")
  }
}
