import SwiftUI
import AppKit

@MainActor
final class FDAModel: ObservableObject {
    @Published var status = "unknown"
    @Published var dismissed = false
    var showBanner: Bool { status != "granted" && !dismissed }

    func refresh() async {
        let s = await Core.fdaStatus()
        status = s.status
        if s.status == "granted" { dismissed = false }
    }

    func openSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles") {
            NSWorkspace.shared.open(url)
        }
    }
}

struct FDABanner: View {
    @ObservedObject var model: FDAModel
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            IconTile(symbol: "lock.shield", fill: LinearGradient(colors: [.blue, .indigo],
                     startPoint: .topLeading, endPoint: .bottomTrailing), size: 40)
            VStack(alignment: .leading, spacing: 6) {
                Text("Allow Full Disk Access for the best results").font(.headline)
                Text("Parts of your Library, like app caches and logs, are protected by macOS. Without Full Disk Access MacuumCleaner can't see them, so scans may miss files. It only reads file names and sizes, and nothing is removed without your confirmation.")
                    .font(.callout).foregroundStyle(.secondary)
                Text("macOS may also ask for permission the first time you scan; choose Allow.")
                    .font(.caption).foregroundStyle(.secondary)
                HStack {
                    Button("Open System Settings") { model.openSettings() }.buttonStyle(.borderedProminent)
                    Button("Re-check") { Task { await model.refresh() } }
                }
            }
            Spacer()
            Button { model.dismissed = true } label: { Image(systemName: "xmark.circle.fill") }
                .buttonStyle(.plain).foregroundStyle(.secondary)
        }
        .padding(14)
        .background(Color.blue.opacity(0.1), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}
