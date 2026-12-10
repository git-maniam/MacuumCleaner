import SwiftUI
import AppKit

extension Notification.Name {
    static let trashChanged = Notification.Name("MacuumTrashChanged")
}

/// Live size of the user's Trash plus the "Empty Trash" action. Refreshes on
/// launch, when the app becomes active, and after any removal in the app.
@MainActor
final class TrashModel: ObservableObject {
    @Published var bytes: UInt64 = 0
    @Published var itemCount = 0
    @Published var emptying = false
    @Published var message: String?
    @Published var error: String?
    /// Protected items needing an administrator delete.
    @Published var adminPaths: [String] = []
    private var items: [ScanItem] = []
    private var observers: [NSObjectProtocol] = []

    init() {
        let nc = NotificationCenter.default
        for name in [Notification.Name.trashChanged, NSApplication.didBecomeActiveNotification] {
            observers.append(nc.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in await self?.refresh() }
            })
        }
        Task { await refresh() }
    }

    func refresh() async {
        guard !emptying else { return }
        if let r = try? await Core.scan("cleanup.trash") {
            items = r.items
            itemCount = r.items.count
            bytes = r.items.reduce(0) { $0 + $1.size }
        }
    }

    func empty() async {
        guard !items.isEmpty else { return }
        emptying = true; error = nil; message = nil
        defer { emptying = false }
        do {
            let r = try await Core.remove(items)
            let protectedLeft = r.skipped.filter { FileManager.default.fileExists(atPath: $0) }
            message = "Emptied the Trash, freed \(formatBytes(r.freed_bytes))"
            if !protectedLeft.isEmpty { adminPaths = protectedLeft }
        } catch { self.error = error.localizedDescription }
        emptying = false
        await refresh()
    }

    func deleteProtected() async {
        let paths = adminPaths
        adminPaths = []
        emptying = true
        defer { emptying = false }
        do {
            let r = try await Core.deleteTrashAdmin(paths: paths)
            message = "Emptied the Trash (\(r.removed.count) protected item(s) removed as administrator)"
                + (r.skipped.isEmpty ? "" : "; \(r.skipped.count) could not be removed")
        } catch { self.error = error.localizedDescription }
        emptying = false
        await refresh()
    }
}

/// "Empty Trash 7.55 GB" button with confirmation and admin fallback.
struct EmptyTrashButton: View {
    @ObservedObject var trash: TrashModel
    @State private var confirming = false

    var body: some View {
        Button(role: .destructive) { confirming = true } label: {
            Label(trash.emptying ? "Emptying…"
                  : (trash.bytes == 0 ? "Trash is empty" : "Empty Trash \(formatBytes(trash.bytes))"),
                  systemImage: "trash.slash")
        }
        .buttonStyle(.bordered).controlSize(.large)
        .disabled(trash.bytes == 0 || trash.emptying)
        .confirmationDialog("Empty the Trash (\(formatBytes(trash.bytes)))?",
                            isPresented: $confirming, titleVisibility: .visible) {
            Button("Empty Trash Now", role: .destructive) { Task { await trash.empty() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("\(trash.itemCount) item(s) will be permanently deleted. This cannot be undone.")
        }
        .confirmationDialog("\(trash.adminPaths.count) protected item(s) in the Trash",
                            isPresented: Binding(get: { !trash.adminPaths.isEmpty },
                                                 set: { if !$0 { trash.adminPaths = [] } }),
                            titleVisibility: .visible) {
            Button("Delete as administrator", role: .destructive) { Task { await trash.deleteProtected() } }
            Button("Keep them", role: .cancel) { trash.adminPaths = [] }
        } message: {
            Text("macOS owns these items, so your password is needed once to delete them permanently.")
        }
        .help(trash.message ?? trash.error ?? "Permanently delete everything in the Trash")
    }
}
