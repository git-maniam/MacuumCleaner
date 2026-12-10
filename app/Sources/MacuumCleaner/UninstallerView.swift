import SwiftUI
import AppKit

@MainActor
final class UninstallerModel: ObservableObject {
    @Published var apps: [AppInfo] = []
    @Published var loading = false
    @Published var loaded = false
    @Published var error: String?
    @Published var message: String?
    @Published var selected: Set<String> = []

    func load() async {
        loading = true; error = nil
        defer { loading = false; loaded = true }
        do { apps = try await Core.listApps() } catch { self.error = error.localizedDescription }
    }
}

struct UninstallerView: View {
    @ObservedObject var model: UninstallerModel
    var trash: TrashModel
    @State private var search = ""
    @State private var sortKey = "Size"
    @State private var ascending = false
    @State private var chosen: AppInfo?
    @State private var batch = false

    private var filtered: [AppInfo] {
        let q = search.trimmingCharacters(in: .whitespaces)
        let words = q.split(separator: " ").map(String.init)
        let list = words.isEmpty ? model.apps : model.apps.filter { a in
            words.allSatisfy { (a.name + " " + a.bundle_path).localizedCaseInsensitiveContains($0) }
        }
        return list.sorted { a, b in
            switch sortKey {
            case "Size": return a.size == b.size ? a.name < b.name : (ascending ? a.size < b.size : a.size > b.size)
            case "Path":
                let c = a.bundle_path.localizedStandardCompare(b.bundle_path)
                return ascending ? c == .orderedAscending : c == .orderedDescending
            default:
                let c = a.name.localizedCaseInsensitiveCompare(b.name)
                return ascending ? c == .orderedAscending : c == .orderedDescending
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: .uninstaller, subtitle: "Remove apps together with their leftover files")
            HStack(spacing: 12) {
                TextField("Search apps by keyword", text: $search).textFieldStyle(.roundedBorder).frame(maxWidth: 260)
                Picker("Sort", selection: $sortKey) {
                    Text("Size").tag("Size"); Text("Name").tag("Name"); Text("Path").tag("Path")
                }.pickerStyle(.segmented).frame(width: 200).labelsHidden()
                Button { ascending.toggle() } label: { Image(systemName: ascending ? "arrow.up" : "arrow.down") }
                Spacer()
                if !model.selected.isEmpty {
                    Button(role: .destructive) { batch = true } label: {
                        Label("Uninstall \(model.selected.count) selected…", systemImage: "trash")
                    }.buttonStyle(.borderedProminent).tint(.red)
                    Button("Clear") { model.selected.removeAll() }
                }
                EmptyTrashButton(trash: trash)
                Button { Task { await model.load() } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                    .disabled(model.loading)
            }
            if let e = model.error { Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout) }
            if let m = model.message { Label(m, systemImage: "checkmark.seal.fill").foregroundStyle(.green).font(.callout) }
            if model.loading && model.apps.isEmpty {
                VStack(spacing: 12) { ProgressView().controlSize(.large); Text("Finding your apps…") }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(filtered) { app in
                    HStack(spacing: 10) {
                        Toggle("", isOn: Binding(
                            get: { model.selected.contains(app.bundle_path) },
                            set: { on in
                                if on { model.selected.insert(app.bundle_path) } else { model.selected.remove(app.bundle_path) }
                            })).labelsHidden()
                    Button { chosen = app } label: {
                        HStack(spacing: 12) {
                            Image(nsImage: NSWorkspace.shared.icon(forFile: app.bundle_path))
                                .resizable().frame(width: 36, height: 36)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(app.name).font(.body.weight(.medium))
                                if let v = app.version { Text("Version \(v)").font(.caption).foregroundStyle(.secondary) }
                            }
                            Spacer()
                            Text(formatBytes(app.size)).font(.callout.weight(.semibold)).monospacedDigit()
                            Image(systemName: "chevron.right").foregroundStyle(.tertiary)
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain)
                    }
                }
                .scrollContentBackground(.hidden)
                .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            }
        }
        .padding(24)
        .task { if !model.loaded { await model.load() } }
        .sheet(isPresented: $batch) {
            BatchUninstallSheet(apps: model.apps.filter { model.selected.contains($0.bundle_path) }) { msg in
                model.message = msg
                model.selected.removeAll()
                Task { await model.load() }
            }
        }
        .sheet(item: $chosen) { app in
            AppLeftoversSheet(app: app) { msg in
                model.message = msg
                Task { await model.load() }
            }
        }
    }
}

