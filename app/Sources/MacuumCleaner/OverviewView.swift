import SwiftUI

struct UsageRing: View {
    let fraction: Double
    var body: some View {
        ZStack {
            Circle().stroke(.quaternary, lineWidth: 18)
            Circle()
                .trim(from: 0, to: max(0.001, min(fraction, 1)))
                .stroke(AngularGradient(colors: fraction > 0.85 ? [.green, .orange, .red] : [.green, .yellow, .orange],
                                        center: .center, startAngle: .degrees(0),
                                        endAngle: .degrees(max(1, 360 * min(fraction, 1)))),
                        style: StrokeStyle(lineWidth: 18, lineCap: .round))
                .rotationEffect(.degrees(-90))
            VStack(spacing: 0) {
                Text("\(Int((fraction * 100).rounded()))%")
                    .font(.system(size: 34, weight: .bold, design: .rounded))
                Text("used").font(.caption).foregroundStyle(.secondary)
            }
        }
        .frame(width: 150, height: 150)
        .padding(6)
    }
}

struct OverviewView: View {
    @State private var overview: Overview?
    @State private var error: String?

    private func style(_ name: String) -> (String, Color) {
        switch name.lowercased() {
        case "caches": ("internaldrive", .blue)
        case "logs": ("doc.text", .gray)
        case "trash": ("trash", .red)
        default: ("folder", .orange)
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HeaderBanner(section: .overview)
                if let o = overview {
                    HStack(spacing: 24) {
                        UsageRing(fraction: Double(o.used_bytes) / Double(max(o.total_bytes, 1)))
                        VStack(alignment: .leading, spacing: 10) {
                            Text("Macintosh HD").font(.title2.weight(.semibold))
                            Text("\(formatBytes(o.used_bytes)) used of \(formatBytes(o.total_bytes))")
                                .foregroundStyle(.secondary)
                            HStack(spacing: 12) {
                                StatCard(title: "Free", value: formatBytes(o.free_bytes), symbol: "checkmark.circle.fill", color: .green)
                                StatCard(title: "Reclaimable", value: formatBytes(o.reclaimable_estimate_bytes), symbol: "sparkles", color: .pink)
                            }
                        }
                    }
                    .padding(20)
                    .background(cardFill, in: RoundedRectangle(cornerRadius: 18, style: .continuous))

                    Text("What you could clean").font(.headline)
                    HStack(spacing: 12) {
                        ForEach(o.category_breakdown, id: \.self) { c in
                            let st = style(c.name)
                            StatCard(title: c.name.capitalized, value: formatBytes(c.bytes), symbol: st.0, color: st.1)
                        }
                    }
                } else if let error {
                    Label(error, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red)
                } else {
                    ProgressView().frame(maxWidth: .infinity).padding(40)
                }
            }
            .padding(24)
        }
        .task { await load() }
        .toolbar {
            Button { Task { await load() } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
        }
    }

    private func load() async {
        do { overview = try await Core.overview(); error = nil }
        catch { self.error = error.localizedDescription }
    }
}
