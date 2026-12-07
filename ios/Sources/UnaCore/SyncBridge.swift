import Foundation

/// Pending offline write row mirrored from `una-sync-ffi`'s `WriteRow`.
public struct PendingSyncWrite: Codable, Equatable, Identifiable, Sendable {
    public var id: Int64 { seq }
    public var seq: Int64
    public var key: String
    public var method: String
    public var path: String
    public var body: String?
    public var state: String
    public var attempts: UInt32
    public var error: String?

    public init(
        seq: Int64,
        key: String,
        method: String,
        path: String,
        body: String? = nil,
        state: String = "pending",
        attempts: UInt32 = 0,
        error: String? = nil
    ) {
        self.seq = seq
        self.key = key
        self.method = method
        self.path = path
        self.body = body
        self.state = state
        self.attempts = attempts
        self.error = error
    }
}

/// Protocol mirroring `crates/una-sync-ffi` (`SyncStore`) so SwiftUI screens and
/// sync loops bind cleanly against either the UniFFI Rust SQLite library or the
/// in-memory test/preview implementation.
public protocol OfflineSyncStore: Sendable {
    var storageEngineName: String { get }
    func cursor() async throws -> String?
    func setCursor(_ cursor: String?) async throws
    func keep(list: String, entitiesJSON: String, fresh: Bool) async throws -> Int
    func list(name: String, limit: UInt32) async throws -> String
    func putDoc(name: String, json: String) async throws
    func doc(name: String) async throws -> String?
    func deleteDoc(name: String) async throws
    func applyWith(answerJSON: String, toldJSON: String, writeCursor: Bool) async throws -> String
    func applyFrame(frameJSON: String) async throws -> String?
    func enqueueWrite(method: String, path: String, body: String?, key: String) async throws -> PendingSyncWrite
    func pendingWrites() async throws -> [PendingSyncWrite]
    func settleWrite(seq: Int64, status: Int) async throws
    func prune() async throws -> UInt64
    func clearAll() async throws
}

/// Lightweight in-memory implementation of `OfflineSyncStore` used in SwiftUI
/// previews, unit tests, and Linux CI where the compiled iOS XCFramework is absent.
public actor InMemorySyncStore: OfflineSyncStore {
    public nonisolated let storageEngineName = "In-Memory"
    private var currentCursor: String?
    private var lists: [String: [JSONValue]] = [:]
    private var docs: [String: String] = [:]
    private var outbox: [PendingSyncWrite] = []
    private var nextSeq: Int64 = 1

    public init() {}

    public func cursor() async throws -> String? { currentCursor }

    public func setCursor(_ cursor: String?) async throws {
        currentCursor = cursor
    }

    public func keep(list: String, entitiesJSON: String, fresh: Bool) async throws -> Int {
        let data = Data(entitiesJSON.utf8)
        let incoming = try JSONDecoder.una.decode([JSONValue].self, from: data)
        if fresh {
            lists[list] = incoming
        } else {
            lists[list, default: []].append(contentsOf: incoming)
        }
        return lists[list]?.count ?? 0
    }

    public func list(name: String, limit: UInt32) async throws -> String {
        let items = Array((lists[name] ?? []).prefix(Int(limit)))
        let data = try JSONEncoder.una.encode(items)
        return String(data: data, encoding: .utf8) ?? "[]"
    }

    public func putDoc(name: String, json: String) async throws {
        docs[name] = json
    }

    public func doc(name: String) async throws -> String? {
        docs[name]
    }

    public func deleteDoc(name: String) async throws {
        docs.removeValue(forKey: name)
    }

    public func applyWith(answerJSON: String, toldJSON: String, writeCursor: Bool) async throws -> String {
        let data = Data(answerJSON.utf8)
        if let parsed = try? JSONDecoder.una.decode(JSONValue.self, from: data).objectValue,
           writeCursor,
           let next = parsed["cursor"]?.stringValue
        {
            currentCursor = next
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
        let row = PendingSyncWrite(seq: nextSeq, key: key, method: method, path: path, body: body)
        nextSeq += 1
        outbox.append(row)
        return row
    }

    public func pendingWrites() async throws -> [PendingSyncWrite] {
        outbox
    }

    public func settleWrite(seq: Int64, status: Int) async throws {
        if (200...299).contains(status) {
            outbox.removeAll { $0.seq == seq }
        } else if let idx = outbox.firstIndex(where: { $0.seq == seq }) {
            outbox[idx].attempts += 1
            outbox[idx].state = status >= 500 ? "retry" : "failed"
            outbox[idx].error = "HTTP \(status)"
        }
    }

    public func prune() async throws -> UInt64 {
        let before = outbox.count
        outbox.removeAll { $0.state == "failed" }
        return UInt64(before - outbox.count)
    }

    public func clearAll() async throws {
        currentCursor = nil
        lists.removeAll()
        docs.removeAll()
        outbox.removeAll()
    }
}
