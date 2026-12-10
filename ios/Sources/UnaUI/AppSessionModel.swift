#if canImport(SwiftUI)
import Foundation
import Observation
import SwiftUI
import UnaCore

@MainActor
@Observable
public final class AppSessionModel {
    public var serverURLString: String
    public var useFixtureMode: Bool
    public private(set) var config: ClientConfiguration = .bundledDefault
    public private(set) var configSource: ConfigSource = .bundled
    public private(set) var configETag: String?
    public private(set) var currentUser: ViewerMe?
    public private(set) var navigation: Navigation?
    public private(set) var homePage: ResolvedPage?
    public private(set) var feed: [Activity] = []
    public private(set) var notifications: [NotificationView] = []
    public private(set) var unreadNotificationsCount: Int = 0
    public private(set) var conversations: [ConversationView] = []
    public private(set) var unreadMessagesCount: Int = 0
    public private(set) var people: [ProfileSummary] = []
    public private(set) var groups: [GroupView] = []
    public private(set) var events: [EventView] = []
    public private(set) var discussions: [DiscussionView] = []
    public private(set) var locale: String = "en"
    public private(set) var lastMessageEventConversationId: String?
    public private(set) var messageEventTick: Int = 0
    public private(set) var likedContentIds: Set<String> = []
    public private(set) var reactionDeltaByContentId: [String: Int64] = [:]
    public private(set) var pendingApprovals: [AgentApprovalInfo] = []
    public private(set) var pendingWritesCount: Int = 0
    public private(set) var syncCursor: String?
    public private(set) var cachedFeedCount: Int = 0
    public private(set) var storageEngineName: String
    public private(set) var realtimeState: RealtimeConnectionState = .disconnected
    public private(set) var isLoading: Bool = false
    public private(set) var lastError: String?
    public var selectedTab: Int = 0
    public var showOperatorConsole: Bool = false
    public var showNotificationsSheet: Bool = false
    public var showEditProfileSheet: Bool = false
    public var selectedProfileId: String?
    public var activeChatConversation: ConversationView?
    public var pendingTwoFactorChallenge: String?
    public var deepLinkedType: ClientTypeInfo?
    public var deepLinkedSearchQuery: String?
    public private(set) var registeredPushDevice: PushDeviceView?

    private var apiClient: UnaAPIClient
    private var configStore: AppConfigStore
    private var outboxPumper: OutboxPumper
    private let realtimeClient = RealtimeClient()
    private let syncStore: any OfflineSyncStore
    private let tokenStore: any TokenStore
    private let fixturePlatform: FixturePlatform
    private let cacheURL: URL?

    public init(
        serverURLString: String = "http://127.0.0.1:8090",
        useFixtureMode: Bool = false,
        syncStore: any OfflineSyncStore = InMemorySyncStore(),
        tokenStore: any TokenStore = InMemoryTokenStore(),
        cacheURL: URL? = AppSessionModel.defaultCacheURL()
    ) {
        self.serverURLString = serverURLString
        self.useFixtureMode = useFixtureMode
        self.syncStore = syncStore
        self.storageEngineName = syncStore.storageEngineName
        self.tokenStore = tokenStore
        self.locale = UnaStrings.normalizedLocale(
            UserDefaults.standard.string(forKey: Self.savedLocaleKey) ?? Locale.current.identifier
        )
        self.fixturePlatform = FixturePlatform()
        self.cacheURL = cacheURL

        let url = URL(string: serverURLString) ?? URL(filePath: "/")
        let transport: any HTTPTransport = useFixtureMode ? fixturePlatform : URLSessionTransport()
        let client = UnaAPIClient(baseURL: url, transport: transport, tokenStore: tokenStore)
        self.apiClient = client
        self.configStore = AppConfigStore(client: client, cacheURL: cacheURL)
        self.outboxPumper = OutboxPumper(client: client, store: syncStore)
    }

    public static func defaultCacheURL() -> URL? {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
            .appendingPathComponent("UnaRS", isDirectory: true)
            .appendingPathComponent("client-config.json")
    }

