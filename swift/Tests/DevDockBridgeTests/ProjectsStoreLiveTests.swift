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
}
