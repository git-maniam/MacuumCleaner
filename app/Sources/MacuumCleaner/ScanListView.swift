import SwiftUI

/// Shared state for scan + select + confirm-then-remove flows.
@MainActor
final class ScanModel: ObservableObject {
    let scannerIDs: [String]
    @Published var items: [ScanItem] = []
    @Published var selected: Set<String> = []
    @Published var scanning = false
    @Published var message: String?
    @Published var error: String?

    init(scannerIDs: [String]) { self.scannerIDs = scannerIDs }

    var selectedItems: [ScanItem] { items.filter { selected.contains($0.path) } }
    var selectedBytes: UInt64 { selectedItems.reduce(0) { $0 + $1.size } }

    func scan() async {
        scanning = true; error = nil; message = nil
        defer { scanning = false }
        var all: [ScanItem] = []
        var errors: [String] = []
        for id in scannerIDs {
            do { all += try await Core.scan(id).items }
            catch { errors.append("\(id): \(error.localizedDescription)") }
        }
        items = all
        // Default-check only items the engine flags as safe.
        selected = Set(all.filter(\.safe_to_remove).map(\.path))
        if !errors.isEmpty { error = errors.joined(separator: "\n") }
    }

    /// Must only be invoked from the confirmation dialog's action.
    func removeSelected() async {
        let toRemove = selectedItems
        guard !toRemove.isEmpty else { return }
        do {
            let r = try await Core.remove(toRemove)
            message = "Moved \(r.removed.count) item(s) to Trash, freed \(formatBytes(r.freed_bytes))"
                + (r.skipped.isEmpty ? "" : "; skipped \(r.skipped.count)")
            await scan()
            message = message  // keep
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct ScanResultList: View {
    @ObservedObject var model: ScanModel
    let removable: Bool
    @State private var confirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Button(model.scanning ? "Scanning…" : "Scan") { Task { await model.scan() } }
                    .disabled(model.scanning)
                if model.scanning { ProgressView().controlSize(.small) }
                Spacer()
                if removable {
                    Text("\(model.selected.count) selected, \(formatBytes(model.selectedBytes))")
                        .foregroundStyle(.secondary)
                    Button("Move to Trash…") { confirming = true }
                        .disabled(model.selected.isEmpty || model.scanning)
                }
            }
            if let e = model.error { Text(e).foregroundStyle(.red).font(.callout) }
            if let m = model.message { Text(m).foregroundStyle(.green).font(.callout) }
            List(model.items) { item in
                HStack(alignment: .top) {
                    if removable {
                        Toggle("", isOn: Binding(
                            get: { model.selected.contains(item.path) },
                            set: { on in
                                if on { model.selected.insert(item.path) } else { model.selected.remove(item.path) }
                            })).labelsHidden()
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.path).lineLimit(1).truncationMode(.middle)
                        Text(item.reason).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(formatBytes(item.size)).monospacedDigit()
                }
            }
        }
        .confirmationDialog(
            "Move \(model.selected.count) item(s) to Trash?",
            isPresented: $confirming, titleVisibility: .visible
        ) {
            Button("Move to Trash (\(formatBytes(model.selectedBytes)))", role: .destructive) {
                Task { await model.removeSelected() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Items are moved to the Trash and can be restored from there.")
        }
    }
}

struct CleanupView: View {
    @StateObject private var model = ScanModel(scannerIDs: [
        "cleanup.caches", "cleanup.logs", "cleanup.trash",
        "cleanup.updater_leftovers", "cleanup.unused_languages",
    ])
    var body: some View {
        VStack(alignment: .leading) {
            Text("Cleanup").font(.largeTitle)
            Text("Caches, logs, Trash, updater leftovers and unused languages.").foregroundStyle(.secondary)
            ScanResultList(model: model, removable: true)
        }.padding(24)
    }
}

struct ListScanView: View {
    let title: String
    let blurb: String
    let removable: Bool
    @StateObject private var model: ScanModel

    init(title: String, scannerIDs: [String], blurb: String, removable: Bool) {
        self.title = title; self.blurb = blurb; self.removable = removable
        _model = StateObject(wrappedValue: ScanModel(scannerIDs: scannerIDs))
    }

    var body: some View {
        VStack(alignment: .leading) {
            Text(title).font(.largeTitle)
            Text(blurb).foregroundStyle(.secondary)
            ScanResultList(model: model, removable: removable)
        }.padding(24)
    }
}
