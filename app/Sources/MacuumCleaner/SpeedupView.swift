import SwiftUI

@MainActor
final class SpeedupModel: ObservableObject {
    @Published var items: [LoginItem] = []
    @Published var memory: MemoryStats?
    @Published var loading = false
    @Published var loaded = false
    @Published var error: String?
    @Published var query = ""
    @Published var sortKey: Key = .name
    @Published var ascending = true

    enum Key: String, CaseIterable, Identifiable {
        case name = "Name", path = "Path", kind = "Kind"
        var id: String { rawValue }
    }

    static func kind(_ i: LoginItem) -> String {
        if i.source_dir.contains("LaunchDaemons") { return "Launch Daemon" }
        if i.source_dir.hasPrefix(NSHomeDirectory()) { return "User Agent" }
        return "Launch Agent"
    }

    var visible: [LoginItem] {
        let words = query.split(separator: " ").map(String.init)
        let f = items.filter { i in
            let hay = [i.label, i.program ?? "", i.plist_path, Self.kind(i)].joined(separator: " ")
            return words.allSatisfy { hay.localizedCaseInsensitiveContains($0) }
        }
        return f.sorted { a, b in
            let l: String, r: String
            switch sortKey {
            case .name: l = a.label; r = b.label
            case .path: l = a.plist_path; r = b.plist_path
            case .kind: l = Self.kind(a) + a.label; r = Self.kind(b) + b.label
            }
            let c = l.localizedStandardCompare(r)
            return ascending ? c == .orderedAscending : c == .orderedDescending
        }
    }

    func load() async {
        loading = true; error = nil
        defer { loading = false; loaded = true }
        do { items = try await Core.loginItems() } catch { self.error = error.localizedDescription }
        do { memory = try await Core.memoryStats() } catch {
            self.error = [self.error, error.localizedDescription].compactMap { $0 }.joined(separator: "\n")
        }
    }
}

struct SpeedupView: View {
    @ObservedObject var model: SpeedupModel

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HeaderBanner(section: .speedup, subtitle: "Login and launch items, and memory use (read-only; nothing is disabled here)")
            HStack(spacing: 12) {
                Button { Task { await model.load() } } label: {
                    Label(model.loading ? "Loading…" : (model.loaded ? "Refresh" : "Load"),
                          systemImage: model.loading ? "hourglass" : "arrow.clockwise").frame(minWidth: 90)
                }
                .buttonStyle(.borderedProminent).tint(Section.speedup.color).controlSize(.large)
                .disabled(model.loading)
                if model.loading { ProgressView().controlSize(.small) }
                Spacer()
            }
            if let e = model.error {
                Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout)
            }
            if let m = model.memory { MemorySection(m: m) }
            if model.loaded || !model.items.isEmpty { itemsSection } else {
                VStack(spacing: 10) {
                    Image(systemName: "bolt").font(.system(size: 48)).foregroundStyle(Section.speedup.color.opacity(0.7))
                    Text("Press Load to list launch items and memory use").foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .padding(24)
        .task { if !model.loaded { await model.load() } }
    }

    private var itemsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Search login items", text: $model.query).textFieldStyle(.plain)
                    if !model.query.isEmpty {
                        Button { model.query = "" } label: { Image(systemName: "xmark.circle.fill") }
                            .buttonStyle(.plain).foregroundStyle(.secondary)
                    }
                }
                .padding(.horizontal, 8).padding(.vertical, 5)
                .background(cardFill, in: RoundedRectangle(cornerRadius: 8))
                .frame(maxWidth: 320)
                Picker("Sort", selection: $model.sortKey) {
                    ForEach(SpeedupModel.Key.allCases) { Text($0.rawValue).tag($0) }
                }.pickerStyle(.segmented).frame(width: 190).labelsHidden()
                Button { model.ascending.toggle() } label: {
                    Image(systemName: model.ascending ? "arrow.up" : "arrow.down")
                }
                Spacer()
                Text("\(model.visible.count) of \(model.items.count) items")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if model.visible.isEmpty {
                Text(model.items.isEmpty ? "No launch items found (system folders may need Full Disk Access)." : "No results match \"\(model.query)\"")
                    .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(model.visible) { item in
                    HStack(spacing: 12) {
                        IconTile(symbol: "bolt.fill",
                                 fill: LinearGradient(colors: [.yellow, .orange.opacity(0.7)], startPoint: .topLeading, endPoint: .bottomTrailing),
                                 size: 32)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.label).font(.body.weight(.medium)).lineLimit(1)
                            Text(item.program ?? "(no program)").font(.caption).foregroundStyle(.secondary)
                                .lineLimit(1).truncationMode(.middle)
                            Text(item.plist_path).font(.caption2).foregroundStyle(.tertiary)
                                .lineLimit(1).truncationMode(.middle)
                        }
                        Spacer()
                        if item.run_at_load { Pill(text: "Runs at load", color: .green) }
                        Pill(text: SpeedupModel.kind(item), color: .indigo)
                    }.padding(.vertical, 3)
                }
                .scrollContentBackground(.hidden)
                .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            }
        }
    }
}

struct MemorySection: View {
    let m: MemoryStats
    private var total: UInt64 { m.free_bytes + m.active_bytes + m.inactive_bytes + m.wired_bytes + m.compressed_bytes }
    private var parts: [(String, UInt64, Color)] {
        [("Active", m.active_bytes, .blue), ("Wired", m.wired_bytes, .red),
         ("Compressed", m.compressed_bytes, .purple), ("Inactive", m.inactive_bytes, .orange),
         ("Free", m.free_bytes, .green)]
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Memory").font(.headline)
            GeometryReader { geo in
                HStack(spacing: 1) {
                    ForEach(parts, id: \.0) { p in
                        Rectangle().fill(p.2)
                            .frame(width: max(1, geo.size.width * CGFloat(Double(p.1) / Double(max(total, 1)))))
                    }
                }.clipShape(RoundedRectangle(cornerRadius: 6))
            }.frame(height: 16)
            HStack(spacing: 10) {
                ForEach(parts, id: \.0) { p in
                    StatCard(title: p.0, value: formatBytes(p.1), symbol: "memorychip", color: p.2)
                }
            }
        }
    }
}
