import Foundation
#if canImport(UnaSyncFFI)
import UnaSyncFFI
#endif

private struct SyncSnapshot: Codable, Sendable {
    var cursor: String?
    var lists: [String: [JSONValue]]
    var docs: [String: String]
    var outbox: [PendingSyncWrite]
    var nextSeq: Int64

    static let empty = SyncSnapshot(cursor: nil, lists: [:], docs: [:], outbox: [], nextSeq: 1)
}

/// Persistent, atomic-write `OfflineSyncStore` backed by a local file in
/// Application Support. Survives cold restarts across iOS, macOS, and Linux CI
/// without requiring external binaries, and caps cached lists to `maxListItems`.
public actor FileBackedSyncStore: OfflineSyncStore {
    public nonisolated let storageEngineName = "Persistent Disk"

    private let fileURL: URL
    private let maxListItems: Int
    private var state: SyncSnapshot

    public init(fileURL: URL, maxListItems: Int = 200) {
        self.fileURL = fileURL
        self.maxListItems = max(10, maxListItems)
        if let data = try? Data(contentsOf: fileURL),
           let loaded = try? JSONDecoder.una.decode(SyncSnapshot.self, from: data)
        {
            self.state = loaded
        } else {
            self.state = .empty
        }
    }

    public func cursor() async throws -> String? {
        state.cursor
    }

    public func setCursor(_ cursor: String?) async throws {
        state.cursor = cursor
        persist()
    }

    public func keep(list: String, entitiesJSON: String, fresh: Bool) async throws -> Int {
        let data = Data(entitiesJSON.utf8)
        let incoming = try JSONDecoder.una.decode([JSONValue].self, from: data)
        if fresh {
            state.lists[list] = Array(incoming.prefix(maxListItems))
        } else {
            var merged = state.lists[list] ?? []
            merged.append(contentsOf: incoming)
            state.lists[list] = Array(merged.prefix(maxListItems))
        }
        persist()
        return state.lists[list]?.count ?? 0
    }

    public func list(name: String, limit: UInt32) async throws -> String {
        let items = Array((state.lists[name] ?? []).prefix(Int(limit)))
        let data = try JSONEncoder.una.encode(items)
        return String(data: data, encoding: .utf8) ?? "[]"
    }

    public func putDoc(name: String, json: String) async throws {
        state.docs[name] = json
        persist()
    }

    public func doc(name: String) async throws -> String? {
        state.docs[name]
    }

    public func deleteDoc(name: String) async throws {
        state.docs.removeValue(forKey: name)
        persist()
    }

    public func applyWith(answerJSON: String, toldJSON: String, writeCursor: Bool) async throws -> String {
        let data = Data(answerJSON.utf8)
        if let parsed = try? JSONDecoder.una.decode(JSONValue.self, from: data).objectValue,
           writeCursor,
           let next = parsed["cursor"]?.stringValue
        {
            state.cursor = next
            persist()
        }
        return #"{"applied":true}"#
    }

    public func applyFrame(frameJSON: String) async throws -> String? {
        let data = Data(frameJSON.utf8)
        if let parsed = try? JSONDecoder.una.decode(RealtimeFrame.self, from: data),
           parsed.type == .known(.syncHint)
        {
            return nil
        }
        return frameJSON
    }

    public func enqueueWrite(method: String, path: String, body: String?, key: String) async throws -> PendingSyncWrite {
        let row = PendingSyncWrite(seq: state.nextSeq, key: key, method: method, path: path, body: body)
        state.nextSeq += 1
        state.outbox.append(row)
        persist()
        return row
    }

    public func pendingWrites() async throws -> [PendingSyncWrite] {
        state.outbox
    }

    public func settleWrite(seq: Int64, status: Int) async throws {
        if (200...299).contains(status) {
            state.outbox.removeAll { $0.seq == seq }
        } else if let idx = state.outbox.firstIndex(where: { $0.seq == seq }) {
            state.outbox[idx].attempts += 1
            state.outbox[idx].state = status >= 500 ? "retry" : "failed"
            state.outbox[idx].error = "HTTP \(status)"
        }
        persist()
    }

    public func prune() async throws -> UInt64 {
        let before = state.outbox.count
        state.outbox.removeAll { $0.state == "failed" }
        let removed = UInt64(before - state.outbox.count)
        if removed > 0 {
            persist()
        }
        return removed
    }

    public func clearAll() async throws {
        state = .empty
        try? FileManager.default.removeItem(at: fileURL)
    }

    private func persist() {
        let dir = fileURL.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        if let encoded = try? JSONEncoder.una.encode(state) {
            try? encoded.write(to: fileURL, options: .atomic)
        }
    }
}

