// swift-tools-version: 6.0
// UNVERIFIED SKELETON (written on Linux, never compiled). Needs macOS to finish S1/S2.
import PackageDescription
let package = Package(
  name: "DevDockKit",
  platforms: [.macOS(.v14)],
  products: [.library(name: "DevDockBridge", targets: ["DevDockBridge"])],
  targets: [
    // Produced by `cargo xtask apple` (not yet implemented beyond the Rust build step).
    .binaryTarget(name: "DevDockRust", path: "../rust/target/apple/DevDockRust.xcframework"),
    // Generated UniFFI Swift goes into Sources/DevDockFFI; Swift 6 workarounds allowed only here.
    .target(name: "DevDockFFI", dependencies: ["DevDockRust"]),
    .target(name: "DevDockBridge", dependencies: ["DevDockFFI"]),
  ]
)
