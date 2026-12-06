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
