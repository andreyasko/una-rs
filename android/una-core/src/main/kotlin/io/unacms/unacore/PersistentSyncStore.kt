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
import java.io.File

@Serializable
private data class SyncSnapshot(
    val cursor: String? = null,
    val lists: Map<String, List<JsonElement>> = emptyMap(),
    val docs: Map<String, String> = emptyMap(),
    val outbox: List<PendingSyncWrite> = emptyList(),
    val nextSeq: Long = 1L,
)

/**
 * Pure-JVM atomic-write persistent [OfflineSyncStore] usable in JVM unit tests
 * and desktop/CLI targets; Android `:app` uses [SqliteSyncStore] backed by WAL SQLite.
 */
class FileBackedSyncStore(
    private val file: File,
    private val maxListItems: Int = 200,
) : OfflineSyncStore {
    override val storageEngineName: String = "Persistent Disk"

    private val mutex = Mutex()
    private val cap = maxListItems.coerceAtLeast(10)
    private var state: SyncSnapshot = loadFromDisk()

    private fun loadFromDisk(): SyncSnapshot {
        if (!file.exists()) return SyncSnapshot()
        return runCatching {
            UnaJson.decodeFromString(SyncSnapshot.serializer(), file.readText())
        }.getOrDefault(SyncSnapshot())
    }

    private fun persistLocked() {
        runCatching {
            file.parentFile?.mkdirs()
            val tmp = File(file.parentFile, "${file.name}.tmp")
            tmp.writeText(UnaJson.encodeToString(state))
            if (!tmp.renameTo(file)) {
                file.writeText(UnaJson.encodeToString(state))
                tmp.delete()
            }
        }
    }

    override suspend fun cursor(): String? = mutex.withLock { state.cursor }

    override suspend fun setCursor(cursor: String?) {
        mutex.withLock {
            state = state.copy(cursor = cursor)
            persistLocked()
        }
    }

    override suspend fun keep(list: String, entitiesJson: String, fresh: Boolean): Int {
        val incoming = UnaJson.decodeFromString(JsonArray.serializer(), entitiesJson)
        return mutex.withLock {
            val updated = if (fresh) {
                incoming.take(cap)
            } else {
                ((state.lists[list] ?: emptyList()) + incoming).take(cap)
            }
            state = state.copy(lists = state.lists + (list to updated))
            persistLocked()
            updated.size
        }
    }

    override suspend fun list(name: String, limit: Int): String = mutex.withLock {
        val items = state.lists[name]?.take(limit) ?: emptyList()
        UnaJson.encodeToString(JsonArray(items))
    }

    override suspend fun putDoc(name: String, json: String) {
        mutex.withLock {
            state = state.copy(docs = state.docs + (name to json))
            persistLocked()
        }
    }

    override suspend fun doc(name: String): String? = mutex.withLock { state.docs[name] }

    override suspend fun deleteDoc(name: String) {
        mutex.withLock {
            state = state.copy(docs = state.docs - name)
            persistLocked()
        }
    }

    override suspend fun applyWith(answerJson: String, toldJson: String, writeCursor: Boolean): String {
        val parsed = runCatching { UnaJson.parseToJsonElement(answerJson) as? JsonObject }.getOrNull()
        val next = (parsed?.get("cursor") as? JsonPrimitive)?.contentOrNull
        if (writeCursor && next != null) {
            mutex.withLock {
                state = state.copy(cursor = next)
                persistLocked()
            }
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
            val row = PendingSyncWrite(seq = state.nextSeq, key = key, method = method, path = path, body = body)
            state = state.copy(outbox = state.outbox + row, nextSeq = state.nextSeq + 1L)
            persistLocked()
            row
        }

    override suspend fun pendingWrites(): List<PendingSyncWrite> = mutex.withLock { state.outbox }

    override suspend fun settleWrite(seq: Long, status: Int) {
        mutex.withLock {
            val updated = if (status in 200..299) {
                state.outbox.filterNot { it.seq == seq }
            } else {
                state.outbox.map { row ->
                    if (row.seq == seq) {
                        row.copy(
                            attempts = row.attempts + 1,
                            state = if (status >= 500) "retry" else "failed",
                            error = "HTTP $status",
                        )
                    } else {
                        row
                    }
                }
            }
            state = state.copy(outbox = updated)
            persistLocked()
        }
    }

    override suspend fun prune(): Long = mutex.withLock {
        val kept = state.outbox.filterNot { it.state == "failed" }
        val removed = (state.outbox.size - kept.size).toLong()
        if (removed > 0L) {
            state = state.copy(outbox = kept)
            persistLocked()
        }
        removed
    }

    override suspend fun clearAll() {
        mutex.withLock {
            state = SyncSnapshot()
            runCatching { file.delete() }
        }
    }
}
