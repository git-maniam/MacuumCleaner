import SwiftUI

extension Section {
    var color: Color {
        switch self {
        case .overview: .blue
        case .cleanup: .pink
        case .uninstaller: .orange
        case .biggest: .purple
        case .duplicates: .teal
        case .speedup: .yellow
        case .extensions: .indigo
        case .diskMap: .green
        case .hidden: .gray
        }
    }
    var gradient: LinearGradient {
        LinearGradient(colors: [color.opacity(0.95), color.opacity(0.55)],
                       startPoint: .topLeading, endPoint: .bottomTrailing)
    }
    var tagline: String {
        switch self {
        case .overview: "Your Mac's storage at a glance"
        case .cleanup: "Caches, logs, Trash and other junk"
        case .uninstaller: "Leftovers from apps you removed"
        case .biggest: "What's eating your disk"
        case .duplicates: "Identical files, kept once"
        case .speedup: "Login items and memory"
        case .extensions: "Manage browser add-ons"
        case .diskMap: "See where space goes"
        case .hidden: "Orphaned dotfiles"
        }
    }
}

/// Rounded-square icon tile, like System Settings.
struct IconTile: View {
    let symbol: String
    let fill: LinearGradient
    var size: CGFloat = 28
    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.52, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(fill, in: RoundedRectangle(cornerRadius: size * 0.26, style: .continuous))
            .shadow(color: .black.opacity(0.18), radius: 2, y: 1)
    }
}

/// Big colourful header used at the top of every screen.
struct HeaderBanner: View {
    let section: Section
    var subtitle: String? = nil
    var body: some View {
        HStack(spacing: 16) {
            Image(systemName: section.icon)
                .font(.system(size: 34, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 64, height: 64)
                .background(.white.opacity(0.2), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                Text(section.rawValue).font(.system(size: 28, weight: .bold, design: .rounded))
                Text(subtitle ?? section.tagline).font(.callout).opacity(0.9)
            }
            Spacer()
        }
        .foregroundStyle(.white)
        .padding(20)
        .background(section.gradient, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .shadow(color: section.color.opacity(0.35), radius: 10, y: 4)
    }
}

struct Pill: View {
    let text: String
    let color: Color
    var body: some View {
        Text(text)
            .font(.caption.weight(.semibold))
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(color.opacity(0.18), in: Capsule())
            .foregroundStyle(color)
    }
}

struct StatCard: View {
    let title: String
    let value: String
    let symbol: String
    let color: Color
    var body: some View {
        HStack(spacing: 12) {
            IconTile(symbol: symbol, fill: LinearGradient(colors: [color, color.opacity(0.6)],
                                                          startPoint: .topLeading, endPoint: .bottomTrailing), size: 38)
            VStack(alignment: .leading, spacing: 2) {
                Text(value).font(.system(.title3, design: .rounded).weight(.bold)).monospacedDigit()
                Text(title).font(.caption).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .frame(maxWidth: .infinity)
        .background(cardFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

func kindStyle(_ kind: String) -> (symbol: String, color: Color) {
    let k = kind.lowercased()
    if k.contains("cache") { return ("internaldrive", .blue) }
    if k.contains("log") { return ("doc.text", .gray) }
    if k.contains("trash") { return ("trash", .red) }
    if k.contains("leftover") { return ("shippingbox", .orange) }
    if k.contains("dup") { return ("doc.on.doc", .teal) }
    if k.contains("language") { return ("globe", .green) }
    if k.contains("large") { return ("externaldrive.fill", .purple) }
    if k.contains("hidden") { return ("eye.slash", .gray) }
    if k.contains("extension") { return ("puzzlepiece.extension", .indigo) }
    return ("doc", .secondary)
}
let cardFill = Color(nsColor: .controlBackgroundColor)
