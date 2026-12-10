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

/// Always-visible Full Disk Access status, pinned to the bottom of the sidebar.
struct FDASidebarCard: View {
    @ObservedObject var model: FDAModel
    @State private var checking = false
    private var granted: Bool { model.status == "granted" }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: granted ? "checkmark.shield.fill" : "exclamationmark.shield.fill")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(granted ? .green : .orange)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Full Disk Access").font(.system(size: 12, weight: .semibold))
                    Text(granted ? "On · scans see everything" : "Off · scans may miss files")
                        .font(.system(size: 10.5)).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 6) {
                if !granted {
                    Button("Open Settings") { model.openSettings() }
                        .buttonStyle(.borderedProminent).controlSize(.small)
                }
                Button {
                    checking = true
                    Task { await model.refresh(); checking = false }
                } label: {
                    Label(checking ? "Checking…" : "Re-check", systemImage: "arrow.clockwise")
                }
                .controlSize(.small).disabled(checking)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background((granted ? Color.green : Color.orange).opacity(0.12),
                    in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous)
            .strokeBorder((granted ? Color.green : Color.orange).opacity(0.3)))
        .padding(10)
        .help(granted ? "MacuumCleaner has Full Disk Access." :
              "Without Full Disk Access, protected parts of your Library can't be scanned or cleaned.")
    }
}
