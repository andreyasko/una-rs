package io.unacms.unacore

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

data class OutboxDrainResult(
    val sent: Int,
    val failed: Int,
    val remaining: Int,
)

/**
 * Drains queued offline mutations from [OfflineSyncStore] in sequence order,
 * replaying each write with its original `Idempotency-Key` and settling results.
 */
class OutboxPumper(
    private val client: UnaApiClient,
    private val store: OfflineSyncStore,
) {
    private val mutex = Mutex()

    suspend fun drain(): OutboxDrainResult = mutex.withLock {
        val writes = runCatching { store.pendingWrites() }.getOrDefault(emptyList())
        var sent = 0
        var failed = 0

        for (write in writes) {
            if (write.state == "failed") continue
            try {
                val status = client.replayQueuedWrite(write)
                runCatching { store.settleWrite(write.seq, status) }
                when {
                    status in 200..299 -> sent += 1
                    status < 500 -> failed += 1
                    else -> break
                }
            } catch (_: Exception) {
                break
            }
        }

        val remaining = runCatching {
            store.pendingWrites().count { it.state != "failed" }
        }.getOrDefault(0)
        OutboxDrainResult(sent = sent, failed = failed, remaining = remaining)
    }
}
