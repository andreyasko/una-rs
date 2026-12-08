package io.unacms.unacore

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.encodeToJsonElement
import java.nio.charset.StandardCharsets

/**
 * Deterministic in-process fixture server mimicking `una-rs` routes for fast,
 * zero-network JVM tests, Compose previews, and Hot Mode / Operator Console verification.
 */
class FixturePlatform : HttpTransport {
    private val mutex = Mutex()

    private var configuration = ClientConfiguration(
        revision = 1,
        server = "0.6.0",
        site = SiteSummary(name = "UNA Demo", defaultLocale = "en"),
        modules = listOf(
            ModuleInfo("timeline", "0.6.0"),
            ModuleInfo("posts", "0.6.0"),
            ModuleInfo("profiles", "0.6.0"),
            ModuleInfo("groups", "0.6.0"),
            ModuleInfo("types", "0.6.0"),
            ModuleInfo("agents", "0.6.0"),
        ),
        features = ClientFeatures(
            commentsEnabled = true,
            reactionsEnabled = true,
            uploadsEnabled = true,
            reportsEnabled = true,
            memberAgentsEnabled = true,
            inviteOnlySignup = false,
        ),
        types = listOf(
            ClientTypeInfo(
                typeKey = "job_listing",
                version = 1,
                labelEn = "Job listing",
                labelRu = "Вакансия",
                pluralEn = "Job listings",
                pluralRu = "Вакансии",
                icon = "briefcase",
                fieldCount = 2,
            )
        ),
        realtime = RealtimeConfig(),
        push = PushConfig(providers = listOf("fcm"), vapidPublicKey = null),
        signIn = SignInConfig(password = true, registration = true, providers = emptyList()),
        minClient = mapOf("ios" to "0.6.0", "android" to "0.6.0", "desktop" to "0.6.0"),
    )

    private var etag = """W/"fixture-rev-1""""

    private val navigation = Navigation(
        layout = OpenEnum.Known(KnownNavigationLayout.Rail),
        barItems = 4,
        bar = Menu(
            name = "bar",
            items = listOf(
                MenuItem(id = "1", label = "Home", labelKey = "menu.home", icon = "home", target = MenuTarget(OpenEnum.Known(KnownMenuTargetType.Route), path = "/")),
                MenuItem(id = "2", label = "Feed", labelKey = "menu.feed", icon = "flame", target = MenuTarget(OpenEnum.Known(KnownMenuTargetType.Route), path = "/feed")),
                MenuItem(id = "3", label = "Types", labelKey = "menu.types", icon = "briefcase", target = MenuTarget(OpenEnum.Known(KnownMenuTargetType.Route), path = "/types")),
            ),
        ),
    )

    private val loginForm = FormSpec(
        name = "identity.login",
        description = "Sign in to UNA Demo.",
        method = "POST",
        action = "/api/v1/auth/login",
        fields = listOf(
            FormField(field = "email", widget = OpenEnum.Known(KnownFormWidget.Email)),
            FormField(field = "password", widget = OpenEnum.Known(KnownFormWidget.Password)),
            FormField(field = "client", widget = OpenEnum.Known(KnownFormWidget.Hidden)),
        ),
        allowed = true,
    )

    private val pages = mapOf(
        "/" to ResolvedPage(
            id = "page-home",
            uri = "/",
            title = "Welcome",
            titleKey = "page.home",
            layout = "sidebar_right",
            version = "1",
            cells = listOf(
                PageCell(
                    name = "main",
                    blocks = listOf(
                        ResolvedBlock(
                            id = "blk-login",
                            kind = OpenEnum.Known(KnownBlockKind.LayoutForm),
                            title = "Sign in",
                            titleKey = "block.sign_in",
                            description = "Sign in with your community account.",
                            icon = "user-round-key",
                            endpoint = "/api/v1/forms/identity.login",
                            paged = false,
                            data = UnaJson.encodeToJsonElement(loginForm),
                        ),
                        ResolvedBlock(
                            id = "blk-future",
                            kind = OpenEnum.Unknown("custom.telemetry_sparkline"),
                            title = "Community Pulse",
                            icon = "sparkles",
                            data = JsonObject(mapOf("active_members" to JsonPrimitive(42))),
                        ),
                    ),
                )
            ),
        )
    )

    private val publicTypes = mutableListOf(
        PublicTypeInfo(
            typeKey = "job_listing",
            version = 1,
            labelEn = "Job listing",
            labelRu = "Вакансия",
            pluralEn = "Job listings",
            pluralRu = "Вакансии",
            descriptionEn = "Open roles posted by community members.",
            descriptionRu = "Открытые позиции от участников сообщества.",
            icon = "briefcase",
            fields = listOf(
                TypeFieldSpec(name = "location", labelEn = "Location", labelRu = "Локация", kind = OpenEnum.Known(KnownTypeFieldKind.Text), required = true, slot = "text_slot_1"),
                TypeFieldSpec(name = "salary_k", labelEn = "Salary (k)", labelRu = "Зарплата (тыс.)", kind = OpenEnum.Known(KnownTypeFieldKind.Number), required = false, slot = "num_slot_1"),
            ),
        )
    )

