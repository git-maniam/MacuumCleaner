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
    @Published var scannedCount: UInt64 = 0
    /// Scanner id -> title/items, in scanner order (for grouped display).
    @Published var reports: [(id: String, title: String, items: [ScanItem])] = []
    private var currentHandle: UInt64?
    private var cancelRequested = false
    /// Keyword filter (all words must match path, name or reason) and sort order.
    /// Trash items macOS wouldn't let us delete normally; offered an admin delete.
    @Published var adminTrashPaths: [String] = []
    @Published var query = ""
    @Published var sortKey: SortKey = .size
    @Published var ascending = false

    enum SortKey: String, CaseIterable, Identifiable {
        case size = "Size", path = "Path"
        var id: String { rawValue }
    }

    /// When false (Duplicates) nothing is ticked after a scan; the user opts in.
    let preselectSafe: Bool

    init(scannerIDs: [String], preselectSafe: Bool = true) {
        self.scannerIDs = scannerIDs
        self.preselectSafe = preselectSafe
    }

    /// Ticks every item the engine marks safe (for Duplicates: the extra copies,
    /// never the keeper), limited to what the current search shows.
    func selectAllExtras() {
        for i in items where i.safe_to_remove && matches(i) { selected.insert(i.path) }
    }

    func matches(_ item: ScanItem) -> Bool {
        let words = query.split(separator: " ").map(String.init)
        if words.isEmpty { return true }
        let hay = item.path + " " + item.reason
        return words.allSatisfy { hay.localizedCaseInsensitiveContains($0) }
    }
    func sorted(_ list: [ScanItem]) -> [ScanItem] {
        list.sorted { a, b in
            switch sortKey {
            case .size:
                if a.size != b.size { return ascending ? a.size < b.size : a.size > b.size }
                return a.path < b.path
            case .path:
                let c = a.path.localizedStandardCompare(b.path)
                return ascending ? c == .orderedAscending : c == .orderedDescending
            }
        }
    }
    /// Items matching the current keyword, in the chosen order.
    var visibleItems: [ScanItem] { sorted(items.filter(matches)) }
    var isFiltering: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    func selectVisible(_ on: Bool) {
        for i in items where matches(i) {
            if on { selected.insert(i.path) } else { selected.remove(i.path) }
        }
    }

    /// Only items that are both ticked AND visible under the current keyword,
    /// so a search never removes anything outside what the user can see.
    var selectedItems: [ScanItem] { items.filter { selected.contains($0.path) && matches($0) } }
    var selectedBytes: UInt64 { selectedItems.reduce(0) { $0 + $1.size } }

    func cancel() {
        cancelRequested = true
        if let h = currentHandle { Core.scanCancel(h) }
    }

    /// Runs one scanner via the async start/poll/result path.
    private func runScanner(_ id: String, base: UInt64) async throws -> ScanReport? {
        let h = try Core.scanStart(id)
        currentHandle = h
        defer { currentHandle = nil }
        if cancelRequested { Core.scanCancel(h) }
        while true {
            try? await Task.sleep(nanoseconds: 300_000_000)
            let st = try Core.scanStatus(h)
            scannedCount = base + st.scanned
            switch st.state {
            case "running": continue
            case "done": return try Core.scanResult(h)
            case "cancelled": _ = try? Core.scanResult(h); return nil
            default:
                _ = try? Core.scanResult(h)
                throw FFIError(message: st.error ?? "scan failed")
            }
        }
    }

    func scan() async {
        scanning = true; error = nil; message = nil
        cancelRequested = false; scannedCount = 0
        defer { scanning = false; hasScanned = true }
        var all: [ScanItem] = []
        var reps: [(id: String, title: String, items: [ScanItem])] = []
        var errors: [String] = []
        for id in scannerIDs {
            if cancelRequested { break }
            do {
                if let r = try await runScanner(id, base: scannedCount) {
                    all += r.items
                    reps.append((r.id, r.title, r.items))
                }
            } catch { errors.append("\(id): \(error.localizedDescription)") }
        }
        items = all
        reports = reps
        // Default-check only items the engine flags as safe.
        selected = preselectSafe ? Set(all.filter(\.safe_to_remove).map(\.path)) : []
        if !errors.isEmpty { error = errors.joined(separator: "\n") }
        if cancelRequested { message = "Scan cancelled" }
    }

    func deleteProtectedTrash() async {
        let paths = adminTrashPaths
        adminTrashPaths = []
        do {
            let r = try await Core.deleteTrashAdmin(paths: paths)
            await scan()
            message = "Emptied \(r.removed.count) protected item(s) from the Trash"
                + (r.skipped.isEmpty ? "" : "; \(r.skipped.count) could not be removed")
        } catch { self.error = error.localizedDescription }
    }

    /// Must only be invoked from the confirmation dialog's action.
    func removeSelected() async {
        let toRemove = selectedItems
        guard !toRemove.isEmpty else { return }
        do {
            let r = try await Core.remove(toRemove)
            let trashOnly = toRemove.allSatisfy { $0.path.contains("/.Trash/") }
            let protectedTrash = r.skipped.filter { $0.contains("/.Trash/") && FileManager.default.fileExists(atPath: $0) }
            let verb = trashOnly ? "Deleted" : "Moved"
            let msg = trashOnly ? "Emptied \(r.removed.count) item(s) from the Trash, freed \(formatBytes(r.freed_bytes))"
                : "\(verb) \(r.removed.count) item(s), freed \(formatBytes(r.freed_bytes))"
                + (r.skipped.isEmpty ? "" : "; skipped \(r.skipped.count)")
            await scan()
            message = msg
            adminTrashPaths = protectedTrash
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Keyword search + sort controls shared by every list tab.
struct SearchSortBar: View {
    @ObservedObject var model: ScanModel
    let tint: Color
    let removable: Bool
    var showExtras = false
    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("Search by keyword, e.g. Antigravity", text: $model.query)
                    .textFieldStyle(.plain)
                if model.isFiltering {
                    Button { model.query = "" } label: { Image(systemName: "xmark.circle.fill") }
                        .buttonStyle(.plain).foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 8).padding(.vertical, 5)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 8))
            .frame(maxWidth: 320)
            Picker("Sort", selection: $model.sortKey) {
                ForEach(ScanModel.SortKey.allCases) { Text($0.rawValue).tag($0) }
            }.pickerStyle(.segmented).frame(width: 130).labelsHidden()
            Button { model.ascending.toggle() } label: {
                Image(systemName: model.ascending ? "arrow.up" : "arrow.down")
            }.help(model.ascending ? "Ascending" : "Descending")
            Spacer()
            if model.isFiltering {
                Text("\(model.visibleItems.count) of \(model.items.count) shown")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if showExtras {
                Button("Select all extras") { model.selectAllExtras() }
                Button("Clear") { model.selected.removeAll() }
            }
            if removable && model.isFiltering && !showExtras {
                Button("Select matches") { model.selectVisible(true) }
                Button("Clear") { model.selectVisible(false) }
            }
        }
    }
}

