import AppKit
import SwiftUI

/// DD-085 design tokens. One palette, two appearances (dark first, light equal), following the
/// system unless the user picks one in Settings. Every color here is used by name; views never
/// write their own hex.
enum Theme {
  private static func dyn(_ dark: UInt32, _ light: UInt32) -> Color {
    Color(nsColor: NSColor(name: nil) { a in
      let v = a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
      return NSColor(srgbRed: CGFloat(v >> 16 & 0xFF) / 255, green: CGFloat(v >> 8 & 0xFF) / 255,
                     blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    })
  }

  // Surfaces: the window canvas sits below panels; panels carry one hairline.
  static let canvas = dyn(0x14121C, 0xF2F1F7)
  static let panel = dyn(0x1D1A29, 0xFFFFFF)
  static let panelRaised = dyn(0x26223A, 0xF6F5FB)
  static let hairline = dyn(0x2E2A42, 0xE4E2EE)
  static let logWell = dyn(0x100E17, 0x1A1726)  // logs stay dark in both, like a terminal

  // Ink
  static let ink = dyn(0xECEAF5, 0x1B1830)
  static let inkSoft = dyn(0x9C97B5, 0x6B6784)
  static let inkFaint = dyn(0x6C6787, 0x9E9AB4)

  // Signal
  static let accent = dyn(0x9B7BFF, 0x6D4AE8)
  static let accentWash = dyn(0x2C2548, 0xEDE8FD)
  static let running = dyn(0x3DD68C, 0x15A05B)
  static let runningWash = dyn(0x163A2B, 0xDDF5E8)
  static let partial = dyn(0xF2B14A, 0xC47D0E)
  static let partialWash = dyn(0x3D2F16, 0xFCEFD6)
  static let danger = dyn(0xFF6B78, 0xD3364A)
  static let dangerWash = dyn(0x41202A, 0xFDE3E6)
  static let idle = dyn(0x6C6787, 0xA8A4BC)
  static let idleWash = dyn(0x262337, 0xEEEDF4)

  static let radius: CGFloat = 12
  static let gap: CGFloat = 14
}

enum Appearance: String, CaseIterable, Identifiable {
  case system, dark, light
  var id: String { rawValue }
  var label: String { switch self { case .system: "Match System"; case .dark: "Dark"; case .light: "Light" } }
  var scheme: ColorScheme? { switch self { case .system: nil; case .dark: .dark; case .light: .light } }
  /// SwiftUI's preferredColorScheme(nil) does not undo an earlier override; NSApp.appearance does.
  @MainActor func apply() {
    NSApplication.shared.appearance = switch self {
    case .system: nil
    case .dark: NSAppearance(named: .darkAqua)
    case .light: NSAppearance(named: .aqua)
    }
  }
}

/// A titled panel. The title row is the only chrome; content decides its own padding.
struct Panel<Content: View, Trailing: View>: View {
  let title: String
  var systemImage: String? = nil
  var count: Int? = nil
  @ViewBuilder var trailing: Trailing
  @ViewBuilder var content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 8) {
        if let systemImage { Image(systemName: systemImage).foregroundStyle(Theme.accent) }
        Text(title).font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.ink)
        if let count {
          Text("\(count)").font(.system(size: 11, weight: .semibold)).monospacedDigit()
            .padding(.horizontal, 6).padding(.vertical, 1)
            .background(Theme.panelRaised, in: .capsule).foregroundStyle(Theme.inkSoft)
        }
        Spacer(minLength: 8)
        trailing
      }
      .padding(.horizontal, 14).frame(height: 40)
      content
    }
    .background(Theme.panel, in: .rect(cornerRadius: Theme.radius))
    .overlay(RoundedRectangle(cornerRadius: Theme.radius).strokeBorder(Theme.hairline))
  }
}

extension Panel where Trailing == EmptyView {
  init(title: String, systemImage: String? = nil, count: Int? = nil, @ViewBuilder content: () -> Content) {
    self.init(title: title, systemImage: systemImage, count: count, trailing: { EmptyView() }, content: content)
  }
}

enum RunState {
  case running, partial, stopped, broken, busy
  var color: Color { switch self { case .running: Theme.running; case .partial, .busy: Theme.partial; case .stopped: Theme.idle; case .broken: Theme.danger } }
  var wash: Color { switch self { case .running: Theme.runningWash; case .partial, .busy: Theme.partialWash; case .stopped: Theme.idleWash; case .broken: Theme.dangerWash } }
  var label: String { switch self { case .running: "Running"; case .partial: "Partly running"; case .stopped: "Stopped"; case .broken: "Broken"; case .busy: "Working…" } }

  static func of(container state: String) -> RunState {
    switch state { case "running": .running; case "restarting", "paused", "created": .partial; case "dead": .broken; default: .stopped }
  }
}

struct StatusDot: View {
  let state: RunState
  var body: some View {
    Circle().fill(state.color).frame(width: 7, height: 7)
      .overlay(Circle().stroke(state.color.opacity(0.25), lineWidth: state == .running ? 3 : 0))
      .accessibilityLabel(state.label)
  }
}

