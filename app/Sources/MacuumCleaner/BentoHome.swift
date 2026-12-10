import SwiftUI
import AppKit

// MARK: - Live memory pulse (sparkline data)

/// Polls memory every 2 s while the home screen is visible and keeps the last
/// 40 "used" fractions for the sparkline. Read-only.
@MainActor
final class MemoryPulse: ObservableObject {
    @Published var samples: [Double] = []
    @Published var latest: MemoryStats?
    private var timer: Timer?

    func start() {
        guard timer == nil else { return }
        Task { await sample() }
        timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            Task { @MainActor in await self?.sample() }
        }
    }

    func stop() { timer?.invalidate(); timer = nil }

    var usedFraction: Double { samples.last ?? 0 }

    private func sample() async {
        guard let m = try? await Core.memoryStats() else { return }
        latest = m
        let used = Double(m.active_bytes + m.wired_bytes + m.compressed_bytes)
        let total = used + Double(m.free_bytes + m.inactive_bytes)
        guard total > 0 else { return }
        samples.append(used / total)
        if samples.count > 40 { samples.removeFirst(samples.count - 40) }
    }
}

// MARK: - Scale (text grows with tile size)

private struct BentoScaleKey: EnvironmentKey { static let defaultValue: CGFloat = 1 }
extension EnvironmentValues {
    var bentoScale: CGFloat {
        get { self[BentoScaleKey.self] }
        set { self[BentoScaleKey.self] = newValue }
    }
}

// MARK: - Tile chrome

/// A bento tile: vivid gradient with soft colour blobs, hover lift, click to open.
struct BentoTile<Content: View>: View {
    let section: Section
    var title: String? = nil
    var icon: String? = nil
    var tint: Color? = nil
    let action: () -> Void
    @ViewBuilder var content: () -> Content
    @State private var hovering = false
    @Environment(\.bentoScale) private var k

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .topLeading) {
                // Background: gradient + two blurred blobs for a mesh-like feel.
                RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .fill(LinearGradient(colors: [tint ?? section.color, (tint ?? section.color).opacity(0.62)],
                                         startPoint: .topLeading, endPoint: .bottomTrailing))
                GeometryReader { g in
                    Circle().fill(.white.opacity(0.18)).frame(width: g.size.width * 0.7)
                        .blur(radius: 30).offset(x: g.size.width * 0.5, y: -g.size.height * 0.3)
                    Circle().fill(.black.opacity(0.12)).frame(width: g.size.width * 0.6)
                        .blur(radius: 40).offset(x: -g.size.width * 0.2, y: g.size.height * 0.55)
                }
                .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))

                VStack(alignment: .leading, spacing: 8 * k) {
                    HStack(spacing: 8 * k) {
                        Image(systemName: icon ?? section.icon).font(.system(size: 13 * k, weight: .bold))
                            .frame(width: 26 * k, height: 26 * k)
                            .background(.white.opacity(0.22), in: RoundedRectangle(cornerRadius: 8 * k, style: .continuous))
                        Text((title ?? section.rawValue).uppercased())
                            .font(.system(size: 11 * k, weight: .heavy, design: .rounded)).tracking(0.8)
                            .opacity(0.9)
                        Spacer()
                        Image(systemName: "arrow.up.right").font(.system(size: 11, weight: .bold))
                            .opacity(hovering ? 0.95 : 0)
                    }
                    content()
                }
                .padding(16 * k)
                .foregroundStyle(.white)
            }
            .contentShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
        }
        .buttonStyle(.plain)
        .scaleEffect(hovering ? 1.025 : 1)
        .shadow(color: (tint ?? section.color).opacity(hovering ? 0.55 : 0.28), radius: hovering ? 18 : 8, y: hovering ? 10 : 4)
        .animation(.spring(response: 0.3, dampingFraction: 0.7), value: hovering)
        .onHover { hovering = $0 }
    }
}

/// Big rounded number used across tiles.
struct HeroNumber: View {
    let text: String
    var size: CGFloat = 30
    @Environment(\.bentoScale) private var k
    var body: some View {
        Text(text).font(.system(size: size * k, weight: .heavy, design: .rounded))
            .monospacedDigit().minimumScaleFactor(0.5).lineLimit(1)
    }
}

