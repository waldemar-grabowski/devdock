import SwiftUI
import DevDockBridge
import DevDockFFI

/// Disk used per compose project (containers' writable layers, images only that project uses, volumes).
/// Read-only: nothing here deletes anything.
struct DiskView: View {
  let store: ProjectsStore
  @State private var expanded: Set<String> = []
  /// "" = whole runtime, else a project name.
  @State private var cleanup: String?
  @State private var history = false

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        if let r = store.disk {
          Text("Images \(fmt(r.imagesTotalBytes)) · Volumes \(fmt(r.volumesTotalBytes)) · Containers \(fmt(r.containersTotalBytes)) · Build cache \(fmt(r.buildCacheBytes))")
            .font(.callout).monospacedDigit()
            .help("Totals for the whole runtime. Build cache: \(fmt(r.buildCacheReclaimableBytes)) not in use")
        }
        Spacer()
        if store.isScanningDisk {
          ProgressView().controlSize(.small)
          Button("Cancel") { store.cancelDiskScan() }
        } else {
          Button("Rescan") { store.scanDisk() }
        }
        Button("Clean Up Runtime…") { cleanup = "" }
          .help("Dangling images and unused build cache, after a preview")
        Button("History") { history = true }
      }
      if let r = store.disk {
        List {
          ForEach(r.projects, id: \.project) { p in
            DisclosureGroup(isExpanded: Binding(get: { expanded.contains(p.project) },
                                                set: { if $0 { expanded.insert(p.project) } else { expanded.remove(p.project) } })) {
              detail(p)
            } label: {
              HStack {
                Text(p.project).font(.headline)
                Button("Clean Up…") { cleanup = p.project }.controlSize(.small)
                Spacer()
                Text("containers \(fmt(p.containersBytes)) · images \(fmt(p.imagesExclusiveBytes)) · volumes \(fmt(p.volumesBytes))")
                  .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                Text(fmt(p.totalBytes)).monospacedDigit().frame(minWidth: 70, alignment: .trailing)
              }
            }
          }
        }
        Text("Images used by more than one project or container are listed but not counted in a project's total. Build cache belongs to the whole runtime.")
          .font(.caption).foregroundStyle(.secondary)
      } else if store.isScanningDisk {
        ContentUnavailableView("Measuring disk usage…", systemImage: "internaldrive")
      } else {
        ContentUnavailableView("No scan yet", systemImage: "internaldrive", description: Text("Press Rescan."))
      }
    }
    .padding()
    .navigationTitle("Disk Usage")
    .sheet(item: Binding(get: { cleanup.map(CleanupTarget.init) }, set: { cleanup = $0?.id }), onDismiss: { store.scanDisk() }) { t in
      CleanupView(model: CleanupModel(project: t.id.isEmpty ? nil : t.id, engine: store.engine))
    }
    .sheet(isPresented: $history) {
      VStack(alignment: .leading) {
        Text("Cleanup History").font(.title2.bold())
        CleanupHistoryView(engine: store.engine)
        HStack { Spacer(); Button("Done") { history = false }.keyboardShortcut(.defaultAction) }
      }.padding(20)
    }
    .onAppear { if store.disk == nil { store.scanDisk() } }
    .onDisappear { store.cancelDiskScan() }
  }

  @ViewBuilder func detail(_ p: ProjectDiskInfo) -> some View {
    ForEach(p.images, id: \.id) { i in
      HStack {
        Image(systemName: "square.stack.3d.up").foregroundStyle(.secondary)
        Text(i.tag)
        if i.shared { Text("shared").font(.caption2).padding(.horizontal, 4).background(.quaternary, in: .capsule) }
        Spacer()
        Text(fmt(i.bytes)).monospacedDigit().foregroundStyle(i.shared ? .secondary : .primary)
      }
    }
    ForEach(p.volumes, id: \.name) { v in
      HStack {
        Image(systemName: "cylinder").foregroundStyle(.secondary)
        Text(v.name).textSelection(.enabled)
        if !v.inUse { Text("unused").font(.caption2).padding(.horizontal, 4).background(.quaternary, in: .capsule) }
        Spacer()
        Text(v.bytes.map(fmt) ?? "not measured").monospacedDigit()
      }
    }
  }

  func fmt(_ b: UInt64) -> String { ProjectsStore.formatBytes(b) }
}

struct CleanupTarget: Identifiable { let id: String }
