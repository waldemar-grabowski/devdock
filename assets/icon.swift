// Draws the DevDock app icon at every iconset size: swift assets/icon.swift <out.iconset>
import AppKit

let out = CommandLine.arguments[1]
func draw(_ px: Int) -> Data {
  let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8,
                             samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
  NSGraphicsContext.saveGraphicsState()
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
  let s = CGFloat(px), inset = s * 0.1, r = NSRect(x: inset, y: inset, width: s - 2 * inset, height: s - 2 * inset)
  // squircle-ish tile with a deep blue gradient
  let tile = NSBezierPath(roundedRect: r, xRadius: r.width * 0.225, yRadius: r.width * 0.225)
  NSGradient(starting: NSColor(red: 0.13, green: 0.36, blue: 0.86, alpha: 1), ending: NSColor(red: 0.05, green: 0.15, blue: 0.42, alpha: 1))!.draw(in: tile, angle: -90)
  // three stacked containers on a dock line
  NSColor.white.setFill()
  let w = r.width * 0.2, h = r.width * 0.14, gap = r.width * 0.04
  let baseY = r.minY + r.height * 0.3, startX = r.midX - (3 * w + 2 * gap) / 2
  for i in 0..<3 {
    let box = NSRect(x: startX + CGFloat(i) * (w + gap), y: baseY, width: w, height: h)
    NSBezierPath(roundedRect: box, xRadius: h * 0.18, yRadius: h * 0.18).fill()
  }
  NSBezierPath(roundedRect: NSRect(x: startX + w + gap, y: baseY + h + gap, width: w, height: h), xRadius: h * 0.18, yRadius: h * 0.18).fill()
  NSColor(white: 1, alpha: 0.85).setFill()
  NSBezierPath(roundedRect: NSRect(x: r.minX + r.width * 0.16, y: baseY - gap * 2.2, width: r.width * 0.68, height: h * 0.32), xRadius: h * 0.16, yRadius: h * 0.16).fill()
  NSGraphicsContext.restoreGraphicsState()
  return rep.representation(using: .png, properties: [:])!
}
for base in [16, 32, 128, 256, 512] {
  try! draw(base).write(to: URL(fileURLWithPath: "\(out)/icon_\(base)x\(base).png"))
  try! draw(base * 2).write(to: URL(fileURLWithPath: "\(out)/icon_\(base)x\(base)@2x.png"))
}
