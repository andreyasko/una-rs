import Foundation
import XCTest
@testable import UnaCore

final class UnaCoreTests: XCTestCase {
    private let baseURL = URL(string: "http://fixture.una.local")!

    func testOpenEnumDecodesKnownAndUnknownLosslessly() throws {
        let json = """
        {
          "id": "b1",
          "kind": "future.ai_canvas",
          "title": "Future Block",
          "title_key": null,
          "description": null,
          "description_key": null,
          "icon": "unknown-icon",
          "endpoint": null,
          "paged": false,
          "data": {"score": 99},
          "error": null
        }
        """
        let block = try JSONDecoder.una.decode(ResolvedBlock.self, from: Data(json.utf8))
        XCTAssertEqual(block.kind, .unknown("future.ai_canvas"))
        XCTAssertTrue(block.kind.isUnknown)
        XCTAssertEqual(block.kind.rawValue, "future.ai_canvas")

        let reencoded = try JSONEncoder.una.encode(block)
        let roundTripped = try JSONDecoder.una.decode(ResolvedBlock.self, from: reencoded)
        XCTAssertEqual(roundTripped, block)
        XCTAssertEqual(UnaIcons.sfSymbol(for: block.icon), "square.grid.2x2")
        XCTAssertEqual(UnaIcons.sfSymbol(for: "briefcase"), "briefcase")
    }

    func testLiveServerClientConfigurationPayloadDecodesCleanly() throws {
        let livePayload = """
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
        """
        let cfg = try JSONDecoder.una.decode(ClientConfiguration.self, from: Data(livePayload.utf8))
        XCTAssertEqual(cfg.revision, 3)
        XCTAssertEqual(cfg.modules.count, 3)
        XCTAssertEqual(cfg.modules[0].name, "timeline")
        XCTAssertEqual(cfg.types.count, 1)
        XCTAssertEqual(cfg.types[0].typeKey, "job_listing")
        XCTAssertEqual(cfg.types[0].localizedLabel(locale: "ru"), "Вакансия")
        XCTAssertEqual(cfg.realtime.limits.maxFrameBytes, 524_288)
    }

    func testLiveServerPublicFeedPayloadDecodesCardAndAuthorDisplayName() throws {
        let liveFeed = """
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
        """
        let page = try JSONDecoder.una.decode(KeysetPage<Activity>.self, from: Data(liveFeed.utf8))
        XCTAssertEqual(page.items.count, 1)
        let item = page.items[0]
        XCTAssertEqual(item.actor?.displayName, "Maya Chen")
        XCTAssertEqual(item.actor?.resolvedAvatarPath, "/api/v1/images/123")
        XCTAssertEqual(item.cardTitle, "Open Q&A and recommendations")
        XCTAssertEqual(item.cardBody, "Ask anything or share favorite links.")
        XCTAssertEqual(item.statsSummary?.reactions, 9)
        XCTAssertEqual(item.statsSummary?.comments, 4)
        XCTAssertEqual(item.statsSummary?.reposts, 2)
    }

    func testAppConfigStoreFourTierHotModeLifecycle() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("una-ios-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let cacheURL = tempDir.appendingPathComponent("client-config.json")

        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        // 1. Bundled defaults on fresh start
        let store1 = AppConfigStore(client: client, cacheURL: cacheURL)
        let initialSource = await store1.source
        let initialRev = await store1.configuration.revision
        XCTAssertEqual(initialSource, .bundled)
        XCTAssertEqual(initialRev, 0)

        // 2. Live refresh persists to disk and caches ETag
        let changed1 = try await store1.refresh()
        XCTAssertTrue(changed1)
        let liveSource = await store1.source
        let liveRev = await store1.configuration.revision
        let liveTag = await store1.etag
        XCTAssertEqual(liveSource, .live)
        XCTAssertEqual(liveRev, 1)
        XCTAssertEqual(liveTag, "W/\"fixture-rev-1\"")

        // 3. Cold restart reads disk cache immediately
        let store2 = AppConfigStore(client: client, cacheURL: cacheURL)
        let diskSource = await store2.source
        let diskRev = await store2.configuration.revision
        XCTAssertEqual(diskSource, .diskCache)
        XCTAssertEqual(diskRev, 1)

        // 4. Conditional GET hits 304 Not Modified
        let changed304 = try await store2.refresh()
        XCTAssertFalse(changed304)

        // 5. Server publishes revision 2 + Hot Mode realtime frame arrives
        await fixture.publishHotModeRevision(
            adding: ClientTypeInfo(
                typeKey: "kb_article",
                version: 1,
                labelEn: "Article",
                labelRu: "Статья",
                pluralEn: "Articles",
                pluralRu: "Статьи",
                icon: "book-open",
                fieldCount: 1
            ),
            fullType: PublicTypeInfo(
                typeKey: "kb_article",
                version: 1,
                labelEn: "Article",
                labelRu: "Статья",
                pluralEn: "Articles",
                pluralRu: "Статьи",
                fields: []
            )
        )

        // Stale revision frame is ignored
        let ignoredStale = try await store2.handleRealtimeFrame(
            RealtimeFrame(type: .known(.configChanged), revision: 1)
        )
        XCTAssertFalse(ignoredStale)

        // Newer revision triggers immediate Hot Mode refresh
        let hotUpdated = try await store2.handleRealtimeFrame(
            RealtimeFrame(type: .known(.configChanged), revision: 2)
        )
        XCTAssertTrue(hotUpdated)
        let updatedConfig = await store2.configuration
        XCTAssertEqual(updatedConfig.revision, 2)
        XCTAssertTrue(updatedConfig.types.contains(where: { $0.typeKey == "kb_article" }))
    }

