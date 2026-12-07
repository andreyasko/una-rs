import Foundation

public struct OutboxDrainResult: Equatable, Sendable {
    public var sent: Int
    public var failed: Int
    public var remaining: Int

    public init(sent: Int, failed: Int, remaining: Int) {
        self.sent = sent
        self.failed = failed
        self.remaining = remaining
    }
}

/// Drains queued offline mutations from `OfflineSyncStore` in sequence order,
/// replaying each write with its original `Idempotency-Key` and settling results.
public actor OutboxPumper {
    private let client: UnaAPIClient
    private let store: any OfflineSyncStore
    private var isDraining = false

    public init(client: UnaAPIClient, store: any OfflineSyncStore) {
        self.client = client
        self.store = store
    }

    public func drain() async -> OutboxDrainResult {
        guard !isDraining else {
            let pending = (try? await store.pendingWrites().count) ?? 0
            return OutboxDrainResult(sent: 0, failed: 0, remaining: pending)
        }
        isDraining = true
        defer { isDraining = false }

        let writes = (try? await store.pendingWrites()) ?? []
        var sent = 0
        var failed = 0

        for write in writes where write.state != "failed" {
            do {
                let status = try await client.replayQueuedWrite(write)
                try? await store.settleWrite(seq: write.seq, status: status)
                if (200...299).contains(status) {
                    sent += 1
                } else if status < 500 {
                    failed += 1
                } else {
                    break
                }
            } catch {
                // Transport still unreachable: leave queued for next reconnect.
                break
            }
        }

        let remaining = (try? await store.pendingWrites().filter { $0.state != "failed" }.count) ?? 0
        return OutboxDrainResult(sent: sent, failed: failed, remaining: remaining)
    }
}
