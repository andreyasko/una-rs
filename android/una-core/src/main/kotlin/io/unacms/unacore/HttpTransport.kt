package io.unacms.unacore

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonElement
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.util.UUID

data class HttpRequest(
    val method: String = "GET",
    val path: String,
    val query: List<Pair<String, String>> = emptyList(),
    val headers: Map<String, String> = emptyMap(),
    val body: ByteArray? = null,
)

data class HttpResponse(
    val statusCode: Int,
    val headers: Map<String, String> = emptyMap(),
    val body: ByteArray = ByteArray(0),
) {
    fun header(name: String): String? =
        headers.entries.firstOrNull { it.key.equals(name, ignoreCase = true) }?.value

    fun bodyText(): String = body.toString(StandardCharsets.UTF_8)
}

interface HttpTransport {
    suspend fun send(request: HttpRequest, baseUrl: String): HttpResponse
}

sealed class UnaApiException(message: String) : Exception(message) {
    data class Problem(val document: ProblemDocument) :
        UnaApiException(document.detail ?: document.title ?: document.code)

    data class UnexpectedStatus(val statusCode: Int, val body: String) :
        UnaApiException("Server returned HTTP $statusCode")

    data class DecodingFailed(val reason: String) :
        UnaApiException("Response decoding failed: $reason")

    data class TransportFailed(val reason: String) :
        UnaApiException(reason)
}

class UrlConnectionTransport(
    private val connectTimeoutMs: Int = 10_000,
    private val readTimeoutMs: Int = 15_000,
) : HttpTransport {
    override suspend fun send(request: HttpRequest, baseUrl: String): HttpResponse =
        withContext(Dispatchers.IO) {
            val trimmedBase = baseUrl.trimEnd('/')
            val normalizedPath = if (request.path.startsWith("/")) request.path else "/${request.path}"
            val querySuffix = if (request.query.isEmpty()) {
                ""
            } else {
                request.query.joinToString("&", prefix = "?") { (k, v) ->
                    "${URLEncoder.encode(k, "UTF-8")}=${URLEncoder.encode(v, "UTF-8")}"
                }
            }

            val url = try {
                URI("$trimmedBase$normalizedPath$querySuffix").toURL()
            } catch (e: Exception) {
                throw UnaApiException.TransportFailed("Invalid URL: ${e.message}")
            }

            val conn = (url.openConnection() as? HttpURLConnection)
                ?: throw UnaApiException.TransportFailed("Non-HTTP connection")

            try {
                conn.requestMethod = request.method
                conn.connectTimeout = connectTimeoutMs
                conn.readTimeout = readTimeoutMs
                conn.useCaches = false
                for ((k, v) in request.headers) {
                    conn.setRequestProperty(k, v)
                }
                if (request.body != null) {
                    conn.doOutput = true
                    conn.outputStream.use { it.write(request.body) }
                }

                val status = conn.responseCode
                val stream = if (status in 200..399) conn.inputStream else conn.errorStream
                val bytes = stream?.use { it.readBytes() } ?: ByteArray(0)
                val headers = buildMap {
                    for ((k, values) in conn.headerFields) {
                        if (k != null && values.isNotEmpty()) {
                            put(k, values.joinToString(", "))
                        }
                    }
                }
                HttpResponse(statusCode = status, headers = headers, body = bytes)
            } catch (e: IOException) {
                throw UnaApiException.TransportFailed(e.message ?: "Network error")
            } finally {
                conn.disconnect()
            }
        }
}

sealed class ConditionalResult<out T> {
    data class Modified<T>(val value: T, val etag: String?) : ConditionalResult<T>()
    data object NotModified : ConditionalResult<Nothing>()
}