    func testOperatorApprovalFlowTriggersHotModeUpdate() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)
        let configStore = AppConfigStore(client: client)
        _ = try await configStore.refresh()

        let pending = try await client.fetchPendingApprovals().items
        XCTAssertEqual(pending.count, 1)
        let approval = pending[0]
        XCTAssertEqual(approval.toolName, "type_publish")

        // Wrong digest must fail with 409 problem document
        do {
            _ = try await client.decideApproval(
                id: approval.id,
                decision: AgentApprovalDecisionRequest(approve: true, digest: "sha256:wrong")
            )
            XCTFail("Expected digest mismatch error")
        } catch UnaAPIError.problem(let doc) {
            XCTAssertEqual(doc.code, "digest_mismatch")
        }

        // Valid digest approves and bumps fixture revision
        let decided = try await client.decideApproval(
            id: approval.id,
            decision: AgentApprovalDecisionRequest(approve: true, digest: approval.digest)
        )
        XCTAssertEqual(decided.status, .known(.approved))

        let updated = try await configStore.handleRealtimeFrame(
            RealtimeFrame(type: .known(.configChanged), revision: 2)
        )
        XCTAssertTrue(updated)
        let types = await configStore.configuration.types
        XCTAssertTrue(types.contains(where: { $0.typeKey == "kb_article" }))
    }

    func testFixtureNavigationPagesTypesAndSyncBridge() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        let nav = try await client.fetchNavigation()
        XCTAssertEqual(nav.layout, .known(.rail))
        XCTAssertEqual(nav.bar?.items.count, 3)

        let page = try await client.resolvePage(path: "/")
        XCTAssertEqual(page.cells.first?.blocks.count, 2)
        XCTAssertEqual(page.cells.first?.blocks[1].kind, .unknown("custom.telemetry_sparkline"))

        let created = try await client.createTypeItem(
            key: "job_listing",
            request: CreateTypeItemRequest(
                title: "iOS Staff Engineer",
                body: "SwiftUI + UniFFI",
                fields: ["location": .string("Remote"), "salary_k": .integer(190)]
            )
        )
        XCTAssertEqual(created.title, "iOS Staff Engineer")

        let items = try await client.fetchTypeItems(key: "job_listing").items
        XCTAssertEqual(items.count, 2)

        // Exercise OfflineSyncStore parity surface
        let sync = InMemorySyncStore()
        try await sync.putDoc(name: "me", json: #"{"id":"7"}"#)
        let me = try await sync.doc(name: "me")
        XCTAssertEqual(me, #"{"id":"7"}"#)

        let count = try await sync.keep(list: "home", entitiesJSON: #"[{"id":"1"},{"id":"2"}]"#, fresh: true)
        XCTAssertEqual(count, 2)

        _ = try await sync.applyWith(answerJSON: #"{"cursor":"c42"}"#, toldJSON: "{}", writeCursor: true)
        let cur = try await sync.cursor()
        XCTAssertEqual(cur, "c42")

        let hintResult = try await sync.applyFrame(frameJSON: #"{"type":"sync.hint"}"#)
        XCTAssertNil(hintResult)

        let write = try await sync.enqueueWrite(method: "POST", path: "/api/v1/types/job_listing/items", body: "{}", key: "k1")
        let pendingBefore = try await sync.pendingWrites()
        XCTAssertEqual(pendingBefore.count, 1)

        try await sync.settleWrite(seq: write.seq, status: 201)
        let pendingAfter = try await sync.pendingWrites()
        XCTAssertEqual(pendingAfter.count, 0)
    }

    func testNativeLoginPersistsTokenAndLoadsViewerMe() async throws {
        let fixture = FixturePlatform()
        let tokenStore = InMemoryTokenStore()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture, tokenStore: tokenStore)

        // Unauthenticated /me fails with 401
        do {
            _ = try await client.fetchMe()
            XCTFail("Expected unauthenticated error")
        } catch UnaAPIError.problem(let doc) {
            XCTAssertEqual(doc.code, "unauthenticated")
        }

        // Submit native login form
        let response = try await client.submitForm(
            method: "POST",
            action: "/api/v1/auth/login",
            values: ["email": .string("ada@example.com"), "password": .string("secret"), "client": .string("native")]
        )
        let login = try JSONDecoder.una.decode(LoginResult.self, from: response.body)
        XCTAssertEqual(login.status, .known(.signedIn))
        let token = try XCTUnwrap(login.session?.token)
        try await tokenStore.saveAccessToken(token)

        let me = try await client.fetchMe()
        XCTAssertEqual(me.displayName, "Ada Lovelace")
        XCTAssertEqual(me.activeProfile?.handle, "ada")
        XCTAssertEqual(me.studioRoles, ["owner"])

        try await client.logout()

        // Two-factor sign-in flow: login returns challenge -> verifyTwoFactor exchanges code for native token
        let mfaLoginResp = try await client.submitForm(
            method: "POST",
            action: "/api/v1/auth/login",
            values: ["email": .string("mfa@example.com"), "password": .string("secret"), "client": .string("native")]
        )
        let mfaLogin = try JSONDecoder.una.decode(LoginResult.self, from: mfaLoginResp.body)
        XCTAssertEqual(mfaLogin.status, .known(.twoFactorRequired))
        let challenge = try XCTUnwrap(mfaLogin.challenge)

        do {
            _ = try await client.verifyTwoFactor(challenge: challenge, code: "000000")
            XCTFail("Expected invalid_code error")
        } catch UnaAPIError.problem(let doc) {
            XCTAssertEqual(doc.code, "invalid_code")
        }

        let verified = try await client.verifyTwoFactor(challenge: challenge, code: "123456")
        XCTAssertEqual(verified.status, .known(.signedIn))
        let mfaToken = try XCTUnwrap(verified.session?.token)
        try await tokenStore.saveAccessToken(mfaToken)
        let meAfter2FA = try await client.fetchMe()
        XCTAssertEqual(meAfter2FA.displayName, "Ada Lovelace")
    }

    func testRealtimeClientHelpersAndEnvelopedConfigChangedFrame() async throws {
        XCTAssertEqual(
            RealtimeClient.webSocketURL(baseURL: URL(string: "https://una.example")!)?.absoluteString,
            "wss://una.example/api/v1/realtime"
        )
        XCTAssertEqual(
            RealtimeClient.webSocketURL(baseURL: URL(string: "http://192.168.4.23:8090")!)?.absoluteString,
            "ws://192.168.4.23:8090/api/v1/realtime"
        )
        XCTAssertEqual(RealtimeClient.closeAction(for: 4401), .stopSessionEnded)
        XCTAssertEqual(RealtimeClient.closeAction(for: 4403), .reconnectImmediately)
        XCTAssertEqual(RealtimeClient.closeAction(for: 4400), .stopUnsupportedProtocol)
        XCTAssertEqual(RealtimeClient.closeAction(for: 1012), .reconnect)
        XCTAssertTrue(RealtimeClient.helloPayload(cursor: "c9").contains("\"protocol\":1"))
        XCTAssertEqual(RealtimeClient.backoffNanoseconds(attempt: 1), 1_000_000_000)
        XCTAssertEqual(RealtimeClient.backoffNanoseconds(attempt: 10), 16_000_000_000)

        // Enveloped config.changed frame from una-realtime::broadcast
        let rawFrame = #"{"type":"config.changed","data":{"revision":2,"reason":"publish"}}"#
        let decoded = try JSONDecoder.una.decode(RealtimeFrame.self, from: Data(rawFrame.utf8))
        XCTAssertEqual(decoded.effectiveRevision, 2)

        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)
        let store = AppConfigStore(client: client)
        _ = try await store.refresh()
        await fixture.publishHotModeRevision(
            adding: ClientTypeInfo(typeKey: "kb_article", version: 1, labelEn: "Article", labelRu: "Статья", pluralEn: "Articles", pluralRu: "Статьи", icon: "book-open", fieldCount: 1),
            fullType: PublicTypeInfo(typeKey: "kb_article", version: 1, labelEn: "Article", labelRu: "Статья", pluralEn: "Articles", pluralRu: "Статьи", fields: [])
        )
        let refreshed = try await store.handleRealtimeFrame(decoded)
        XCTAssertTrue(refreshed)
        let rev = await store.configuration.revision
        XCTAssertEqual(rev, 2)
    }

    func testSocialComposerReactionsCommentsNotificationsAndOutboxPumper() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        let post = try await client.createFeedPost(text: "Hello <world> & friends")
        XCTAssertEqual(post.cardBody, "Hello &lt;world&gt; &amp; friends")

        try await client.setReaction(contentId: post.contentId, kind: "like")
        try await client.removeReaction(contentId: post.contentId)

        let comment = try await client.createComment(contentId: "c-9001", body: "Great update!")
        XCTAssertEqual(comment.body, "Great update!")
        let allComments = try await client.fetchComments(contentId: "c-9001").items
        XCTAssertEqual(allComments.count, 2)

        let unreadBefore = try await client.fetchUnreadNotificationCount()
        XCTAssertEqual(unreadBefore, 1)
        let notes = try await client.fetchNotifications().items
        XCTAssertEqual(notes.count, 2)
        XCTAssertTrue(notes[0].actionSummary.contains("commented"))
        try await client.markNotificationsRead(ids: nil)
        let unreadAfter = try await client.fetchUnreadNotificationCount()
        XCTAssertEqual(unreadAfter, 0)

        // Queue offline write and verify OutboxPumper drains it cleanly
        let sync = InMemorySyncStore()
        _ = try await sync.enqueueWrite(
            method: "POST",
            path: "/api/v1/content/c-9001/comments",
            body: #"{"body":"Sent after reconnect"}"#,
            key: "idem-outbox-1"
        )
        let pumper = OutboxPumper(client: client, store: sync)
        let result = await pumper.drain()
        XCTAssertEqual(result, OutboxDrainResult(sent: 1, failed: 0, remaining: 0))
        let commentsAfterDrain = try await client.fetchComments(contentId: "c-9001").items
        XCTAssertEqual(commentsAfterDrain.count, 3)
    }

    func testConversationsProfilesGraphAndSearch() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        // Conversations & messages
        let unreadBefore = try await client.fetchUnreadMessagesCount()
        XCTAssertEqual(unreadBefore, 1)

        let conversations = try await client.fetchConversations().items
        XCTAssertEqual(conversations.count, 1)
        XCTAssertEqual(conversations[0].displayTitle(viewerProfileId: "7"), "Grace Hopper")

        let sent = try await client.sendMessage(conversationId: "conv-1", text: "On it — pushing Wave 5B now!")
        XCTAssertEqual(sent.text, "On it — pushing Wave 5B now!")

        let thread = try await client.fetchMessages(conversationId: "conv-1").items
        XCTAssertEqual(thread.count, 2)

        try await client.markConversationRead(conversationId: "conv-1", messageId: sent.id)
        let unreadAfter = try await client.fetchUnreadMessagesCount()
        XCTAssertEqual(unreadAfter, 0)

        let direct = try await client.startDirectConversation(profileId: "9")
        XCTAssertEqual(direct.kind, .known(.direct))
        XCTAssertEqual(direct.displayTitle(viewerProfileId: "7"), "Maya Chen")

        // Profiles & social graph
        let people = try await client.fetchPeople().items
        XCTAssertEqual(people.count, 3)

        let maya = try await client.fetchProfile(id: "9")
        XCTAssertEqual(maya.handle, "maya")

        let connBefore = try await client.fetchProfileConnections(id: "9")
        XCTAssertEqual(connBefore.viewer?.following, false)

        try await client.followProfile(id: "9")
        let connFollowed = try await client.fetchProfileConnections(id: "9")
        XCTAssertEqual(connFollowed.viewer?.following, true)
        XCTAssertEqual(connFollowed.followers, connBefore.followers + 1)

        try await client.unfollowProfile(id: "9")
        let connUnfollowed = try await client.fetchProfileConnections(id: "9")
        XCTAssertEqual(connUnfollowed.viewer?.following, false)

        let friendRes = try await client.befriendProfile(id: "9")
        XCTAssertEqual(friendRes.status, .known(.requested))
        try await client.unfriendProfile(id: "9")
        let connUnfriended = try await client.fetchProfileConnections(id: "9")
        XCTAssertEqual(connUnfriended.viewer?.requestSent, false)

        // Global search (people + content)
        let matchedPeople = try await client.searchPeople(query: "maya").items
        XCTAssertEqual(matchedPeople.map(\.id), ["9"])

        let matchedContent = try await client.searchContent(query: "Hot Mode").items
        XCTAssertEqual(matchedContent.count, 1)

        // Realtime frame message badge & conversation extraction
        let msgFrameJSON = #"{"type":"sync","data":{"cursor":"c12","badges":{"notifications":2,"messages":4}}}"#
        let msgFrame = try JSONDecoder.una.decode(RealtimeFrame.self, from: Data(msgFrameJSON.utf8))
        XCTAssertEqual(msgFrame.notificationBadgeCount, 2)
        XCTAssertEqual(msgFrame.messagesBadgeCount, 4)

        let newMsgFrameJSON = #"{"type":"messages.new","data":{"conversation_id":"conv-1"}}"#
        let newMsgFrame = try JSONDecoder.una.decode(RealtimeFrame.self, from: Data(newMsgFrameJSON.utf8))
        XCTAssertEqual(newMsgFrame.type, .known(.messagesNew))
        XCTAssertEqual(newMsgFrame.conversationId, "conv-1")
    }

    func testMediaUploadAttachmentsPushDevicesAndDeepLinks() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        // URL resolution
        XCTAssertEqual(client.resolveURL("/api/v1/images/m-1")?.absoluteString, "http://fixture.una.local/api/v1/images/m-1")
        XCTAssertEqual(client.resolveURL("https://cdn.example/a.jpg")?.absoluteString, "https://cdn.example/a.jpg")
        XCTAssertNil(client.resolveURL("  "))

        // Multipart image upload -> attach to feed post & chat message
        let jpegBytes = Data([0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10])
        let uploaded = try await client.uploadMedia(data: jpegBytes, filename: "sunset.jpg", mimeType: "image/jpeg")
        XCTAssertEqual(uploaded.kind, .known(.image))
        XCTAssertEqual(uploaded.state, .known(.ready))
        XCTAssertTrue(uploaded.isImage)
        XCTAssertTrue(uploaded.previewPath.contains(uploaded.id))

        let fetched = try await client.fetchMedia(id: uploaded.id)
        XCTAssertEqual(fetched.id, uploaded.id)

        let post = try await client.createFeedPost(text: "Photo update", mediaIds: [uploaded.id])
        XCTAssertEqual(post.mediaAttachments.count, 1)
        XCTAssertEqual(post.mediaAttachments.first?.id, uploaded.id)

        let chatMsg = try await client.sendMessage(conversationId: "conv-1", text: nil, mediaIds: [uploaded.id])
        XCTAssertEqual(chatMsg.media.count, 1)
        XCTAssertEqual(chatMsg.media.first?.id, uploaded.id)

        try await client.deleteMedia(id: uploaded.id)

        // Push device registration & unregistration
        let device = try await client.registerPushDevice(
            RegisterPushDeviceRequest(provider: .known(.apns), token: "deadbeef01234567", app: "com.neo.unars", locale: "en")
        )
        XCTAssertEqual(device.provider, .known(.apns))
        XCTAssertEqual(device.app, "com.neo.unars")
        try await client.unregisterPushDevice(id: device.id)

        // Deep links (custom scheme + universal https)
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "una-rs://feed")!), .feed)
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "una-rs://chat/conv-42")!), .chatThread(conversationId: "conv-42"))
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "https://community.example/profiles/99")!), .profile(profileId: "99"))
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "https://community.example/types/job_listing")!), .customType(typeKey: "job_listing"))
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "una-rs://explore?q=rust")!), .explore(query: "rust"))
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "https://community.example/notifications")!), .alerts)
        XCTAssertEqual(UnaDeepLink.parse(URL(string: "una-rs://settings")!), .settings)
    }

    func testFileBackedSyncStoreSurvivesColdRestart() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("una-ios-sync-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let fileURL = tempDir.appendingPathComponent("sync-store.json")

        let store1 = FileBackedSyncStore(fileURL: fileURL)
        XCTAssertEqual(store1.storageEngineName, "Persistent Disk")
        try await store1.setCursor("cur-99")
        try await store1.putDoc(name: "me", json: #"{"id":"7","name":"Ada"}"#)
        let kept = try await store1.keep(list: "public_feed", entitiesJSON: #"[{"id":"a1"},{"id":"a2"}]"#, fresh: true)
        XCTAssertEqual(kept, 2)
        let write = try await store1.enqueueWrite(method: "POST", path: "/api/v1/feed-posts", body: #"{"body_html":"<p>Hi</p>"}"#, key: "k-cold-1")
        XCTAssertEqual(write.seq, 1)

        // Simulate cold restart by opening a brand-new instance at the same path
        let store2 = FileBackedSyncStore(fileURL: fileURL)
        let restoredCursor = try await store2.cursor()
        let restoredDoc = try await store2.doc(name: "me")
        let restoredList = try await store2.list(name: "public_feed", limit: 10)
        let restoredWrites = try await store2.pendingWrites()
        XCTAssertEqual(restoredCursor, "cur-99")
        XCTAssertEqual(restoredDoc, #"{"id":"7","name":"Ada"}"#)
        XCTAssertTrue(restoredList.contains("a1"))
        XCTAssertEqual(restoredWrites.count, 1)
        XCTAssertEqual(restoredWrites.first?.key, "k-cold-1")

        // Settle write and delete user doc, verify persistence
        try await store2.settleWrite(seq: write.seq, status: 201)
        try await store2.deleteDoc(name: "me")

        let store3 = FileBackedSyncStore(fileURL: fileURL)
        let pendingAfter = try await store3.pendingWrites()
        let docAfter = try await store3.doc(name: "me")
        XCTAssertTrue(pendingAfter.isEmpty)
        XCTAssertNil(docAfter)

        try await store3.clearAll()
        let cursorCleared = try await store3.cursor()
        XCTAssertNil(cursorCleared)
    }

    func testGroupsEventsDiscussionsProfileEditAndLocalization() async throws {
        let fixture = FixturePlatform()
        let client = UnaAPIClient(baseURL: baseURL, transport: fixture)

        // Groups: list, join, leave
        let groupsBefore = try await client.fetchGroups().items
        XCTAssertEqual(groupsBefore.count, 1)
        let joined = try await client.joinGroup(id: "grp-1")
        XCTAssertEqual(joined.status, .known(.active))
        let groupsJoined = try await client.fetchGroups().items
        XCTAssertEqual(groupsJoined[0].memberCount, groupsBefore[0].memberCount + 1)
        try await client.leaveGroup(id: "grp-1")
        let groupsLeft = try await client.fetchGroups().items
        XCTAssertNil(groupsLeft[0].viewer)

        // Events: list, RSVP going, cancel RSVP
        let eventsBefore = try await client.fetchEvents().items
        XCTAssertEqual(eventsBefore.count, 1)
        let going = try await client.rsvpEvent(id: "evt-1", status: .known(.going))
        XCTAssertEqual(going.goingCount, eventsBefore[0].goingCount + 1)
        XCTAssertEqual(going.viewer?.rsvp, .known(.going))
        try await client.cancelEventRsvp(id: "evt-1")
        let eventsAfter = try await client.fetchEvents().items
        XCTAssertEqual(eventsAfter[0].goingCount, eventsBefore[0].goingCount)

        // Discussions: list, create
        let discBefore = try await client.fetchDiscussions().items
        XCTAssertEqual(discBefore.count, 1)
        let created = try await client.createDiscussion(title: "Native Sync Benchmarks", body: "SQLite WAL benchmarks look great.")
        XCTAssertEqual(created.title, "Native Sync Benchmarks")
        let discAfter = try await client.fetchDiscussions().items
        XCTAssertEqual(discAfter.count, 2)

        // Profile edit & account locale
        let updated = try await client.updateProfile(
            id: "7",
            request: UpdateProfileRequest(displayName: "Ada Byron", handle: "ada_b", about: "Writing engines.")
        )
        XCTAssertEqual(updated.displayName, "Ada Byron")
        XCTAssertEqual(updated.handle, "ada_b")
        try await client.updateAccountLocale(locale: "ru")

        // Bilingual EN/RU localization strings
        XCTAssertEqual(UnaStrings.text("tab.feed", locale: "en"), "Feed")
        XCTAssertEqual(UnaStrings.text("tab.feed", locale: "ru"), "Лента")
        XCTAssertEqual(UnaStrings.text("explore.discussions", locale: "ru-RU"), "Обсуждения")
        XCTAssertEqual(UnaStrings.normalizedLocale("ru_RU"), "ru")
    }
}