func skippedNote(_ r: RemoveResult) -> String {
    r.skipped.isEmpty ? "" :
        "; \(r.skipped.count) leftover item(s) are protected by macOS and were left in place (grant Full Disk Access to remove them)"
}

struct AppLeftoversSheet: View {
    let app: AppInfo
    let onDone: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var items: [ScanItem] = []
    @State private var selected: Set<String> = []
    @State private var loading = true
    @State private var working = false
    @State private var error: String?
    @State private var confirming = false
    @State private var needsAdmin = false

    private var chosenItems: [ScanItem] { items.filter { selected.contains($0.path) } }
    private var leftoverBytes: UInt64 { chosenItems.reduce(0) { $0 + $1.size } }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                Image(nsImage: NSWorkspace.shared.icon(forFile: app.bundle_path)).resizable().frame(width: 48, height: 48)
                VStack(alignment: .leading) {
                    Text(app.name).font(.title2.weight(.bold))
                    Text("App: \(formatBytes(app.size))").font(.callout).foregroundStyle(.secondary)
                }
                Spacer()
            }
            if let e = error { Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout) }
            if loading {
                HStack { ProgressView().controlSize(.small); Text("Looking for leftover files…") }
            } else if items.isEmpty {
                Text("No leftover files found. Only the app itself will be moved to the Trash.")
                    .foregroundStyle(.secondary)
            } else {
                Text("Leftover files").font(.headline)
                List(items) { item in
                    HStack(spacing: 10) {
                        Toggle("", isOn: Binding(
                            get: { selected.contains(item.path) },
                            set: { on in if on { selected.insert(item.path) } else { selected.remove(item.path) } }
                        )).labelsHidden()
                        VStack(alignment: .leading, spacing: 2) {
                            Text(displayName(item.path)).lineLimit(1)
                            Text(item.path).font(.caption2).foregroundStyle(.tertiary)
                                .lineLimit(1).truncationMode(.middle)
                            Text(item.reason).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        }
                        Spacer()
                        if !item.safe_to_remove { Pill(text: "Review", color: .orange) }
                        Text(formatBytes(item.size)).font(.callout).monospacedDigit()
                    }
                }.frame(minHeight: 200)
            }
            HStack {
                Text("Total to remove: \(formatBytes(app.size + leftoverBytes))")
                    .font(.callout.weight(.semibold))
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(role: .destructive) { confirming = true } label: { Label("Uninstall…", systemImage: "trash") }
                    .buttonStyle(.borderedProminent).tint(.red)
                    .disabled(loading || working)
            }
        }
        .padding(22)
        .frame(width: 600, height: 520)
        .task {
            do {
                items = try await Core.leftovers(bundlePath: app.bundle_path).items
                selected = Set(items.filter(\.safe_to_remove).map(\.path))
            } catch { self.error = error.localizedDescription }
            loading = false
        }
        .confirmationDialog("Move \(app.name) and \(selected.count) leftover item(s) to the Trash?",
                            isPresented: $confirming, titleVisibility: .visible) {
            Button("Move to Trash (\(formatBytes(app.size + leftoverBytes)))", role: .destructive) {
                working = true
                Task {
                    do {
                        let r = try await Core.removeApp(bundlePath: app.bundle_path, leftovers: chosenItems)
                        onDone("Uninstalled \(app.name): moved \(r.removed.count) item(s) to Trash, freed \(formatBytes(r.freed_bytes))" + skippedNote(r))
                        dismiss()
                    } catch {
                        let m = error.localizedDescription
                        if m.localizedCaseInsensitiveContains("permission denied") || m.contains("os error 13") {
                            needsAdmin = true
                        } else { self.error = m }
                    }
                    working = false
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Everything is moved to the Trash and can be restored from there.")
        }
        .confirmationDialog("\(app.name) is protected by macOS", isPresented: $needsAdmin, titleVisibility: .visible) {
            Button("Continue as administrator", role: .destructive) {
                working = true
                Task {
                    do {
                        let r = try await Core.removeAppAdmin(bundlePath: app.bundle_path, leftovers: chosenItems)
                        onDone("Uninstalled \(app.name) as administrator: moved \(r.removed.count) item(s) to Trash" + skippedNote(r))
                        dismiss()
                    } catch { self.error = error.localizedDescription }
                    working = false
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This app is owned by the system, so macOS will ask for your password to move it to the Trash. Only this app is affected.")
        }
    }
}


/// Uninstall several apps at once. Protected (root-owned) apps are collected
/// and moved behind a single administrator password prompt.
struct BatchUninstallSheet: View {
    let apps: [AppInfo]
    let onDone: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var leftovers: [String: [ScanItem]] = [:]
    @State private var loading = true
    @State private var working = false
    @State private var error: String?
    @State private var confirming = false

    private func chosen(_ app: AppInfo) -> [ScanItem] {
        (leftovers[app.bundle_path] ?? []).filter(\.safe_to_remove)
    }
    private var totalBytes: UInt64 {
        apps.reduce(0) { $0 + $1.size + chosen($1).reduce(0) { $0 + $1.size } }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Uninstall \(apps.count) apps").font(.title2.weight(.bold))
            Text("Each app and its safe leftover files go to the Trash. Review-level leftovers are kept; use a single app's screen to pick those.")
                .font(.callout).foregroundStyle(.secondary)
            if let e = error { Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout) }
            List(apps) { app in
                HStack(spacing: 10) {
                    Image(nsImage: NSWorkspace.shared.icon(forFile: app.bundle_path)).resizable().frame(width: 32, height: 32)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.name).font(.body.weight(.medium))
                        Text(loading ? "Looking for leftovers…" : "\(chosen(app).count) leftover item(s)")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(formatBytes(app.size + chosen(app).reduce(0) { $0 + $1.size }))
                        .font(.callout).monospacedDigit()
                }
            }.frame(minHeight: 220)
            HStack {
                Text("Total: \(formatBytes(totalBytes))").font(.callout.weight(.semibold))
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).disabled(working)
                Button(role: .destructive) { confirming = true } label: {
                    Label(working ? "Working…" : "Uninstall all…", systemImage: "trash")
                }.buttonStyle(.borderedProminent).tint(.red).disabled(loading || working)
            }
        }
        .padding(22).frame(width: 600, height: 500)
        .task {
            for app in apps {
                if let r = try? await Core.leftovers(bundlePath: app.bundle_path) {
                    leftovers[app.bundle_path] = r.items
                }
            }
            loading = false
        }
        .confirmationDialog("Move \(apps.count) apps and their leftovers to the Trash?",
                            isPresented: $confirming, titleVisibility: .visible) {
            Button("Move to Trash (\(formatBytes(totalBytes)))", role: .destructive) { run() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Items go to the Trash and can be restored. If some apps are protected by macOS you will be asked for your password once.")
        }
    }

    private func run() {
        working = true; error = nil
        Task {
            var done: [String] = []
            var failed: [String] = []
            var needAdmin: [AppInfo] = []
            var freed: UInt64 = 0
            var skippedLeft = 0
            for app in apps {
                do {
                    let r = try await Core.removeApp(bundlePath: app.bundle_path, leftovers: chosen(app))
                    done.append(app.name); freed += r.freed_bytes; skippedLeft += r.skipped.count
                } catch {
                    let m = error.localizedDescription
                    if m.localizedCaseInsensitiveContains("permission denied") || m.contains("os error 13") {
                        needAdmin.append(app)
                    } else { failed.append("\(app.name): \(m)") }
                }
            }
            if !needAdmin.isEmpty {
                do {
                    let r = try await Core.removeAppsAdmin(needAdmin.map { ($0.bundle_path, chosen($0)) })
                    let removedBundles = Set(r.removed)
                    for a in needAdmin {
                        if removedBundles.contains(a.bundle_path) || !FileManager.default.fileExists(atPath: a.bundle_path) {
                            done.append(a.name)
                        } else { failed.append("\(a.name): not removed") }
                    }
                    freed += r.freed_bytes
                } catch {
                    failed.append(contentsOf: needAdmin.map { "\($0.name): \(error.localizedDescription)" })
                }
            }
            working = false
            if failed.isEmpty {
                onDone("Uninstalled \(done.count) app(s), freed \(formatBytes(freed))"
                       + (skippedLeft > 0 ? "; \(skippedLeft) protected leftover(s) kept (grant Full Disk Access to remove them)" : ""))
                dismiss()
            } else {
                error = "Uninstalled \(done.count); failed:\n" + failed.joined(separator: "\n")
            }
        }
    }
}