    public static let savedServerURLKey = "una.ios.serverURL"
    public static let savedFixtureModeKey = "una.ios.useFixtureMode"
    public static let savedPushDeviceIdKey = "una.ios.pushDeviceId"
    public static let savedLocaleKey = "una.ios.locale"

    public func t(_ key: String) -> String {
        UnaStrings.text(key, locale: locale)
    }

    public func setLocale(_ newLocale: String) async {
        let normalized = UnaStrings.normalizedLocale(newLocale)
        self.locale = normalized
        UserDefaults.standard.set(normalized, forKey: Self.savedLocaleKey)
        if currentUser != nil {
            try? await apiClient.updateAccountLocale(locale: normalized)
        }
    }

    public func resolveURL(_ path: String?) -> URL? {
        apiClient.resolveURL(path)
    }

    public func uploadMedia(data: Data, filename: String, mimeType: String) async throws -> MediaView {
        try await apiClient.uploadMedia(data: data, filename: filename, mimeType: mimeType)
    }

    public func registerPushDevice(
        token: String,
        provider: PushService = .known(.apns),
        appId: String? = Bundle.main.bundleIdentifier,
        locale: String? = Locale.current.identifier
    ) async throws -> PushDeviceView {
        let device = try await apiClient.registerPushDevice(
            RegisterPushDeviceRequest(provider: provider, token: token, app: appId, locale: locale)
        )
        self.registeredPushDevice = device
        UserDefaults.standard.set(device.id, forKey: Self.savedPushDeviceIdKey)
        return device
    }

    public func unregisterPushDevice() async {
        let deviceId = registeredPushDevice?.id ?? UserDefaults.standard.string(forKey: Self.savedPushDeviceIdKey)
        if let deviceId, !deviceId.isEmpty {
            try? await apiClient.unregisterPushDevice(id: deviceId)
        }
        self.registeredPushDevice = nil
        UserDefaults.standard.removeObject(forKey: Self.savedPushDeviceIdKey)
    }

    public func handleDeepLink(_ url: URL) async {
        guard let target = UnaDeepLink.parse(url) else { return }
        switch target {
        case .home:
            selectedTab = 0
        case .feed:
            selectedTab = 1
        case .chatInbox:
            selectedTab = 2
        case .chatThread(let conversationId):
            selectedTab = 2
            if let existing = conversations.first(where: { $0.id == conversationId }) {
                activeChatConversation = existing
            } else {
                await loadConversations()
                if let loaded = conversations.first(where: { $0.id == conversationId }) {
                    activeChatConversation = loaded
                }
            }
        case .profile(let profileId):
            selectedProfileId = profileId
        case .customType(let typeKey):
            selectedTab = 3
            if let match = config.types.first(where: { $0.typeKey == typeKey }) {
                deepLinkedType = match
            }
        case .explore(let query):
            selectedTab = 3
            deepLinkedSearchQuery = query
        case .alerts:
            showNotificationsSheet = true
        case .settings:
            selectedTab = 4
        }
    }

    public func reconfigure(serverURLString: String, useFixtureMode: Bool) async {
        self.serverURLString = serverURLString
        self.useFixtureMode = useFixtureMode
        UserDefaults.standard.set(serverURLString, forKey: Self.savedServerURLKey)
        UserDefaults.standard.set(useFixtureMode, forKey: Self.savedFixtureModeKey)
        guard let url = URL(string: serverURLString) else {
            self.lastError = "Invalid server URL."
            return
        }
        let transport: any HTTPTransport = useFixtureMode ? fixturePlatform : URLSessionTransport()
        self.apiClient = UnaAPIClient(baseURL: url, transport: transport, tokenStore: tokenStore)
        self.configStore = AppConfigStore(client: apiClient, cacheURL: useFixtureMode ? nil : cacheURL)
        self.outboxPumper = OutboxPumper(client: apiClient, store: syncStore)
        await realtimeClient.stop()
        self.realtimeState = .disconnected
        self.homePage = nil
        self.navigation = nil
        self.currentUser = nil
        self.feed = []
        self.conversations = []
        self.notifications = []
        await bootstrap()
    }

