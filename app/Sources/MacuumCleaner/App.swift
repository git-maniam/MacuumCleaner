import SwiftUI

@main
struct MacuumCleanerApp: App {
    var body: some Scene {
        WindowGroup("MacuumCleaner") {
            ContentView().frame(minWidth: 820, minHeight: 540)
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

    var body: some View {
        NavigationSplitView {
            List(Section.allCases, selection: $selection) { s in
                Label(s.rawValue, systemImage: s.icon).tag(s)
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 210)
        } detail: {
            switch selection ?? .overview {
            case .overview: OverviewView()
            case .cleanup: CleanupView()
            case .uninstaller: ListScanView(title: "Uninstaller", scannerIDs: ["cleanup.updater_leftovers"],
                                            blurb: "Leftover files from removed apps.", removable: false)
            case .biggest: ListScanView(title: "Biggest Files", scannerIDs: ["file_manager.biggest_files"],
                                        blurb: "Largest files in your home folder.", removable: false)
            case .duplicates: ListScanView(title: "Duplicates", scannerIDs: ["duplicates"],
                                           blurb: "Identical files. Review carefully before removing.", removable: true)
            case let s: ComingSoonView(name: s.rawValue)
            }
        }
    }
}

struct ComingSoonView: View {
    let name: String
    var body: some View {
        VStack(spacing: 8) {
            Text(name).font(.title)
            Text("Coming soon").foregroundStyle(.secondary)
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

func formatBytes(_ b: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: b), countStyle: .file)
}
