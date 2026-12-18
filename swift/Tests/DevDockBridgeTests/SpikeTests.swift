import Foundation
import Testing
import DevDockFFI
import DevDockBridge

@Suite(.serialized) struct SpikeTests {
  @MainActor @Test func asyncResultOnMainActor() async throws {
    let engine = DevDockEngine()
    let r = try await engine.slowEcho(text: "hi", millis: 20, cancel: nil)
    MainActor.assertIsolated()
    #expect(r == "hi")
  }

  @Test func panicSurfacesAsInternal() {
    let engine = DevDockEngine()
    do { try engine.panicNow(); Issue.record("no throw") }
    catch FfiError.Internal(let m) { #expect(m == "spike panic") }
    catch { Issue.record("wrong error \(error)") }
  }

  /// Without a token UniFFI ignores Task cancellation (documented baseline).
  @Test func cancellationIgnoredWithoutToken() async throws {
    let engine = DevDockEngine()
    let t = Task { try await engine.slowEcho(text: "x", millis: 500, cancel: nil) }
    try await Task.sleep(for: .milliseconds(50)); t.cancel()
    #expect(try await t.value == "x")
  }

  /// With withRustCancellation, cancelling the Task stops the Rust future promptly.
  @Test func taskCancellationStopsRust() async throws {
    let engine = DevDockEngine()
    let start = ContinuousClock.now
    let t = Task { try await withRustCancellation { try await engine.slowEcho(text: "x", millis: 2000, cancel: $0) } }
    try await Task.sleep(for: .milliseconds(50))
    t.cancel()
    let result = await t.result
    let elapsed = ContinuousClock.now - start
    print("CANCEL: finished after \(elapsed), result: \(result)")
    #expect(elapsed < .milliseconds(500))
    #expect(throws: FfiError.Cancelled) { try result.get() }
  }

  @MainActor @Test func callbacks1000PerSecond() async throws {
    let seconds = UInt64(ProcessInfo.processInfo.environment["EVENT_SECONDS"] ?? "5") ?? 5
    let count = seconds * 1000
    let engine = DevDockEngine()
    let (stream, cont) = AsyncStream<UInt64>.makeStream()
    try engine.subscribe(listener: StreamListener(cont))
    let start = ContinuousClock.now
    try engine.startEvents(count: count, perSecond: 1000)
    var seen: UInt64 = 0, last: UInt64 = 0, ordered = true
    for await e in stream {
      MainActor.assertIsolated()
      if seen > 0 && e != last + 1 { ordered = false }
      last = e; seen += 1
      if e == count - 1 { break }
    }
    print("EVENTS: \(seen)/\(count) in \(ContinuousClock.now - start), ordered=\(ordered)")
    #expect(seen == count); #expect(ordered)
  }
}
