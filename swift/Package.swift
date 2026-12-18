// swift-tools-version: 6.0
// Swift 6 language mode (tools 6.0 default) = complete strict concurrency. Warnings are errors.
import PackageDescription
let strict: [SwiftSetting] = [.unsafeFlags(["-warnings-as-errors"])]
let package = Package(
  name: "DevDockKit",
  platforms: [.macOS(.v14)],
  products: [
    .library(name: "DevDockBridge", targets: ["DevDockBridge"]),
    .executable(name: "DevDockApp", targets: ["DevDockApp"]),
  ],
  targets: [
    // Produced by `cargo xtask apple` (run from rust/).
    .binaryTarget(name: "DevDockRust", path: "../rust/target/apple/DevDockRust.xcframework"),
    // Generated UniFFI Swift lives in Sources/DevDockFFI; Swift 6 workarounds (#2448) allowed only here and in DevDockBridge.
    .target(name: "DevDockFFI", dependencies: ["DevDockRust"], swiftSettings: strict),
    .target(name: "DevDockBridge", dependencies: ["DevDockFFI"], swiftSettings: strict),
    .executableTarget(name: "DevDockApp", dependencies: ["DevDockBridge", "DevDockFFI"], swiftSettings: strict),
    .testTarget(name: "DevDockBridgeTests", dependencies: ["DevDockBridge", "DevDockFFI"], swiftSettings: strict),
  ],
  swiftLanguageModes: [.v6]
)