struct ScanResultList: View {
    @ObservedObject var model: ScanModel
    let removable: Bool
    let section: Section
    var grouped = false
    var trash: TrashModel? = nil
    @State private var confirming = false
    private var scannedOnce: Bool { model.hasScanned }
    private var trashOnlySelection: Bool {
        let sel = model.selectedItems
        return !sel.isEmpty && sel.allSatisfy { $0.path.contains("/.Trash/") }
    }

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
                if model.scanning {
                    ProgressView().controlSize(.small)
                    Button("Cancel") { model.cancel() }.controlSize(.large)
                }
                Spacer()
                if removable, let trash { EmptyTrashButton(trash: trash) }
                if removable && !model.items.isEmpty {
                    Pill(text: "\(model.selectedItems.count) selected · \(formatBytes(model.selectedBytes))", color: section.color)
                    Button(role: .destructive) { confirming = true } label: {
                        Label(trashOnlySelection ? "Empty Trash Now…" : "Move to Trash…",
                              systemImage: trashOnlySelection ? "trash.slash" : "trash")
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
            if !model.items.isEmpty {
                SearchSortBar(model: model, tint: section.color, removable: removable, showExtras: section == .duplicates)
            }
            if model.items.isEmpty && model.scanning {
                VStack(spacing: 14) {
                    ProgressView().controlSize(.large)
                    Text("Scanning your Mac…").font(.headline)
                    Text("\(model.scannedCount) files scanned").font(.callout).monospacedDigit()
                    Button("Cancel") { model.cancel() }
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
            } else if model.isFiltering && model.visibleItems.isEmpty {
                Text("No results match \"\(model.query)\"")
                    .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if grouped {
                GroupedCleanupList(model: model, section: section)
            } else {
                List(model.visibleItems) { item in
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
            "\(model.adminTrashPaths.count) protected item(s) in the Trash",
            isPresented: Binding(get: { !model.adminTrashPaths.isEmpty }, set: { if !$0 { model.adminTrashPaths = [] } }),
            titleVisibility: .visible
        ) {
            Button("Delete as administrator", role: .destructive) { Task { await model.deleteProtectedTrash() } }
            Button("Keep them", role: .cancel) { model.adminTrashPaths = [] }
        } message: {
            Text("macOS owns these items, so your password is needed once to delete them permanently.")
        }
        .confirmationDialog(
            trashOnlySelection ? "Permanently delete \(model.selectedItems.count) item(s) from the Trash?"
                               : "Move \(model.selectedItems.count) item(s) to Trash?",
            isPresented: $confirming, titleVisibility: .visible
        ) {
            Button(trashOnlySelection ? "Empty Trash Now (\(formatBytes(model.selectedBytes)))"
                                      : "Move to Trash (\(formatBytes(model.selectedBytes)))", role: .destructive) {
                Task { await model.removeSelected() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(model.selectedItems.contains(where: { $0.path.contains("/.Trash/") })
                 ? "Items already in the Trash are deleted permanently and cannot be restored. Everything else goes to the Trash."
                 : model.isFiltering
                 ? "Only the selected items matching \"\(model.query)\" are moved; everything else is untouched. They can be restored from the Trash."
                 : "Items are moved to the Trash and can be restored from there.")
        }
    }
}

struct CleanupView: View {
    @ObservedObject var model: ScanModel
    var trash: TrashModel
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: .cleanup, subtitle: "Caches, logs, updater leftovers and unused languages")
            ScanResultList(model: model, removable: true, section: .cleanup, grouped: true, trash: trash)
        }.padding(24)
    }
}

struct ListScanView: View {
    let section: Section
    let removable: Bool
    var subtitle: String? = nil
    @ObservedObject var model: ScanModel
    var trash: TrashModel? = nil

    init(section: Section, model: ScanModel, removable: Bool, subtitle: String? = nil, trash: TrashModel? = nil) {
        self.section = section; self.removable = removable; self.trash = trash
        self.model = model; self.subtitle = subtitle
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: section, subtitle: subtitle)
            ScanResultList(model: model, removable: removable, section: section, trash: trash)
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

/// App folder for cache items: the folder under Application Support / Library/Caches.
func appGroup(_ path: String) -> String {
    let comps = path.split(separator: "/").map(String.init)
    for marker in ["Application Support", "Caches", "Containers", "Logs"] {
        if let i = comps.firstIndex(of: marker), i + 1 < comps.count - 0 {
            return comps[i + 1]
        }
    }
    return URL(fileURLWithPath: path).deletingLastPathComponent().lastPathComponent
}

struct GroupedCleanupList: View {
    @ObservedObject var model: ScanModel
    let section: Section
    @State private var expanded: Set<String> = []
    @State private var seeded = false

    private func triState(_ items: [ScanItem]) -> Int {
        let n = items.filter { model.selected.contains($0.path) }.count
        return n == 0 ? 0 : (n == items.count ? 2 : 1)
    }
    private func toggle(_ items: [ScanItem]) {
        if triState(items) == 2 { items.forEach { model.selected.remove($0.path) } }
        else { items.forEach { model.selected.insert($0.path) } }
    }
    private func total(_ items: [ScanItem]) -> UInt64 { items.reduce(0) { $0 + $1.size } }

    private func checkbox(_ items: [ScanItem]) -> some View {
        let t = triState(items)
        return Button { toggle(items) } label: {
            Image(systemName: t == 2 ? "checkmark.square.fill" : (t == 1 ? "minus.square.fill" : "square"))
                .foregroundStyle(t == 0 ? Color.secondary : section.color)
                .font(.title3)
        }.buttonStyle(.plain)
    }

    private func header(_ title: String, _ items: [ScanItem]) -> some View {
        HStack(spacing: 10) {
            checkbox(items)
            Text(title).font(.headline)
            Pill(text: "\(items.count)", color: section.color)
            Spacer()
            Text(formatBytes(total(items))).font(.callout.weight(.semibold)).monospacedDigit()
        }
    }

    private func row(_ item: ScanItem) -> some View {
        HStack(spacing: 10) {
            Toggle("", isOn: Binding(
                get: { model.selected.contains(item.path) },
                set: { on in if on { model.selected.insert(item.path) } else { model.selected.remove(item.path) } }
            )).labelsHidden()
            VStack(alignment: .leading, spacing: 2) {
                Text(displayName(item.path)).font(.body.weight(.medium)).lineLimit(1)
                Text(item.path).font(.caption2).foregroundStyle(.tertiary).lineLimit(1).truncationMode(.middle)
                Text(item.reason).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            Spacer()
            Pill(text: item.safe_to_remove ? "Safe" : "Review", color: item.safe_to_remove ? .green : .orange)
            Text(formatBytes(item.size)).font(.callout).monospacedDigit().frame(minWidth: 70, alignment: .trailing)
        }.padding(.vertical, 2)
    }

    private func binding(_ key: String) -> Binding<Bool> {
        Binding(get: { model.isFiltering || expanded.contains(key) },
                set: { on in if on { expanded.insert(key) } else { expanded.remove(key) } })
    }

    var body: some View {
        VStack(spacing: 8) {
            HStack {
                Image(systemName: "checklist").foregroundStyle(section.color)
                Text("\(model.selectedItems.count) items · \(formatBytes(model.selectedBytes)) selected")
                    .font(.callout.weight(.semibold))
                Spacer()
            }.padding(.horizontal, 4)
            List {
                ForEach(model.reports.filter { r in r.items.contains(where: model.matches) }, id: \.id) { rep in
                    let sorted = model.sorted(rep.items.filter(model.matches))
                    DisclosureGroup(isExpanded: binding(rep.id)) {
                        if rep.id == "cleanup.caches" {
                            let byApp = Dictionary(grouping: sorted, by: { appGroup($0.path) })
                            let apps = byApp.keys.sorted {
                                model.sortKey == .path
                                    ? (model.ascending ? $0 < $1 : $0 > $1)
                                    : (model.ascending ? total(byApp[$0]!) < total(byApp[$1]!) : total(byApp[$0]!) > total(byApp[$1]!))
                            }
                            ForEach(apps, id: \.self) { app in
                                let its = byApp[app]!
                                if its.count == 1 { row(its[0]) }
                                else {
                                    DisclosureGroup(isExpanded: binding(rep.id + "/" + app)) {
                                        ForEach(its) { row($0) }
                                    } label: { header(app, its) }
                                }
                            }
                        } else {
                            ForEach(sorted) { row($0) }
                        }
                    } label: { header(rep.title, sorted) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .onAppear { seed() }
        .onChange(of: model.reports.map(\.id)) { _ in seeded = false; seed() }
        .onChange(of: model.hasScanned) { _ in seeded = false; seed() }
    }

    private func seed() {
        guard !seeded, !model.reports.isEmpty else { return }
        seeded = true
        expanded = Set(model.reports.filter { $0.items.count <= 5 }.map(\.id))
    }
}
