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

  private let engine: DevDockEngine
  private var subscription: Subscription?
  private var pump: Task<Void, Never>?

  public init(engine: DevDockEngine = DevDockEngine()) { self.engine = engine }

  public var isWatching: Bool { subscription != nil }

  /// Starts the Rust watcher (reconnects and resyncs on its own). Idempotent.
  public func startWatching() {
    guard subscription == nil else { return }
    // Snapshots are full state, so dropping all but the newest under load is safe.
    let (stream, cont) = AsyncStream<WatchEvent>.makeStream(bufferingPolicy: .bufferingNewest(32))
    do {
      subscription = try engine.watchProjects(listener: WatchListener(cont))
    } catch {
      lastError = "\(error)"; cont.finish(); return
    }
    pump = Task { [weak self] in
      for await e in stream {
        guard let self else { return }
        switch e {
        case .connection(let c): self.connection = c
        case .projects(let p): self.projects = p
        }
      }
    }
  }

  public func stopWatching() {
    try? subscription?.cancel()
    subscription = nil
    pump?.cancel(); pump = nil
  }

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
      lastError = "\(error)"
    }
  }
}

enum WatchEvent: Sendable { case connection(ConnectionState), projects([ProjectInfo]) }

final class WatchListener: ProjectsListener {
  let continuation: AsyncStream<WatchEvent>.Continuation
  init(_ c: AsyncStream<WatchEvent>.Continuation) { continuation = c }
  func onConnection(state: ConnectionState) { continuation.yield(.connection(state)) }
  func onProjects(projects: [ProjectInfo]) { continuation.yield(.projects(projects)) }
}

/// Follows one container's logs; keeps the last `limit` lines.
@MainActor @Observable
public final class LogTail {
  public private(set) var lines: [String] = []
  public private(set) var ended: String??  // nil = running, .some(nil) = clean end, .some(msg) = error
  public let limit: Int
  private var subscription: Subscription?
  private var pump: Task<Void, Never>?

  public init(limit: Int = 2000) { self.limit = limit }

  public private(set) var containerId: String?

  /// Starts following `containerId`. With `keepLines` (resuming the same container after its
  /// stream ended, e.g. on restart) old lines stay and only new ones are fetched (tail 0).
  public func follow(containerId: String, engine: DevDockEngine, tail: UInt32 = 200, keepLines: Bool = false) {
    stop()
    if !keepLines { lines = [] }
    ended = nil
    self.containerId = containerId
    let (stream, cont) = AsyncStream<LogEvent>.makeStream(bufferingPolicy: .bufferingNewest(4096))
    do { subscription = try engine.followLogs(containerId: containerId, tail: tail, listener: LogStreamListener(cont)) }
    catch { ended = .some("\(error)"); return }
    pump = Task { [weak self] in
      for await e in stream {
        guard let self else { return }
        switch e {
        case .line(let l):
          self.lines.append(l.hasSuffix("\n") ? String(l.dropLast()) : l)
          if self.lines.count > self.limit { self.lines.removeFirst(self.lines.count - self.limit) }
        case .end(let err): self.ended = .some(err)
        }
      }
    }
  }

  public func stop() {
    try? subscription?.cancel(); subscription = nil
    pump?.cancel(); pump = nil
  }

  /// Stops and forgets everything (the container is gone or deselected).
  public func clear() { stop(); lines = []; ended = nil; containerId = nil }
}

enum LogEvent: Sendable { case line(String), end(String?) }

final class LogStreamListener: LogListener {
  let continuation: AsyncStream<LogEvent>.Continuation
  init(_ c: AsyncStream<LogEvent>.Continuation) { continuation = c }
  func onLine(line: String) { continuation.yield(.line(line)) }
  func onEnd(error: String?) { continuation.yield(.end(error)); continuation.finish() }
}
