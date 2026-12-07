package io.unacms.unacore

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.net.URI
import java.util.concurrent.TimeUnit
import kotlin.math.min

sealed class RealtimeConnectionState {
    data object Disconnected : RealtimeConnectionState()
    data object Connecting : RealtimeConnectionState()
    data object Connected : RealtimeConnectionState()
    data class Reconnecting(val attempt: Int) : RealtimeConnectionState()

    val label: String
        get() = when (this) {
            Disconnected -> "Disconnected"
            Connecting -> "Connecting…"
            Connected -> "Connected"
            is Reconnecting -> "Reconnecting (#$attempt)…"
        }
}

enum class RealtimeCloseAction {
    Reconnect,
    ReconnectImmediately,
    StopSessionEnded,
    StopUnsupportedProtocol,
}

/**
 * Live WebSocket client for `GET /api/v1/realtime` (`protocol: 1`) using OkHttp,
 * handling `hello`, `config.changed` Hot Mode broadcasts, `sync` frames, `me`
 * updates, close codes (`4400`/`4401`/`4403`/`1012`/`1013`), and exponential backoff.
 */
class RealtimeClient {
    private val httpClient: OkHttpClient = OkHttpClient.Builder()
        .pingInterval(30, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.MILLISECONDS)
        .build()
    private var job: Job? = null
    private var activeSocket: WebSocket? = null

    fun stop() {
        job?.cancel()
        job = null
        activeSocket?.close(1000, "client_stop")
        activeSocket = null
    }

    fun start(
        scope: CoroutineScope,
        baseUrl: String,
        path: String = "/api/v1/realtime",
        tokenStore: TokenStore,
        cursorProvider: suspend () -> String?,
        onState: suspend (RealtimeConnectionState) -> Unit,
        onFrame: suspend (RealtimeFrame) -> Unit,
        onSessionEnded: suspend () -> Unit,
    ) {
        stop()
        job = scope.launch(Dispatchers.IO) {
            var attempt = 0
            while (isActive) {
                val token = tokenStore.accessToken()
                if (token.isNullOrEmpty()) {
                    onState(RealtimeConnectionState.Disconnected)
                    return@launch
                }
                val wsUrl = webSocketUrl(baseUrl, path)
                if (wsUrl == null) {
                    onState(RealtimeConnectionState.Disconnected)
                    return@launch
                }

                onState(if (attempt == 0) RealtimeConnectionState.Connecting else RealtimeConnectionState.Reconnecting(attempt))

                val closed = CompletableDeferred<Int>()
                val request = Request.Builder()
                    .url(wsUrl)
                    .header("Authorization", "Bearer $token")
                    .build()

                val cursor = cursorProvider()
                val ws = httpClient.newWebSocket(
                    request,
                    object : WebSocketListener() {
                        override fun onOpen(webSocket: WebSocket, response: Response) {
                            webSocket.send(helloPayload(cursor))
                            attempt = 0
                            scope.launch { onState(RealtimeConnectionState.Connected) }
                        }

                        override fun onMessage(webSocket: WebSocket, text: String) {
                            val frame = runCatching {
                                UnaJson.decodeFromString(RealtimeFrame.serializer(), text)
                            }.getOrNull() ?: return
                            scope.launch { onFrame(frame) }
                        }

                        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                            webSocket.close(code, reason)
                            closed.complete(code)
                        }

                        override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                            closed.complete(code)
                        }

                        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                            closed.complete(1006)
                        }
                    },
                )
                activeSocket = ws
                val closeCode = try {
                    closed.await()
                } finally {
                    ws.cancel()
                    activeSocket = null
                }

                if (!isActive) {
                    onState(RealtimeConnectionState.Disconnected)
                    return@launch
                }

                when (closeAction(closeCode)) {
                    RealtimeCloseAction.StopSessionEnded -> {
                        onState(RealtimeConnectionState.Disconnected)
                        onSessionEnded()
                        return@launch
                    }
                    RealtimeCloseAction.StopUnsupportedProtocol -> {
                        onState(RealtimeConnectionState.Disconnected)
                        return@launch
                    }
                    RealtimeCloseAction.ReconnectImmediately -> {
                        attempt = 1
                    }
                    RealtimeCloseAction.Reconnect -> {
                        attempt += 1
                        onState(RealtimeConnectionState.Reconnecting(attempt))
                        delay(backoffMillis(attempt))
                    }
                }
            }
            onState(RealtimeConnectionState.Disconnected)
        }
    }

    companion object {
        fun webSocketUrl(baseUrl: String, path: String = "/api/v1/realtime"): String? {
            val parsed = runCatching { URI(baseUrl.trim()) }.getOrNull() ?: return null
            val wsScheme = when (parsed.scheme?.lowercase()) {
                "https" -> "wss"
                "http" -> "ws"
                "wss", "ws" -> parsed.scheme.lowercase()
                else -> return null
            }
            val authority = parsed.rawAuthority ?: return null
            val basePath = (parsed.rawPath ?: "").trimEnd('/')
            val reqPath = if (path.startsWith("/")) path else "/$path"
            return "$wsScheme://$authority$basePath$reqPath"
        }

        fun helloPayload(cursor: String? = null): String {
            val cursorJson = if (cursor != null) "\"$cursor\"" else "null"
            return """{"type":"hello","protocol":1,"cursor":$cursorJson,"holds":[],"heads":{}}"""
        }

        fun closeAction(closeCode: Int): RealtimeCloseAction = when (closeCode) {
            4401 -> RealtimeCloseAction.StopSessionEnded
            4400 -> RealtimeCloseAction.StopUnsupportedProtocol
            4403 -> RealtimeCloseAction.ReconnectImmediately
            else -> RealtimeCloseAction.Reconnect
        }

        fun backoffMillis(attempt: Int): Long {
            val clamped = attempt.coerceIn(1, 5)
            val seconds = min(30, 1 shl (clamped - 1))
            return seconds * 1_000L
        }
    }
}
