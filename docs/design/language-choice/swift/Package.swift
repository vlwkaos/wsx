// swift-tools-version: 6.0
// ^ Tools 6.0 builds in the Swift 6 language mode: data-race safety is a compile error.
import PackageDescription

let package = Package(
    name: "cron-test",
    platforms: [.macOS(.v13)],
    targets: [.executableTarget(name: "cron-test")]
)
