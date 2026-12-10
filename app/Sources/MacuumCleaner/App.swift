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
    case overview = "Home", cleanup = "Cleanup", uninstaller = "Uninstaller"
    case biggest = "Biggest Files", duplicates = "Duplicates"
    case speedup = "Speedup", extensions = "Browser Extensions"
    case diskMap = "Disk Map", hidden = "Hidden Files"
    var id: String { rawValue }
    var icon: String {
        switch self {
        case .overview: "square.grid.2x2.fill"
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
    @State private var zoomAnchor: UnitPoint = .center
    // Owned here so scans and results survive switching tabs.
    @StateObject private var cleanupModel = ScanModel(scannerIDs: [
        "cleanup.caches", "cleanup.logs",
        "cleanup.updater_leftovers", "cleanup.unused_languages",
    ])
    @StateObject private var uninstaller = UninstallerModel()
    @StateObject private var fda = FDAModel()
    @StateObject private var trash = TrashModel()
    @StateObject private var biggestModel = ScanModel(scannerIDs: ["file_manager.biggest_files"])
    @StateObject private var hiddenModel = ScanModel(scannerIDs: ["hidden_files"], preselectSafe: false)
    @StateObject private var extensionsModel = ScanModel(scannerIDs: ["browser_extensions"], preselectSafe: false)
    @StateObject private var speedupModel = SpeedupModel()
    @StateObject private var diskMapModel = DiskMapModel()
    @StateObject private var duplicatesModel = ScanModel(scannerIDs: ["duplicates"], preselectSafe: false)

    private let groups: [(String, [Section])] = [
        ("", [.overview]),
        ("Maintain", [.cleanup, .uninstaller, .duplicates, .biggest, .hidden, .extensions, .speedup, .diskMap]),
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
                ZStack {
                    detailContent
                        .id(selection ?? .overview)
                        .transition(.asymmetric(
                            insertion: .scale(scale: 0.86, anchor: zoomAnchor).combined(with: .opacity),
                            removal: .opacity))
                }
                .animation(.spring(response: 0.45, dampingFraction: 0.86), value: selection)
            }
            .toolbar {
                if (selection ?? .overview) != .overview {
                    ToolbarItem(placement: .navigation) {
                        Button {
                            zoomAnchor = .center
                            withAnimation(.spring(response: 0.45, dampingFraction: 0.86)) { selection = .overview }
                        } label: { Label("Home", systemImage: "square.grid.2x2") }
                        .help("Back to Home")
                    }
                }
            }
        }
        .task { await fda.refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await fda.refresh() }
        }
    }

    @ViewBuilder private var detailContent: some View {
        switch selection ?? .overview {
        case .overview:
            BentoHome(selection: $selection, zoomAnchor: $zoomAnchor,
                      cleanup: cleanupModel, duplicates: duplicatesModel, biggest: biggestModel,
                      hidden: hiddenModel, extensions: extensionsModel, uninstaller: uninstaller,
                      trash: trash, diskMap: diskMapModel, speedup: speedupModel)
        case .cleanup: CleanupView(model: cleanupModel, trash: trash)
        case .uninstaller: UninstallerView(model: uninstaller, trash: trash)
        case .biggest: ListScanView(section: .biggest, model: biggestModel, removable: true, trash: trash)
        case .duplicates: ListScanView(section: .duplicates, model: duplicatesModel, removable: true, trash: trash)
        case .hidden:
            ListScanView(section: .hidden, model: hiddenModel, removable: true,
                         subtitle: "Dotfiles and dot-folders that don't belong to an installed app. Nothing is pre-selected; review carefully.",
                         trash: trash)
        case .extensions:
            ListScanView(section: .extensions, model: extensionsModel, removable: false,
                         subtitle: "Installed browser extensions (read-only). To remove one, use the browser's own extension settings.")
        case .speedup: SpeedupView(model: speedupModel)
        case .diskMap: DiskMapView(model: diskMapModel)
        }
    }
}

func formatBytes(_ b: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: b), countStyle: .file)
}
