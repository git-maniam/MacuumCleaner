import SwiftUI

/// Shared state for scan + select + confirm-then-remove flows.
@MainActor
final class ScanModel: ObservableObject {
    let scannerIDs: [String]
    @Published var items: [ScanItem] = []
    @Published var selected: Set<String> = []
    @Published var scanning = false
    @Published var hasScanned = false
    @Published var message: String?
    @Published var error: String?

    init(scannerIDs: [String]) { self.scannerIDs = scannerIDs }

    var selectedItems: [ScanItem] { items.filter { selected.contains($0.path) } }
    var selectedBytes: UInt64 { selectedItems.reduce(0) { $0 + $1.size } }

    func scan() async {
        scanning = true; error = nil; message = nil
        defer { scanning = false; hasScanned = true }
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
    let section: Section
    @State private var confirming = false
    private var scannedOnce: Bool { model.hasScanned }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Button {
                    Task { await model.scan() }
                } label: {
                    Label(model.scanning ? "Scanning…" : (scannedOnce ? "Rescan" : "Scan"),
                          systemImage: model.scanning ? "hourglass" : "magnifyingglass")
                        .frame(minWidth: 90)
                }
                .buttonStyle(.borderedProminent).tint(section.color).controlSize(.large)
                .disabled(model.scanning)
                if model.scanning { ProgressView().controlSize(.small) }
                Spacer()
                if removable && !model.items.isEmpty {
                    Pill(text: "\(model.selected.count) selected · \(formatBytes(model.selectedBytes))", color: section.color)
                    Button(role: .destructive) { confirming = true } label: {
                        Label("Move to Trash…", systemImage: "trash")
                    }
                    .buttonStyle(.borderedProminent).tint(.red).controlSize(.large)
                    .disabled(model.selected.isEmpty || model.scanning)
                }
            }
            if let e = model.error {
                Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout)
            }
            if let m = model.message {
                Label(m, systemImage: "checkmark.seal.fill").foregroundStyle(.green).font(.callout)
            }
            if model.items.isEmpty && model.scanning {
                VStack(spacing: 14) {
                    ProgressView().controlSize(.large)
                    Text("Scanning your Mac…").font(.headline)
                    Text("This can take a few minutes for large folders. You can switch tabs; the scan keeps running.")
                        .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }.frame(maxWidth: .infinity, maxHeight: .infinity).padding(40)
            } else if model.items.isEmpty {
                VStack(spacing: 10) {
                    Image(systemName: scannedOnce ? "checkmark.circle.fill" : section.icon)
                        .font(.system(size: 48)).foregroundStyle(scannedOnce ? .green : section.color.opacity(0.7))
                    Text(scannedOnce ? "Nothing found. You're all clean!" : "Press Scan to get started")
                        .foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(model.items) { item in
                    let st = kindStyle(item.kind)
                    HStack(spacing: 12) {
                        if removable {
                            Toggle("", isOn: Binding(
                                get: { model.selected.contains(item.path) },
                                set: { on in
                                    if on { model.selected.insert(item.path) } else { model.selected.remove(item.path) }
                                })).labelsHidden()
                        }
                        IconTile(symbol: st.symbol,
                                 fill: LinearGradient(colors: [st.color, st.color.opacity(0.6)],
                                                      startPoint: .topLeading, endPoint: .bottomTrailing),
                                 size: 32)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(displayName(item.path)).font(.body.weight(.medium)).lineLimit(1)
                            Text(item.path).font(.caption2).foregroundStyle(.tertiary)
                                .lineLimit(1).truncationMode(.middle)
                            Text(item.reason).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        }
                        Spacer()
                        if removable {
                            Pill(text: item.safe_to_remove ? "Safe" : "Review", color: item.safe_to_remove ? .green : .orange)
                        }
                        Text(formatBytes(item.size)).font(.callout.weight(.semibold)).monospacedDigit()
                            .frame(minWidth: 70, alignment: .trailing)
                    }
                    .padding(.vertical, 3)
                }
                .scrollContentBackground(.hidden)
                .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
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
    @ObservedObject var model: ScanModel
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: .cleanup, subtitle: "Caches, logs, Trash, updater leftovers and unused languages")
            ScanResultList(model: model, removable: true, section: .cleanup)
        }.padding(24)
    }
}

struct ListScanView: View {
    let section: Section
    let removable: Bool
    @ObservedObject var model: ScanModel

    init(section: Section, model: ScanModel, removable: Bool) {
        self.section = section; self.removable = removable
        self.model = model
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: section)
            ScanResultList(model: model, removable: removable, section: section)
        }.padding(24)
    }
}

/// "Parent › name" so rows like many different "Cache" folders are distinguishable.
func displayName(_ path: String) -> String {
    let url = URL(fileURLWithPath: path)
    let name = url.lastPathComponent
    let parent = url.deletingLastPathComponent().lastPathComponent
    if parent.isEmpty || parent == "/" || parent == NSUserName() { return name }
    return "\(parent) › \(name)"
}
