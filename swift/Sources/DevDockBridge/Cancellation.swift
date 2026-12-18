import DevDockFFI

/// UniFFI does not forward Swift `Task` cancellation into Rust (D-001). Every async
/// export takes a `CancelToken`; this wrapper cancels it when the calling Task is cancelled.
public func withRustCancellation<T: Sendable>(
  isolation: isolated (any Actor)? = #isolation,
  _ body: (CancelToken) async throws -> T
) async throws -> T {
  let token = CancelToken()
  return try await withTaskCancellationHandler(operation: {
    try await body(token)
  }, onCancel: {
    try? token.cancel()
  }, isolation: isolation)
}
