package io.unacms.unacore

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import java.io.File

enum class ConfigSource(val label: String) {
    Bundled("bundled"),
    DiskCache("diskCache"),
    Live("live"),
}

@Serializable
data class CachedClientConfig(
    val configuration: ClientConfiguration,
    val etag: String? = null,
    val fetchedAtEpochSeconds: Long = 0,
)

/**
 * Four-tier Hot Mode client configuration store:
 * 1. Disk cache (`client-config.json` + saved ETag)
 * 2. Bundled defaults ([ClientConfiguration.BundledDefault])
 * 3. Live refresh (`GET /api/v1/configuration/client` with `If-None-Match` / `304`)
 * 4. Realtime `config.changed` Hot Mode updates without restarting the app.
 */
class AppConfigStore(
    private val client: UnaApiClient,
    private val cacheFile: File? = null,
    bundledDefault: ClientConfiguration = ClientConfiguration.BundledDefault,
) {
    private val mutex = Mutex()
    private var currentConfig: ClientConfiguration
    private var currentETag: String?
    private var currentSource: ConfigSource

    init {
        val cached = cacheFile?.takeIf { it.isFile }?.let { file ->
            runCatching { UnaJson.decodeFromString(CachedClientConfig.serializer(), file.readText()) }.getOrNull()
        }
        if (cached != null) {
            currentConfig = cached.configuration
            currentETag = cached.etag
            currentSource = ConfigSource.DiskCache
        } else {
            currentConfig = bundledDefault
            currentETag = null
            currentSource = ConfigSource.Bundled
        }
    }

    suspend fun configuration(): ClientConfiguration = mutex.withLock { currentConfig }
    suspend fun source(): ConfigSource = mutex.withLock { currentSource }
    suspend fun etag(): String? = mutex.withLock { currentETag }

    suspend fun refresh(force: Boolean = false): Boolean {
        val tag = mutex.withLock { if (force) null else currentETag }
        return when (val result = client.fetchClientConfiguration(ifNoneMatch = tag)) {
            is ConditionalResult.NotModified -> false
            is ConditionalResult.Modified -> {
                mutex.withLock {
                    val changed = result.value != currentConfig || result.etag != currentETag
                    currentConfig = result.value
                    currentETag = result.etag
                    currentSource = ConfigSource.Live
                    persist(result.value, result.etag)
                    changed
                }
            }
        }
    }

    suspend fun handleRealtimeFrame(frame: RealtimeFrame): Boolean {
        if (frame.type != OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged)) {
            return false
        }
        val currentRev = mutex.withLock { currentConfig.revision }
        val incoming = frame.effectiveRevision
        if (incoming != null && incoming <= currentRev) {
            return false
        }
        return refresh(force = true)
    }

    private fun persist(configuration: ClientConfiguration, etag: String?) {
        val target = cacheFile ?: return
        val snapshot = CachedClientConfig(
            configuration = configuration,
            etag = etag,
            fetchedAtEpochSeconds = System.currentTimeMillis() / 1000L,
        )
        runCatching {
            target.parentFile?.mkdirs()
            val tmp = File(target.parentFile, "${target.name}.tmp")
            tmp.writeText(UnaJson.encodeToString(snapshot))
            if (!tmp.renameTo(target)) {
                target.writeText(UnaJson.encodeToString(snapshot))
                tmp.delete()
            }
        }
    }
}