struct Caption: View {
    let text: String
    @Environment(\.bentoScale) private var k
    var body: some View { Text(text).font(.system(size: 12 * k, weight: .medium)).opacity(0.85).lineLimit(2) }
}

// MARK: - Mini visuals

struct Sparkline: View {
    let values: [Double]
    var body: some View {
        GeometryReader { g in
            let pts = values.isEmpty ? [0.0] : values
            let step = pts.count > 1 ? g.size.width / CGFloat(pts.count - 1) : 0
            let path = Path { p in
                for (i, v) in pts.enumerated() {
                    let pt = CGPoint(x: CGFloat(i) * step, y: g.size.height * (1 - CGFloat(v)))
                    if i == 0 { p.move(to: pt) } else { p.addLine(to: pt) }
                }
            }
            ZStack {
                Path { p in
                    p.addPath(path)
                    p.addLine(to: CGPoint(x: CGFloat(pts.count - 1) * step, y: g.size.height))
                    p.addLine(to: CGPoint(x: 0, y: g.size.height))
                    p.closeSubpath()
                }.fill(LinearGradient(colors: [.white.opacity(0.35), .white.opacity(0)],
                                      startPoint: .top, endPoint: .bottom))
                path.stroke(.white, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
            }
        }
    }
}

/// Glowing white ring for the disk tile.
struct GlowRing: View {
    let fraction: Double
    @Environment(\.bentoScale) private var k
    var body: some View {
        ZStack {
            Circle().stroke(.white.opacity(0.2), lineWidth: 14)
            Circle().trim(from: 0, to: max(0.001, min(fraction, 1)))
                .stroke(.white, style: StrokeStyle(lineWidth: 14, lineCap: .round))
                .rotationEffect(.degrees(-90))
                .shadow(color: .white.opacity(0.7), radius: 6)
            VStack(spacing: 0) {
                HeroNumber(text: "\(Int((fraction * 100).rounded()))%", size: 34)
                Text("used").font(.system(size: 11 * k, weight: .semibold)).opacity(0.85)
            }
        }
    }
}

/// Slice-and-dice treemap thumbnail of the top-level folders.
struct TreemapThumb: View {
    let nodes: [DiskNode]
    var body: some View {
        GeometryReader { g in
            let top = Array(nodes.filter { $0.size > 0 }.prefix(6))
            let total = Double(top.reduce(0) { $0 + $1.size })
            HStack(spacing: 3) {
                ForEach(Array(top.enumerated()), id: \.element.id) { i, n in
                    let w = total > 0 ? g.size.width * CGFloat(Double(n.size) / total) : 0
                    ZStack(alignment: .bottomLeading) {
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(.white.opacity(0.42 - Double(i) * 0.05))
                        if w > 54 {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(n.name).font(.system(size: 10, weight: .bold)).lineLimit(1)
                                Text(formatBytes(n.size)).font(.system(size: 9)).opacity(0.85)
                            }.padding(5)
                        }
                    }
                    .frame(width: max(w - 3, 2))
                }
            }
        }
    }
}

/// Placeholder treemap art before a scan.
struct TreemapPlaceholder: View {
    var body: some View {
        HStack(spacing: 3) {
            RoundedRectangle(cornerRadius: 6).fill(.white.opacity(0.35)).frame(maxWidth: .infinity)
            VStack(spacing: 3) {
                RoundedRectangle(cornerRadius: 6).fill(.white.opacity(0.28))
                HStack(spacing: 3) {
                    RoundedRectangle(cornerRadius: 6).fill(.white.opacity(0.22))
                    RoundedRectangle(cornerRadius: 6).fill(.white.opacity(0.16))
                }
            }.frame(maxWidth: .infinity)
        }
    }
}

struct MiniBar: View {
    let fraction: Double
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(.white.opacity(0.22))
                Capsule().fill(.white).frame(width: max(6, g.size.width * CGFloat(min(max(fraction, 0), 1))))
            }
        }.frame(height: 8)
    }
}

// MARK: - Home screen

