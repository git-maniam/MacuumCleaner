import Foundation
import CMacuumFFI

struct ScanItem: Codable, Identifiable, Hashable {
    let path: String
    let size: UInt64
    let kind: String
    let reason: String
    let safe_to_remove: Bool
    let modified_at: UInt64
    var id: String { path }
}

struct ScanReport: Codable {
    let id: String
    let title: String
    let items: [ScanItem]
    let total_size: UInt64
    let scanned_paths: Int
    let duration_ms: UInt64
}

struct BreakdownEntry: Codable, Hashable { let name: String; let bytes: UInt64 }

struct Overview: Codable {
    let total_bytes: UInt64
    let used_bytes: UInt64
    let free_bytes: UInt64
    let reclaimable_estimate_bytes: UInt64
    let category_breakdown: [BreakdownEntry]
}

struct RemoveResult: Codable {
    let removed: [String]
    let skipped: [String]
    let freed_bytes: UInt64
}

struct FFIError: Error, LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

private struct ErrorEnvelope: Codable { let error: String }

/// Thin wrapper over the Rust C ABI. All calls are blocking; call off the main thread.
enum Core {
    static let root = NSHomeDirectory()

    private static func take(_ p: UnsafeMutablePointer<CChar>?) throws -> Data {
        guard let p else { throw FFIError(message: "null response from core") }
        defer { mc_free_string(p) }
        return Data(bytes: p, count: strlen(p))
    }

