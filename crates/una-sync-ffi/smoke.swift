// Calls the core from Swift through the generated bindings (docs/stage5-spike.md): opens a store, keeps a page,
// stores docs, applies sync answers & frames, reads lists back and pumps writes atomically through the outbox.
// Built and run by build.sh on macOS.
import Foundation

@main
struct Smoke {
    static func main() throws {
        let path = NSTemporaryDirectory() + "una-sync-swift-\(ProcessInfo.processInfo.processIdentifier).db"
        defer { try? FileManager.default.removeItem(atPath: path) }
        let store = try SyncStore.openWithMaxList(path: path, owner: "7", maxList: 60)
        print("info:", try store.info())
        try store.putDoc(name: "me", json: #"{"id":"7","handle":"ada"}"#)
        guard let meDoc = try store.doc(name: "me"), meDoc.contains("ada") else { fatalError("missing doc") }
        let page = #"[{"type":"activity","id":"30","version":"a","data":{"id":"30"}},{"type":"activity","id":"20","version":"b","data":{"id":"20"}}]"#
        _ = try store.keep(list: "home", entities: page, fresh: true)
        let answer = #"{"cursor":"c1","changes":[{"type":"activity","id":"20","gone":true}],"lists":{"home":{"entries":[{"type":"activity","id":"40","version":"d","data":{"id":"40"}}],"gap":false}}}"#
        print("applied:", try store.applyWith(answer: answer, toldJson: #"{"home":"30"}"#, writeCursor: true))
        guard try store.cursor() == "c1" else { fatalError("cursor mismatch") }
        if try store.applyFrame(frame: #"{"type":"sync.hint"}"#) != nil { fatalError("hint should be nil") }
        print("home:", try store.list(name: "home", limit: 10))
        print("badges:", try store.badges())
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let enq = try store.enqueueThenNext(
            writeJson: #"{"method":"POST","path":"/content/30/reactions","body":"{\"reaction\":\"like\"}","key":"\#(UUID().uuidString)"}"#,
            nowMs: now,
            session: "smoke"
        )
        print("enqueueThenNext:", enq)
        let writes = try store.writes()
        guard let write = writes.first else { fatalError("no write") }
        print("settled:", try store.settleThenNext(seq: write.seq, outcomeJson: #"{"status":201}"#, nowMs: now, session: "smoke"))
        print("pruned:", try store.prune(), "nextDue:", String(describing: try store.nextDue()))
        print("request:", try store.request())
    }
}
