// Calls the core from Swift through the generated bindings (docs/stage5-spike.md): opens a store, keeps a page,
// applies an answer, reads the list back and sends a write through the outbox. Built and run by build.sh on macOS.
import Foundation

@main
struct Smoke {
    static func main() throws {
        let path = NSTemporaryDirectory() + "una-sync-swift-\(ProcessInfo.processInfo.processIdentifier).db"
        defer { try? FileManager.default.removeItem(atPath: path) }
        let store = try SyncStore.open(path: path, owner: "7")
        let page = #"[{"type":"activity","id":"30","version":"a","data":{"id":"30"}},{"type":"activity","id":"20","version":"b","data":{"id":"20"}}]"#
        _ = try store.keep(list: "home", entities: page, fresh: true)
        let answer = #"{"cursor":"c1","changes":[{"type":"activity","id":"20","gone":true}],"lists":{"home":{"entries":[{"type":"activity","id":"40","version":"d","data":{"id":"40"}}],"gap":false}}}"#
        print("applied:", try store.apply(answer: answer))
        print("home:", try store.list(name: "home", limit: 10))
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let seq = try store.enqueue(method: "POST", path: "/content/30/reactions", body: #"{"reaction":"like"}"#, slot: nil, key: UUID().uuidString, meta: nil, nowMs: now)
        guard let write = try store.nextWrite(nowMs: now, session: "smoke") else { fatalError("no write") }
        print("sending", write.method, write.path, "with key", write.key, "seq", seq)
        print("settled:", try store.settle(seq: write.seq, status: 201, retryAfter: nil, code: nil, nowMs: now))
        print("request:", try store.request())
    }
}