struct BentoHome: View {
    @Binding var selection: Section?
    @Binding var zoomAnchor: UnitPoint
    @ObservedObject var cleanup: ScanModel
    @ObservedObject var duplicates: ScanModel
    @ObservedObject var biggest: ScanModel
    @ObservedObject var hidden: ScanModel
    @ObservedObject var extensions: ScanModel
    @ObservedObject var uninstaller: UninstallerModel
    @ObservedObject var trash: TrashModel
    @ObservedObject var diskMap: DiskMapModel
    @ObservedObject var speedup: SpeedupModel
    @StateObject private var pulse = MemoryPulse()
    @State private var overview: Overview?
    @State private var appeared = false

    private let gap: CGFloat = 14

    private func open(_ s: Section, _ anchor: UnitPoint) {
        zoomAnchor = anchor
        withAnimation(.spring(response: 0.45, dampingFraction: 0.86)) { selection = s }
    }

    private var greeting: String {
        let h = Calendar.current.component(.hour, from: Date())
        return h < 12 ? "Good morning" : (h < 18 ? "Good afternoon" : "Good evening")
    }

    private var usedFraction: Double {
        guard let o = overview, o.total_bytes > 0 else { return 0 }
        return Double(o.used_bytes) / Double(o.total_bytes)
    }

    /// Staggered entrance.
    private func enter(_ i: Int) -> some ViewModifier { Entrance(index: i, appeared: appeared) }