    /// Retries loading when returning to foreground (for example, right after
    /// dismissing the iOS Local Network permission dialog on first launch).
    public func retryIfNeededOnForeground() async {
        _ = await drainOutbox()
        if configSource == .bundled || lastError != nil || feed.isEmpty {
            await bootstrap()
        } else if currentUser != nil && realtimeState == .disconnected && !useFixtureMode {
            await startRealtimeIfSignedIn()
        }
    }

    public func bootstrap() async {
        isLoading = true
        lastError = nil
        defer { isLoading = false }

        // Read cached/bundled config + persisted offline feed/outbox immediately
        // so cold restarts render instantly even while offline.
        self.config = await configStore.configuration
        self.configSource = await configStore.source
        self.configETag = await configStore.etag
        await hydrateFromOfflineStore()

        do {
            _ = try await configStore.refresh()
            self.config = await configStore.configuration
            self.configSource = await configStore.source
            self.configETag = await configStore.etag
        } catch {
            self.lastError = describe(error)
        }

        await refreshContent()
    }

    public func hydrateFromOfflineStore() async {
        self.syncCursor = try? await syncStore.cursor()
        self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0

        if feed.isEmpty,
           let feedJSON = try? await syncStore.list(name: "public_feed", limit: 40),
           let cached = try? JSONDecoder.una.decode([Activity].self, from: Data(feedJSON.utf8)),
           !cached.isEmpty
        {
            self.feed = cached
            self.cachedFeedCount = cached.count
        }
        if conversations.isEmpty,
           let convosJSON = try? await syncStore.list(name: "conversations", limit: 30),
           let cached = try? JSONDecoder.una.decode([ConversationView].self, from: Data(convosJSON.utf8)),
           !cached.isEmpty
        {
            self.conversations = cached
        }
        if currentUser == nil,
           let token = await tokenStore.accessToken(), !token.isEmpty,
           let meJSON = try? await syncStore.doc(name: "me"),
           meJSON != "null",
           let cachedMe = try? JSONDecoder.una.decode(ViewerMe.self, from: Data(meJSON.utf8))
        {
            self.currentUser = cachedMe
        }
    }

    public func clearLocalCache() async {
        try? await syncStore.clearAll()
        self.syncCursor = nil
        self.pendingWritesCount = 0
        self.cachedFeedCount = 0
    }

    public func forceHotModeRefresh() async {
        lastError = nil
        do {
            _ = try await configStore.refresh(force: true)
            self.config = await configStore.configuration
            self.configSource = await configStore.source
            self.configETag = await configStore.etag
            await refreshContent()
        } catch {
            self.lastError = describe(error)
        }
    }

