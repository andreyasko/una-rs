package io.unacms.unacore

import kotlinx.coroutines.test.runTest
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class UnaCoreTest {
    private val baseUrl = "http://fixture.una.local"

    @Test
    fun openEnumDecodesKnownAndUnknownLosslessly() {
        val json = """
        {
          "id": "b1",
          "kind": "future.ai_canvas",
          "title": "Future Block",
          "icon": "unknown-icon",
          "data": {"score": 99}
        }
        """.trimIndent()
        val block = UnaJson.decodeFromString(ResolvedBlock.serializer(), json)
        assertEquals(OpenEnum.Unknown("future.ai_canvas"), block.kind)
        assertTrue(block.kind.isUnknown)
        assertEquals("future.ai_canvas", block.kind.rawValue)

        val reencoded = UnaJson.encodeToString(block)
        val roundTripped = UnaJson.decodeFromString(ResolvedBlock.serializer(), reencoded)
        assertEquals(block, roundTripped)
        assertEquals("widgets", UnaIcons.materialKey(block.icon))
        assertEquals("work", UnaIcons.materialKey("briefcase"))
        assertEquals("1 field", block.data?.displayString())
    }

    @Test
    fun liveServerClientConfigurationPayloadDecodesCleanly() {
        val livePayload = """
        {
          "revision": 3,
          "server": "0.6.0",
          "site": { "name": "UNA", "default_locale": "en" },
          "modules": [
            { "name": "timeline", "version": "0.6.0" },
            { "name": "posts", "version": "0.6.0" },
            { "name": "types", "version": "0.6.0" }
          ],
          "features": {
            "comments_enabled": true,
            "reactions_enabled": true,
            "uploads_enabled": true,
            "reports_enabled": true,
            "member_agents_enabled": false,
            "invite_only_signup": false
          },
          "types": [
            {
              "type_key": "job_listing",
              "version": 1,
              "label_en": "Job listing",
              "label_ru": "Вакансия",
              "plural_en": "Job listings",
              "plural_ru": "Вакансии",
              "icon": "briefcase",
              "field_count": 2
            }
          ],
          "realtime": {
            "path": "/api/v1/realtime",
            "protocols": [1],
            "limits": {
              "max_frame_bytes": 524288,
              "max_holds": 2000,
              "max_topics": 16,
              "list_limit": 200,
              "max_cursor_bytes": 4096,
              "ping_seconds": 30,
              "max_connections_per_profile": 8
            }
          },
          "push": { "providers": [], "vapid_public_key": null },
          "sign_in": { "password": true, "registration": true, "providers": [] },
          "min_client": {}
        }
        """.trimIndent()
        val cfg = UnaJson.decodeFromString(ClientConfiguration.serializer(), livePayload)
        assertEquals(3, cfg.revision)
        assertEquals(3, cfg.modules.size)
        assertEquals("timeline", cfg.modules[0].name)
        assertEquals(1, cfg.types.size)
        assertEquals("job_listing", cfg.types[0].typeKey)
        assertEquals("Вакансия", cfg.types[0].localizedLabel("ru"))
        assertEquals(524_288, cfg.realtime.limits.maxFrameBytes)
    }

    @Test
    fun liveServerPublicFeedPayloadDecodesCardAndAuthorDisplayName() {
        val liveFeed = """
        {
          "items": [
            {
              "id": "1780693098884505600",
              "verb": "posted",
              "actor": {
                "id": "1737206226193715201",
                "handle": "maya_chen_1",
                "display_name": "Maya Chen",
                "avatar": "/api/v1/images/123"
              },
              "object": {
                "id": "1780693098857242624",
                "kind": "discussion",
                "card": {
                  "title": "Open Q&A and recommendations",
                  "text": "Ask anything or share favorite links.",
                  "body_html": null
                },
                "stats": { "comments": 4, "reactions": 9, "reposts": 2, "views": 30 }
              },
              "pinned": false,
              "sticky": false,
              "promoted": false,
              "created_at": "2026-11-27T13:17:16.903150Z",
              "version": "708ff55f6147905a"
            }
          ],
          "next_cursor": "abc"
        }
        """.trimIndent()
        val page = UnaJson.decodeFromString(KeysetPage.serializer(Activity.serializer()), liveFeed)
        assertEquals(1, page.items.size)
        val item = page.items[0]
        assertEquals("Maya Chen", item.actor?.displayName)
        assertEquals("/api/v1/images/123", item.actor?.resolvedAvatarPath)
        assertEquals("Open Q&A and recommendations", item.cardTitle)
        assertEquals("Ask anything or share favorite links.", item.cardBody)
        assertEquals(ActivityStats(reactions = 9, comments = 4, reposts = 2), item.statsSummary)
    }

    @Test
    fun appConfigStoreFourTierHotModeLifecycle() = runTest {
        val tempDir = Files.createTempDirectory("una-android-test").toFile()
        try {
            val cacheFile = File(tempDir, "client-config.json")
            val fixture = FixturePlatform()
            val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

            // 1. Bundled defaults on fresh start
            val store1 = AppConfigStore(client = client, cacheFile = cacheFile)
            assertEquals(ConfigSource.Bundled, store1.source())
            assertEquals(0, store1.configuration().revision)

            // 2. Live refresh persists to disk and caches ETag
            assertTrue(store1.refresh())
            assertEquals(ConfigSource.Live, store1.source())
            assertEquals(1, store1.configuration().revision)
            assertEquals("""W/"fixture-rev-1"""", store1.etag())

            // 3. Cold restart reads disk cache immediately
            val store2 = AppConfigStore(client = client, cacheFile = cacheFile)
            assertEquals(ConfigSource.DiskCache, store2.source())
            assertEquals(1, store2.configuration().revision)

            // 4. Conditional GET hits 304 Not Modified
            assertFalse(store2.refresh())

            // 5. Server publishes revision 2 + Hot Mode realtime frame arrives
            fixture.publishHotModeRevision(
                ClientTypeInfo("kb_article", 1, "Article", "Статья", "Articles", "Статьи", "book-open", 1),
                PublicTypeInfo("kb_article", 1, "Article", "Статья", "Articles", "Статьи", fields = emptyList()),
            )
            assertFalse(store2.handleRealtimeFrame(RealtimeFrame(OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged), revision = 1)))
            assertTrue(store2.handleRealtimeFrame(RealtimeFrame(OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged), revision = 2)))
            assertEquals(2, store2.configuration().revision)
            assertTrue(store2.configuration().types.any { it.typeKey == "kb_article" })
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun operatorApprovalFlowTriggersHotModeUpdate() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)
        val configStore = AppConfigStore(client = client)
        configStore.refresh()

        val pending = client.fetchPendingApprovals().items
        assertEquals(1, pending.size)
        val approval = pending[0]
        assertEquals("type_publish", approval.toolName)

        val err = assertFailsWith<UnaApiException.Problem> {
            client.decideApproval(approval.id, AgentApprovalDecisionRequest(approve = true, digest = "sha256:wrong"))
        }
        assertEquals("digest_mismatch", err.document.code)

        val decided = client.decideApproval(approval.id, AgentApprovalDecisionRequest(approve = true, digest = approval.digest))
        assertEquals(OpenEnum.Known(KnownApprovalStatus.Approved), decided.status)

        assertTrue(configStore.handleRealtimeFrame(RealtimeFrame(OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged), revision = 2)))
        assertTrue(configStore.configuration().types.any { it.typeKey == "kb_article" })
    }

    @Test
    fun fixtureNavigationPagesTypesAndSyncBridge() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

        val nav = client.fetchNavigation()
        assertEquals(OpenEnum.Known(KnownNavigationLayout.Rail), nav.layout)
        assertEquals(3, nav.bar?.items?.size)

        val page = client.resolvePage("/")
        assertEquals(2, page.cells.first().blocks.size)
        assertEquals(OpenEnum.Unknown("custom.telemetry_sparkline"), page.cells.first().blocks[1].kind)

        val created = client.createTypeItem(
            key = "job_listing",
            request = CreateTypeItemRequest(
                title = "Android Staff Engineer",
                body = "Jetpack Compose + UniFFI",
                fields = mapOf("location" to JsonPrimitive("Remote"), "salary_k" to JsonPrimitive(190)),
            ),
        )
        assertEquals("Android Staff Engineer", created.title)
        assertEquals(2, client.fetchTypeItems("job_listing").items.size)

        val sync = InMemorySyncStore()
        sync.putDoc("me", """{"id":"7"}""")
        assertEquals("""{"id":"7"}""", sync.doc("me"))
        assertEquals(2, sync.keep("home", """[{"id":"1"},{"id":"2"}]""", fresh = true))
        sync.applyWith("""{"cursor":"c42"}""", "{}", writeCursor = true)
        assertEquals("c42", sync.cursor())
        assertNull(sync.applyFrame("""{"type":"sync.hint"}"""))
        val write = sync.enqueueWrite("POST", "/api/v1/types/job_listing/items", "{}", "k1")
        assertEquals(1, sync.pendingWrites().size)
        sync.settleWrite(write.seq, 201)
        assertEquals(0, sync.pendingWrites().size)
    }

    @Test
    fun nativeLoginPersistsTokenAndLoadsViewerMe() = runTest {
        val fixture = FixturePlatform()
        val tokenStore = InMemoryTokenStore()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture, tokenStore = tokenStore)

        val err = assertFailsWith<UnaApiException.Problem> { client.fetchMe() }
        assertEquals("unauthenticated", err.document.code)

        val response = client.submitForm(
            method = "POST",
            action = "/api/v1/auth/login",
            values = mapOf(
                "email" to JsonPrimitive("ada@example.com"),
                "password" to JsonPrimitive("secret"),
                "client" to JsonPrimitive("native"),
            ),
        )
        val login = UnaJson.decodeFromString(LoginResult.serializer(), response.bodyText())
        assertEquals(OpenEnum.Known(KnownLoginStatus.SignedIn), login.status)
        val token = assertNotNull(login.session?.token)
        tokenStore.saveAccessToken(token)

        val me = client.fetchMe()
        assertEquals("Ada Lovelace", me.displayName)
        assertEquals("ada", me.activeProfile?.handle)
        assertEquals(listOf("owner"), me.studioRoles)
        client.logout()

        // Two-factor sign-in flow: login returns challenge -> verifyTwoFactor exchanges code for native token
        val mfaResp = client.submitForm(
            method = "POST",
            action = "/api/v1/auth/login",
            values = mapOf(
                "email" to JsonPrimitive("mfa@example.com"),
                "password" to JsonPrimitive("secret"),
                "client" to JsonPrimitive("native"),
            ),
        )
        val mfaLogin = UnaJson.decodeFromString(LoginResult.serializer(), mfaResp.bodyText())
        assertEquals(OpenEnum.Known(KnownLoginStatus.TwoFactorRequired), mfaLogin.status)
        val challenge = mfaLogin.challenge ?: error("Expected 2FA challenge")

        var invalidCodeCaught = false
        try {
            client.verifyTwoFactor(challenge, "000000")
        } catch (e: UnaApiException.Problem) {
            invalidCodeCaught = e.document.code == "invalid_code"
        }
        assertTrue(invalidCodeCaught)

        val verified = client.verifyTwoFactor(challenge, "123456")
        assertEquals(OpenEnum.Known(KnownLoginStatus.SignedIn), verified.status)
        val mfaToken = verified.session?.token ?: error("Expected native token after 2FA")
        tokenStore.saveAccessToken(mfaToken)
        assertEquals("Ada Lovelace", client.fetchMe().displayName)
    }

    @Test
    fun realtimeClientHelpersAndEnvelopedConfigChangedFrame() = runTest {
        assertEquals("wss://una.example/api/v1/realtime", RealtimeClient.webSocketUrl("https://una.example"))
        assertEquals("ws://10.0.2.2:8090/api/v1/realtime", RealtimeClient.webSocketUrl("http://10.0.2.2:8090"))
        assertEquals(RealtimeCloseAction.StopSessionEnded, RealtimeClient.closeAction(4401))
        assertEquals(RealtimeCloseAction.ReconnectImmediately, RealtimeClient.closeAction(4403))
        assertEquals(RealtimeCloseAction.StopUnsupportedProtocol, RealtimeClient.closeAction(4400))
        assertEquals(RealtimeCloseAction.Reconnect, RealtimeClient.closeAction(1012))
        assertTrue(RealtimeClient.helloPayload("c9").contains("\"protocol\":1"))
        assertEquals(1_000L, RealtimeClient.backoffMillis(1))
        assertEquals(16_000L, RealtimeClient.backoffMillis(10))

        val rawFrame = """{"type":"config.changed","data":{"revision":2,"reason":"publish"}}"""
        val decoded = UnaJson.decodeFromString(RealtimeFrame.serializer(), rawFrame)
        assertEquals(2, decoded.effectiveRevision)

        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)
        val store = AppConfigStore(client = client)
        store.refresh()
        fixture.publishHotModeRevision(
            ClientTypeInfo("kb_article", 1, "Article", "Статья", "Articles", "Статьи", "book-open", 1),
            PublicTypeInfo("kb_article", 1, "Article", "Статья", "Articles", "Статьи", fields = emptyList()),
        )
        assertTrue(store.handleRealtimeFrame(decoded))
        assertEquals(2, store.configuration().revision)
    }

    @Test
    fun socialComposerReactionsCommentsNotificationsAndOutboxPumper() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

        val post = client.createFeedPost("Hello <world> & friends")
        assertEquals("Hello &lt;world&gt; &amp; friends", post.cardBody)

        client.setReaction(post.contentId, "like")
        client.removeReaction(post.contentId)

        val comment = client.createComment("c-9001", "Great update!")
        assertEquals("Great update!", comment.body)
        assertEquals(2, client.fetchComments("c-9001").items.size)

        assertEquals(1, client.fetchUnreadNotificationCount())
        val notes = client.fetchNotifications().items
        assertEquals(2, notes.size)
        assertTrue(notes[0].actionSummary.contains("commented"))
        client.markNotificationsRead()
        assertEquals(0, client.fetchUnreadNotificationCount())

        val sync = InMemorySyncStore()
        sync.enqueueWrite("POST", "/api/v1/content/c-9001/comments", """{"body":"Sent after reconnect"}""", "idem-outbox-1")
        val pumper = OutboxPumper(client = client, store = sync)
        assertEquals(OutboxDrainResult(sent = 1, failed = 0, remaining = 0), pumper.drain())
        assertEquals(3, client.fetchComments("c-9001").items.size)
    }

    @Test
    fun conversationsProfilesGraphAndSearch() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

        assertEquals(1, client.fetchUnreadMessagesCount())
        val convos = client.fetchConversations().items
        assertEquals(1, convos.size)
        assertEquals("Grace Hopper", convos[0].displayTitle(viewerProfileId = "7"))

        val sent = client.sendMessage("conv-1", "On it — pushing Wave 5B now!")
        assertEquals("On it — pushing Wave 5B now!", sent.text)
        assertEquals(2, client.fetchMessages("conv-1").items.size)

        client.markConversationRead("conv-1", sent.id)
        assertEquals(0, client.fetchUnreadMessagesCount())

        val direct = client.startDirectConversation("9")
        assertEquals(OpenEnum.Known(KnownConversationKind.Direct), direct.kind)
        assertEquals("Maya Chen", direct.displayTitle(viewerProfileId = "7"))

        // Profiles & social graph
        assertEquals(3, client.fetchPeople().items.size)
        val maya = client.fetchProfile("9")
        assertEquals("maya", maya.handle)

        val connBefore = client.fetchProfileConnections("9")
        assertEquals(false, connBefore.viewer?.following)

        client.followProfile("9")
        val connFollowed = client.fetchProfileConnections("9")
        assertEquals(true, connFollowed.viewer?.following)
        assertEquals(connBefore.followers + 1, connFollowed.followers)

        client.unfollowProfile("9")
        assertEquals(false, client.fetchProfileConnections("9").viewer?.following)

        val friendRes = client.befriendProfile("9")
        assertEquals(OpenEnum.Known(KnownFriendStatus.Requested), friendRes.status)
        client.unfriendProfile("9")
        assertEquals(false, client.fetchProfileConnections("9").viewer?.requestSent)

        // Global search
        val peopleHits = client.searchPeople("maya").items
        assertEquals(listOf("9"), peopleHits.map { it.id })
        val contentHits = client.searchContent("Hot Mode").items
        assertEquals(1, contentHits.size)

        // Realtime message badge & conversation_id parsing
        val syncFrame = UnaJson.decodeFromString(
            RealtimeFrame.serializer(),
            """{"type":"sync","data":{"cursor":"c12","badges":{"notifications":2,"messages":4}}}""",
        )
        assertEquals(2, syncFrame.notificationBadgeCount)
        assertEquals(4, syncFrame.messagesBadgeCount)

        val msgFrame = UnaJson.decodeFromString(
            RealtimeFrame.serializer(),
            """{"type":"messages.new","data":{"conversation_id":"conv-1"}}""",
        )
        assertEquals(OpenEnum.Known(KnownRealtimeFrameType.MessagesNew), msgFrame.type)
        assertEquals("conv-1", msgFrame.conversationId)
    }

    @Test
    fun mediaUploadAttachmentsPushDevicesAndDeepLinks() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

        // URL resolution
        assertEquals("http://fixture.una.local/api/v1/images/m-1", client.resolveUrl("/api/v1/images/m-1"))
        assertEquals("https://cdn.example/a.jpg", client.resolveUrl("https://cdn.example/a.jpg"))
        assertEquals(null, client.resolveUrl("   "))

        // Multipart upload -> attach to feed post & chat message
        val jpegBytes = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 0x00, 0x10)
        val uploaded = client.uploadMedia(jpegBytes, "sunset.jpg", "image/jpeg")
        assertEquals(OpenEnum.Known(KnownMediaKind.Image), uploaded.kind)
        assertEquals(OpenEnum.Known(KnownMediaState.Ready), uploaded.state)
        assertTrue(uploaded.isImage)
        assertTrue(uploaded.previewPath.contains(uploaded.id))
        assertEquals(uploaded.id, client.fetchMedia(uploaded.id).id)

        val post = client.createFeedPost(text = "Photo update", mediaIds = listOf(uploaded.id))
        assertEquals(1, post.mediaAttachments.size)
        assertEquals(uploaded.id, post.mediaAttachments.first().id)

        val chatMsg = client.sendMessage(conversationId = "conv-1", text = null, mediaIds = listOf(uploaded.id))
        assertEquals(1, chatMsg.media.size)
        assertEquals(uploaded.id, chatMsg.media.first().id)

        client.deleteMedia(uploaded.id)

        // Push device registration & unregistration
        val device = client.registerPushDevice(
            RegisterPushDeviceRequest(
                provider = OpenEnum.Known(KnownPushService.Fcm),
                token = "fcm-token-abc123",
                app = "io.unacms.unars",
                locale = "en",
            )
        )
        assertEquals(OpenEnum.Known(KnownPushService.Fcm), device.provider)
        assertEquals("io.unacms.unars", device.app)
        client.unregisterPushDevice(device.id)

        // Deep links (custom scheme + universal https)
        assertEquals(UnaDeepLink.Feed, UnaDeepLink.parse("una-rs://feed"))
        assertEquals(UnaDeepLink.ChatThread("conv-42"), UnaDeepLink.parse("una-rs://chat/conv-42"))
        assertEquals(UnaDeepLink.Profile("99"), UnaDeepLink.parse("https://community.example/profiles/99"))
        assertEquals(UnaDeepLink.CustomType("job_listing"), UnaDeepLink.parse("https://community.example/types/job_listing"))
        assertEquals(UnaDeepLink.Explore("rust"), UnaDeepLink.parse("una-rs://explore?q=rust"))
        assertEquals(UnaDeepLink.Alerts, UnaDeepLink.parse("https://community.example/notifications"))
        assertEquals(UnaDeepLink.Settings, UnaDeepLink.parse("una-rs://settings"))
    }

    @Test
    fun fileBackedSyncStoreSurvivesColdRestart() = runTest {
        val tempDir = java.nio.file.Files.createTempDirectory("una-android-sync-").toFile()
        try {
            val file = java.io.File(tempDir, "sync-store.json")
            val store1 = FileBackedSyncStore(file)
            assertEquals("Persistent Disk", store1.storageEngineName)
            store1.setCursor("cur-99")
            store1.putDoc("me", """{"id":"7","name":"Ada"}""")
            assertEquals(2, store1.keep("public_feed", """[{"id":"a1"},{"id":"a2"}]""", fresh = true))
            val write = store1.enqueueWrite("POST", "/api/v1/feed-posts", """{"body_html":"<p>Hi</p>"}""", "k-cold-1")
            assertEquals(1L, write.seq)

            // Cold restart with a brand-new instance reading the same file
            val store2 = FileBackedSyncStore(file)
            assertEquals("cur-99", store2.cursor())
            assertEquals("""{"id":"7","name":"Ada"}""", store2.doc("me"))
            assertTrue(store2.list("public_feed", 10).contains("a1"))
            val pending = store2.pendingWrites()
            assertEquals(1, pending.size)
            assertEquals("k-cold-1", pending.first().key)

            store2.settleWrite(write.seq, 201)
            store2.deleteDoc("me")

            val store3 = FileBackedSyncStore(file)
            assertTrue(store3.pendingWrites().isEmpty())
            assertEquals(null, store3.doc("me"))

            store3.clearAll()
            assertEquals(null, store3.cursor())
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun groupsEventsDiscussionsProfileEditAndLocalization() = runTest {
        val fixture = FixturePlatform()
        val client = UnaApiClient(baseUrl = baseUrl, transport = fixture)

        // Groups: list, join, leave
        val groupsBefore = client.fetchGroups().items
        assertEquals(1, groupsBefore.size)
        val joined = client.joinGroup("grp-1")
        assertEquals(OpenEnum.Known(KnownMemberStatus.Active), joined.status)
        assertEquals(groupsBefore[0].memberCount + 1, client.fetchGroups().items[0].memberCount)
        client.leaveGroup("grp-1")
        assertEquals(null, client.fetchGroups().items[0].viewer)

        // Events: list, RSVP going, cancel RSVP
        val eventsBefore = client.fetchEvents().items
        assertEquals(1, eventsBefore.size)
        val going = client.rsvpEvent("evt-1", OpenEnum.Known(KnownEventRsvpStatus.Going))
        assertEquals(eventsBefore[0].goingCount + 1, going.goingCount)
        assertEquals(OpenEnum.Known(KnownEventRsvpStatus.Going), going.viewer?.rsvp)
        client.cancelEventRsvp("evt-1")
        assertEquals(eventsBefore[0].goingCount, client.fetchEvents().items[0].goingCount)

        // Discussions: list, create
        assertEquals(1, client.fetchDiscussions().items.size)
        val created = client.createDiscussion("Native Sync Benchmarks", "SQLite WAL benchmarks look great.")
        assertEquals("Native Sync Benchmarks", created.title)
        assertEquals(2, client.fetchDiscussions().items.size)

        // Profile edit & account locale
        val updated = client.updateProfile("7", UpdateProfileRequest("Ada Byron", "ada_b", "Writing engines."))
        assertEquals("Ada Byron", updated.displayName)
        assertEquals("ada_b", updated.handle)
        client.updateAccountLocale("ru")

        // Bilingual EN/RU localization
        assertEquals("Feed", UnaStrings.text("tab.feed", "en"))
        assertEquals("Лента", UnaStrings.text("tab.feed", "ru"))
        assertEquals("Обсуждения", UnaStrings.text("explore.discussions", "ru-RU"))
        assertEquals("ru", UnaStrings.normalizedLocale("ru_RU"))
    }

    @Test
    fun aTokenBelongsToOneServer() {
        assertEquals("http://10.0.2.2:8090", serverOrigin("http://10.0.2.2:8090"))
        assertEquals("https://example.org:443", serverOrigin(" HTTPS://Example.ORG/api/v1/ "))
        assertEquals(serverOrigin("https://example.org"), serverOrigin("https://example.org:443/"))
        assertEquals("http://localhost:80", serverOrigin("http://localhost"))
        // Another host, port or scheme is another server, and gets none of this one's token.
        assertFalse(serverOrigin("https://example.org") == serverOrigin("https://example.org.evil.test"))
        assertFalse(serverOrigin("https://example.org") == serverOrigin("http://example.org"))
        assertFalse(serverOrigin("https://example.org") == serverOrigin("https://example.org:8443"))
        assertEquals(null, serverOrigin("example.org"))
        assertEquals(null, serverOrigin("ftp://example.org"))
        assertEquals(null, serverOrigin("not a url"))
    }
}
