// swift-tools-version:5.5
// The phone's native iOS side (the counterpart of the Kotlin plugins in gen/android): build.rs builds this package and
// links it into the app, the way a Tauri plugin crate does with its ios/ folder.
import PackageDescription

let package = Package(
  name: "relay-mobile-ios",
  platforms: [.iOS(.v15)],
  products: [.library(name: "relay-mobile-ios", type: .static, targets: ["relay-mobile-ios"])],
  // build.rs links .tauri/tauri-api to the Swift API of the tauri crate in use
  dependencies: [.package(name: "Tauri", path: ".tauri/tauri-api")],
  targets: [.target(name: "relay-mobile-ios", dependencies: [.byName(name: "Tauri")], path: "Sources")]
)
