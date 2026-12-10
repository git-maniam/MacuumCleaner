import SwiftUI

@MainActor
final class DiskMapModel: ObservableObject {
    @Published var root: DiskNode?
    /// Drill-down path; last element is the node being shown.
    @Published var stack: [DiskNode] = []
    @Published var scanning = false
    @Published var error: String?
    @Published var query = ""
    @Published var loadingSub = false

    var current: DiskNode? { stack.last }

    func scan() async {
        scanning = true; error = nil
        defer { scanning = false }
        do {
            let r = try await Core.diskMap(root: Core.root, maxDepth: 3)
            root = r; stack = [r]; query = ""
        } catch { self.error = error.localizedDescription }
    }

    func drill(_ n: DiskNode) async {
        guard n.is_dir, !n.is_other, n.size > 0 else { return }
        query = ""
        if !n.children.isEmpty { stack.append(n); return }
        // Beyond the pre-scanned depth: scan that folder on demand.
        loadingSub = true; defer { loadingSub = false }
        do { stack.append(try await Core.diskMap(root: n.path, maxDepth: 3)) }
        catch { self.error = error.localizedDescription }
    }

    func jump(to index: Int) {
        guard index < stack.count else { return }
        stack = Array(stack[...index]); query = ""
    }

    func visibleChildren() -> [DiskNode] {
        guard let c = current else { return [] }
        let words = query.split(separator: " ").map(String.init)
        return c.children.filter { n in words.allSatisfy { (n.path + " " + n.name).localizedCaseInsensitiveContains($0) } }
    }
}

private let palette: [Color] = [.blue, .pink, .orange, .purple, .teal, .green, .indigo, .red, .mint, .cyan, .brown, .yellow]
private func color(for i: Int, other: Bool) -> Color { other ? .gray : palette[i % palette.count] }

/// Squarified treemap layout (Bruls et al.). Returns a rect per input, in order.
func squarify(_ sizes: [Double], in rect: CGRect) -> [CGRect] {
    var out = [CGRect](repeating: .zero, count: sizes.count)
    let total = sizes.reduce(0, +)
    guard total > 0, rect.width > 0, rect.height > 0 else { return out }
    let scale = Double(rect.width * rect.height) / total
    let areas = sizes.map { $0 * scale }
    var r = rect
    var i = 0
    func worst(_ row: ArraySlice<Double>, _ side: Double) -> Double {
        let s = row.reduce(0, +)
        guard let mx = row.max(), let mn = row.min(), mn > 0, side > 0 else { return .infinity }
        return max(side * side * mx / (s * s), s * s / (side * side * mn))
    }
    while i < areas.count {
        let side = Double(min(r.width, r.height))
        var j = i + 1
        while j < areas.count, worst(areas[i...j], side) <= worst(areas[i..<j], side) { j += 1 }
        let row = areas[i..<j]
        let s = row.reduce(0, +)
        if r.width >= r.height {
            let w = CGFloat(s / Double(r.height)); var y = r.minY
            for k in i..<j { let h = CGFloat(areas[k] / Double(w)); out[k] = CGRect(x: r.minX, y: y, width: w, height: h); y += h }
            r = CGRect(x: r.minX + w, y: r.minY, width: max(0, r.width - w), height: r.height)
        } else {
            let h = CGFloat(s / Double(r.width)); var x = r.minX
            for k in i..<j { let w = CGFloat(areas[k] / Double(h)); out[k] = CGRect(x: x, y: r.minY, width: w, height: h); x += w }
            r = CGRect(x: r.minX, y: r.minY + h, width: r.width, height: max(0, r.height - h))
        }
        i = j
    }
    return out
}