    public func refreshContent() async {
        // Restore signed-in session if a Bearer token is present in TokenStore.
        // If the server rejects the stored token with 401, clear it immediately so
        // guest routes (/layout/resolve, /feeds/public, /people) don't inherit a
        // stale Authorization header and fail with 401.
        if let token = await tokenStore.accessToken(), !token.isEmpty {
            do {
                let me = try await apiClient.fetchMe()
                self.currentUser = me
                if let data = try? JSONEncoder.una.encode(me),
                   let json = String(data: data, encoding: .utf8)
                {
                    try? await syncStore.putDoc(name: "me", json: json)
                }
            } catch {
                if isUnauthorized(error) {
                    self.currentUser = nil
                    try? await tokenStore.saveAccessToken(nil)
                    try? await syncStore.deleteDoc(name: "me")
                }
            }
        } else {
            self.currentUser = nil
            try? await syncStore.deleteDoc(name: "me")
        }

        async let navTask: Navigation? = try? apiClient.fetchNavigation()
        async let pageTask: ResolvedPage? = try? apiClient.resolvePage(path: "/")
        async let approvalsTask: KeysetPage<AgentApprovalInfo>? = try? apiClient.fetchPendingApprovals()
        async let peopleTask: KeysetPage<ProfileSummary>? = try? apiClient.fetchPeople(limit: 25)
        async let groupsTask: KeysetPage<GroupView>? = try? apiClient.fetchGroups(limit: 25)
        async let eventsTask: KeysetPage<EventView>? = try? apiClient.fetchEvents(limit: 25)
        async let discussionsTask: KeysetPage<DiscussionView>? = try? apiClient.fetchDiscussions(limit: 25)

        let feedPage: KeysetPage<Activity>?
        if currentUser != nil {
            if let home = try? await apiClient.fetchHomeFeed(limit: 20), !home.items.isEmpty {
                feedPage = home
            } else {
                feedPage = try? await apiClient.fetchPublicFeed(limit: 20)
            }
        } else {
            feedPage = try? await apiClient.fetchPublicFeed(limit: 20)
        }

        self.navigation = await navTask
        self.homePage = await pageTask
        if let feedPage {
            self.feed = feedPage.items
            for item in feedPage.items where item.viewerReactionKind != nil {
                self.likedContentIds.insert(item.contentId)
            }
            if let data = try? JSONEncoder.una.encode(feedPage.items),
               let json = String(data: data, encoding: .utf8)
            {
                let kept = (try? await syncStore.keep(list: "public_feed", entitiesJSON: json, fresh: true)) ?? feedPage.items.count
                self.cachedFeedCount = kept
            }
        }
        if let approvalsPage = await approvalsTask {
            self.pendingApprovals = approvalsPage.items
        }
        if let peoplePage = await peopleTask {
            self.people = peoplePage.items
        }
        if let groupsPage = await groupsTask {
            self.groups = groupsPage.items
        }
        if let eventsPage = await eventsTask {
            self.events = eventsPage.items
        }
        if let discussionsPage = await discussionsTask {
            self.discussions = discussionsPage.items
        }
        if currentUser != nil {
            await loadNotifications()
            await loadConversations()
            await startRealtimeIfSignedIn()
        } else {
            self.notifications = []
            self.unreadNotificationsCount = 0
            self.conversations = []
            self.unreadMessagesCount = 0
            await realtimeClient.stop()
            self.realtimeState = .disconnected
        }
        _ = await drainOutbox()
    }

    public func startRealtimeIfSignedIn() async {
        guard currentUser != nil, !useFixtureMode else { return }
        let baseURL = apiClient.baseURL
        let wsPath = config.realtime.path
        let store = syncStore
        let tokens = tokenStore
        await realtimeClient.start(
            baseURL: baseURL,
            path: wsPath,
            tokenStore: tokens,
            cursorProvider: { (try? await store.cursor()) ?? nil },
            onState: { [weak self] state in
                await MainActor.run { self?.realtimeState = state }
            },
            onFrame: { [weak self] frame in
                await self?.handleIncomingRealtimeFrame(frame)
            },
            onSessionEnded: { [weak self] in
                await self?.handleSessionEnded()
            }
        )
    }

    private func handleIncomingRealtimeFrame(_ frame: RealtimeFrame) async {
        switch frame.type {
        case .known(.configChanged):
            if (try? await configStore.handleRealtimeFrame(frame)) == true {
                self.config = await configStore.configuration
                self.configSource = await configStore.source
                self.configETag = await configStore.etag
                await refreshContent()
            }
        case .known(.sync):
            if let cursor = frame.syncCursor {
                try? await syncStore.setCursor(cursor)
                self.syncCursor = cursor
            }
            if let badge = frame.notificationBadgeCount {
                self.unreadNotificationsCount = badge
            }
            if let msgBadge = frame.messagesBadgeCount {
                self.unreadMessagesCount = msgBadge
            }
        case .known(.messagesNew), .known(.messagesRead):
            self.lastMessageEventConversationId = frame.conversationId
            self.messageEventTick += 1
            await loadConversations()
        case .known(.syncHint):
            await refreshContent()
        case .known(.me):
            if let me = try? await apiClient.fetchMe() {
                self.currentUser = me
            }
        default:
            break
        }
    }

    private func handleSessionEnded() async {
        try? await tokenStore.saveAccessToken(nil)
        self.currentUser = nil
        self.notifications = []
        self.unreadNotificationsCount = 0
        self.conversations = []
        self.unreadMessagesCount = 0
        self.activeChatConversation = nil
        self.realtimeState = .disconnected
    }

