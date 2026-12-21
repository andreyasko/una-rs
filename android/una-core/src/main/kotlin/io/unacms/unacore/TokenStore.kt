package io.unacms.unacore

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

interface TokenStore {
    suspend fun accessToken(): String?
    suspend fun saveAccessToken(token: String?)
}

class InMemoryTokenStore(initialToken: String? = null) : TokenStore {
    private val mutex = Mutex()
    private var token: String? = initialToken

    override suspend fun accessToken(): String? = mutex.withLock { token }

    override suspend fun saveAccessToken(token: String?) {
        mutex.withLock {
            this.token = token
        }
    }
}

/**
 * The server a session token belongs to: scheme, host and port, lowercased, with the scheme's default port filled in.
 * A token is kept under this key and handed only to the same origin, so pointing the app at another server never
 * sends it the token of the one the viewer signed in to. Null when [url] isn't an absolute http(s) address.
 */
fun serverOrigin(url: String): String? {
    val uri = runCatching { java.net.URI(url.trim()) }.getOrNull() ?: return null
    val scheme = uri.scheme?.lowercase() ?: return null
    if (scheme != "http" && scheme != "https") return null
    val host = uri.host?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
    val port = if (uri.port != -1) uri.port else if (scheme == "https") 443 else 80
    return "$scheme://$host:$port"
}
