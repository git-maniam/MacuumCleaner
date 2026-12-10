import SwiftUI
import AppKit

@main
struct MacuumCleanerApp: App {
    var body: some Scene {
        WindowGroup("MacuumCleaner") {
            ContentView().frame(minWidth: 900, minHeight: 600)
        }
    }
}

enum Section: String, CaseIterable, Identifiable {
    case overview = "Overview", cleanup = "Cleanup", uninstaller = "Uninstaller"
    case biggest = "Biggest Files", duplicates = "Duplicates"
    case speedup = "Speedup", extensions = "Browser Extensions"
    case diskMap = "Disk Map", hidden = "Hidden Files"
    var id: String { rawValue }
    var icon: String {
        switch self {
        case .overview: "gauge"
        case .cleanup: "sparkles"
        case .uninstaller: "trash.square"
        case .biggest: "doc.badge.ellipsis"
        case .duplicates: "doc.on.doc"
        case .speedup: "bolt"
        case .extensions: "puzzlepiece.extension"
        case .diskMap: "chart.pie"
        case .hidden: "eye.slash"
        }
    }
}

struct ContentView: View {
    @State private var selection: Section? = .overview
    // Owned here so scans and results survive switching tabs.
    @StateObject private var cleanupModel = ScanModel(scannerIDs: [
        "cleanup.caches", "cleanup.logs", "cleanup.trash",
        "cleanup.updater_leftovers", "cleanup.unused_languages",
    ])
    @StateObject private var uninstaller = UninstallerModel()
    @StateObject private var fda = FDAModel()
    @StateObject private var biggestModel = ScanModel(scannerIDs: ["file_manager.biggest_files"])
    @StateObject private var duplicatesModel = ScanModel(scannerIDs: ["duplicates"], preselectSafe: false)

    private let groups: [(String, [Section])] = [
        ("Dashboard", [.overview]),
        ("Maintain", [.cleanup, .uninstaller, .duplicates, .biggest]),
        ("Coming soon", [.speedup, .extensions, .diskMap, .hidden]),
    ]

    var body: some View {
        NavigationSplitView {
            List(selection: $selection) {
                ForEach(groups, id: \.0) { group in
                    SwiftUI.Section(group.0) {
                        ForEach(group.1) { s in
                            HStack(spacing: 10) {
                                IconTile(symbol: s.icon, fill: s.gradient, size: 26)
                                Text(s.rawValue)
                            }
                            .padding(.vertical, 2)
                            .tag(s)
                        }
                    }
                }
            }
            .navigationSplitViewColumnWidth(min: 200, ideal: 230)
        } detail: {
            VStack(spacing: 0) {
                if fda.showBanner { FDABanner(model: fda).padding([.top, .horizontal], 16) }
                detailContent
            }
        }
        .task { await fda.refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await fda.refresh() }
        }
    }

    @ViewBuilder private var detailContent: some View {
        switch selection ?? .overview {
        case .overview: OverviewView()
        case .cleanup: CleanupView(model: cleanupModel)
        case .uninstaller: UninstallerView(model: uninstaller)
        case .biggest: ListScanView(section: .biggest, model: biggestModel, removable: true)
        case .duplicates: ListScanView(section: .duplicates, model: duplicatesModel, removable: true)
        case let s: ComingSoonView(section: s)
        }
    }
}

struct ComingSoonView: View {
    let section: Section
    var body: some View {
        VStack(spacing: 18) {
            IconTile(symbol: section.icon, fill: section.gradient, size: 88)
            Text(section.rawValue).font(.system(size: 28, weight: .bold, design: .rounded))
            Text(section.tagline).foregroundStyle(.secondary)
            Pill(text: "Coming soon", color: section.color)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

func formatBytes(_ b: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: b), countStyle: .file)
}
