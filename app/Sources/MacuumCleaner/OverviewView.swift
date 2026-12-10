import SwiftUI

struct OverviewView: View {
    @State private var overview: Overview?
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Overview").font(.largeTitle)
            if let o = overview {
                ProgressView(value: Double(o.used_bytes), total: Double(max(o.total_bytes, 1)))
                    .frame(height: 12)
                Text("\(formatBytes(o.used_bytes)) used of \(formatBytes(o.total_bytes)) — \(formatBytes(o.free_bytes)) free")
                Text("Estimated reclaimable: \(formatBytes(o.reclaimable_estimate_bytes))")
                    .foregroundStyle(.secondary)
                ForEach(o.category_breakdown, id: \.self) { c in
                    HStack { Text(c.name); Spacer(); Text(formatBytes(c.bytes)).monospacedDigit() }
                }
            } else if let error {
                Text(error).foregroundStyle(.red)
            } else {
                ProgressView()
            }
            Spacer()
        }
        .padding(24)
        .task { await load() }
        .toolbar { Button("Refresh") { Task { await load() } } }
    }

    private func load() async {
        do { overview = try await Core.overview(); error = nil }
        catch { self.error = error.localizedDescription }
    }
}
