package io.unacms.unacore

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

@Serializable
data class PendingSyncWrite(
    val seq: Long,
    val key: String,
    val method: String,
    val path: String,
    val body: String? = null,
    val state: String = "pending",
    val attempts: Int = 0,
    val error: String? = null,
)

/**
 * Mirrors `crates/una-sync-ffi` (`SyncStore`) so Compose screens and sync loops
 * bind cleanly against either the UniFFI Rust SQLite library or the in-memory
 * test/preview implementation.
 */
interface OfflineSyncStore {
    val storageEngineName: String
    suspend fun cursor(): String?
    suspend fun setCursor(cursor: String?)
    suspend fun keep(list: String, entitiesJson: String, fresh: Boolean): Int
    suspend fun list(name: String, limit: Int): String
    suspend fun putDoc(name: String, json: String)
    suspend fun doc(name: String): String?
    suspend fun deleteDoc(name: String)
    suspend fun applyWith(answerJson: String, toldJson: String, writeCursor: Boolean): String
    suspend fun applyFrame(frameJson: String): String?
    suspend fun enqueueWrite(method: String, path: String, body: String?, key: String): PendingSyncWrite
    suspend fun pendingWrites(): List<PendingSyncWrite>
    suspend fun settleWrite(seq: Long, status: Int)
    suspend fun prune(): Long
    suspend fun clearAll()
}

class InMemorySyncStore : OfflineSyncStore {
    override val storageEngineName: String = "In-Memory"
    private val mutex = Mutex()
    private var currentCursor: String? = null
    private val lists = mutableMapOf<String, MutableList<JsonElement>>()
    private val docs = mutableMapOf<String, String>()
    private val outbox = mutableListOf<PendingSyncWrite>()
    private var nextSeq = 1L

    override suspend fun cursor(): String? = mutex.withLock { currentCursor }

    override suspend fun setCursor(cursor: String?) {
        mutex.withLock { currentCursor = cursor }
    }

    override suspend fun keep(list: String, entitiesJson: String, fresh: Boolean): Int {
        val incoming = UnaJson.decodeFromString(JsonArray.serializer(), entitiesJson)
        return mutex.withLock {
            val target = lists.getOrPut(list) { mutableListOf() }
            if (fresh) target.clear()
            target.addAll(incoming)
            target.size
        }
    }

    override suspend fun list(name: String, limit: Int): String = mutex.withLock {
        val items = lists[name]?.take(limit) ?: emptyList()
        UnaJson.encodeToString(JsonArray(items))
    }

    override suspend fun putDoc(name: String, json: String) {
        mutex.withLock { docs[name] = json }
    }

    override suspend fun doc(name: String): String? = mutex.withLock { docs[name] }

    override suspend fun deleteDoc(name: String) {
        mutex.withLock { docs.remove(name) }
    }

    override suspend fun applyWith(answerJson: String, toldJson: String, writeCursor: Boolean): String {
        val parsed = runCatching { UnaJson.parseToJsonElement(answerJson) as? JsonObject }.getOrNull()
        val next = (parsed?.get("cursor") as? JsonPrimitive)?.contentOrNull
        if (writeCursor && next != null) {
            mutex.withLock { currentCursor = next }
        }
        return """{"applied":true}"""
    }

    override suspend fun applyFrame(frameJson: String): String? {
        val parsed = runCatching { UnaJson.decodeFromString(RealtimeFrame.serializer(), frameJson) }.getOrNull()
        if (parsed?.type == OpenEnum.Known(KnownRealtimeFrameType.SyncHint)) {
            return null
        }
        return frameJson
    }

    override suspend fun enqueueWrite(method: String, path: String, body: String?, key: String): PendingSyncWrite =
        mutex.withLock {
            val row = PendingSyncWrite(seq = nextSeq, key = key, method = method, path = path, body = body)
            nextSeq += 1
            outbox.add(row)
            row
        }

    override suspend fun pendingWrites(): List<PendingSyncWrite> = mutex.withLock { outbox.toList() }

    override suspend fun settleWrite(seq: Long, status: Int) {
        mutex.withLock {
            if (status in 200..299) {
                outbox.removeAll { it.seq == seq }
            } else {
                val idx = outbox.indexOfFirst { it.seq == seq }
                if (idx >= 0) {
                    val cur = outbox[idx]
                    outbox[idx] = cur.copy(
                        attempts = cur.attempts + 1,
                        state = if (status >= 500) "retry" else "failed",
                        error = "HTTP $status",
                    )
                }
            }
        }
    }

    override suspend fun prune(): Long = mutex.withLock {
        val before = outbox.size
        outbox.removeAll { it.state == "failed" }
        (before - outbox.size).toLong()
    }

    override suspend fun clearAll() {
        mutex.withLock {
            currentCursor = null
            lists.clear()
            docs.clear()
            outbox.clear()
        }
    }
}