class UnaApiClient(
    val baseUrl: String,
    private val transport: HttpTransport = UrlConnectionTransport(),
    private val tokenStore: TokenStore = InMemoryTokenStore(),
) {
    suspend fun fetchClientConfiguration(ifNoneMatch: String? = null): ConditionalResult<ClientConfiguration> {
        val headers = buildMap {
            put("Accept", "application/json")
            if (!ifNoneMatch.isNullOrEmpty()) {
                put("If-None-Match", ifNoneMatch)
            }
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/configuration/client", headers = headers)
        )
        if (response.statusCode == 304) {
            return ConditionalResult.NotModified
        }
        val decoded = decodeResponse(response, ClientConfiguration.serializer())
        return ConditionalResult.Modified(decoded, response.header("ETag"))
    }

    suspend fun fetchNavigation(): Navigation {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/layout/navigation", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, Navigation.serializer())
    }

    suspend fun resolvePage(path: String): ResolvedPage {
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/layout/resolve",
                query = listOf("path" to path),
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, ResolvedPage.serializer())
    }

    suspend fun fetchPublicTypes(): List<PublicTypeInfo> {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/types", headers = mapOf("Accept" to "application/json"))
        )
        return decodeJson(response)
    }

    suspend fun fetchPublicType(key: String): PublicTypeInfo {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/types/$key", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, PublicTypeInfo.serializer())
    }

    suspend fun fetchTypeItems(key: String, cursor: String? = null, limit: Int = 20): KeysetPage<TypeItemView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/types/$key/items",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(TypeItemView.serializer()))
    }

    suspend fun createTypeItem(
        key: String,
        request: CreateTypeItemRequest,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): TypeItemView {
        val body = UnaJson.encodeToString(request).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/types/$key/items",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = body,
            )
        )
        return decodeResponse(response, TypeItemView.serializer())
    }

    suspend fun fetchPublicFeed(cursor: String? = null, limit: Int = 20): KeysetPage<Activity> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/feeds/public",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(Activity.serializer()))
    }

    suspend fun fetchHomeFeed(cursor: String? = null, limit: Int = 20): KeysetPage<Activity> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/feeds/home",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(Activity.serializer()))
    }

    suspend fun fetchMe(): ViewerMe {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/me", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, ViewerMe.serializer())
    }

    suspend fun logout() {
        val response = rawRequest(
            HttpRequest(method = "POST", path = "/api/v1/auth/logout", headers = mapOf("Accept" to "application/json"))
        )
        if (response.statusCode !in 200..299 && response.statusCode != 401) {
            throw parseError(response)
        }
    }

    suspend fun verifyTwoFactor(
        challenge: String,
        code: String,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): LoginResult {
        val payload = UnaJson.encodeToString(TwoFactorVerifyRequest(challenge = challenge, code = code))
            .toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/auth/2fa/verify",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, LoginResult.serializer())
    }

    fun resolveUrl(path: String?): String? {
        val raw = path?.trim()
        if (raw.isNullOrEmpty()) return null
        if (raw.startsWith("http://") || raw.startsWith("https://")) return raw
        val base = baseUrl.trimEnd('/')
        return if (raw.startsWith("/")) "$base$raw" else "$base/$raw"
    }

    suspend fun createFeedPost(
        text: String?,
        mediaIds: List<String>? = null,
        audience: String? = "public",
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): Activity {
        val body = UnaJson.encodeToString(NewFeedPostRequest.fromPlainText(text, mediaIds, audience))
            .toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/feed-posts",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = body,
            )
        )
        return decodeResponse(response, Activity.serializer())
    }

    // MARK: - Media Uploads (/uploads, /media/*)

    suspend fun uploadMedia(
        data: ByteArray,
        filename: String,
        mimeType: String,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): MediaView {
        val boundary = "UnaBoundary-${UUID.randomUUID()}"
        val safeName = filename.replace("\"", "").replace("\r", "").replace("\n", "")
        val prefix = "--$boundary\r\n" +
            "Content-Disposition: form-data; name=\"file\"; filename=\"$safeName\"\r\n" +
            "Content-Type: $mimeType\r\n\r\n"
        val suffix = "\r\n--$boundary--\r\n"
        val prefixBytes = prefix.toByteArray(StandardCharsets.UTF_8)
        val suffixBytes = suffix.toByteArray(StandardCharsets.UTF_8)
        val payload = ByteArray(prefixBytes.size + data.size + suffixBytes.size)
        prefixBytes.copyInto(payload, 0)
        data.copyInto(payload, prefixBytes.size)
        suffixBytes.copyInto(payload, prefixBytes.size + data.size)

        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/uploads",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "multipart/form-data; boundary=$boundary",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, MediaView.serializer())
    }

    suspend fun fetchMedia(id: String): MediaView {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/media/$id", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, MediaView.serializer())
    }

    suspend fun deleteMedia(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/media/$id",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    // MARK: - Push Device Registration (/me/push-devices)

    suspend fun registerPushDevice(
        request: RegisterPushDeviceRequest,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): PushDeviceView {
        val payload = UnaJson.encodeToString(request).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/me/push-devices",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, PushDeviceView.serializer())
    }

    suspend fun unregisterPushDevice(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/me/push-devices/$id",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299 && response.statusCode != 404) throw parseError(response)
    }

    suspend fun setReaction(
        contentId: String,
        kind: String = "like",
        idempotencyKey: String = UUID.randomUUID().toString(),
    ) {
        val body = UnaJson.encodeToString(ReactRequest(kind)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "PUT",
                path = "/api/v1/content/$contentId/reaction",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = body,
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun removeReaction(
        contentId: String,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/content/$contentId/reaction",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun fetchComments(contentId: String, cursor: String? = null, limit: Int = 30): KeysetPage<CommentView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/content/$contentId/comments",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(CommentView.serializer()))
    }

    suspend fun createComment(
        contentId: String,
        body: String,
        parentId: String? = null,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): CommentView {
        val payload = UnaJson.encodeToString(NewCommentRequest(body, parentId)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/content/$contentId/comments",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, CommentView.serializer())
    }

    suspend fun fetchNotifications(cursor: String? = null, limit: Int = 30): KeysetPage<NotificationView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/notifications",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(NotificationView.serializer()))
    }

    suspend fun fetchUnreadNotificationCount(): Int {
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/notifications/unread-count",
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, UnreadCountResponse.serializer()).unread.toInt()
    }

    suspend fun markNotificationsRead(
        ids: List<String>? = null,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ) {
        val payload = UnaJson.encodeToString(MarkNotificationsReadRequest(ids)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/notifications/read",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    // MARK: - Messenger / Conversations

    suspend fun fetchConversations(cursor: String? = null, limit: Int = 30): KeysetPage<ConversationView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/conversations", query = query, headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, KeysetPage.serializer(ConversationView.serializer()))
    }

    suspend fun fetchUnreadMessagesCount(): Int {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/me/messages/unread-count", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, UnreadCountResponse.serializer()).unread.toInt()
    }

    suspend fun startDirectConversation(
        profileId: String,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): ConversationView {
        val payload = UnaJson.encodeToString(StartConversationRequest(listOf(profileId)))
            .toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/conversations",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, ConversationView.serializer())
    }

    suspend fun fetchMessages(conversationId: String, cursor: String? = null, limit: Int = 40): KeysetPage<ChatMessageView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/conversations/$conversationId/messages",
                query = query,
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(ChatMessageView.serializer()))
    }

    suspend fun sendMessage(
        conversationId: String,
        text: String? = null,
        mediaIds: List<String>? = null,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): ChatMessageView {
        val trimmed = text?.trim()?.takeIf { it.isNotEmpty() }
        val ids = mediaIds?.takeIf { it.isNotEmpty() }
        val payload = UnaJson.encodeToString(SendMessageRequest(text = trimmed, mediaIds = ids))
            .toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/conversations/$conversationId/messages",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, ChatMessageView.serializer())
    }

    suspend fun markConversationRead(
        conversationId: String,
        messageId: String,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ) {
        val payload = UnaJson.encodeToString(ConversationReadRequest(messageId)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/conversations/$conversationId/read",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    // MARK: - Profiles, Graph & Global Search

    suspend fun fetchPeople(cursor: String? = null, limit: Int = 25): KeysetPage<ProfileSummary> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/people", query = query, headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, KeysetPage.serializer(ProfileSummary.serializer()))
    }

    suspend fun fetchProfile(id: String): ProfileSummary {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/profiles/$id", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, ProfileSummary.serializer())
    }

    suspend fun fetchProfileConnections(id: String): ProfileConnections {
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/profiles/$id/connections", headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, ProfileConnections.serializer())
    }

    suspend fun followProfile(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/profiles/$id/follow",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun unfollowProfile(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/profiles/$id/follow",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun befriendProfile(id: String, idempotencyKey: String = UUID.randomUUID().toString()): FriendResult {
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/profiles/$id/friend",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        return decodeResponse(response, FriendResult.serializer())
    }

    suspend fun unfriendProfile(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/profiles/$id/friend",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun searchPeople(query: String, limit: Int = 20): KeysetPage<ProfileSummary> {
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/search/people",
                query = listOf("q" to query, "limit" to limit.toString()),
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(ProfileSummary.serializer()))
    }

    suspend fun searchContent(query: String, limit: Int = 20): KeysetPage<SearchContentHit> {
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/search/content",
                query = listOf("q" to query, "limit" to limit.toString()),
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(SearchContentHit.serializer()))
    }

    // MARK: - Groups, Events, Discussions & Profile Editing

    suspend fun fetchGroups(cursor: String? = null, limit: Int = 25): KeysetPage<GroupView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/groups", query = query, headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, KeysetPage.serializer(GroupView.serializer()))
    }

    suspend fun joinGroup(id: String, idempotencyKey: String = UUID.randomUUID().toString()): JoinGroupResult {
        val payload = UnaJson.encodeToString(JoinGroupRequest()).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/groups/$id/membership",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, JoinGroupResult.serializer())
    }

    suspend fun leaveGroup(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/groups/$id/membership",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun fetchEvents(cursor: String? = null, limit: Int = 25): KeysetPage<EventView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/events", query = query, headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, KeysetPage.serializer(EventView.serializer()))
    }

    suspend fun rsvpEvent(
        id: String,
        status: EventRsvpStatus,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): EventView {
        val payload = UnaJson.encodeToString(EventRsvpRequest(status)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "PUT",
                path = "/api/v1/events/$id/rsvp",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, EventView.serializer())
    }

    suspend fun cancelEventRsvp(id: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val response = rawRequest(
            HttpRequest(
                method = "DELETE",
                path = "/api/v1/events/$id/rsvp",
                headers = mapOf("Accept" to "application/json", "Idempotency-Key" to idempotencyKey),
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun fetchDiscussions(cursor: String? = null, limit: Int = 25): KeysetPage<DiscussionView> {
        val query = buildList {
            add("limit" to limit.toString())
            if (!cursor.isNullOrEmpty()) add("cursor" to cursor)
        }
        val response = rawRequest(
            HttpRequest(method = "GET", path = "/api/v1/discussions", query = query, headers = mapOf("Accept" to "application/json"))
        )
        return decodeResponse(response, KeysetPage.serializer(DiscussionView.serializer()))
    }

    suspend fun createDiscussion(
        title: String,
        body: String,
        audience: String? = "public",
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): DiscussionView {
        val payload = UnaJson.encodeToString(NewDiscussionRequest.fromPlainText(title, body, audience))
            .toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/discussions",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, DiscussionView.serializer())
    }

    suspend fun updateProfile(
        id: String,
        request: UpdateProfileRequest,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): ProfileSummary {
        val payload = UnaJson.encodeToString(request).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "PATCH",
                path = "/api/v1/profiles/$id",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        return decodeResponse(response, ProfileSummary.serializer())
    }

    suspend fun updateAccountLocale(locale: String, idempotencyKey: String = UUID.randomUUID().toString()) {
        val payload = UnaJson.encodeToString(UpdateAccountRequest(locale = locale)).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "PATCH",
                path = "/api/v1/me",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = payload,
            )
        )
        if (response.statusCode !in 200..299) throw parseError(response)
    }

    suspend fun replayQueuedWrite(write: PendingSyncWrite): Int {
        val bodyBytes = write.body?.toByteArray(StandardCharsets.UTF_8)
        val headers = buildMap {
            put("Accept", "application/json")
            put("Idempotency-Key", write.key)
            if (bodyBytes != null) put("Content-Type", "application/json")
        }
        val response = rawRequest(
            HttpRequest(
                method = write.method,
                path = write.path,
                headers = headers,
                body = bodyBytes,
            )
        )
        return response.statusCode
    }

    suspend fun submitForm(
        method: String,
        action: String,
        values: Map<String, JsonElement>,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): HttpResponse {
        val body = UnaJson.encodeToString(values).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = method,
                path = action,
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = body,
            )
        )
        if (response.statusCode !in 200..299) {
            throw parseError(response)
        }
        return response
    }

    suspend fun fetchPendingApprovals(): KeysetPage<AgentApprovalInfo> {
        val response = rawRequest(
            HttpRequest(
                method = "GET",
                path = "/api/v1/admin/agents/approvals",
                query = listOf("status" to "pending"),
                headers = mapOf("Accept" to "application/json"),
            )
        )
        return decodeResponse(response, KeysetPage.serializer(AgentApprovalInfo.serializer()))
    }

    suspend fun decideApproval(
        id: String,
        decision: AgentApprovalDecisionRequest,
        idempotencyKey: String = UUID.randomUUID().toString(),
    ): AgentApprovalInfo {
        val body = UnaJson.encodeToString(decision).toByteArray(StandardCharsets.UTF_8)
        val response = rawRequest(
            HttpRequest(
                method = "POST",
                path = "/api/v1/admin/agents/approvals/$id/decide",
                headers = mapOf(
                    "Accept" to "application/json",
                    "Content-Type" to "application/json",
                    "Idempotency-Key" to idempotencyKey,
                ),
                body = body,
            )
        )
        return decodeResponse(response, AgentApprovalInfo.serializer())
    }

    private suspend fun rawRequest(request: HttpRequest): HttpResponse {
        val token = tokenStore.accessToken()
        val enriched = if (!token.isNullOrEmpty()) {
            request.copy(headers = request.headers + ("Authorization" to "Bearer $token"))
        } else {
            request
        }
        return transport.send(enriched, baseUrl)
    }

    private fun <T> decodeResponse(response: HttpResponse, serializer: DeserializationStrategy<T>): T {
        if (response.statusCode !in 200..299) {
            throw parseError(response)
        }
        return try {
            UnaJson.decodeFromString(serializer, response.bodyText())
        } catch (e: Exception) {
            throw UnaApiException.DecodingFailed(e.message ?: "decode error")
        }
    }

    private inline fun <reified T> decodeJson(response: HttpResponse): T {
        if (response.statusCode !in 200..299) {
            throw parseError(response)
        }
        return try {
            UnaJson.decodeFromString(response.bodyText())
        } catch (e: Exception) {
            throw UnaApiException.DecodingFailed(e.message ?: "decode error")
        }
    }

    private fun parseError(response: HttpResponse): UnaApiException {
        val text = response.bodyText()
        val problem = runCatching { UnaJson.decodeFromString(ProblemDocument.serializer(), text) }.getOrNull()
        return if (problem != null) {
            UnaApiException.Problem(problem)
        } else {
            UnaApiException.UnexpectedStatus(response.statusCode, text)
        }
    }
}
