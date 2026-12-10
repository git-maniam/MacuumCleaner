// swift-tools-version:5.9
import PackageDescription
import Foundation

// Rust static library built by: cargo build --release -p macuumcleaner-ffi
let repoRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().path
let rustLibDir = repoRoot + "/target/release"

let package = Package(
    name: "MacuumCleaner",
    platforms: [.macOS(.v13)],
    targets: [
        .systemLibrary(name: "CMacuumFFI", path: "Sources/CMacuumFFI"),
        .executableTarget(
            name: "MacuumCleaner",
            dependencies: ["CMacuumFFI"],
            path: "Sources/MacuumCleaner",
            linkerSettings: [
                .unsafeFlags(["-L", rustLibDir]),
                .linkedLibrary("macuumcleaner_ffi"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedLibrary("iconv"),
            ]
        ),
    ]
)