    private static func decode<T: Decodable>(_ type: T.Type, _ data: Data) throws -> T {
        if let e = try? JSONDecoder().decode(ErrorEnvelope.self, from: data) {
            throw FFIError(message: e.error)
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    static func scan(_ id: String) async throws -> ScanReport {
        try await Task.detached(priority: .userInitiated) {
            let data = try take(mc_scan(id, root))
            return try decode(ScanReport.self, data)
        }.value
    }

    static func overview() async throws -> Overview {
        try await Task.detached(priority: .userInitiated) {
            try decode(Overview.self, try take(mc_overview(root)))
        }.value
    }

    /// Only call after explicit user confirmation.
    static func remove(_ items: [ScanItem]) async throws -> RemoveResult {
        let r = try await Task.detached(priority: .userInitiated) {
            let json = try JSONEncoder().encode(items)
            guard let s = String(data: json, encoding: .utf8) else {
                throw FFIError(message: "encoding failed")
            }
            return try decode(RemoveResult.self, try take(mc_remove(s, root, true)))
        }.value
        await MainActor.run { NotificationCenter.default.post(name: .trashChanged, object: nil) }
        return r
    }

    // MARK: FDA, apps, async scans

    static func fdaStatus() async -> FDAStatus {
        (try? await Task.detached {
            try decode(FDAStatus.self, try take(mc_fda_status()))
        }.value) ?? FDAStatus(status: "unknown", explanation: "", hint: "")
    }

    static func listApps() async throws -> [AppInfo] {
        try await Task.detached(priority: .userInitiated) {
            try decode(AppList.self, try take(mc_list_apps(root))).apps
        }.value
    }

    static func leftovers(bundlePath: String) async throws -> ScanReport {
        try await Task.detached(priority: .userInitiated) {
            try decode(ScanReport.self, try take(mc_leftovers(bundlePath, root)))
        }.value
    }

    /// Only call after explicit user confirmation.
    static func removeApp(bundlePath: String, leftovers: [ScanItem]) async throws -> RemoveResult {
        let r = try await Task.detached(priority: .userInitiated) {
            let json = try JSONEncoder().encode(leftovers)
            guard let s = String(data: json, encoding: .utf8) else {
                throw FFIError(message: "encoding failed")
            }
            return try decode(RemoveResult.self, try take(mc_remove_app(bundlePath, s, root, true)))
        }.value
        await MainActor.run { NotificationCenter.default.post(name: .trashChanged, object: nil) }
        return r
    }

    /// Admin retry for root-owned apps; shows the macOS password prompt.
    static func removeAppAdmin(bundlePath: String, leftovers: [ScanItem]) async throws -> RemoveResult {
        let r = try await Task.detached(priority: .userInitiated) {
            let json = try JSONEncoder().encode(leftovers)
            guard let s = String(data: json, encoding: .utf8) else {
                throw FFIError(message: "encoding failed")
            }
            return try decode(RemoveResult.self, try take(mc_remove_app_admin(bundlePath, s, root)))
        }.value
        await MainActor.run { NotificationCenter.default.post(name: .trashChanged, object: nil) }
        return r
    }

    /// One admin password prompt for several protected apps.
    static func removeAppsAdmin(_ apps: [(bundlePath: String, leftovers: [ScanItem])]) async throws -> RemoveResult {
        let r = try await Task.detached(priority: .userInitiated) {
            struct In: Encodable { let bundle_path: String; let leftovers: [ScanItem] }
            let json = try JSONEncoder().encode(apps.map { In(bundle_path: $0.bundlePath, leftovers: $0.leftovers) })
            guard let s = String(data: json, encoding: .utf8) else {
                throw FFIError(message: "encoding failed")
            }
            return try decode(RemoveResult.self, try take(mc_remove_apps_admin(s, root)))
        }.value
        await MainActor.run { NotificationCenter.default.post(name: .trashChanged, object: nil) }
        return r
    }

    /// One admin prompt to permanently delete protected items already in the Trash.
    static func deleteTrashAdmin(paths: [String]) async throws -> RemoveResult {
        let r = try await Task.detached(priority: .userInitiated) {
            struct In: Encodable { let path: String }
            let json = try JSONEncoder().encode(paths.map { In(path: $0) })
            guard let s = String(data: json, encoding: .utf8) else {
                throw FFIError(message: "encoding failed")
            }
            return try decode(RemoveResult.self, try take(mc_delete_trash_admin(s, root)))
        }.value
        await MainActor.run { NotificationCenter.default.post(name: .trashChanged, object: nil) }
        return r
    }

    static func loginItems() async throws -> [LoginItem] {
        try await Task.detached(priority: .userInitiated) {
            try decode([LoginItem].self, try take(mc_login_items(root)))
        }.value
    }

    static func memoryStats() async throws -> MemoryStats {
        try await Task.detached(priority: .userInitiated) {
            try decode(MemoryStats.self, try take(mc_memory_stats()))
        }.value
    }

    /// Synchronous in core and not cancellable; runs off the main thread. Read-only.
    static func diskMap(root path: String, maxDepth: UInt32) async throws -> DiskNode {
        try await Task.detached(priority: .userInitiated) {
            try decode(DiskNode.self, try take(mc_disk_map(path, maxDepth)))
        }.value
    }

    static func scanStart(_ id: String) throws -> UInt64 {
        try decode(HandleEnvelope.self, try take(mc_scan_start(id, root))).handle
    }
    static func scanStatus(_ h: UInt64) throws -> ScanStatus {
        try decode(ScanStatus.self, try take(mc_scan_status(h)))
    }
    static func scanResult(_ h: UInt64) throws -> ScanReport {
        try decode(ScanReport.self, try take(mc_scan_result(h)))
    }
    static func scanCancel(_ h: UInt64) {
        _ = try? take(mc_scan_cancel(h))
    }
}

struct FDAStatus: Codable { let status: String; let explanation: String; let hint: String }
struct AppInfo: Codable, Identifiable, Hashable {
    let name: String
    let bundle_id: String?
    let version: String?
    let bundle_path: String
    let size: UInt64
    var id: String { bundle_path }
}
struct AppList: Codable { let apps: [AppInfo] }
struct HandleEnvelope: Codable { let handle: UInt64 }
struct ScanStatus: Codable { let state: String; let scanned: UInt64; let error: String? }

struct LoginItem: Codable, Identifiable, Hashable {
    let label: String
    let program: String?
    let run_at_load: Bool
    let source_dir: String
    let plist_path: String
    var id: String { plist_path }
}
struct MemoryStats: Codable {
    let page_size: UInt64
    let free_bytes: UInt64
    let active_bytes: UInt64
    let inactive_bytes: UInt64
    let wired_bytes: UInt64
    let compressed_bytes: UInt64
}
struct DiskNode: Codable, Identifiable, Hashable {
    let path: String
    let name: String
    let size: UInt64
    let is_dir: Bool
    let is_other: Bool
    let children: [DiskNode]
    var id: String { path }
}