#if canImport(UnaSyncFFI)
/// Rust SQLite (`una-sync-ffi`) UniFFI adapter automatically activated when
/// `UnaSyncFFI.xcframework` is built via `ios/scripts/build-xcframework.sh`.
public actor UnaSyncFFIStore: OfflineSyncStore {
    public nonisolated let storageEngineName = "Rust SQLite (UniFFI)"

    private let store: SyncStore

    public init(databasePath: String, maxListItems: UInt32 = 200) throws {
        self.store = try SyncStore.openWithMaxList(path: databasePath, maxList: maxListItems)
    }

    public func cursor() async throws -> String? {
        try store.cursor()
    }

    public func setCursor(_ cursor: String?) async throws {
        try store.setCursor(cursor: cursor)
    }

    public func keep(list: String, entitiesJSON: String, fresh: Bool) async throws -> Int {
        Int(try store.keep(list: list, entitiesJson: entitiesJSON, fresh: fresh))
    }

    public func list(name: String, limit: UInt32) async throws -> String {
        try store.list(name: name, limit: limit)
    }

    public func putDoc(name: String, json: String) async throws {
        try store.putDoc(name: name, json: json)
    }

    public func doc(name: String) async throws -> String? {
        try store.doc(name: name)
    }

    public func deleteDoc(name: String) async throws {
        try store.putDoc(name: name, json: "null")
    }

    public func applyWith(answerJSON: String, toldJSON: String, writeCursor: Bool) async throws -> String {
        try store.applyWith(answerJson: answerJSON, toldJson: toldJSON, writeCursor: writeCursor)
    }

    public func applyFrame(frameJSON: String) async throws -> String? {
        try store.applyFrame(frameJson: frameJSON)
    }

    public func enqueueWrite(method: String, path: String, body: String?, key: String) async throws -> PendingSyncWrite {
        let row = try store.enqueueWrite(method: method, path: path, body: body, key: key)
        return PendingSyncWrite(
            seq: row.seq,
            key: row.key,
            method: row.method,
            path: row.path,
            body: row.body,
            state: row.state,
            attempts: row.attempts,
            error: row.error
        )
    }

    public func pendingWrites() async throws -> [PendingSyncWrite] {
        try store.pendingWrites().map { row in
            PendingSyncWrite(
                seq: row.seq,
                key: row.key,
                method: row.method,
                path: row.path,
                body: row.body,
                state: row.state,
                attempts: row.attempts,
                error: row.error
            )
        }
    }

    public func settleWrite(seq: Int64, status: Int) async throws {
        try store.settleWrite(seq: seq, status: UInt16(clamping: status))
    }

    public func prune() async throws -> UInt64 {
        try store.prune()
    }

    public func clearAll() async throws {
        try store.setCursor(cursor: nil)
        _ = try store.prune()
    }
}
#endif

/// Selects the best persistent `OfflineSyncStore` available at runtime:
/// Rust `UnaSyncFFIStore` when `UnaSyncFFI.xcframework` is linked, otherwise
/// `FileBackedSyncStore` in Application Support.
public enum PersistentSyncStoreFactory {
    public static func defaultDirectoryURL() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("UnaRS", isDirectory: true)
    }

    public static func openDefault(directoryURL: URL = defaultDirectoryURL()) -> any OfflineSyncStore {
        try? FileManager.default.createDirectory(at: directoryURL, withIntermediateDirectories: true)
        #if canImport(UnaSyncFFI)
        let dbPath = directoryURL.appendingPathComponent("una-sync.sqlite").path
        if let ffi = try? UnaSyncFFIStore(databasePath: dbPath) {
            return ffi
        }
        #endif
        return FileBackedSyncStore(fileURL: directoryURL.appendingPathComponent("sync-store.json"))
    }
}