struct StatusPill: View {
  let state: RunState
  var text: String? = nil
  var body: some View {
    HStack(spacing: 5) {
      Circle().fill(state.color).frame(width: 6, height: 6)
      Text(text ?? state.label)
    }
    .font(.system(size: 11, weight: .medium))
    .foregroundStyle(state.color)
    .padding(.horizontal, 8).padding(.vertical, 3)
    .background(state.wash, in: .capsule)
  }
}

/// A sampled series as a line with a soft fill below it. Fixed scale when `ceiling` is given
/// (percentages), otherwise scaled to the series' own maximum.
struct Sparkline: View {
  let values: [Double]
  var ceiling: Double? = nil
  var color: Color = Theme.accent

  var body: some View {
    Canvas { ctx, size in
      guard values.count > 1 else { return }
      let top = max(ceiling ?? (values.max() ?? 1), 0.0001)
      let step = size.width / CGFloat(values.count - 1)
      let pts = values.enumerated().map { i, v in
        CGPoint(x: CGFloat(i) * step, y: size.height - CGFloat(min(v / top, 1)) * (size.height - 2) - 1)
      }
      var line = Path(); line.addLines(pts)
      var fill = line
      fill.addLine(to: CGPoint(x: size.width, y: size.height)); fill.addLine(to: CGPoint(x: 0, y: size.height)); fill.closeSubpath()
      ctx.fill(fill, with: .linearGradient(Gradient(colors: [color.opacity(0.28), color.opacity(0)]),
                                            startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
      ctx.stroke(line, with: .color(color), style: StrokeStyle(lineWidth: 1.5, lineJoin: .round))
    }
    .accessibilityHidden(true)
  }
}

/// One figure in the strip above the panels: a label, a large value, a quiet footnote, and
/// optionally the last few minutes as a sparkline.
struct Metric: View {
  let label: String
  let value: String
  var footnote: String? = nil
  var footColor: Color = Theme.inkSoft
  var series: [Double] = []
  var ceiling: Double? = nil
  var color: Color = Theme.accent

  var body: some View {
    HStack(alignment: .bottom, spacing: 10) {
      VStack(alignment: .leading, spacing: 3) {
        Text(label).font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.inkSoft)
        Text(value).font(.system(size: 22, weight: .semibold, design: .rounded)).monospacedDigit().foregroundStyle(Theme.ink)
          .contentTransition(.numericText())
        if let footnote { Text(footnote).font(.system(size: 11)).foregroundStyle(footColor) }
      }
      .fixedSize()
      if series.count > 1 {
        Sparkline(values: series, ceiling: ceiling, color: color).frame(height: 30).frame(maxWidth: 110)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(14)
    .background(Theme.panel, in: .rect(cornerRadius: Theme.radius))
    .overlay(RoundedRectangle(cornerRadius: Theme.radius).strokeBorder(Theme.hairline))
    .accessibilityElement(children: .combine)
  }
}

/// Log level found in a line, for the colored badge. Only the first few words are looked at.
enum LogLevel: String {
  case error = "ERROR", warn = "WARN", info = "INFO", debug = "DEBUG"

  static func of(_ line: Substring) -> LogLevel? {
    let head = line.prefix(48).uppercased()
    if head.contains("ERROR") || head.contains("FATAL") || head.contains("PANIC") { return .error }
    if head.contains("WARN") { return .warn }
    if head.contains("INFO") || head.contains("NOTICE") { return .info }
    if head.contains("DEBUG") || head.contains("TRACE") { return .debug }
    return nil
  }

  var color: Color {
    switch self { case .error: Theme.danger; case .warn: Theme.partial; case .info: Color(red: 0.45, green: 0.66, blue: 1); case .debug: Theme.inkFaint }
  }
}

struct LevelBadge: View {
  let level: LogLevel
  var body: some View {
    Text(level.rawValue)
      .font(.system(size: 9.5, weight: .bold, design: .monospaced))
      .foregroundStyle(level.color)
      .frame(width: 40)
      .padding(.vertical, 1)
      .background(level.color.opacity(0.16), in: .rect(cornerRadius: 3))
  }
}

/// Quiet bordered button used across panel headers.
struct ChromeButtonStyle: ButtonStyle {
  var prominent = false
  @Environment(\.isEnabled) private var enabled
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .font(.system(size: 12, weight: .medium))
      .padding(.horizontal, 10).frame(height: 26)
      .foregroundStyle(prominent ? Color.white : Theme.ink)
      .background(prominent ? Theme.accent : (configuration.isPressed ? Theme.panelRaised : Theme.panel),
                  in: .rect(cornerRadius: 7))
      .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(prominent ? .clear : Theme.hairline))
      .opacity(enabled ? (configuration.isPressed ? 0.85 : 1) : 0.4)
  }
}

extension ButtonStyle where Self == ChromeButtonStyle {
  static var chrome: ChromeButtonStyle { ChromeButtonStyle() }
  static var chromeProminent: ChromeButtonStyle { ChromeButtonStyle(prominent: true) }
}