    @discardableResult
    public func drainOutbox() async -> OutboxDrainResult {
        let result = await outboxPumper.drain()
        self.pendingWritesCount = result.remaining
        return result
    }

    public func publishFeedPost(text: String, mediaIds: [String] = [], audience: String = "public") async throws {
        let keyId = UUID().uuidString
        do {
            let created = try await apiClient.createFeedPost(
                text: text,
                mediaIds: mediaIds.isEmpty ? nil : mediaIds,
                audience: audience,
                idempotencyKey: keyId
            )
            self.feed.insert(created, at: 0)
        } catch {
            let payload = NewFeedPostRequest.fromPlainText(
                text,
                mediaIds: mediaIds.isEmpty ? nil : mediaIds,
                audience: audience
            )
            let bodyJSON = try? String(data: JSONEncoder.una.encode(payload), encoding: .utf8)
            _ = try? await syncStore.enqueueWrite(
                method: "POST",
                path: "/api/v1/feed-posts",
                body: bodyJSON,
                key: keyId
            )
            self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
            throw error
        }
    }

    public func isLiked(_ activity: Activity) -> Bool {
        likedContentIds.contains(activity.contentId)
    }

    public func displayedReactionCount(for activity: Activity) -> Int64 {
        let base = activity.statsSummary?.reactions ?? 0
        let delta = reactionDeltaByContentId[activity.contentId] ?? 0
        return max(0, base + delta)
    }

    public func toggleReaction(for activity: Activity) async {
        guard currentUser != nil else { return }
        let cid = activity.contentId
        let wasLiked = likedContentIds.contains(cid)
        if wasLiked {
            likedContentIds.remove(cid)
            reactionDeltaByContentId[cid, default: 0] -= 1
        } else {
            likedContentIds.insert(cid)
            reactionDeltaByContentId[cid, default: 0] += 1
        }

        let keyId = UUID().uuidString
        do {
            if wasLiked {
                try await apiClient.removeReaction(contentId: cid, idempotencyKey: keyId)
            } else {
                try await apiClient.setReaction(contentId: cid, kind: "like", idempotencyKey: keyId)
            }
        } catch {
            let bodyJSON = wasLiked ? nil : #"{"kind":"like"}"#
            _ = try? await syncStore.enqueueWrite(
                method: wasLiked ? "DELETE" : "PUT",
                path: "/api/v1/content/\(cid)/reaction",
                body: bodyJSON,
                key: keyId
            )
            self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
        }
    }

    public func fetchComments(contentId: String) async throws -> [CommentView] {
        try await apiClient.fetchComments(contentId: contentId).items
    }

    public func postComment(contentId: String, body: String) async throws -> CommentView {
        let keyId = UUID().uuidString
        do {
            return try await apiClient.createComment(contentId: contentId, body: body, idempotencyKey: keyId)
        } catch {
            let payload = NewCommentRequest(body: body)
            let bodyJSON = try? String(data: JSONEncoder.una.encode(payload), encoding: .utf8)
            _ = try? await syncStore.enqueueWrite(
                method: "POST",
                path: "/api/v1/content/\(contentId)/comments",
                body: bodyJSON,
                key: keyId
            )
            self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
            throw error
        }
    }

    public func loadNotifications() async {
        guard currentUser != nil else { return }
        async let listTask: KeysetPage<NotificationView>? = try? apiClient.fetchNotifications(limit: 30)
        async let countTask: Int? = try? apiClient.fetchUnreadNotificationCount()
        if let list = await listTask {
            self.notifications = list.items
        }
        if let unread = await countTask {
            self.unreadNotificationsCount = unread
        }
    }

    public func markAllNotificationsRead() async {
        guard currentUser != nil else { return }
        do {
            try await apiClient.markNotificationsRead(ids: nil)
            self.notifications = notifications.map { item in
                var copy = item
                copy.read = true
                return copy
            }
            self.unreadNotificationsCount = 0
        } catch {
            self.lastError = describe(error)
        }
    }