    private val typeItems = mutableMapOf(
        "job_listing" to mutableListOf(
            TypeItemView(
                id = "1001",
                typeKey = "job_listing",
                title = "Staff Rust Engineer",
                body = "Build high-throughput distributed community services.",
                fields = mapOf("location" to JsonPrimitive("Remote"), "salary_k" to JsonPrimitive(195)),
                createdAt = "2026-12-06T09:00:00Z",
                authorId = "7",
            )
        )
    )

    private val feed = mutableListOf(
        Activity(
            id = "9001",
            verb = OpenEnum.Known(KnownActivityVerb.Posted),
            createdAt = "2026-12-06T10:00:00Z",
            actor = ActivityActor(id = "7", displayNameRaw = "Ada Lovelace", handle = "ada"),
            obj = JsonObject(
                mapOf(
                    "id" to JsonPrimitive("c-9001"),
                    "kind" to JsonPrimitive("feed_post"),
                    "card" to JsonObject(
                        mapOf(
                            "title" to JsonPrimitive("Shipping una-rs native Hot Mode"),
                            "text" to JsonPrimitive("Both iOS and Android now share zero-DB configuration revisions."),
                        )
                    ),
                    "stats" to JsonObject(
                        mapOf(
                            "reactions" to JsonPrimitive(12),
                            "comments" to JsonPrimitive(1),
                            "reposts" to JsonPrimitive(2),
                        )
                    ),
                )
            ),
            pinned = true,
        ),
        Activity(
            id = "9002",
            verb = OpenEnum.Unknown("celebrated"),
            createdAt = "2026-12-06T09:30:00Z",
            actor = ActivityActor(id = "8", displayNameRaw = "Grace Hopper", handle = "grace"),
            obj = JsonObject(
                mapOf(
                    "id" to JsonPrimitive("c-9002"),
                    "kind" to JsonPrimitive("feed_post"),
                    "card" to JsonObject(
                        mapOf("text" to JsonPrimitive("Zero-DDL runtime types are live on Android."))
                    ),
                    "stats" to JsonObject(
                        mapOf(
                            "reactions" to JsonPrimitive(1),
                            "comments" to JsonPrimitive(0),
                            "reposts" to JsonPrimitive(0),
                        )
                    ),
                )
            ),
        ),
    )

    private val comments = mutableMapOf(
        "c-9001" to mutableListOf(
            CommentView(
                id = "cm-1",
                targetId = "c-9001",
                author = ActivityActor(id = "8", displayNameRaw = "Grace Hopper", handle = "grace"),
                body = "Looks super responsive over Hot Mode!",
                createdAt = "2026-12-06T10:05:00Z",
            )
        )
    )

    private val reactions = mutableMapOf<String, String>()

    private val notifications = mutableListOf(
        NotificationView(
            id = "n-1",
            kind = OpenEnum.Known(KnownNotificationKind.SocialComment),
            actor = ActivityActor(id = "8", displayNameRaw = "Grace Hopper", handle = "grace"),
            actors = 1,
            objectId = "c-9001",
            item = NotificationItemRef("c-9001", "feed_post", "/feed/c-9001", "Shipping una-rs native Hot Mode"),
            read = false,
            createdAt = "2026-12-06T10:05:00Z",
            updatedAt = "2026-12-06T10:05:00Z",
        ),
        NotificationView(
            id = "n-2",
            kind = OpenEnum.Known(KnownNotificationKind.SocialReacted),
            actor = ActivityActor(id = "7", displayNameRaw = "Ada Lovelace", handle = "ada"),
            actors = 2,
            objectId = "c-9002",
            item = NotificationItemRef("c-9002", "feed_post", "/feed/c-9002", "Zero-DDL runtime types"),
            read = true,
            createdAt = "2026-12-06T09:40:00Z",
            updatedAt = "2026-12-06T09:40:00Z",
        ),
    )

    private val people = mutableListOf(
        ProfileSummary(id = "7", handle = "ada", displayNameRaw = "Ada Lovelace", about = "Mathematician & early computing pioneer."),
        ProfileSummary(id = "8", handle = "grace", displayNameRaw = "Grace Hopper", about = "Compiler architect & rear admiral."),
        ProfileSummary(id = "9", handle = "maya", displayNameRaw = "Maya Chen", about = "Systems engineer writing Rust and roasting coffee."),
    )

    private val connectionsByProfileId = mutableMapOf(
        "8" to ProfileConnections(followers = 12, following = 5, friends = 4, canContact = true, viewer = ProfileRelation(following = true, followedBy = true)),
        "9" to ProfileConnections(followers = 8, following = 10, friends = 2, canContact = true, viewer = ProfileRelation()),
    )

    private val conversations = mutableListOf(
        ConversationView(
            id = "conv-1",
            kind = OpenEnum.Known(KnownConversationKind.Direct),
            members = listOf(
                ProfileSummary(id = "8", handle = "grace", displayNameRaw = "Grace Hopper"),
                ProfileSummary(id = "7", handle = "ada", displayNameRaw = "Ada Lovelace"),
            ),
            memberCount = 2,
            lastMessage = ConversationLastMessage(
                id = "msg-1",
                authorId = "8",
                text = "Ready to test Hot Mode live over WebSocket?",
                createdAt = "2026-12-07T09:15:00Z",
            ),
            unread = 1,
            createdAt = "2026-12-06T10:00:00Z",
            updatedAt = "2026-12-07T09:15:00Z",
        )
    )

