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
                // Link the static archive by full path: `-lname` would prefer the
                // cdylib next to it, which can't load into the signed app.
                .unsafeFlags([rustLibDir + "/libmacuumcleaner_ffi.a"]),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedLibrary("iconv"),
            ]
        ),
    ]
)
