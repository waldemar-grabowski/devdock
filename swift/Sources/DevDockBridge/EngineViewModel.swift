// Compiled under Swift 6 strict concurrency (D-001). Illustrates the S1 consumer: @MainActor view model + AsyncStream from callbacks.
import Foundation
import DevDockFFI

public final class StreamListener: EventListener {
  let continuation: AsyncStream<UInt64>.Continuation
  public init(_ c: AsyncStream<UInt64>.Continuation) { continuation = c }
  public func onEvent(seq: UInt64) { continuation.yield(seq) }
}

@MainActor @Observable
final class EngineViewModel {
  private(set) var echo = ""
  private(set) var lastEvent: UInt64 = 0
  private let engine = DevDockEngine()

  func run() async {
    echo = (try? await withRustCancellation { try await engine.slowEcho(text: "hi", millis: 50, cancel: $0) }) ?? "error"
    do { try engine.panicNow() } catch FfiError.Internal(let m) { echo += " / caught: \(m)" } catch {}
    let (stream, cont) = AsyncStream<UInt64>.makeStream()
    try? engine.subscribe(listener: StreamListener(cont))
    try? engine.startEvents(count: 1000, perSecond: 1000)
    for await e in stream { lastEvent = e; if e == 999 { break } }
  }
}
