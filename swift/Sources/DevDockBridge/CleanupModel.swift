import Foundation
import Observation
import DevDockFFI

/// Preview → confirm → result for one cleanup (a project, or the whole runtime when `project` is nil).
/// Nothing is removed until `confirm()`, and then only what the preview showed (the core re-checks).
@MainActor @Observable
public final class CleanupModel {
  public enum Phase: Equatable { case idle, previewing, ready, running, done }

  public let project: String?
  public var images = true { didSet { invalidate() } }
  public var volumes = false { didSet { invalidate() } }
  public var buildCache = false { didSet { invalidate() } }
  /// Volume name -> what the user typed.
  public var typed: [String: String] = [:]

  public private(set) var phase: Phase = .idle
  public private(set) var preview: CleanupPreviewInfo?
  public private(set) var report: CleanupReportInfo?
  public private(set) var error: String?

  private let engine: DevDockEngine
  private var task: Task<Void, Never>?

  public init(project: String?, engine: DevDockEngine) { self.project = project; self.engine = engine }

  public var volumeItems: [CleanupItemInfo] { preview?.items.filter { $0.kind == .volume } ?? [] }

  /// Every volume's name typed exactly.
  public var volumesConfirmed: Bool { volumeItems.allSatisfy { typed[$0.id] == $0.id } }

  public var canConfirm: Bool {
    phase == .ready && !(preview?.items.isEmpty ?? true) && volumesConfirmed
  }

  private func invalidate() {
    if phase == .ready || phase == .done { preview = nil; report = nil; phase = .idle }
  }

  /// Read-only.
  public func loadPreview() {
    task?.cancel()
    phase = .previewing; error = nil; report = nil; typed = [:]
    let (engine, project, images, volumes, cache) = (engine, project, images, volumes, buildCache)
    task = Task { [weak self] in
      do {
        let p = try await withRustCancellation {
          try await engine.previewCleanup(project: project, images: images, volumes: volumes, buildCache: cache, cancel: $0)
        }
        self?.preview = p; self?.phase = .ready
      } catch is CancellationError {
      } catch FfiError.Cancelled {
      } catch {
        self?.error = ProjectsStore.describe(error); self?.phase = .idle
      }
    }
  }

  /// Approves exactly the previewed plan and runs it. Awaitable for tests.
  public func confirm() async {
    guard canConfirm, let p = preview else { return }
    phase = .running; error = nil
    do {
      let token = try engine.approveCleanup(planId: p.planId)
      report = try await engine.executeCleanup(project: project, images: images, volumes: volumes, buildCache: buildCache,
                                               planId: p.planId, token: token,
                                               typedVolumeNames: volumeItems.compactMap { typed[$0.id] })
      phase = .done
    } catch {
      self.error = ProjectsStore.describe(error); phase = .ready
    }
  }

  public func cancel() { task?.cancel(); task = nil; if phase == .previewing { phase = .idle } }
}