struct DiskMapView: View {
    @ObservedObject var model: DiskMapModel

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HeaderBanner(section: .diskMap, subtitle: "See where space goes. Click a folder to drill in (read-only)")
            HStack(spacing: 12) {
                Button { Task { await model.scan() } } label: {
                    Label(model.scanning ? "Scanning…" : (model.root == nil ? "Scan" : "Rescan"),
                          systemImage: model.scanning ? "hourglass" : "magnifyingglass").frame(minWidth: 90)
                }
                .buttonStyle(.borderedProminent).tint(Section.diskMap.color).controlSize(.large)
                .disabled(model.scanning)
                if model.scanning || model.loadingSub { ProgressView().controlSize(.small) }
                Spacer()
            }
            if let e = model.error {
                Label(e, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red).font(.callout)
            }
            if model.scanning && model.root == nil {
                VStack(spacing: 14) {
                    ProgressView().controlSize(.large)
                    Text("Mapping your home folder…").font(.headline)
                    Text("This can take a few minutes. You can switch tabs; the scan keeps running.")
                        .font(.callout).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let cur = model.current {
                breadcrumb
                HStack(alignment: .top, spacing: 14) {
                    TreemapView(model: model, node: cur)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    sideList(cur).frame(width: 340)
                }
            } else {
                VStack(spacing: 10) {
                    Image(systemName: "chart.pie").font(.system(size: 48)).foregroundStyle(Section.diskMap.color.opacity(0.7))
                    Text("Press Scan to map your disk usage").foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.padding(24)
    }

    private var breadcrumb: some View {
        HStack(spacing: 4) {
            ForEach(Array(model.stack.enumerated()), id: \.offset) { i, n in
                if i > 0 { Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.secondary) }
                Button(i == 0 ? "Home" : n.name) { model.jump(to: i) }
                    .buttonStyle(.plain)
                    .foregroundStyle(i == model.stack.count - 1 ? Color.primary : Section.diskMap.color)
                    .font(.callout.weight(.semibold))
            }
            Spacer()
            if let c = model.current { Pill(text: formatBytes(c.size), color: Section.diskMap.color) }
        }
    }

    private func sideList(_ cur: DiskNode) -> some View {
        VStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("Search by keyword", text: $model.query).textFieldStyle(.plain)
                if !model.query.isEmpty {
                    Button { model.query = "" } label: { Image(systemName: "xmark.circle.fill") }
                        .buttonStyle(.plain).foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 8).padding(.vertical, 5)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 8))
            let kids = model.visibleChildren()
            List(kids) { n in
                let idx = cur.children.firstIndex(where: { $0.path == n.path }) ?? 0
                Button { Task { await model.drill(n) } } label: {
                    HStack(spacing: 8) {
                        RoundedRectangle(cornerRadius: 3).fill(color(for: idx, other: n.is_other)).frame(width: 12, height: 12)
                        Image(systemName: n.is_dir ? "folder.fill" : "doc").foregroundStyle(.secondary)
                        Text(n.name).lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Text(formatBytes(n.size)).font(.callout.weight(.semibold)).monospacedDigit()
                    }
                }
                .buttonStyle(.plain)
                .help(n.path)
            }
            .scrollContentBackground(.hidden)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
    }
}

struct TreemapView: View {
    @ObservedObject var model: DiskMapModel
    let node: DiskNode

    var body: some View {
        GeometryReader { geo in
            let kids = node.children.filter { $0.size > 0 }
            let rects = squarify(kids.map { Double($0.size) }, in: CGRect(origin: .zero, size: geo.size))
            ZStack(alignment: .topLeading) {
                ForEach(Array(kids.enumerated()), id: \.element.id) { i, n in
                    let r = rects[i].insetBy(dx: 1.5, dy: 1.5)
                    if r.width > 2 && r.height > 2 {
                        let dim = !model.query.isEmpty && !model.visibleChildren().contains(where: { $0.path == n.path })
                        let c = color(for: i, other: n.is_other)
                        RoundedRectangle(cornerRadius: 6)
                            .fill(LinearGradient(colors: [c.opacity(0.95), c.opacity(0.6)], startPoint: .topLeading, endPoint: .bottomTrailing))
                            .overlay(alignment: .topLeading) {
                                if r.width > 60 && r.height > 34 {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(n.name).font(.caption.weight(.bold)).lineLimit(1)
                                        Text(formatBytes(n.size)).font(.caption2).monospacedDigit()
                                    }
                                    .foregroundStyle(.white).shadow(color: .black.opacity(0.4), radius: 1)
                                    .padding(6)
                                }
                            }
                            .opacity(dim ? 0.2 : 1)
                            .frame(width: r.width, height: r.height)
                            .offset(x: r.minX, y: r.minY)
                            .contentShape(Rectangle().path(in: CGRect(origin: .zero, size: r.size)))
                            .onTapGesture { Task { await model.drill(n) } }
                            .help("\(n.path)\n\(formatBytes(n.size))")
                    }
                }
            }
            .frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
        }
        .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .frame(minHeight: 300)
    }
}