    var body: some View {
        GeometryReader { g in
            // 4 equal columns sized to the window (capped on very wide screens),
            // rows sized so the grid fills the height without scrolling when it can.
            // Row height follows the window height; column width follows the
            // window width but never gets wider than ~1.6x the row height, so
            // tiles keep their shape and the grid is centred on huge screens.
            let unit = min(max((g.size.height - 48 - 70 - gap * 4) / 4, 130), 330)
            let c = floor(min((g.size.width - 48 - 3 * gap) / 4, unit * 1.6))
            ScrollView {
                VStack(alignment: .leading, spacing: gap) {
                    header
                    row1(c, unit)
                    row2(c, unit)
                    row3(c, unit)
                }
                .frame(width: 4 * c + 3 * gap)
                .padding(.vertical, 24)
                .frame(maxWidth: .infinity, minHeight: g.size.height)
                .environment(\.bentoScale, min(max(unit / 160, 1), 1.9))
            }
        }
        .task {
            await loadOverview()
            if !speedup.loaded && !speedup.loading { await speedup.load() }
            if !uninstaller.loaded && !uninstaller.loading { await uninstaller.load() }
        }
        .onAppear {
            pulse.start()
            withAnimation(.easeOut(duration: 0.01)) { appeared = true }
        }
        .onDisappear { pulse.stop() }
        .toolbar {
            Button { Task { await loadOverview() } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
        }
    }

    private var header: some View {
        HomeHeader(greeting: greeting, fullText: overview == nil ? nil : "Your Mac is \(Int((usedFraction * 100).rounded()))% full")
            .modifier(enter(0))
    }

    // Row 1: Disk (2x2) | Cleanup (2x1) over Trash + Memory
    private func row1(_ c: CGFloat, _ unit: CGFloat) -> some View {
        HStack(alignment: .top, spacing: gap) {
            BentoTile(section: .overview, title: "Disk", icon: "internaldrive.fill", action: { open(.diskMap, .topLeading) }) {
                HStack(spacing: 18) {
                    GlowRing(fraction: usedFraction).frame(width: min(unit * 1.15, c * 0.85), height: min(unit * 1.15, c * 0.85))
                    VStack(alignment: .leading, spacing: 6) {
                        if let o = overview {
                            HeroNumber(text: formatBytes(o.free_bytes), size: 28)
                            Caption(text: "free of \(formatBytes(o.total_bytes))")
                            Spacer().frame(height: 6)
                            Caption(text: "\(formatBytes(o.reclaimable_estimate_bytes)) looks reclaimable")
                        } else {
                            ProgressView().controlSize(.small).tint(.white)
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(width: 2 * c + gap, height: unit * 2 + gap)
            .modifier(enter(1))

            VStack(spacing: gap) {
                BentoTile(section: .cleanup, action: { open(.cleanup, .topTrailing) }) {
                    cleanupBody
                }
                .frame(width: 2 * c + gap, height: unit)
                .modifier(enter(2))
                HStack(spacing: gap) {
                    BentoTile(section: .cleanup, title: "Trash", icon: "trash.fill", tint: .red, action: { open(.cleanup, .trailing) }) {
                        trashBody
                    }
                    .frame(width: c)
                    .modifier(enter(3))
                    BentoTile(section: .speedup, title: "Memory", icon: "memorychip", tint: .mint, action: { open(.speedup, .trailing) }) {
                        memoryBody
                    }
                    .frame(width: c)
                    .modifier(enter(4))
                }
                .frame(height: unit)
            }
        }
    }

    // Row 2: Disk Map (2x1) | Apps | Duplicates
    private func row2(_ c: CGFloat, _ unit: CGFloat) -> some View {
        HStack(spacing: gap) {
            BentoTile(section: .diskMap, action: { open(.diskMap, .leading) }) {
                if let r = diskMap.root {
                    TreemapThumb(nodes: r.children).frame(maxHeight: .infinity)
                    Caption(text: "\(formatBytes(r.size)) mapped · click to explore")
                } else {
                    TreemapPlaceholder().frame(maxHeight: .infinity).opacity(diskMap.scanning ? 0.6 : 1)
                    Caption(text: diskMap.scanning ? "Mapping your disk…" : "See where your space goes")
                }
            }
            .frame(width: 2 * c + gap)
            .modifier(enter(5))

            HStack(spacing: gap) {
                BentoTile(section: .uninstaller, title: "Apps", action: { open(.uninstaller, .center) }) {
                    appsBody
                }
                .frame(width: c)
                .modifier(enter(6))
                BentoTile(section: .duplicates, title: "Dupes", action: { open(.duplicates, .trailing) }) {
                    scanBody(duplicates, empty: "Find identical files", unit: "in extra copies",
                             bytes: duplicates.items.filter(\.safe_to_remove).reduce(0) { $0 + $1.size })
                }
                .frame(width: c)
                .modifier(enter(7))
            }
        }
        .frame(height: unit)
    }

    // Row 3: four small tiles
    private func row3(_ c: CGFloat, _ unit: CGFloat) -> some View {
        HStack(spacing: gap) {
            BentoTile(section: .biggest, title: "Biggest", action: { open(.biggest, .bottomLeading) }) {
                if let top = biggest.items.first {
                    HeroNumber(text: formatBytes(top.size), size: 24)
                    Caption(text: URL(fileURLWithPath: top.path).lastPathComponent)
                    Spacer(minLength: 0)
                } else { scanBody(biggest, empty: "Hunt the juggernauts", unit: "", bytes: 0) }
            }
            .frame(width: c)
            .modifier(enter(8))
            BentoTile(section: .hidden, title: "Hidden", action: { open(.hidden, .bottom) }) {
                scanBody(hidden, empty: "Orphaned dotfiles", unit: "items to review", count: true)
            }
            .frame(width: c)
            .modifier(enter(9))
            BentoTile(section: .extensions, title: "Extensions", action: { open(.extensions, .bottom) }) {
                scanBody(extensions, empty: "Browser add-ons", unit: "installed", count: true)
            }
            .frame(width: c)
            .modifier(enter(10))
            BentoTile(section: .speedup, title: "Login items", icon: "power", action: { open(.speedup, .bottomTrailing) }) {
                if speedup.loaded {
                    HeroNumber(text: "\(speedup.items.count)", size: 28)
                    Caption(text: "start with your Mac")
                } else {
                    Caption(text: "What launches at login")
                }
                Spacer(minLength: 0)
            }
            .frame(width: c)
            .modifier(enter(11))
        }
        .frame(height: unit)
    }

    // MARK: tile bodies

    private var cleanupBody: some View {
        VStack(alignment: .leading, spacing: 6) {
            if cleanup.hasScanned {
                let total = cleanup.items.reduce(0) { $0 + $1.size }
                HeroNumber(text: formatBytes(total))
                Caption(text: "\(cleanup.items.count) items of junk found")
            } else if cleanup.scanning {
                HeroNumber(text: "\(cleanup.scannedCount)", size: 26)
                Caption(text: "files checked…")
            } else if let o = overview {
                HeroNumber(text: "≈ " + formatBytes(o.reclaimable_estimate_bytes))
                Caption(text: "caches & logs · click to scan")
            }
            Spacer(minLength: 0)
            if let o = overview, !o.category_breakdown.isEmpty {
                let total = Double(max(o.category_breakdown.reduce(0) { $0 + $1.bytes }, 1))
                HStack(spacing: 3) {
                    ForEach(o.category_breakdown, id: \.self) { c in
                        Capsule().fill(.white.opacity(c.name.lowercased() == "caches" ? 0.95 : 0.5))
                            .frame(width: max(8, 260 * CGFloat(Double(c.bytes) / total)), height: 8)
                    }
                }
            }
        }
    }

    private var trashBody: some View {
        VStack(alignment: .leading, spacing: 6) {
            HeroNumber(text: trash.bytes == 0 ? "Empty" : formatBytes(trash.bytes), size: 24)
            Caption(text: trash.bytes == 0 ? "Nothing to clear" : "\(trash.itemCount) items in Trash")
            Spacer(minLength: 0)
            Image(systemName: trash.bytes == 0 ? "trash" : "trash.fill")
                .font(.system(size: 26, weight: .semibold)).opacity(0.5)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
    }

    private var memoryBody: some View {
        VStack(alignment: .leading, spacing: 4) {
            HeroNumber(text: "\(Int((pulse.usedFraction * 100).rounded()))%", size: 24)
            Caption(text: "memory in use")
            Sparkline(values: pulse.samples).frame(maxHeight: .infinity)
        }
    }

    private var appsBody: some View {
        VStack(alignment: .leading, spacing: 6) {
            if uninstaller.loaded {
                HeroNumber(text: "\(uninstaller.apps.count)", size: 28)
                Caption(text: "apps installed")
            } else {
                Caption(text: "Finding your apps…")
            }
            Spacer(minLength: 0)
            HStack(spacing: -10) {
                ForEach(Array(uninstaller.apps.sorted { $0.size > $1.size }.prefix(4))) { a in
                    AppIconChip(path: a.bundle_path)
                }
            }
        }
    }

    @ViewBuilder
    private func scanBody(_ m: ScanModel, empty: String, unit: String, bytes: UInt64 = 0, count: Bool = false) -> some View {
        if m.scanning {
            HeroNumber(text: "\(m.scannedCount)", size: 22)
            Caption(text: "files scanned…")
        } else if m.hasScanned {
            HeroNumber(text: count ? "\(m.items.count)" : formatBytes(bytes), size: 24)
            Caption(text: unit)
        } else {
            Caption(text: empty)
            Spacer(minLength: 0)
            ScanPill()
        }
    }

    private func loadOverview() async {
        if let o = try? await Core.overview() {
            withAnimation(.easeOut(duration: 0.6)) { overview = o }
        }
    }
}

/// Fade + rise in, staggered by index.
struct Entrance: ViewModifier {
    let index: Int
    let appeared: Bool
    @State private var shown = false
    func body(content: Content) -> some View {
        content
            .opacity(shown ? 1 : 0)
            .offset(y: shown ? 0 : 18)
            .onAppear {
                withAnimation(.spring(response: 0.55, dampingFraction: 0.8).delay(Double(index) * 0.045)) {
                    shown = true
                }
            }
    }
}

struct ScanPill: View {
    @Environment(\.bentoScale) private var k
    var body: some View {
        Text("Click to scan").font(.system(size: 11 * k, weight: .bold))
            .padding(.horizontal, 8 * k).padding(.vertical, 3 * k)
            .background(.white.opacity(0.22), in: Capsule())
    }
}

struct HomeHeader: View {
    let greeting: String
    let fullText: String?
    @Environment(\.bentoScale) private var k
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(Date.now.formatted(.dateTime.weekday(.wide).day().month(.wide)).uppercased())
                .font(.system(size: 11 * k, weight: .bold, design: .rounded)).tracking(1).foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("\(greeting) ✦").font(.system(size: 30 * k, weight: .heavy, design: .rounded))
                if let fullText {
                    Text(fullText).font(.system(size: 18 * k, weight: .semibold, design: .rounded)).foregroundStyle(.secondary)
                }
            }
        }
    }
}

struct AppIconChip: View {
    let path: String
    @Environment(\.bentoScale) private var k
    var body: some View {
        Image(nsImage: NSWorkspace.shared.icon(forFile: path))
            .resizable().frame(width: 30 * k, height: 30 * k)
            .shadow(color: .black.opacity(0.25), radius: 2, y: 1)
    }
}
