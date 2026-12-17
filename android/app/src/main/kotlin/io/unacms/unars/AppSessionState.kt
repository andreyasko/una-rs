package io.unacms.unars

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.unacms.unacore.Activity
import io.unacms.unacore.AgentApprovalDecisionRequest
import io.unacms.unacore.AgentApprovalInfo
import io.unacms.unacore.AppConfigStore
import io.unacms.unacore.ChatMessageView
import io.unacms.unacore.ClientConfiguration
import io.unacms.unacore.ClientTypeInfo
import io.unacms.unacore.CommentView
import io.unacms.unacore.ConfigSource
import io.unacms.unacore.ConversationLastMessage
import io.unacms.unacore.ConversationView
import io.unacms.unacore.CreateTypeItemRequest
import io.unacms.unacore.DiscussionView
import io.unacms.unacore.EventRsvpStatus
import io.unacms.unacore.EventView
import io.unacms.unacore.FixturePlatform
import io.unacms.unacore.FormSpec
import io.unacms.unacore.FriendStatus
import io.unacms.unacore.GroupView
import io.unacms.unacore.GroupViewerMembership
import io.unacms.unacore.HttpTransport
import io.unacms.unacore.InMemorySyncStore
import io.unacms.unacore.KnownEventRsvpStatus
import io.unacms.unacore.KnownFriendStatus
import io.unacms.unacore.KnownLoginStatus
import io.unacms.unacore.KnownMemberStatus
import io.unacms.unacore.KnownPushService
import io.unacms.unacore.KnownRealtimeFrameType
import io.unacms.unacore.LoginResult
import io.unacms.unacore.MediaView
import io.unacms.unacore.Navigation
import io.unacms.unacore.NewCommentRequest
import io.unacms.unacore.NewFeedPostRequest
import io.unacms.unacore.NotificationView
import io.unacms.unacore.OfflineSyncStore
import io.unacms.unacore.OpenEnum
import io.unacms.unacore.OutboxDrainResult
import io.unacms.unacore.OutboxPumper
import io.unacms.unacore.ProblemDocument
import io.unacms.unacore.ProfileConnections
import io.unacms.unacore.ProfileSummary
import io.unacms.unacore.PublicTypeInfo
import io.unacms.unacore.PushDeviceView
import io.unacms.unacore.PushService
import io.unacms.unacore.RealtimeClient
import io.unacms.unacore.RealtimeConnectionState
import io.unacms.unacore.RealtimeFrame
import io.unacms.unacore.RegisterPushDeviceRequest
import io.unacms.unacore.ResolvedPage
import io.unacms.unacore.SearchContentHit
import io.unacms.unacore.SendMessageRequest
import io.unacms.unacore.TokenStore
import io.unacms.unacore.serverOrigin
import io.unacms.unacore.TypeItemView
import io.unacms.unacore.UnaApiClient
import io.unacms.unacore.UnaApiException
import io.unacms.unacore.UnaDeepLink
import io.unacms.unacore.UnaJson
import io.unacms.unacore.UnaStrings
import io.unacms.unacore.UpdateProfileRequest
import io.unacms.unacore.UrlConnectionTransport
import io.unacms.unacore.ViewerMe
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonElement
import java.io.File
import java.util.UUID

/**
 * The session token of one server, kept under that server's origin: pointing the app at another server finds no
 * token there, so it never sends one server's sign-in to another. An address that isn't http(s) has no token.
 */
class SharedPrefsTokenStore(context: Context, serverUrl: String) : TokenStore {
    private val prefs = context.getSharedPreferences("una_rs_auth", Context.MODE_PRIVATE)
    private val key = serverOrigin(serverUrl)?.let { "bearer_token:$it" }

    init {
        // Tokens kept before they were tied to a server can't say whose they are; signing in again replaces them.
        if (prefs.contains(LEGACY_KEY)) prefs.edit().remove(LEGACY_KEY).apply()
    }

    override suspend fun accessToken(): String? = key?.let { prefs.getString(it, null) }

    override suspend fun saveAccessToken(token: String?) {
        val key = key ?: return
        prefs.edit().apply {
            if (token.isNullOrEmpty()) remove(key) else putString(key, token)
        }.apply()
    }

    private companion object {
        const val LEGACY_KEY = "bearer_token"
    }
}