    private val messagesByConversationId = mutableMapOf(
        "conv-1" to mutableListOf(
            ChatMessageView(
                id = "msg-1",
                conversationId = "conv-1",
                author = ProfileSummary(id = "8", handle = "grace", displayNameRaw = "Grace Hopper"),
                text = "Ready to test Hot Mode live over WebSocket?",
                createdAt = "2026-12-07T09:15:00Z",
            )
        )
    )

    private val mediaItems = mutableMapOf(
        "m-1" to MediaView(
            id = "m-1",
            kind = OpenEnum.Known(KnownMediaKind.Image),
            mime = "image/jpeg",
            size = 48_200L,
            width = 1200,
            height = 800,
            state = OpenEnum.Known(KnownMediaState.Ready),
            originalName = "hot-mode-preview.jpg",
            url = "/api/v1/images/m-1",
            downloadUrl = "/api/v1/files/m/m-1/hot-mode-preview.jpg",
            variants = mapOf("medium" to MediaVariant("/api/v1/images/m-1?v=medium", 800, 533)),
        )
    )

    private val pushDevices = mutableMapOf<String, PushDeviceView>()

    private val groups = mutableListOf(
        GroupView(
            id = "grp-1",
            handle = "rust-builders",
            displayName = "Rust & Native Builders",
            about = "Sharing patterns across una-rs, SwiftUI, and Jetpack Compose.",
            visibility = OpenEnum.Known(KnownGroupVisibility.Public),
            joinPolicy = OpenEnum.Known(KnownGroupJoinPolicy.Open),
            memberCount = 28,
            featured = true,
            viewer = null,
            createdAt = "2026-11-15T10:00:00Z",
        )
    )

    private val events = mutableListOf(
        EventView(
            id = "evt-1",
            title = "UNA Native Architecture Live Q&A",
            summary = "Walkthrough of Hot Mode, UniFFI offline sync, and custom types.",
            author = ProfileSummary(id = "8", handle = "grace", displayNameRaw = "Grace Hopper"),
            startsAt = "2026-12-15T18:00:00Z",
            location = "Online · Community Stage",
            goingCount = 14,
            viewer = EventViewerState(rsvp = null),
        )
    )

    private val discussions = mutableListOf(
        DiscussionView(
            id = "disc-1",
            title = "Best practices for offline-first mobile feeds",
            excerpt = "How should clients reconcile keyset pages with local SQLite outbox queues?",
            author = ProfileSummary(id = "9", handle = "maya", displayNameRaw = "Maya Chen"),
            pinned = true,
            stats = DiscussionStats(replies = 3, reactions = 7, views = 42L, score = 5),
            lastActivityAt = "2026-12-07T14:00:00Z",
            createdAt = "2026-12-06T12:00:00Z",
        )
    )

    private val approvals = mutableListOf(
        AgentApprovalInfo(
            id = "appr-1",
            toolName = "type_publish",
            summary = "Publish runtime type `kb_article` v1 (2 indexed fields)",
            digest = "sha256:fixture-kb-article-v1",
            status = OpenEnum.Known(KnownApprovalStatus.Pending),
            createdAt = "2026-12-06T10:15:00Z",
        )
    )

    private var nextItemId = 2000

    suspend fun publishHotModeRevision(typeInfo: ClientTypeInfo, fullType: PublicTypeInfo) {
        mutex.withLock {
            publishLocked(typeInfo, fullType)
        }
    }

    private fun publishLocked(typeInfo: ClientTypeInfo, fullType: PublicTypeInfo) {
        val nextRev = configuration.revision + 1
        val updatedTypes = if (configuration.types.any { it.typeKey == typeInfo.typeKey }) {
            configuration.types
        } else {
            configuration.types + typeInfo
        }
        configuration = configuration.copy(revision = nextRev, types = updatedTypes)
        if (publicTypes.none { it.typeKey == fullType.typeKey }) {
            publicTypes.add(fullType)
        }
        etag = """W/"fixture-rev-$nextRev""""
    }

