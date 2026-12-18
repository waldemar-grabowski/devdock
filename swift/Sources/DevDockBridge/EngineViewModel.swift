// UNVERIFIED: never compiled. Illustrates the S1 consumer: @MainActor view model + AsyncStream from callbacks.
import Foundation
import DevDockFFI

final class StreamListener: EventListener, @unchecked Sendable {  // workaround #1 (#2448), confined here
  let continuation: AsyncStream<UInt64>.Continuation
  init(_ c: AsyncStream<UInt64>.Continuation) { continuation = c }
  func onEvent(seq: UInt64) { continuation.yield(seq) }
}

@MainActor @Observable
final class EngineViewModel {
  private(set) var echo = ""
  private(set) var lastEvent: UInt64 = 0
  private let engine = DevDockEngine()

  func run() async {
    echo = (try? await engine.slowEcho(text: "hi", millis: 50)) ?? "error"
    do { try engine.panicNow() } catch FfiError.Internal(let m) { echo += " / caught: \(m)" } catch {}
    let (stream, cont) = AsyncStream<UInt64>.makeStream()
    try? engine.subscribe(listener: StreamListener(cont))
    try? engine.startEvents(count: 1000, perSecond: 1000)
    for await e in stream { lastEvent = e; if e == 999 { break } }
  }
}