class AppSessionState(
    context: Context,
    initialServerUrl: String? = null,
    initialFixtureMode: Boolean? = null,
    private val syncStore: OfflineSyncStore = InMemorySyncStore(),
) {
    private val appContext = context.applicationContext
    private val prefs = context.getSharedPreferences("una_rs_settings", Context.MODE_PRIVATE)
    /** The token of the server [apiClient] talks to; [buildClient] sets it with the client. */
    private lateinit var tokenStore: TokenStore
    private val fixturePlatform = FixturePlatform()
    private val cacheFile = File(context.cacheDir, "UnaRS/client-config.json")

    var serverUrl by mutableStateOf(
        initialServerUrl
            ?: prefs.getString("server_url", null)
            ?: DEFAULT_EMULATOR_URL
    )
        private set

    var useFixtureMode by mutableStateOf(
        initialFixtureMode ?: prefs.getBoolean("use_fixture", false)
    )
        private set

    var config by mutableStateOf(ClientConfiguration.BundledDefault)
        private set
    var configSource by mutableStateOf(ConfigSource.Bundled)
        private set
    var configETag by mutableStateOf<String?>(null)
        private set
    var currentUser by mutableStateOf<ViewerMe?>(null)
        private set
    var navigation by mutableStateOf<Navigation?>(null)
        private set
    var homePage by mutableStateOf<ResolvedPage?>(null)
        private set
    var feed by mutableStateOf<List<Activity>>(emptyList())
        private set
    var notifications by mutableStateOf<List<NotificationView>>(emptyList())
        private set
    var unreadNotificationsCount by mutableIntStateOf(0)
        private set
    var conversations by mutableStateOf<List<ConversationView>>(emptyList())
        private set
    var unreadMessagesCount by mutableIntStateOf(0)
        private set
    var people by mutableStateOf<List<ProfileSummary>>(emptyList())
        private set
    var groups by mutableStateOf<List<GroupView>>(emptyList())
        private set
    var events by mutableStateOf<List<EventView>>(emptyList())
        private set
    var discussions by mutableStateOf<List<DiscussionView>>(emptyList())
        private set
    var locale by mutableStateOf(
        UnaStrings.normalizedLocale(prefs.getString("locale", null) ?: java.util.Locale.getDefault().language)
    )
        private set
    var showEditProfileDialog by mutableStateOf(false)
    var lastMessageEventConversationId by mutableStateOf<String?>(null)
        private set
    var messageEventTick by mutableIntStateOf(0)
        private set
    var likedContentIds by mutableStateOf<Set<String>>(emptySet())
        private set
    var reactionDeltaByContentId by mutableStateOf<Map<String, Long>>(emptyMap())
        private set
    var pendingApprovals by mutableStateOf<List<AgentApprovalInfo>>(emptyList())
        private set
    var pendingWritesCount by mutableIntStateOf(0)
        private set
    var syncCursor by mutableStateOf<String?>(null)
        private set
    var cachedFeedCount by mutableIntStateOf(0)
        private set
    val storageEngineName: String = syncStore.storageEngineName
    var realtimeState by mutableStateOf<RealtimeConnectionState>(RealtimeConnectionState.Disconnected)
        private set
    var isLoading by mutableStateOf(false)
        private set
    var lastError by mutableStateOf<String?>(null)
        private set
    var selectedTab by mutableIntStateOf(0)
    var showOperatorConsole by mutableStateOf(false)
    var showNotificationsSheet by mutableStateOf(false)
    var selectedProfileId by mutableStateOf<String?>(null)
    var activeChatConversation by mutableStateOf<ConversationView?>(null)
    var pendingTwoFactorChallenge by mutableStateOf<String?>(null)
    var deepLinkedType by mutableStateOf<ClientTypeInfo?>(null)
    var deepLinkedSearchQuery by mutableStateOf<String?>(null)
    var registeredPushDevice by mutableStateOf<PushDeviceView?>(null)
        private set

    private val realtimeScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val realtimeClient = RealtimeClient()
    private var apiClient: UnaApiClient = buildClient(serverUrl, useFixtureMode)
    private var configStore: AppConfigStore = buildConfigStore(apiClient, useFixtureMode)
    private var outboxPumper: OutboxPumper = OutboxPumper(apiClient, syncStore)

    init {
        if (initialServerUrl != null) {
            prefs.edit().putString("server_url", initialServerUrl).apply()
        }
        if (initialFixtureMode != null) {
            prefs.edit().putBoolean("use_fixture", initialFixtureMode).apply()
        }
    }

    private fun buildClient(url: String, fixture: Boolean): UnaApiClient {
        tokenStore = SharedPrefsTokenStore(appContext, url)
        val transport: HttpTransport = if (fixture) fixturePlatform else UrlConnectionTransport()
        return UnaApiClient(baseUrl = url, transport = transport, tokenStore = tokenStore)
    }

    private fun buildConfigStore(client: UnaApiClient, fixture: Boolean): AppConfigStore =
        AppConfigStore(client = client, cacheFile = if (fixture) null else cacheFile)

    suspend fun reconfigure(newUrl: String, fixture: Boolean) {
        serverUrl = newUrl.trim()
        useFixtureMode = fixture
        prefs.edit()
            .putString("server_url", serverUrl)
            .putBoolean("use_fixture", fixture)
            .apply()
        realtimeClient.stop()
        realtimeState = RealtimeConnectionState.Disconnected
        apiClient = buildClient(serverUrl, fixture)
        configStore = buildConfigStore(apiClient, fixture)
        outboxPumper = OutboxPumper(apiClient, syncStore)
        bootstrap()
    }

    fun shutdown() {
        realtimeClient.stop()
        realtimeState = RealtimeConnectionState.Disconnected
    }

    suspend fun bootstrap() {
        isLoading = true
        lastError = null
        try {
            syncFromStore()
            hydrateFromOfflineStore()
            try {
                configStore.refresh()
                syncFromStore()
            } catch (e: Exception) {
                lastError = e.message ?: "Unable to connect to server."
            }
            refreshContent()
        } finally {
            isLoading = false
        }
    }

    suspend fun hydrateFromOfflineStore() {
        syncCursor = runCatching { syncStore.cursor() }.getOrNull()
        pendingWritesCount = runCatching { syncStore.pendingWrites().size }.getOrDefault(0)

        if (feed.isEmpty()) {
            val cachedFeed = runCatching {
                val json = syncStore.list("public_feed", 40)
                UnaJson.decodeFromString(
                    kotlinx.serialization.builtins.ListSerializer(Activity.serializer()),
                    json,
                )
            }.getOrDefault(emptyList())
            if (cachedFeed.isNotEmpty()) {
                feed = cachedFeed
                cachedFeedCount = cachedFeed.size
            }
        }

        if (conversations.isEmpty()) {
            val cachedConvos = runCatching {
                val json = syncStore.list("conversations", 30)
                UnaJson.decodeFromString(
                    kotlinx.serialization.builtins.ListSerializer(ConversationView.serializer()),
                    json,
                )
            }.getOrDefault(emptyList())
            if (cachedConvos.isNotEmpty()) {
                conversations = cachedConvos
            }
        }

        if (currentUser == null) {
            val token = tokenStore.accessToken()
            if (!token.isNullOrEmpty()) {
                val meJson = runCatching { syncStore.doc("me") }.getOrNull()
                if (!meJson.isNullOrEmpty() && meJson != "null") {
                    runCatching { UnaJson.decodeFromString(ViewerMe.serializer(), meJson) }.getOrNull()?.let {
                        currentUser = it
                    }
                }
            }
        }
    }

    suspend fun clearLocalCache() {
        runCatching { syncStore.clearAll() }
        syncCursor = null
        pendingWritesCount = 0
        cachedFeedCount = 0
    }

    suspend fun forceHotModeRefresh() {
        isLoading = true
        lastError = null
        try {
            try {
                configStore.refresh(force = true)
                syncFromStore()
            } catch (e: Exception) {
                lastError = e.message ?: "Refresh failed."
            }
            refreshContent()
        } finally {
            isLoading = false
        }
    }

    suspend fun retryIfNeededOnResume() {
        drainOutbox()
        if (configSource == ConfigSource.Bundled || lastError != null || feed.isEmpty()) {
            bootstrap()
        } else if (currentUser != null && realtimeState == RealtimeConnectionState.Disconnected && !useFixtureMode) {
            startRealtimeIfSignedIn()
        }
    }

    suspend fun refreshContent() = coroutineScope {
        val token = tokenStore.accessToken()
        if (!token.isNullOrEmpty()) {
            try {
                val me = apiClient.fetchMe()
                currentUser = me
                runCatching { syncStore.putDoc("me", UnaJson.encodeToString(me)) }
            } catch (e: Exception) {
                if (isUnauthorized(e)) {
                    currentUser = null
                    tokenStore.saveAccessToken(null)
                    runCatching { syncStore.deleteDoc("me") }
                }
            }
        } else {
            currentUser = null
            runCatching { syncStore.deleteDoc("me") }
        }

        val navDeferred = async { runCatching { apiClient.fetchNavigation() }.getOrNull() }
        val pageDeferred = async { runCatching { apiClient.resolvePage("/") }.getOrNull() }
        val approvalsDeferred = async { runCatching { apiClient.fetchPendingApprovals() }.getOrNull() }
        val peopleDeferred = async { runCatching { apiClient.fetchPeople(limit = 25) }.getOrNull() }
        val groupsDeferred = async { runCatching { apiClient.fetchGroups(limit = 25) }.getOrNull() }
        val eventsDeferred = async { runCatching { apiClient.fetchEvents(limit = 25) }.getOrNull() }
        val discussionsDeferred = async { runCatching { apiClient.fetchDiscussions(limit = 25) }.getOrNull() }
        val feedDeferred = async {
            if (currentUser != null) {
                val home = runCatching { apiClient.fetchHomeFeed(limit = 20) }.getOrNull()
                if (home != null && home.items.isNotEmpty()) home
                else runCatching { apiClient.fetchPublicFeed(limit = 20) }.getOrNull()
            } else {
                runCatching { apiClient.fetchPublicFeed(limit = 20) }.getOrNull()
            }
        }

        navigation = navDeferred.await()
        homePage = pageDeferred.await()
        feedDeferred.await()?.let { page ->
            feed = page.items
            val seededLikes = page.items.filter { it.viewerReactionKind != null }.map { it.contentId }
            if (seededLikes.isNotEmpty()) {
                likedContentIds = likedContentIds + seededLikes
            }
            runCatching {
                cachedFeedCount = syncStore.keep("public_feed", UnaJson.encodeToString(page.items), fresh = true)
            }
        }
        approvalsDeferred.await()?.let { page ->
            pendingApprovals = page.items
        }
        peopleDeferred.await()?.let { page ->
            people = page.items
        }
        groupsDeferred.await()?.let { page ->
            groups = page.items
        }
        eventsDeferred.await()?.let { page ->
            events = page.items
        }
        discussionsDeferred.await()?.let { page ->
            discussions = page.items
        }
        if (currentUser != null) {
            loadNotifications()
            loadConversations()
            startRealtimeIfSignedIn()
        } else {
            notifications = emptyList()
            unreadNotificationsCount = 0
            conversations = emptyList()
            unreadMessagesCount = 0
            realtimeClient.stop()
            realtimeState = RealtimeConnectionState.Disconnected
        }
        drainOutbox()
    }

    private fun startRealtimeIfSignedIn() {
        if (currentUser == null || useFixtureMode) return
        realtimeClient.start(
            scope = realtimeScope,
            baseUrl = apiClient.baseUrl,
            path = config.realtime.path,
            tokenStore = tokenStore,
            cursorProvider = { runCatching { syncStore.cursor() }.getOrNull() },
            onState = { state ->
                withContext(Dispatchers.Main) { realtimeState = state }
            },
            onFrame = { frame ->
                withContext(Dispatchers.Main) { handleIncomingRealtimeFrame(frame) }
            },
            onSessionEnded = {
                withContext(Dispatchers.Main) {
                    tokenStore.saveAccessToken(null)
                    currentUser = null
                    notifications = emptyList()
                    unreadNotificationsCount = 0
                    conversations = emptyList()
                    unreadMessagesCount = 0
                    activeChatConversation = null
                    realtimeState = RealtimeConnectionState.Disconnected
                }
            },
        )
    }

    private suspend fun handleIncomingRealtimeFrame(frame: RealtimeFrame) {
        when (frame.type) {
            OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged) -> {
                if (runCatching { configStore.handleRealtimeFrame(frame) }.getOrDefault(false)) {
                    syncFromStore()
                    refreshContent()
                }
            }
            OpenEnum.Known(KnownRealtimeFrameType.Sync) -> {
                frame.syncCursor?.let { cur ->
                    runCatching { syncStore.setCursor(cur) }
                    syncCursor = cur
                }
                frame.notificationBadgeCount?.let { unreadNotificationsCount = it }
                frame.messagesBadgeCount?.let { unreadMessagesCount = it }
            }
            OpenEnum.Known(KnownRealtimeFrameType.MessagesNew),
            OpenEnum.Known(KnownRealtimeFrameType.MessagesRead),
            -> {
                lastMessageEventConversationId = frame.conversationId
                messageEventTick += 1
                loadConversations()
            }
            OpenEnum.Known(KnownRealtimeFrameType.SyncHint) -> {
                refreshContent()
            }
            OpenEnum.Known(KnownRealtimeFrameType.Me) -> {
                runCatching { apiClient.fetchMe() }.getOrNull()?.let { currentUser = it }
            }
            else -> {}
        }
    }

    fun resolveUrl(path: String?): String? = apiClient.resolveUrl(path)

    suspend fun uploadMedia(data: ByteArray, filename: String, mimeType: String): MediaView =
        apiClient.uploadMedia(data = data, filename = filename, mimeType = mimeType)

    suspend fun registerPushDevice(
        token: String,
        provider: PushService = OpenEnum.Known(KnownPushService.Fcm),
        appId: String = "io.unacms.unars",
        locale: String = java.util.Locale.getDefault().toLanguageTag(),
    ): PushDeviceView {
        val device = apiClient.registerPushDevice(
            RegisterPushDeviceRequest(provider = provider, token = token, app = appId, locale = locale)
        )
        registeredPushDevice = device
        prefs.edit().putString("push_device_id", device.id).apply()
        return device
    }

    suspend fun unregisterPushDevice() {
        val deviceId = registeredPushDevice?.id ?: prefs.getString("push_device_id", null)
        if (!deviceId.isNullOrEmpty()) {
            runCatching { apiClient.unregisterPushDevice(deviceId) }
        }
        registeredPushDevice = null
        prefs.edit().remove("push_device_id").apply()
    }

    suspend fun handleDeepLink(rawUrl: String) {
        when (val target = UnaDeepLink.parse(rawUrl)) {
            UnaDeepLink.Home -> selectedTab = 0
            UnaDeepLink.Feed -> selectedTab = 1
            UnaDeepLink.ChatInbox -> selectedTab = 2
            is UnaDeepLink.ChatThread -> {
                selectedTab = 2
                val existing = conversations.firstOrNull { it.id == target.conversationId }
                if (existing != null) {
                    activeChatConversation = existing
                } else {
                    loadConversations()
                    conversations.firstOrNull { it.id == target.conversationId }?.let {
                        activeChatConversation = it
                    }
                }
            }
            is UnaDeepLink.Profile -> selectedProfileId = target.profileId
            is UnaDeepLink.CustomType -> {
                selectedTab = 3
                config.types.firstOrNull { it.typeKey == target.typeKey }?.let {
                    deepLinkedType = it
                }
            }
            is UnaDeepLink.Explore -> {
                selectedTab = 3
                deepLinkedSearchQuery = target.query
            }
            UnaDeepLink.Alerts -> showNotificationsSheet = true
            UnaDeepLink.Settings -> selectedTab = 4
            null -> {}
        }
    }

    suspend fun drainOutbox(): OutboxDrainResult {
        val result = outboxPumper.drain()
        pendingWritesCount = result.remaining
        return result
    }

    suspend fun publishFeedPost(text: String, mediaIds: List<String> = emptyList(), audience: String = "public") {
        val keyId = UUID.randomUUID().toString()
        val ids = mediaIds.takeIf { it.isNotEmpty() }
        try {
            val created = apiClient.createFeedPost(text = text, mediaIds = ids, audience = audience, idempotencyKey = keyId)
            feed = listOf(created) + feed
        } catch (e: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = "POST",
                    path = "/api/v1/feed-posts",
                    body = UnaJson.encodeToString(NewFeedPostRequest.fromPlainText(text, ids, audience)),
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
            throw e
        }
    }

    fun isLiked(activity: Activity): Boolean = likedContentIds.contains(activity.contentId)

    fun displayedReactionCount(activity: Activity): Long {
        val base = activity.statsSummary?.reactions ?: 0L
        val delta = reactionDeltaByContentId[activity.contentId] ?: 0L
        return (base + delta).coerceAtLeast(0L)
    }

    suspend fun toggleReaction(activity: Activity) {
        if (currentUser == null) return
        val cid = activity.contentId
        val wasLiked = likedContentIds.contains(cid)
        likedContentIds = if (wasLiked) likedContentIds - cid else likedContentIds + cid
        val curDelta = reactionDeltaByContentId[cid] ?: 0L
        reactionDeltaByContentId = reactionDeltaByContentId + (cid to (curDelta + if (wasLiked) -1L else 1L))

        val keyId = UUID.randomUUID().toString()
        try {
            if (wasLiked) {
                apiClient.removeReaction(contentId = cid, idempotencyKey = keyId)
            } else {
                apiClient.setReaction(contentId = cid, kind = "like", idempotencyKey = keyId)
            }
        } catch (_: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = if (wasLiked) "DELETE" else "PUT",
                    path = "/api/v1/content/$cid/reaction",
                    body = if (wasLiked) null else """{"kind":"like"}""",
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
        }
    }

    suspend fun fetchComments(contentId: String): List<CommentView> =
        apiClient.fetchComments(contentId).items

    suspend fun postComment(contentId: String, body: String): CommentView {
        val keyId = UUID.randomUUID().toString()
        return try {
            apiClient.createComment(contentId = contentId, body = body, idempotencyKey = keyId)
        } catch (e: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = "POST",
                    path = "/api/v1/content/$contentId/comments",
                    body = UnaJson.encodeToString(NewCommentRequest(body)),
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
            throw e
        }
    }

    suspend fun loadNotifications() = coroutineScope {
        if (currentUser == null) return@coroutineScope
        val listDeferred = async { runCatching { apiClient.fetchNotifications(limit = 30) }.getOrNull() }
        val countDeferred = async { runCatching { apiClient.fetchUnreadNotificationCount() }.getOrNull() }
        listDeferred.await()?.let { notifications = it.items }
        countDeferred.await()?.let { unreadNotificationsCount = it }
    }

    suspend fun markAllNotificationsRead() {
        if (currentUser == null) return
        try {
            apiClient.markNotificationsRead(null)
            notifications = notifications.map { it.copy(read = true) }
            unreadNotificationsCount = 0
        } catch (e: Exception) {
            lastError = e.message ?: "Unable to mark notifications read."
        }
    }

    // MARK: - Messenger / Direct Chat

    suspend fun loadConversations() = coroutineScope {
        if (currentUser == null) return@coroutineScope
        val listDeferred = async { runCatching { apiClient.fetchConversations(limit = 30) }.getOrNull() }
        val countDeferred = async { runCatching { apiClient.fetchUnreadMessagesCount() }.getOrNull() }
        listDeferred.await()?.let { page ->
            conversations = page.items
            runCatching { syncStore.keep("conversations", UnaJson.encodeToString(page.items), fresh = true) }
        }
        countDeferred.await()?.let { unreadMessagesCount = it }
    }

    suspend fun startDirectChat(profileId: String): ConversationView {
        val conversation = apiClient.startDirectConversation(profileId)
        val idx = conversations.indexOfFirst { it.id == conversation.id }
        conversations = if (idx >= 0) {
            conversations.toMutableList().also { it[idx] = conversation }
        } else {
            listOf(conversation) + conversations
        }
        return conversation
    }

    suspend fun fetchMessages(conversationId: String): List<ChatMessageView> =
        apiClient.fetchMessages(conversationId).items

    suspend fun sendMessage(conversationId: String, text: String, mediaIds: List<String> = emptyList()): ChatMessageView {
        val keyId = UUID.randomUUID().toString()
        val trimmed = text.trim().takeIf { it.isNotEmpty() }
        val ids = mediaIds.takeIf { it.isNotEmpty() }
        return try {
            val created = apiClient.sendMessage(
                conversationId = conversationId,
                text = trimmed,
                mediaIds = ids,
                idempotencyKey = keyId,
            )
            val idx = conversations.indexOfFirst { it.id == conversationId }
            if (idx >= 0) {
                conversations = conversations.toMutableList().also { list ->
                    list[idx] = list[idx].copy(
                        lastMessage = ConversationLastMessage(
                            created.id,
                            created.author?.id,
                            created.text.ifEmpty { "Sent an attachment" },
                            created.createdAt,
                        ),
                        updatedAt = created.createdAt,
                    )
                }
            }
            created
        } catch (e: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = "POST",
                    path = "/api/v1/conversations/$conversationId/messages",
                    body = UnaJson.encodeToString(SendMessageRequest(text = trimmed, mediaIds = ids)),
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
            throw e
        }
    }

    suspend fun markConversationRead(conversationId: String, messageId: String) {
        if (currentUser == null) return
        runCatching {
            apiClient.markConversationRead(conversationId, messageId)
            val idx = conversations.indexOfFirst { it.id == conversationId }
            if (idx >= 0) {
                val cleared = conversations[idx].unread.toInt()
                conversations = conversations.toMutableList().also { list ->
                    list[idx] = list[idx].copy(unread = 0)
                }
                unreadMessagesCount = (unreadMessagesCount - cleared).coerceAtLeast(0)
            }
        }
    }

    // MARK: - Profiles, Graph & Global Search

    suspend fun fetchProfile(id: String): ProfileSummary = apiClient.fetchProfile(id)

    suspend fun fetchProfileConnections(id: String): ProfileConnections = apiClient.fetchProfileConnections(id)

    suspend fun toggleFollow(profileId: String, currentlyFollowing: Boolean) {
        if (currentlyFollowing) apiClient.unfollowProfile(profileId)
        else apiClient.followProfile(profileId)
    }

    suspend fun toggleFriend(profileId: String, currentlyActive: Boolean): FriendStatus =
        if (currentlyActive) {
            apiClient.unfriendProfile(profileId)
            OpenEnum.Known(KnownFriendStatus.None)
        } else {
            apiClient.befriendProfile(profileId).status
        }

    suspend fun searchPeople(query: String): List<ProfileSummary> = apiClient.searchPeople(query).items

    suspend fun searchContent(query: String): List<SearchContentHit> = apiClient.searchContent(query).items

    // MARK: - Groups, Events, Discussions, Profile Edit & Localization

    fun t(key: String): String = UnaStrings.text(key, locale)

    suspend fun setLocale(newLocale: String) {
        val normalized = UnaStrings.normalizedLocale(newLocale)
        locale = normalized
        prefs.edit().putString("locale", normalized).apply()
        if (currentUser != null) {
            runCatching { apiClient.updateAccountLocale(normalized) }
        }
    }

    suspend fun toggleGroupMembership(group: GroupView) {
        if (currentUser == null) return
        if (group.viewer != null) {
            apiClient.leaveGroup(group.id)
            groups = groups.map { item ->
                if (item.id != group.id) item
                else {
                    val count = if (item.viewer?.status == OpenEnum.Known(KnownMemberStatus.Active)) {
                        (item.memberCount - 1).coerceAtLeast(0)
                    } else {
                        item.memberCount
                    }
                    item.copy(memberCount = count, viewer = null)
                }
            }
        } else {
            val res = apiClient.joinGroup(group.id)
            groups = groups.map { item ->
                if (item.id != group.id) item
                else {
                    val count = if (res.status == OpenEnum.Known(KnownMemberStatus.Active)) item.memberCount + 1 else item.memberCount
                    item.copy(memberCount = count, viewer = GroupViewerMembership(status = res.status))
                }
            }
        }
    }

    suspend fun setEventRsvp(event: EventView, status: EventRsvpStatus?) {
        if (currentUser == null) return
        if (status != null) {
            val updated = apiClient.rsvpEvent(event.id, status)
            events = events.map { if (it.id == event.id) updated else it }
        } else {
            apiClient.cancelEventRsvp(event.id)
            events = events.map { item ->
                if (item.id != event.id) item
                else {
                    val count = if (item.viewer?.rsvp == OpenEnum.Known(KnownEventRsvpStatus.Going)) {
                        (item.goingCount - 1).coerceAtLeast(0)
                    } else {
                        item.goingCount
                    }
                    item.copy(goingCount = count, viewer = item.viewer?.copy(rsvp = null))
                }
            }
        }
    }

    suspend fun createDiscussion(title: String, body: String): DiscussionView {
        val created = apiClient.createDiscussion(title, body)
        discussions = listOf(created) + discussions
        return created
    }

    suspend fun updateActiveProfile(displayName: String, handle: String?, about: String?) {
        val profileId = currentUser?.activeProfile?.id ?: return
        val trimmedHandle = handle?.trim()?.takeIf { it.isNotEmpty() }
        apiClient.updateProfile(
            id = profileId,
            request = UpdateProfileRequest(
                displayName = displayName.trim(),
                handle = trimmedHandle,
                about = about?.trim(),
            ),
        )
        refreshContent()
    }

    suspend fun fetchPublicType(key: String): PublicTypeInfo = apiClient.fetchPublicType(key)

    suspend fun fetchTypeItems(key: String): List<TypeItemView> = apiClient.fetchTypeItems(key).items

    suspend fun createTypeItem(key: String, request: CreateTypeItemRequest): TypeItemView {
        val keyId = UUID.randomUUID().toString()
        return try {
            apiClient.createTypeItem(key, request, idempotencyKey = keyId)
        } catch (e: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = "POST",
                    path = "/api/v1/types/$key/items",
                    body = UnaJson.encodeToString(request),
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
            throw e
        }
    }

    suspend fun submitForm(spec: FormSpec, values: Map<String, JsonElement>) {
        val response = apiClient.submitForm(spec.method, spec.action, values)
        if (spec.action.endsWith("/auth/login") || spec.action.endsWith("/auth/register")) {
            val result = UnaJson.decodeFromString(LoginResult.serializer(), response.bodyText())
            when (val status = result.status) {
                is OpenEnum.Known -> when (status.value) {
                    KnownLoginStatus.SignedIn -> {
                        val token = result.session?.token
                        if (token.isNullOrEmpty()) {
                            throw UnaApiException.DecodingFailed("Server did not return a native session token.")
                        }
                        pendingTwoFactorChallenge = null
                        tokenStore.saveAccessToken(token)
                        forceHotModeRefresh()
                    }
                    KnownLoginStatus.TwoFactorRequired -> {
                        val challenge = result.challenge
                        if (challenge.isNullOrEmpty()) {
                            throw UnaApiException.DecodingFailed("Server requested 2FA without a challenge token.")
                        }
                        pendingTwoFactorChallenge = challenge
                    }
                }
                is OpenEnum.Unknown -> {
                    throw UnaApiException.Problem(
                        ProblemDocument(status = 200, code = status.raw, detail = "Sign-in returned status: ${status.raw}")
                    )
                }
            }
        }
    }

    suspend fun verifyTwoFactor(code: String) {
        val challenge = pendingTwoFactorChallenge
        if (challenge.isNullOrEmpty()) {
            throw UnaApiException.Problem(
                ProblemDocument(status = 401, code = "invalid_token", detail = "No active two-factor challenge.")
            )
        }
        val result = apiClient.verifyTwoFactor(challenge = challenge, code = code.trim())
        when (result.status) {
            OpenEnum.Known(KnownLoginStatus.SignedIn) -> {
                val token = result.session?.token
                if (token.isNullOrEmpty()) {
                    throw UnaApiException.DecodingFailed("Server did not return a native session token.")
                }
                pendingTwoFactorChallenge = null
                tokenStore.saveAccessToken(token)
                forceHotModeRefresh()
            }
            else -> {
                throw UnaApiException.Problem(
                    ProblemDocument(status = 401, code = "invalid_code", detail = "Verification failed.")
                )
            }
        }
    }

    fun cancelTwoFactor() {
        pendingTwoFactorChallenge = null
    }

    private fun isUnauthorized(error: Throwable): Boolean = when (error) {
        is UnaApiException.Problem ->
            error.document.status == 401 ||
                error.document.code == "unauthenticated" ||
                error.document.code == "invalid_token"
        is UnaApiException.UnexpectedStatus -> error.statusCode == 401
        else -> false
    }

    suspend fun signOut() {
        unregisterPushDevice()
        realtimeClient.stop()
        realtimeState = RealtimeConnectionState.Disconnected
        runCatching { apiClient.logout() }
        tokenStore.saveAccessToken(null)
        runCatching {
            syncStore.deleteDoc("me")
            syncStore.keep("conversations", "[]", fresh = true)
        }
        currentUser = null
        notifications = emptyList()
        unreadNotificationsCount = 0
        conversations = emptyList()
        unreadMessagesCount = 0
        activeChatConversation = null
        likedContentIds = emptySet()
        reactionDeltaByContentId = emptyMap()
        pendingApprovals = emptyList()
        forceHotModeRefresh()
    }

    suspend fun decideApproval(approval: AgentApprovalInfo, approve: Boolean) {
        lastError = null
        try {
            apiClient.decideApproval(
                id = approval.id,
                decision = AgentApprovalDecisionRequest(approve = approve, digest = approval.digest),
            )
            configStore.handleRealtimeFrame(
                RealtimeFrame(
                    type = OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged),
                    revision = config.revision + 1,
                    reason = "approval_decided",
                )
            )
            syncFromStore()
            refreshContent()
        } catch (e: Exception) {
            lastError = e.message ?: "Approval decision failed."
        }
    }

    private suspend fun syncFromStore() {
        config = configStore.configuration()
        configSource = configStore.source()
        configETag = configStore.etag()
    }

    companion object {
        const val DEFAULT_EMULATOR_URL = "http://10.0.2.2:8090"
    }
}
