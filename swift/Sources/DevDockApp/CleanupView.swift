import SwiftUI
import DevDockBridge
import DevDockFFI

/// Clean-up sheet: options, the exact objects that would go, typed volume names, then the result.
struct CleanupView: View {
  @State var model: CleanupModel
  @Environment(\.dismiss) private var dismiss

  var title: String { model.project.map { "Clean Up \($0)" } ?? "Clean Up Runtime" }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(title).font(.title2.bold())
      if model.phase != .done { options }
      Divider()
      content.frame(minHeight: 220)
      if let e = model.error {
        Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.orange).textSelection(.enabled)
      }
      HStack {
        Spacer()
        if model.phase == .done {
          Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
        } else {
          Button("Cancel", role: .cancel) { model.cancel(); dismiss() }.keyboardShortcut(.cancelAction)
          Button(confirmTitle, role: .destructive) { Task { await model.confirm() } }
            .keyboardShortcut(.defaultAction)
            .disabled(!model.canConfirm)
            .help(model.volumesConfirmed ? "" : "Type each volume's name to confirm deleting it")
        }
      }
    }
    .padding(20)
    .frame(width: 600)
    .onAppear { model.loadPreview() }
    .onChange(of: [model.images, model.volumes, model.buildCache]) { _, _ in model.loadPreview() }
  }

  var confirmTitle: String {
    guard let p = model.preview, !p.items.isEmpty else { return "Remove" }
    return "Remove \(p.items.count) item\(p.items.count == 1 ? "" : "s") (\(ProjectsStore.formatBytes(p.totalBytes)))"
  }

  var options: some View {
    HStack(spacing: 16) {
      Toggle("Images", isOn: $model.images)
      Toggle("Volumes (deletes data)", isOn: $model.volumes)
      if model.project == nil { Toggle("Build cache", isOn: $model.buildCache) }
    }
    .disabled(model.phase == .running)
  }

  @ViewBuilder var content: some View {
    switch model.phase {
    case .idle, .previewing:
      ProgressView("Working out what can be removed…").frame(maxWidth: .infinity, maxHeight: .infinity)
    case .ready, .running:
      if let p = model.preview { previewList(p) }
    case .done:
      if let r = model.report { result(r) }
    }
  }

  func previewList(_ p: CleanupPreviewInfo) -> some View {
    List {
      if p.items.isEmpty {
        Text("Nothing to remove. Stopped containers, unused images and (if selected) unused volumes would show here.")
          .foregroundStyle(.secondary)
      }
      Section("Will be removed (nothing is removed until you confirm)") {
        ForEach(p.items, id: \.id) { i in
          VStack(alignment: .leading, spacing: 4) {
            HStack {
              Image(systemName: icon(i.kind)).foregroundStyle(i.kind == .volume ? .red : .secondary)
              Text(i.name).textSelection(.enabled)
              Spacer()
              Text(ProjectsStore.formatBytes(i.bytes)).monospacedDigit()
            }
            Text(i.reason).font(.caption).foregroundStyle(.secondary)
            if i.kind == .volume {
              TextField("Type \(i.id) to delete its data", text: Binding(get: { model.typed[i.id] ?? "" }, set: { model.typed[i.id] = $0 }))
                .textFieldStyle(.roundedBorder).font(.system(.body, design: .monospaced))
                .disabled(model.phase == .running)
            }
          }
        }
      }
      if !p.kept.isEmpty {
        Section("Kept") { ForEach(p.kept, id: \.self) { Text($0).foregroundStyle(.secondary) } }
      }
    }
    .overlay { if model.phase == .running { ProgressView("Removing…").padding().background(.regularMaterial, in: .rect(cornerRadius: 8)) } }
  }

  func result(_ r: CleanupReportInfo) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      if let why = r.refused {
        Label("Nothing was removed: \(why)", systemImage: "hand.raised.fill").foregroundStyle(.orange)
        Button("Preview Again") { model.loadPreview() }
      } else {
        let failed = r.results.filter { $0.error != nil }
        Label(failed.isEmpty ? "Freed \(ProjectsStore.formatBytes(r.freedBytes))"
                             : "Freed \(ProjectsStore.formatBytes(r.freedBytes)); \(failed.count) of \(r.results.count) could not be removed",
              systemImage: failed.isEmpty ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
          .foregroundStyle(failed.isEmpty ? .green : .orange)
        List(r.results, id: \.item.id) { x in
          HStack {
            Image(systemName: x.error == nil ? "checkmark" : "xmark").foregroundStyle(x.error == nil ? .green : .red)
            VStack(alignment: .leading) {
              Text(x.item.name)
              if let e = x.error { Text(e).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
            }
          }
        }
      }
    }
  }

  func icon(_ k: CleanupItemKind) -> String {
    switch k {
    case .container: "shippingbox"
    case .image: "square.stack.3d.up"
    case .volume: "cylinder"
    case .buildCache: "hammer"
    }
  }
}

/// Past cleanups from the audit log.
struct CleanupHistoryView: View {
  let engine: DevDockEngine
  @State private var entries: [AuditEntryInfo] = []
  @State private var error: String?
  var body: some View {
    List(entries, id: \.id) { e in
      HStack {
        Text(Date(timeIntervalSince1970: Double(e.tsMs) / 1000).formatted(date: .abbreviated, time: .shortened)).monospacedDigit()
        Text(e.target).bold()
        Spacer()
        Text(e.outcome).foregroundStyle(e.outcome == "ok" ? .green : .orange)
      }
      .help(e.detailJson)
    }
    .overlay {
      if let error { Text(error).foregroundStyle(.secondary) }
      else if entries.isEmpty { ContentUnavailableView("No cleanups yet", systemImage: "clock") }
    }
    .task {
      do { entries = try await engine.auditLog(action: "cleanup.execute", limit: 200) }
      catch { self.error = ProjectsStore.describe(error) }
    }
    .frame(minWidth: 460, minHeight: 280)
  }
}