    override suspend fun send(request: HttpRequest, baseUrl: String): HttpResponse = mutex.withLock {
        val path = request.path
        when {
            request.method == "GET" && path == "/api/v1/configuration/client" -> {
                if (request.headers["If-None-Match"] == etag) {
                    HttpResponse(statusCode = 304, headers = mapOf("ETag" to etag))
                } else {
                    jsonResponse(configuration, headers = mapOf("ETag" to etag))
                }
            }

            request.method == "GET" && path == "/api/v1/layout/navigation" -> jsonResponse(navigation)

            request.method == "GET" && path == "/api/v1/layout/resolve" -> {
                val target = request.query.firstOrNull { it.first == "path" }?.second ?: "/"
                val page = pages[target]
                if (page != null) jsonResponse(page) else problemResponse(404, "not_found", "Page not found")
            }

            request.method == "GET" && path == "/api/v1/types" -> jsonResponse(publicTypes.toList())

            request.method == "GET" && path.startsWith("/api/v1/types/") && path.endsWith("/items") -> {
                val key = path.removePrefix("/api/v1/types/").removeSuffix("/items")
                jsonResponse(KeysetPage(items = typeItems[key]?.toList() ?: emptyList(), nextCursor = null))
            }

            request.method == "POST" && path.startsWith("/api/v1/types/") && path.endsWith("/items") -> {
                val key = path.removePrefix("/api/v1/types/").removeSuffix("/items")
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(CreateTypeItemRequest.serializer(), body)
                val created = TypeItemView(
                    id = (nextItemId++).toString(),
                    typeKey = key,
                    title = req.title,
                    body = req.body,
                    fields = req.fields,
                    createdAt = "2026-12-06T12:00:00Z",
                    authorId = "7",
                )
                typeItems.getOrPut(key) { mutableListOf() }.add(0, created)
                jsonResponse(created, status = 201)
            }

            request.method == "GET" && path.startsWith("/api/v1/types/") -> {
                val key = path.removePrefix("/api/v1/types/")
                val info = publicTypes.firstOrNull { it.typeKey == key }
                if (info != null) jsonResponse(info) else problemResponse(404, "not_found", "Type not found")
            }

            request.method == "POST" && path == "/api/v1/auth/login" -> {
                val bodyText = request.body?.toString(StandardCharsets.UTF_8).orEmpty()
                if (bodyText.contains("mfa@example.com")) {
                    jsonResponse(
                        LoginResult(
                            status = OpenEnum.Known(KnownLoginStatus.TwoFactorRequired),
                            session = null,
                            challenge = "fixture-mfa-challenge",
                        )
                    )
                } else {
                    jsonResponse(
                        LoginResult(
                            status = OpenEnum.Known(KnownLoginStatus.SignedIn),
                            session = SessionInfo(
                                sessionId = "sess-fixture-1",
                                expiresAt = "2027-01-01T00:00:00Z",
                                csrfToken = null,
                                token = "fixture-bearer-token",
                            ),
                        )
                    )
                }
            }

            request.method == "POST" && path == "/api/v1/auth/2fa/verify" -> {
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing 2FA payload")
                val req = UnaJson.decodeFromString(TwoFactorVerifyRequest.serializer(), body)
                if (req.challenge != "fixture-mfa-challenge") {
                    problemResponse(401, "invalid_token", "Challenge expired or invalid")
                } else if (req.code.trim() != "123456") {
                    problemResponse(401, "invalid_code", "Invalid verification code")
                } else {
                    jsonResponse(
                        LoginResult(
                            status = OpenEnum.Known(KnownLoginStatus.SignedIn),
                            session = SessionInfo(
                                sessionId = "sess-fixture-2fa",
                                expiresAt = "2027-01-01T00:00:00Z",
                                csrfToken = null,
                                token = "fixture-bearer-token-2fa",
                            ),
                        )
                    )
                }
            }

            request.method == "POST" && path == "/api/v1/auth/logout" -> HttpResponse(statusCode = 204)

            request.method == "GET" && path == "/api/v1/me" -> {
                val auth = request.headers["Authorization"]
                if (auth == "Bearer fixture-bearer-token" || auth == "Bearer fixture-bearer-token-2fa") {
                    jsonResponse(
                        ViewerMe(
                            account = ViewerAccount(id = "7", email = "ada@example.com"),
                            activeProfileId = "7",
                            profiles = listOf(ViewerProfile(id = "7", displayName = "Ada Lovelace", handle = "ada")),
                            studioRoles = listOf("owner"),
                            permissions = listOf("studio.structure", "studio.apps", "studio.configuration"),
                        )
                    )
                } else {
                    problemResponse(401, "unauthenticated", "Sign in required")
                }
            }

            request.method == "GET" && (path == "/api/v1/feeds/public" || path == "/api/v1/feeds/home") -> {
                jsonResponse(KeysetPage(items = feed.toList(), nextCursor = null))
            }

            request.method == "POST" && path == "/api/v1/feed-posts" -> {
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(NewFeedPostRequest.serializer(), body)
                val stripped = (req.bodyHtml ?: "").replace(Regex("<[^>]+>"), "")
                val cid = "c-${nextItemId++}"
                val attachedMedia = (req.mediaIds ?: emptyList()).mapNotNull { mediaItems[it] }
                val encodedMedia = UnaJson.encodeToJsonElement(
                    kotlinx.serialization.builtins.ListSerializer(MediaView.serializer()),
                    attachedMedia,
                )
                val created = Activity(
                    id = "act-${nextItemId++}",
                    verb = OpenEnum.Known(KnownActivityVerb.Posted),
                    createdAt = "2026-12-07T00:00:00Z",
                    actor = ActivityActor(id = "7", displayNameRaw = "Ada Lovelace", handle = "ada"),
                    obj = JsonObject(
                        mapOf(
                            "id" to JsonPrimitive(cid),
                            "kind" to JsonPrimitive("feed_post"),
                            "card" to JsonObject(mapOf("text" to JsonPrimitive(stripped))),
                            "media" to encodedMedia,
                            "stats" to JsonObject(
                                mapOf(
                                    "reactions" to JsonPrimitive(0),
                                    "comments" to JsonPrimitive(0),
                                    "reposts" to JsonPrimitive(0),
                                )
                            ),
                        )
                    ),
                )
                feed.add(0, created)
                jsonResponse(created, status = 201)
            }

            request.method == "POST" && path == "/api/v1/uploads" -> {
                val body = request.body
                if (body == null || body.isEmpty()) {
                    return@withLock problemResponse(422, "invalid_input", "Missing upload file")
                }
                val mediaId = "m-${nextItemId++}"
                val headerSnippet = body.copyOfRange(0, body.size.coerceAtMost(512)).toString(StandardCharsets.UTF_8)
                val isVideo = headerSnippet.contains("video/")
                val created = MediaView(
                    id = mediaId,
                    kind = OpenEnum.Known(if (isVideo) KnownMediaKind.Video else KnownMediaKind.Image),
                    mime = if (isVideo) "video/mp4" else "image/jpeg",
                    size = body.size.toLong(),
                    width = 1080,
                    height = 720,
                    state = OpenEnum.Known(KnownMediaState.Ready),
                    originalName = if (isVideo) "clip.mp4" else "photo.jpg",
                    durationMs = if (isVideo) 5400 else null,
                    url = "/api/v1/images/$mediaId",
                    downloadUrl = "/api/v1/files/m/$mediaId/upload",
                    variants = if (isVideo) {
                        mapOf("poster" to MediaVariant("/api/v1/images/$mediaId?v=poster", 1080, 720))
                    } else {
                        mapOf("medium" to MediaVariant("/api/v1/images/$mediaId?v=medium", 800, 533))
                    },
                )
                mediaItems[mediaId] = created
                jsonResponse(created, status = 201)
            }

            request.method == "GET" && path.startsWith("/api/v1/media/") -> {
                val id = path.removePrefix("/api/v1/media/")
                val item = mediaItems[id]
                if (item != null) jsonResponse(item) else problemResponse(404, "not_found", "Media not found")
            }

            request.method == "DELETE" && path.startsWith("/api/v1/media/") -> {
                val id = path.removePrefix("/api/v1/media/")
                mediaItems.remove(id)
                HttpResponse(statusCode = 204)
            }

            request.method == "POST" && path == "/api/v1/me/push-devices" -> {
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing push device payload")
                val req = UnaJson.decodeFromString(RegisterPushDeviceRequest.serializer(), body)
                val id = "pd-${nextItemId++}"
                val device = PushDeviceView(
                    id = id,
                    provider = req.provider,
                    app = req.app,
                    locale = req.locale,
                    createdAt = "2026-12-07T12:00:00Z",
                    lastUsedAt = "2026-12-07T12:00:00Z",
                )
                pushDevices[id] = device
                jsonResponse(device, status = 201)
            }

            request.method == "DELETE" && path.startsWith("/api/v1/me/push-devices/") -> {
                val id = path.removePrefix("/api/v1/me/push-devices/")
                pushDevices.remove(id)
                HttpResponse(statusCode = 204)
            }

            request.method == "PUT" && path.startsWith("/api/v1/content/") && path.endsWith("/reaction") -> {
                val id = path.removePrefix("/api/v1/content/").removeSuffix("/reaction")
                reactions[id] = "like"
                HttpResponse(statusCode = 204)
            }

            request.method == "DELETE" && path.startsWith("/api/v1/content/") && path.endsWith("/reaction") -> {
                val id = path.removePrefix("/api/v1/content/").removeSuffix("/reaction")
                reactions.remove(id)
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path.startsWith("/api/v1/content/") && path.endsWith("/comments") -> {
                val id = path.removePrefix("/api/v1/content/").removeSuffix("/comments")
                jsonResponse(KeysetPage(items = comments[id]?.toList() ?: emptyList(), nextCursor = null))
            }

            request.method == "POST" && path.startsWith("/api/v1/content/") && path.endsWith("/comments") -> {
                val id = path.removePrefix("/api/v1/content/").removeSuffix("/comments")
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(NewCommentRequest.serializer(), body)
                val created = CommentView(
                    id = "cm-${nextItemId++}",
                    targetId = id,
                    parentId = req.parentId,
                    author = ActivityActor(id = "7", displayNameRaw = "Ada Lovelace", handle = "ada"),
                    body = req.body,
                    createdAt = "2026-12-07T00:05:00Z",
                )
                comments.getOrPut(id) { mutableListOf() }.add(created)
                jsonResponse(created, status = 201)
            }

            request.method == "GET" && path == "/api/v1/notifications" -> {
                jsonResponse(KeysetPage(items = notifications.toList(), nextCursor = null))
            }

            request.method == "GET" && path == "/api/v1/notifications/unread-count" -> {
                jsonResponse(UnreadCountResponse(unread = notifications.count { !it.read }.toLong()))
            }

            request.method == "POST" && path == "/api/v1/notifications/read" -> {
                for (i in notifications.indices) {
                    notifications[i] = notifications[i].copy(read = true)
                }
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path == "/api/v1/conversations" -> {
                jsonResponse(KeysetPage(items = conversations.toList(), nextCursor = null))
            }

            request.method == "GET" && path == "/api/v1/me/messages/unread-count" -> {
                val total = conversations.sumOf { it.unread }
                jsonResponse(UnreadCountResponse(unread = total))
            }

            request.method == "POST" && path == "/api/v1/conversations" -> {
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(StartConversationRequest.serializer(), body)
                val targetId = req.memberIds.firstOrNull()
                    ?: return@withLock problemResponse(422, "invalid_input", "member_ids required")
                val existing = conversations.firstOrNull { convo ->
                    convo.kind == OpenEnum.Known(KnownConversationKind.Direct) && convo.members.any { it.id == targetId }
                }
                if (existing != null) return@withLock jsonResponse(existing)
                val peer = people.firstOrNull { it.id == targetId }
                    ?: ProfileSummary(id = targetId, displayNameRaw = "Member")
                val self = people.first()
                val created = ConversationView(
                    id = "conv-${nextItemId++}",
                    kind = OpenEnum.Known(KnownConversationKind.Direct),
                    members = listOf(peer, self),
                    memberCount = 2,
                    createdAt = "2026-12-07T10:00:00Z",
                    updatedAt = "2026-12-07T10:00:00Z",
                )
                conversations.add(0, created)
                messagesByConversationId[created.id] = mutableListOf()
                jsonResponse(created, status = 201)
            }

            request.method == "GET" && path.startsWith("/api/v1/conversations/") && path.endsWith("/messages") -> {
                val id = path.removePrefix("/api/v1/conversations/").removeSuffix("/messages")
                jsonResponse(KeysetPage(items = messagesByConversationId[id]?.toList() ?: emptyList(), nextCursor = null))
            }

            request.method == "POST" && path.startsWith("/api/v1/conversations/") && path.endsWith("/messages") -> {
                val id = path.removePrefix("/api/v1/conversations/").removeSuffix("/messages")
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(SendMessageRequest.serializer(), body)
                val attachedMedia = (req.mediaIds ?: emptyList()).mapNotNull { mediaItems[it] }
                val textVal = req.text ?: ""
                val created = ChatMessageView(
                    id = "msg-${nextItemId++}",
                    conversationId = id,
                    author = people.first(),
                    bodyHtml = if (textVal.isEmpty()) "" else "<p>$textVal</p>",
                    text = textVal,
                    media = attachedMedia,
                    createdAt = "2026-12-07T10:05:00Z",
                )
                messagesByConversationId.getOrPut(id) { mutableListOf() }.add(created)
                val idx = conversations.indexOfFirst { it.id == id }
                if (idx >= 0) {
                    conversations[idx] = conversations[idx].copy(
                        lastMessage = ConversationLastMessage(
                            created.id,
                            "7",
                            textVal.ifEmpty { "Sent an attachment" },
                            created.createdAt,
                        ),
                        updatedAt = created.createdAt,
                    )
                }
                jsonResponse(created, status = 201)
            }

            request.method == "POST" && path.startsWith("/api/v1/conversations/") && path.endsWith("/read") -> {
                val id = path.removePrefix("/api/v1/conversations/").removeSuffix("/read")
                val idx = conversations.indexOfFirst { it.id == id }
                if (idx >= 0) conversations[idx] = conversations[idx].copy(unread = 0)
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path == "/api/v1/people" -> {
                jsonResponse(KeysetPage(items = people.toList(), nextCursor = null))
            }

            request.method == "GET" && path.startsWith("/api/v1/profiles/") && path.endsWith("/connections") -> {
                val id = path.removePrefix("/api/v1/profiles/").removeSuffix("/connections")
                val conn = connectionsByProfileId[id] ?: ProfileConnections(canContact = true, viewer = ProfileRelation())
                jsonResponse(conn)
            }

            request.method == "POST" && path.startsWith("/api/v1/profiles/") && path.endsWith("/follow") -> {
                val id = path.removePrefix("/api/v1/profiles/").removeSuffix("/follow")
                val cur = connectionsByProfileId[id] ?: ProfileConnections(canContact = true, viewer = ProfileRelation())
                val rel = cur.viewer ?: ProfileRelation()
                if (!rel.following) {
                    connectionsByProfileId[id] = cur.copy(followers = cur.followers + 1, viewer = rel.copy(following = true))
                }
                HttpResponse(statusCode = 204)
            }

            request.method == "DELETE" && path.startsWith("/api/v1/profiles/") && path.endsWith("/follow") -> {
                val id = path.removePrefix("/api/v1/profiles/").removeSuffix("/follow")
                val cur = connectionsByProfileId[id] ?: ProfileConnections(canContact = true, viewer = ProfileRelation())
                val rel = cur.viewer ?: ProfileRelation()
                if (rel.following) {
                    connectionsByProfileId[id] = cur.copy(followers = (cur.followers - 1).coerceAtLeast(0), viewer = rel.copy(following = false))
                }
                HttpResponse(statusCode = 204)
            }

            request.method == "POST" && path.startsWith("/api/v1/profiles/") && path.endsWith("/friend") -> {
                val id = path.removePrefix("/api/v1/profiles/").removeSuffix("/friend")
                val cur = connectionsByProfileId[id] ?: ProfileConnections(canContact = true, viewer = ProfileRelation())
                val rel = cur.viewer ?: ProfileRelation()
                connectionsByProfileId[id] = cur.copy(viewer = rel.copy(requestSent = true))
                jsonResponse(FriendResult(status = OpenEnum.Known(KnownFriendStatus.Requested)))
            }

            request.method == "DELETE" && path.startsWith("/api/v1/profiles/") && path.endsWith("/friend") -> {
                val id = path.removePrefix("/api/v1/profiles/").removeSuffix("/friend")
                val cur = connectionsByProfileId[id] ?: ProfileConnections(canContact = true, viewer = ProfileRelation())
                val rel = cur.viewer ?: ProfileRelation()
                connectionsByProfileId[id] = cur.copy(viewer = rel.copy(friends = false, requestSent = false))
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path.startsWith("/api/v1/profiles/") -> {
                val id = path.removePrefix("/api/v1/profiles/")
                val profile = people.firstOrNull { it.id == id }
                if (profile != null) jsonResponse(profile) else problemResponse(404, "not_found", "Profile not found")
            }

            request.method == "PATCH" && path.startsWith("/api/v1/profiles/") -> {
                val id = path.removePrefix("/api/v1/profiles/")
                val idx = people.indexOfFirst { it.id == id }
                val body = request.body?.toString(StandardCharsets.UTF_8)
                if (idx < 0 || body == null) {
                    problemResponse(404, "not_found", "Profile not found")
                } else {
                    val req = UnaJson.decodeFromString(UpdateProfileRequest.serializer(), body)
                    val cur = people[idx]
                    val updated = cur.copy(
                        displayNameRaw = req.displayName?.takeIf { it.isNotEmpty() } ?: cur.displayNameRaw,
                        handle = req.handle ?: cur.handle,
                        about = req.about ?: cur.about,
                    )
                    people[idx] = updated
                    jsonResponse(updated)
                }
            }

            request.method == "PATCH" && path == "/api/v1/me" -> {
                jsonResponse(ViewerAccount(id = "7", email = "ada@example.com"))
            }

            request.method == "GET" && path == "/api/v1/groups" -> {
                jsonResponse(KeysetPage(items = groups.toList(), nextCursor = null))
            }

            request.method == "POST" && path.startsWith("/api/v1/groups/") && path.endsWith("/membership") -> {
                val id = path.removePrefix("/api/v1/groups/").removeSuffix("/membership")
                val idx = groups.indexOfFirst { it.id == id }
                if (idx < 0) {
                    problemResponse(404, "not_found", "Group not found")
                } else {
                    val g = groups[idx]
                    val status: MemberStatus = if (g.joinPolicy == OpenEnum.Known(KnownGroupJoinPolicy.Open)) {
                        OpenEnum.Known(KnownMemberStatus.Active)
                    } else {
                        OpenEnum.Known(KnownMemberStatus.Pending)
                    }
                    val count = if (g.viewer == null && status == OpenEnum.Known(KnownMemberStatus.Active)) g.memberCount + 1 else g.memberCount
                    groups[idx] = g.copy(memberCount = count, viewer = GroupViewerMembership(status = status))
                    jsonResponse(JoinGroupResult(status = status))
                }
            }

            request.method == "DELETE" && path.startsWith("/api/v1/groups/") && path.endsWith("/membership") -> {
                val id = path.removePrefix("/api/v1/groups/").removeSuffix("/membership")
                val idx = groups.indexOfFirst { it.id == id }
                if (idx >= 0) {
                    val g = groups[idx]
                    val count = if (g.viewer?.status == OpenEnum.Known(KnownMemberStatus.Active)) (g.memberCount - 1).coerceAtLeast(0) else g.memberCount
                    groups[idx] = g.copy(memberCount = count, viewer = null)
                }
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path == "/api/v1/events" -> {
                jsonResponse(KeysetPage(items = events.toList(), nextCursor = null))
            }

            request.method == "PUT" && path.startsWith("/api/v1/events/") && path.endsWith("/rsvp") -> {
                val id = path.removePrefix("/api/v1/events/").removeSuffix("/rsvp")
                val idx = events.indexOfFirst { it.id == id }
                val body = request.body?.toString(StandardCharsets.UTF_8)
                if (idx < 0 || body == null) {
                    problemResponse(404, "not_found", "Event not found")
                } else {
                    val req = UnaJson.decodeFromString(EventRsvpRequest.serializer(), body)
                    val e = events[idx]
                    val prev = e.viewer?.rsvp
                    val count = when {
                        prev != OpenEnum.Known(KnownEventRsvpStatus.Going) && req.status == OpenEnum.Known(KnownEventRsvpStatus.Going) -> e.goingCount + 1
                        prev == OpenEnum.Known(KnownEventRsvpStatus.Going) && req.status != OpenEnum.Known(KnownEventRsvpStatus.Going) -> (e.goingCount - 1).coerceAtLeast(0)
                        else -> e.goingCount
                    }
                    val updated = e.copy(goingCount = count, viewer = EventViewerState(rsvp = req.status))
                    events[idx] = updated
                    jsonResponse(updated)
                }
            }

            request.method == "DELETE" && path.startsWith("/api/v1/events/") && path.endsWith("/rsvp") -> {
                val id = path.removePrefix("/api/v1/events/").removeSuffix("/rsvp")
                val idx = events.indexOfFirst { it.id == id }
                if (idx >= 0) {
                    val e = events[idx]
                    val count = if (e.viewer?.rsvp == OpenEnum.Known(KnownEventRsvpStatus.Going)) (e.goingCount - 1).coerceAtLeast(0) else e.goingCount
                    events[idx] = e.copy(goingCount = count, viewer = EventViewerState(rsvp = null))
                }
                HttpResponse(statusCode = 204)
            }

            request.method == "GET" && path == "/api/v1/discussions" -> {
                jsonResponse(KeysetPage(items = discussions.toList(), nextCursor = null))
            }

            request.method == "POST" && path == "/api/v1/discussions" -> {
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val req = UnaJson.decodeFromString(NewDiscussionRequest.serializer(), body)
                val stripped = req.bodyHtml.replace(Regex("<[^>]+>"), "")
                val created = DiscussionView(
                    id = "disc-${nextItemId++}",
                    title = req.title,
                    excerpt = stripped,
                    bodyHtml = req.bodyHtml,
                    author = people.first(),
                    lastActivityAt = "2026-12-08T00:00:00Z",
                    createdAt = "2026-12-08T00:00:00Z",
                )
                discussions.add(0, created)
                jsonResponse(created, status = 201)
            }

            request.method == "GET" && path == "/api/v1/search/people" -> {
                val q = request.query.firstOrNull { it.first == "q" }?.second?.lowercase().orEmpty()
                val matches = people.filter {
                    q.isEmpty() ||
                        it.displayName.lowercase().contains(q) ||
                        (it.handle?.lowercase()?.contains(q) == true) ||
                        (it.about?.lowercase()?.contains(q) == true)
                }
                jsonResponse(KeysetPage(items = matches, nextCursor = null))
            }

            request.method == "GET" && path == "/api/v1/search/content" -> {
                val q = request.query.firstOrNull { it.first == "q" }?.second?.lowercase().orEmpty()
                val hits = feed.mapNotNull { item ->
                    val title = item.cardTitle
                    val text = item.cardBody
                    val hay = "${title.orEmpty()} ${text.orEmpty()}".lowercase()
                    if (q.isEmpty() || hay.contains(q)) {
                        SearchContentHit(
                            id = item.contentId,
                            kind = "feed_post",
                            author = item.actor?.let { ProfileSummary(id = it.id, handle = it.handle, displayNameRaw = it.displayName) },
                            card = SearchContentCard(title = title, text = text),
                            publishedAt = item.createdAt,
                        )
                    } else {
                        null
                    }
                }
                jsonResponse(KeysetPage(items = hits, nextCursor = null))
            }

            request.method == "GET" && path == "/api/v1/admin/agents/approvals" -> {
                val pending = approvals.filter { it.status == OpenEnum.Known(KnownApprovalStatus.Pending) }
                jsonResponse(KeysetPage(items = pending, nextCursor = null))
            }

            request.method == "POST" && path.startsWith("/api/v1/admin/agents/approvals/") && path.endsWith("/decide") -> {
                val id = path.removePrefix("/api/v1/admin/agents/approvals/").removeSuffix("/decide")
                val idx = approvals.indexOfFirst { it.id == id }
                if (idx < 0) return@withLock problemResponse(404, "not_found", "Approval not found")
                val body = request.body?.toString(StandardCharsets.UTF_8)
                    ?: return@withLock problemResponse(422, "invalid_input", "Missing body")
                val decision = UnaJson.decodeFromString(AgentApprovalDecisionRequest.serializer(), body)
                if (decision.digest != approvals[idx].digest) {
                    return@withLock problemResponse(409, "digest_mismatch", "Digest mismatch")
                }
                val updated = approvals[idx].copy(
                    status = OpenEnum.Known(if (decision.approve) KnownApprovalStatus.Approved else KnownApprovalStatus.Rejected)
                )
                approvals[idx] = updated
                if (decision.approve && updated.toolName == "type_publish") {
                    publishLocked(
                        ClientTypeInfo(
                            typeKey = "kb_article",
                            version = 1,
                            labelEn = "Knowledge article",
                            labelRu = "Статья базы знаний",
                            pluralEn = "Knowledge articles",
                            pluralRu = "База знаний",
                            icon = "book-open",
                            fieldCount = 1,
                        ),
                        PublicTypeInfo(
                            typeKey = "kb_article",
                            version = 1,
                            labelEn = "Knowledge article",
                            labelRu = "Статья базы знаний",
                            pluralEn = "Knowledge articles",
                            pluralRu = "База знаний",
                            descriptionEn = "Structured documentation articles.",
                            descriptionRu = "Структурированные статьи базы знаний.",
                            icon = "book-open",
                            fields = listOf(
                                TypeFieldSpec("category", "Category", "Категория", OpenEnum.Known(KnownTypeFieldKind.Text), required = true, slot = "text_slot_1")
                            ),
                        ),
                    )
                }
                jsonResponse(updated)
            }

            else -> problemResponse(404, "not_found", "Unmatched fixture route ${request.method} $path")
        }
    }

    private inline fun <reified T> jsonResponse(
        value: T,
        status: Int = 200,
        headers: Map<String, String> = emptyMap(),
    ): HttpResponse = HttpResponse(
        statusCode = status,
        headers = headers + ("Content-Type" to "application/json"),
        body = UnaJson.encodeToString(value).toByteArray(StandardCharsets.UTF_8),
    )

    private fun problemResponse(status: Int, code: String, detail: String): HttpResponse = HttpResponse(
        statusCode = status,
        headers = mapOf("Content-Type" to "application/problem+json"),
        body = UnaJson.encodeToString(ProblemDocument(status = status, code = code, detail = detail))
            .toByteArray(StandardCharsets.UTF_8),
    )
}