    // MARK: - Messenger / Direct Chat

    public func loadConversations() async {
        guard currentUser != nil else { return }
        async let listTask: KeysetPage<ConversationView>? = try? apiClient.fetchConversations(limit: 30)
        async let countTask: Int? = try? apiClient.fetchUnreadMessagesCount()
        if let list = await listTask {
            self.conversations = list.items
            if let data = try? JSONEncoder.una.encode(list.items),
               let json = String(data: data, encoding: .utf8)
            {
                _ = try? await syncStore.keep(list: "conversations", entitiesJSON: json, fresh: true)
            }
        }
        if let unread = await countTask {
            self.unreadMessagesCount = unread
        }
    }

    public func startDirectChat(profileId: String) async throws -> ConversationView {
        let conversation = try await apiClient.startDirectConversation(profileId: profileId)
        if let existingIdx = conversations.firstIndex(where: { $0.id == conversation.id }) {
            conversations[existingIdx] = conversation
        } else {
            conversations.insert(conversation, at: 0)
        }
        return conversation
    }

    public func fetchMessages(conversationId: String) async throws -> [ChatMessageView] {
        try await apiClient.fetchMessages(conversationId: conversationId).items
    }

    public func sendMessage(conversationId: String, text: String, mediaIds: [String] = []) async throws -> ChatMessageView {
        let keyId = UUID().uuidString
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            let created = try await apiClient.sendMessage(
                conversationId: conversationId,
                text: trimmed.isEmpty ? nil : trimmed,
                mediaIds: mediaIds.isEmpty ? nil : mediaIds,
                idempotencyKey: keyId
            )
            if let idx = conversations.firstIndex(where: { $0.id == conversationId }) {
                conversations[idx].lastMessage = ConversationLastMessage(
                    id: created.id,
                    authorId: created.author?.id,
                    text: created.text.isEmpty ? "Sent an attachment" : created.text,
                    createdAt: created.createdAt
                )
                conversations[idx].updatedAt = created.createdAt
            }
            return created
        } catch {
            let payload = SendMessageRequest(
                text: trimmed.isEmpty ? nil : trimmed,
                mediaIds: mediaIds.isEmpty ? nil : mediaIds
            )
            let bodyJSON = try? String(data: JSONEncoder.una.encode(payload), encoding: .utf8)
            _ = try? await syncStore.enqueueWrite(
                method: "POST",
                path: "/api/v1/conversations/\(conversationId)/messages",
                body: bodyJSON,
                key: keyId
            )
            self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
            throw error
        }
    }

    public func markConversationRead(conversationId: String, messageId: String) async {
        guard currentUser != nil else { return }
        do {
            try await apiClient.markConversationRead(conversationId: conversationId, messageId: messageId)
            if let idx = conversations.firstIndex(where: { $0.id == conversationId }) {
                let cleared = Int(conversations[idx].unread)
                conversations[idx].unread = 0
                unreadMessagesCount = max(0, unreadMessagesCount - cleared)
            }
        } catch {
            // Ignore transient read-receipt errors; next sync reconciles badges.
        }
    }

    // MARK: - Profiles, Graph & Global Search

    public func fetchProfile(id: String) async throws -> ProfileSummary {
        try await apiClient.fetchProfile(id: id)
    }

    public func fetchProfileConnections(id: String) async throws -> ProfileConnections {
        try await apiClient.fetchProfileConnections(id: id)
    }

    public func toggleFollow(profileId: String, currentlyFollowing: Bool) async throws {
        if currentlyFollowing {
            try await apiClient.unfollowProfile(id: profileId)
        } else {
            try await apiClient.followProfile(id: profileId)
        }
    }

    public func toggleFriend(profileId: String, currentlyFriendsOrRequested: Bool) async throws -> FriendStatus {
        if currentlyFriendsOrRequested {
            try await apiClient.unfriendProfile(id: profileId)
            return .known(.none)
        } else {
            return try await apiClient.befriendProfile(id: profileId).status
        }
    }

    public func searchPeople(query: String) async throws -> [ProfileSummary] {
        try await apiClient.searchPeople(query: query).items
    }

    public func searchContent(query: String) async throws -> [SearchContentHit] {
        try await apiClient.searchContent(query: query).items
    }

    // MARK: - Groups, Events, Discussions & Profile Editing

    public func toggleGroupMembership(_ group: GroupView) async throws {
        guard currentUser != nil else { return }
        if group.viewer != nil {
            try await apiClient.leaveGroup(id: group.id)
            if let idx = groups.firstIndex(where: { $0.id == group.id }) {
                if groups[idx].viewer?.status == .known(.active) {
                    groups[idx].memberCount = max(0, groups[idx].memberCount - 1)
                }
                groups[idx].viewer = nil
            }
        } else {
            let res = try await apiClient.joinGroup(id: group.id)
            if let idx = groups.firstIndex(where: { $0.id == group.id }) {
                if res.status == .known(.active) {
                    groups[idx].memberCount += 1
                }
                groups[idx].viewer = GroupViewerMembership(status: res.status)
            }
        }
    }

    public func setEventRsvp(_ event: EventView, status: EventRsvpStatus?) async throws {
        guard currentUser != nil else { return }
        if let status {
            let updated = try await apiClient.rsvpEvent(id: event.id, status: status)
            if let idx = events.firstIndex(where: { $0.id == event.id }) {
                events[idx] = updated
            }
        } else {
            try await apiClient.cancelEventRsvp(id: event.id)
            if let idx = events.firstIndex(where: { $0.id == event.id }) {
                if events[idx].viewer?.rsvp == .known(.going) {
                    events[idx].goingCount = max(0, events[idx].goingCount - 1)
                }
                events[idx].viewer?.rsvp = nil
            }
        }
    }

    public func createDiscussion(title: String, body: String) async throws -> DiscussionView {
        let created = try await apiClient.createDiscussion(title: title, body: body)
        discussions.insert(created, at: 0)
        return created
    }

    public func updateActiveProfile(displayName: String, handle: String?, about: String?) async throws {
        guard let profileId = currentUser?.activeProfile?.id else { return }
        let trimmedHandle = handle?.trimmingCharacters(in: .whitespacesAndNewlines)
        let req = UpdateProfileRequest(
            displayName: displayName.trimmingCharacters(in: .whitespacesAndNewlines),
            handle: (trimmedHandle?.isEmpty == false) ? trimmedHandle : nil,
            about: about?.trimmingCharacters(in: .whitespacesAndNewlines)
        )
        _ = try await apiClient.updateProfile(id: profileId, request: req)
        await refreshContent()
    }

    public func fetchPublicType(key: String) async throws -> PublicTypeInfo {
        try await apiClient.fetchPublicType(key: key)
    }

    public func fetchTypeItems(key: String) async throws -> [TypeItemView] {
        try await apiClient.fetchTypeItems(key: key).items
    }

    public func createTypeItem(key: String, request: CreateTypeItemRequest) async throws -> TypeItemView {
        let keyId = UUID().uuidString
        do {
            return try await apiClient.createTypeItem(key: key, request: request, idempotencyKey: keyId)
        } catch {
            let bodyJSON = (try? String(data: JSONEncoder.una.encode(request), encoding: .utf8))
            _ = try? await syncStore.enqueueWrite(
                method: "POST",
                path: "/api/v1/types/\(key)/items",
                body: bodyJSON,
                key: keyId
            )
            self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
            throw error
        }
    }

    public func submitForm(spec: FormSpec, values: [String: JSONValue]) async throws {
        let response = try await apiClient.submitForm(method: spec.method, action: spec.action, values: values)

        // When submitting a login or registration form, persist the returned native
        // Bearer token and reload the viewer session + authenticated pages/feed.
        if spec.action.hasSuffix("/auth/login") || spec.action.hasSuffix("/auth/register") {
            let result = try JSONDecoder.una.decode(LoginResult.self, from: response.body)
            switch result.status {
            case .known(.signedIn):
                guard let token = result.session?.token, !token.isEmpty else {
                    throw UnaAPIError.decodingFailed("Server did not return a native session token.")
                }
                self.pendingTwoFactorChallenge = nil
                try await tokenStore.saveAccessToken(token)
                await forceHotModeRefresh()
            case .known(.twoFactorRequired):
                guard let challenge = result.challenge, !challenge.isEmpty else {
                    throw UnaAPIError.decodingFailed("Server requested 2FA without a challenge token.")
                }
                self.pendingTwoFactorChallenge = challenge
            case .unknown(let other):
                throw UnaAPIError.problem(
                    ProblemDocument(status: 200, code: other, detail: "Sign-in returned status: \(other).")
                )
            }
        }
    }

    public func verifyTwoFactor(code: String) async throws {
        guard let challenge = pendingTwoFactorChallenge, !challenge.isEmpty else {
            throw UnaAPIError.problem(
                ProblemDocument(status: 401, code: "invalid_token", detail: "No active two-factor challenge.")
            )
        }
        let result = try await apiClient.verifyTwoFactor(
            challenge: challenge,
            code: code.trimmingCharacters(in: .whitespacesAndNewlines)
        )
        switch result.status {
        case .known(.signedIn):
            guard let token = result.session?.token, !token.isEmpty else {
                throw UnaAPIError.decodingFailed("Server did not return a native session token.")
            }
            self.pendingTwoFactorChallenge = nil
            try await tokenStore.saveAccessToken(token)
            await forceHotModeRefresh()
        default:
            throw UnaAPIError.problem(
                ProblemDocument(status: 401, code: "invalid_code", detail: "Verification failed.")
            )
        }
    }

    public func cancelTwoFactor() {
        self.pendingTwoFactorChallenge = nil
    }

    private func isUnauthorized(_ error: Error) -> Bool {
        guard let apiError = error as? UnaAPIError else { return false }
        switch apiError {
        case .problem(let doc):
            return doc.status == 401 || doc.code == "unauthenticated" || doc.code == "invalid_token"
        case .unexpectedStatus(let code, _):
            return code == 401
        default:
            return false
        }
    }

    public func signOut() async {
        await unregisterPushDevice()
        await realtimeClient.stop()
        self.realtimeState = .disconnected
        try? await apiClient.logout()
        try? await tokenStore.saveAccessToken(nil)
        try? await syncStore.deleteDoc(name: "me")
        _ = try? await syncStore.keep(list: "conversations", entitiesJSON: "[]", fresh: true)
        self.currentUser = nil
        self.notifications = []
        self.unreadNotificationsCount = 0
        self.conversations = []
        self.unreadMessagesCount = 0
        self.activeChatConversation = nil
        self.likedContentIds = []
        self.reactionDeltaByContentId = [:]
        self.pendingApprovals = []
        await forceHotModeRefresh()
    }

    public func decideApproval(_ approval: AgentApprovalInfo, approve: Bool) async {
        lastError = nil
        do {
            _ = try await apiClient.decideApproval(
                id: approval.id,
                decision: AgentApprovalDecisionRequest(approve: approve, digest: approval.digest)
            )
            // Simulate Hot Mode frame arriving right after approval
            _ = try await configStore.handleRealtimeFrame(
                RealtimeFrame(type: .known(.configChanged), revision: config.revision + 1, reason: "approval_decided")
            )
            self.config = await configStore.configuration
            self.configSource = await configStore.source
            self.configETag = await configStore.etag
            await refreshContent()
        } catch {
            self.lastError = describe(error)
        }
    }

    private func describe(_ error: Error) -> String {
        if let apiError = error as? UnaAPIError {
            switch apiError {
            case .problem(let doc):
                return doc.detail ?? doc.title ?? doc.code
            case .unexpectedStatus(let code, _):
                return "Server returned HTTP \(code)."
            case .decodingFailed(let detail):
                return "Response decoding failed: \(detail)"
            case .transportError(let detail):
                return detail
            case .invalidURL(let url):
                return "Invalid URL: \(url)"
            }
        }
        return error.localizedDescription
    }
}
#endif
