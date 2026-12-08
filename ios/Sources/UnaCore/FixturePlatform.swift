import Foundation

/// Deterministic in-process fixture server mimicking `una-rs` routes for fast,
/// zero-network unit tests, SwiftUI previews, and Hot Mode / Operator Console
/// end-to-end verification.
public actor FixturePlatform: HTTPTransport {
    public var configuration: ClientConfiguration
    public var etag: String
    public var navigation: Navigation
    public var pages: [String: ResolvedPage]
    public var forms: [String: FormSpec]
    public var publicTypes: [PublicTypeInfo]
    public var typeItems: [String: [TypeItemView]]
    public var feed: [Activity]
    public var comments: [String: [CommentView]]
    public var reactions: [String: String]
    public var notifications: [NotificationView]
    public var people: [ProfileSummary]
    public var connectionsByProfileId: [String: ProfileConnections]
    public var conversations: [ConversationView]
    public var messagesByConversationId: [String: [ChatMessageView]]
    public var mediaItems: [String: MediaView]
    public var pushDevices: [String: PushDeviceView]
    public var groups: [GroupView]
    public var events: [EventView]
    public var discussions: [DiscussionView]
    public var approvals: [AgentApprovalInfo]
    public private(set) var requestLog: [HTTPRequest] = []

    public init() {
        self.configuration = ClientConfiguration(
            revision: 1,
            server: "0.6.0",
            site: SiteSummary(name: "UNA Demo", defaultLocale: "en"),
            modules: [
                ModuleInfo(name: "timeline", version: "0.6.0"),
                ModuleInfo(name: "posts", version: "0.6.0"),
                ModuleInfo(name: "profiles", version: "0.6.0"),
                ModuleInfo(name: "groups", version: "0.6.0"),
                ModuleInfo(name: "types", version: "0.6.0"),
                ModuleInfo(name: "agents", version: "0.6.0"),
            ],
            features: ClientFeatures(
                commentsEnabled: true,
                reactionsEnabled: true,
                uploadsEnabled: true,
                reportsEnabled: true,
                memberAgentsEnabled: true,
                inviteOnlySignup: false
            ),
            types: [
                ClientTypeInfo(
                    typeKey: "job_listing",
                    version: 1,
                    labelEn: "Job listing",
                    labelRu: "Вакансия",
                    pluralEn: "Job listings",
                    pluralRu: "Вакансии",
                    icon: "briefcase",
                    fieldCount: 2
                )
            ],
            realtime: ClientConfiguration.bundledDefault.realtime,
            push: PushConfig(providers: ["apns"], vapidPublicKey: nil),
            signIn: SignInConfig(password: true, registration: true, providers: []),
            minClient: ["ios": "0.6.0", "android": "0.6.0", "desktop": "0.6.0"]
        )
        self.etag = "W/\"fixture-rev-1\""
        self.navigation = Navigation(
            layout: .known(.rail),
            barItems: 4,
            bar: Menu(name: "bar", items: [
                MenuItem(id: "1", label: "Home", labelKey: "menu.home", icon: "home", target: MenuTarget(type: .known(.route), path: "/")),
                MenuItem(id: "2", label: "Feed", labelKey: "menu.feed", icon: "flame", target: MenuTarget(type: .known(.route), path: "/feed")),
                MenuItem(id: "3", label: "Types", labelKey: "menu.types", icon: "briefcase", target: MenuTarget(type: .known(.route), path: "/types")),
            ]),
            rail: Menu(name: "rail", items: [
                MenuItem(id: "1", label: "Home", labelKey: "menu.home", icon: "home", target: MenuTarget(type: .known(.route), path: "/")),
                MenuItem(id: "2", label: "People", labelKey: "menu.people", icon: "user", target: MenuTarget(type: .known(.route), path: "/people")),
            ])
        )
        let loginForm = FormSpec(
            name: "identity.login",
            description: "Sign in to UNA Demo.",
            method: "POST",
            action: "/api/v1/auth/login",
            fields: [
                FormField(field: "email", widget: .known(.email)),
                FormField(field: "password", widget: .known(.password)),
                FormField(field: "client", widget: .known(.hidden)),
            ],
            allowed: true
        )
        self.forms = ["identity.login": loginForm]
        let formJSON = (try? JSONDecoder.una.decode(JSONValue.self, from: JSONEncoder.una.encode(loginForm)))
        self.pages = [
            "/": ResolvedPage(
                id: "page-home",
                uri: "/",
                title: "Welcome",
                titleKey: "page.home",
                layout: "sidebar_right",
                version: "1",
                cells: [
                    PageCell(name: "main", blocks: [
                        ResolvedBlock(
                            id: "blk-login",
                            kind: .known(.layoutForm),
                            title: "Sign in",
                            titleKey: "block.sign_in",
                            description: "Sign in with your community account.",
                            icon: "user-round-key",
                            endpoint: "/api/v1/forms/identity.login",
                            paged: false,
                            data: formJSON
                        ),
                        ResolvedBlock(
                            id: "blk-future",
                            kind: .unknown("custom.telemetry_sparkline"),
                            title: "Community Pulse",
                            icon: "sparkles",
                            data: .object(["active_members": .integer(42)])
                        ),
                    ])
                ]
            )
        ]
        self.publicTypes = [
            PublicTypeInfo(
                typeKey: "job_listing",
                version: 1,
                labelEn: "Job listing",
                labelRu: "Вакансия",
                pluralEn: "Job listings",
                pluralRu: "Вакансии",
                descriptionEn: "Open roles posted by community members.",
                descriptionRu: "Открытые позиции от участников сообщества.",
                icon: "briefcase",
                fields: [
                    TypeFieldSpec(name: "location", labelEn: "Location", labelRu: "Локация", kind: .known(.text), required: true, slot: "text_slot_1"),
                    TypeFieldSpec(name: "salary_k", labelEn: "Salary (k)", labelRu: "Зарплата (тыс.)", kind: .known(.number), required: false, slot: "num_slot_1"),
                ]
            )
        ]
        self.typeItems = [
            "job_listing": [
                TypeItemView(
                    id: "1001",
                    typeKey: "job_listing",
                    title: "Staff Rust Engineer",
                    body: "Build high-throughput distributed community services.",
                    fields: [
                        "location": .string("Remote"),
                        "salary_k": .integer(195),
                    ],
                    createdAt: "2026-12-06T09:00:00Z",
                    authorId: "7"
                )
            ]
        ]
        self.feed = [
            Activity(
                id: "9001",
                verb: .known(.posted),
                createdAt: "2026-12-06T10:00:00Z",
                actor: ActivityActor(id: "7", displayNameRaw: "Ada Lovelace", handle: "ada"),
                object: .object([
                    "id": .string("c-9001"),
                    "kind": .string("feed_post"),
                    "card": .object([
                        "title": .string("Shipping una-rs native Hot Mode"),
                        "text": .string("Real-time config updates, offline outbox, and native composer are live."),
                    ]),
                    "stats": .object([
                        "reactions": .integer(3),
                        "comments": .integer(1),
                        "reposts": .integer(1),
                    ]),
                ]),
                pinned: true
            ),
            Activity(
                id: "9002",
                verb: .unknown("celebrated"),
                createdAt: "2026-12-06T09:30:00Z",
                actor: ActivityActor(id: "8", displayNameRaw: "Grace Hopper", handle: "grace"),
                object: .object([
                    "id": .string("c-9002"),
                    "kind": .string("feed_post"),
                    "card": .object([
                        "text": .string("Zero-DDL runtime types are live on iOS."),
                    ]),
                    "stats": .object([
                        "reactions": .integer(1),
                        "comments": .integer(0),
                        "reposts": .integer(0),
                    ]),
                ])
            ),
        ]
        self.comments = [
            "c-9001": [
                CommentView(
                    id: "cm-1",
                    targetId: "c-9001",
                    author: ActivityActor(id: "8", displayNameRaw: "Grace Hopper", handle: "grace"),
                    body: "Looks super responsive over Hot Mode!",
                    createdAt: "2026-12-06T10:05:00Z"
                )
            ]
        ]
        self.reactions = [:]
        self.notifications = [
            NotificationView(
                id: "n-1",
                kind: .known(.socialComment),
                actor: ActivityActor(id: "8", displayNameRaw: "Grace Hopper", handle: "grace"),
                actors: 1,
                objectId: "c-9001",
                item: NotificationItemRef(id: "c-9001", kind: "feed_post", path: "/feed/c-9001", title: "Shipping una-rs native Hot Mode"),
                read: false,
                createdAt: "2026-12-06T10:05:00Z",
                updatedAt: "2026-12-06T10:05:00Z"
            ),
            NotificationView(
                id: "n-2",
                kind: .known(.socialReacted),
                actor: ActivityActor(id: "7", displayNameRaw: "Ada Lovelace", handle: "ada"),
                actors: 2,
                objectId: "c-9002",
                item: NotificationItemRef(id: "c-9002", kind: "feed_post", path: "/feed/c-9002", title: "Zero-DDL runtime types"),
                read: true,
                createdAt: "2026-12-06T09:40:00Z",
                updatedAt: "2026-12-06T09:40:00Z"
            ),
        ]
        self.people = [
            ProfileSummary(id: "7", handle: "ada", displayName: "Ada Lovelace", about: "Mathematician & early computing pioneer."),
            ProfileSummary(id: "8", handle: "grace", displayName: "Grace Hopper", about: "Compiler architect & rear admiral."),
            ProfileSummary(id: "9", handle: "maya", displayName: "Maya Chen", about: "Systems engineer writing Rust and roasting coffee."),
        ]
        self.connectionsByProfileId = [
            "8": ProfileConnections(followers: 12, following: 5, friends: 4, canContact: true, viewer: ProfileRelation(following: true, followedBy: true, friends: false)),
            "9": ProfileConnections(followers: 8, following: 10, friends: 2, canContact: true, viewer: ProfileRelation(following: false, followedBy: false, friends: false)),
        ]
        self.conversations = [
            ConversationView(
                id: "conv-1",
                kind: .known(.direct),
                members: [
                    ProfileSummary(id: "8", handle: "grace", displayName: "Grace Hopper"),
                    ProfileSummary(id: "7", handle: "ada", displayName: "Ada Lovelace"),
                ],
                memberCount: 2,
                lastMessage: ConversationLastMessage(
                    id: "msg-1",
                    authorId: "8",
                    text: "Ready to test Hot Mode live over WebSocket?",
                    createdAt: "2026-12-07T09:15:00Z"
                ),
                unread: 1,
                createdAt: "2026-12-06T10:00:00Z",
                updatedAt: "2026-12-07T09:15:00Z"
            )
        ]
        self.messagesByConversationId = [
            "conv-1": [
                ChatMessageView(
                    id: "msg-1",
                    conversationId: "conv-1",
                    author: ProfileSummary(id: "8", handle: "grace", displayName: "Grace Hopper"),
                    text: "Ready to test Hot Mode live over WebSocket?",
                    createdAt: "2026-12-07T09:15:00Z"
                )
            ]
        ]
        self.mediaItems = [
            "m-1": MediaView(
                id: "m-1",
                kind: .known(.image),
                mime: "image/jpeg",
                size: 48_200,
                width: 1200,
                height: 800,
                state: .known(.ready),
                originalName: "hot-mode-preview.jpg",
                url: "/api/v1/images/m-1",
                downloadUrl: "/api/v1/files/m/m-1/hot-mode-preview.jpg",
                variants: ["medium": MediaVariant(url: "/api/v1/images/m-1?v=medium", width: 800, height: 533)]
            )
        ]
        self.pushDevices = [:]
        self.groups = [
            GroupView(
                id: "grp-1",
                handle: "rust-builders",
                displayName: "Rust & Native Builders",
                about: "Sharing patterns across una-rs, SwiftUI, and Jetpack Compose.",
                visibility: .known(.public),
                joinPolicy: .known(.open),
                memberCount: 28,
                featured: true,
                viewer: nil,
                createdAt: "2026-11-15T10:00:00Z"
            )
        ]
        self.events = [
            EventView(
                id: "evt-1",
                title: "UNA Native Architecture Live Q&A",
                summary: "Walkthrough of Hot Mode, UniFFI offline sync, and custom types.",
                author: ProfileSummary(id: "8", handle: "grace", displayName: "Grace Hopper"),
                startsAt: "2026-12-15T18:00:00Z",
                location: "Online · Community Stage",
                goingCount: 14,
                viewer: EventViewerState(rsvp: nil)
            )
        ]
        self.discussions = [
            DiscussionView(
                id: "disc-1",
                title: "Best practices for offline-first mobile feeds",
                excerpt: "How should clients reconcile keyset pages with local SQLite outbox queues?",
                author: ProfileSummary(id: "9", handle: "maya", displayName: "Maya Chen"),
                pinned: true,
                locked: false,
                resolved: false,
                stats: DiscussionStats(replies: 3, reactions: 7, views: 42, score: 5),
                lastActivityAt: "2026-12-07T14:00:00Z",
                createdAt: "2026-12-06T12:00:00Z"
            )
        ]
        self.approvals = [
            AgentApprovalInfo(
                id: "appr-1",
                toolName: "type_publish",
                summary: "Publish runtime type `kb_article` v1 (2 indexed fields)",
                digest: "sha256:fixture-kb-article-v1",
                status: .known(.pending),
                createdAt: "2026-12-06T10:15:00Z"
            )
        ]
    }

    /// Simulates a Hot Mode revision publish (e.g. approving a new App Pack or custom type).
    public func publishHotModeRevision(adding typeInfo: ClientTypeInfo, fullType: PublicTypeInfo) {
        configuration.revision += 1
        if !configuration.types.contains(where: { $0.typeKey == typeInfo.typeKey }) {
            configuration.types.append(typeInfo)
        }
        if !publicTypes.contains(where: { $0.typeKey == fullType.typeKey }) {
            publicTypes.append(fullType)
        }
        etag = "W/\"fixture-rev-\(configuration.revision)\""
    }

    public func send(_ request: HTTPRequest, baseURL: URL) async throws -> HTTPResponse {
        requestLog.append(request)

        switch (request.method, request.path) {
        case ("GET", "/api/v1/configuration/client"):
            if let ifNoneMatch = request.headers["If-None-Match"], ifNoneMatch == etag {
                return HTTPResponse(statusCode: 304, headers: ["ETag": etag])
            }
            return try jsonResponse(configuration, headers: ["ETag": etag])

        case ("GET", "/api/v1/layout/navigation"):
            return try jsonResponse(navigation)

        case ("GET", "/api/v1/layout/resolve"):
            let path = request.query.first(where: { $0.0 == "path" })?.1 ?? "/"
            if let page = pages[path] {
                return try jsonResponse(page)
            }
            return try problemResponse(status: 404, code: "not_found", detail: "Page not found")

        case ("GET", let path) where path.hasPrefix("/api/v1/forms/"):
            let name = String(path.dropFirst("/api/v1/forms/".count))
            if let form = forms[name] {
                return try jsonResponse(form)
            }
            return try problemResponse(status: 404, code: "not_found", detail: "Form not found")

        case ("GET", "/api/v1/types"):
            return try jsonResponse(publicTypes)

        case ("GET", let path) where path.hasPrefix("/api/v1/types/") && path.hasSuffix("/items"):
            let key = String(path.dropFirst("/api/v1/types/".count).dropLast("/items".count))
            let items = typeItems[key] ?? []
            return try jsonResponse(KeysetPage(items: items, nextCursor: nil))

        case ("POST", let path) where path.hasPrefix("/api/v1/types/") && path.hasSuffix("/items"):
            let key = String(path.dropFirst("/api/v1/types/".count).dropLast("/items".count))
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(CreateTypeItemRequest.self, from: body)
            let created = TypeItemView(
                id: String(Int.random(in: 2000...9999)),
                typeKey: key,
                title: req.title,
                body: req.body,
                fields: req.fields,
                createdAt: "2026-12-06T12:00:00Z",
                authorId: "7"
            )
            typeItems[key, default: []].insert(created, at: 0)
            return try jsonResponse(created, status: 201)

        case ("GET", let path) where path.hasPrefix("/api/v1/types/"):
            let key = String(path.dropFirst("/api/v1/types/".count))
            if let typeInfo = publicTypes.first(where: { $0.typeKey == key }) {
                return try jsonResponse(typeInfo)
            }
            return try problemResponse(status: 404, code: "not_found", detail: "Type not found")

        case ("POST", "/api/v1/auth/login"):
            if let data = request.body,
               let dict = try? JSONDecoder.una.decode([String: JSONValue].self, from: data),
               dict["email"]?.stringValue == "mfa@example.com"
            {
                return try jsonResponse(
                    LoginResult(
                        status: .known(.twoFactorRequired),
                        session: nil,
                        challenge: "fixture-mfa-challenge"
                    )
                )
            }
            let result = LoginResult(
                status: .known(.signedIn),
                session: SessionInfo(
                    sessionId: "sess-fixture-1",
                    expiresAt: "2027-01-01T00:00:00Z",
                    csrfToken: nil,
                    token: "fixture-bearer-token"
                )
            )
            return try jsonResponse(result)

        case ("POST", "/api/v1/auth/2fa/verify"):
            guard let data = request.body,
                  let req = try? JSONDecoder.una.decode(TwoFactorVerifyRequest.self, from: data)
            else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing 2FA payload")
            }
            guard req.challenge == "fixture-mfa-challenge" else {
                return try problemResponse(status: 401, code: "invalid_token", detail: "Challenge expired or invalid")
            }
            guard req.code.trimmingCharacters(in: .whitespacesAndNewlines) == "123456" else {
                return try problemResponse(status: 401, code: "invalid_code", detail: "Invalid verification code")
            }
            return try jsonResponse(
                LoginResult(
                    status: .known(.signedIn),
                    session: SessionInfo(
                        sessionId: "sess-fixture-2fa",
                        expiresAt: "2027-01-01T00:00:00Z",
                        csrfToken: nil,
                        token: "fixture-bearer-token-2fa"
                    )
                )
            )

        case ("POST", "/api/v1/auth/logout"):
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/me"):
            if let auth = request.headers["Authorization"],
               auth == "Bearer fixture-bearer-token" || auth == "Bearer fixture-bearer-token-2fa"
            {
                let me = ViewerMe(
                    account: ViewerAccount(id: "7", email: "ada@example.com", emailVerified: true, locale: "en"),
                    activeProfileId: "7",
                    profiles: [ViewerProfile(id: "7", displayName: "Ada Lovelace", handle: "ada")],
                    studioRoles: ["owner"],
                    permissions: ["studio.structure", "studio.apps", "studio.configuration"]
                )
                return try jsonResponse(me)
            }
            return try problemResponse(status: 401, code: "unauthenticated", detail: "Sign in required")

        case ("GET", "/api/v1/feeds/home"):
            return try jsonResponse(KeysetPage(items: feed, nextCursor: nil))

        case ("GET", "/api/v1/feeds/public"):
            return try jsonResponse(KeysetPage(items: feed, nextCursor: nil))

        case ("POST", "/api/v1/feed-posts"):
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(NewFeedPostRequest.self, from: body)
            let stripped = (req.bodyHtml ?? "")
                .replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
            let cid = "c-\(Int.random(in: 3000...9999))"
            let attachedMedia = (req.mediaIds ?? []).compactMap { mediaItems[$0] }
            let encodedMedia = (try? JSONDecoder.una.decode(JSONValue.self, from: JSONEncoder.una.encode(attachedMedia))) ?? .array([])
            let created = Activity(
                id: "act-\(Int.random(in: 3000...9999))",
                verb: .known(.posted),
                createdAt: "2026-12-07T00:00:00Z",
                actor: ActivityActor(id: "7", displayNameRaw: "Ada Lovelace", handle: "ada"),
                object: .object([
                    "id": .string(cid),
                    "kind": .string("feed_post"),
                    "card": .object(["text": .string(stripped)]),
                    "media": encodedMedia,
                    "stats": .object(["reactions": .integer(0), "comments": .integer(0), "reposts": .integer(0)]),
                ])
            )
            feed.insert(created, at: 0)
            return try jsonResponse(created, status: 201)

        case ("POST", "/api/v1/uploads"):
            guard let body = request.body, !body.isEmpty else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing upload file")
            }
            let mediaId = "m-\(Int.random(in: 2000...9999))"
            let rawText = String(decoding: body.prefix(512), as: UTF8.self)
            let isVideo = rawText.contains("video/")
            let created = MediaView(
                id: mediaId,
                kind: isVideo ? .known(.video) : .known(.image),
                mime: isVideo ? "video/mp4" : "image/jpeg",
                size: Int64(body.count),
                width: 1080,
                height: 720,
                state: .known(.ready),
                originalName: isVideo ? "clip.mp4" : "photo.jpg",
                durationMs: isVideo ? 5_400 : nil,
                url: "/api/v1/images/\(mediaId)",
                downloadUrl: "/api/v1/files/m/\(mediaId)/upload",
                variants: isVideo
                    ? ["poster": MediaVariant(url: "/api/v1/images/\(mediaId)?v=poster", width: 1080, height: 720)]
                    : ["medium": MediaVariant(url: "/api/v1/images/\(mediaId)?v=medium", width: 800, height: 533)]
            )
            mediaItems[mediaId] = created
            return try jsonResponse(created, status: 201)

        case ("GET", let path) where path.hasPrefix("/api/v1/media/"):
            let id = String(path.dropFirst("/api/v1/media/".count))
            if let item = mediaItems[id] {
                return try jsonResponse(item)
            }
            return try problemResponse(status: 404, code: "not_found", detail: "Media not found")

        case ("DELETE", let path) where path.hasPrefix("/api/v1/media/"):
            let id = String(path.dropFirst("/api/v1/media/".count))
            mediaItems.removeValue(forKey: id)
            return HTTPResponse(statusCode: 204)

        case ("POST", "/api/v1/me/push-devices"):
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing push device payload")
            }
            let req = try JSONDecoder.una.decode(RegisterPushDeviceRequest.self, from: body)
            let id = "pd-\(Int.random(in: 2000...9999))"
            let device = PushDeviceView(
                id: id,
                provider: req.provider,
                app: req.app,
                locale: req.locale,
                createdAt: "2026-12-07T12:00:00Z",
                lastUsedAt: "2026-12-07T12:00:00Z"
            )
            pushDevices[id] = device
            return try jsonResponse(device, status: 201)

        case ("DELETE", let path) where path.hasPrefix("/api/v1/me/push-devices/"):
            let id = String(path.dropFirst("/api/v1/me/push-devices/".count))
            pushDevices.removeValue(forKey: id)
            return HTTPResponse(statusCode: 204)

        case ("PUT", let path) where path.hasPrefix("/api/v1/content/") && path.hasSuffix("/reaction"):
            let id = String(path.dropFirst("/api/v1/content/".count).dropLast("/reaction".count))
            reactions[id] = "like"
            return HTTPResponse(statusCode: 204)

        case ("DELETE", let path) where path.hasPrefix("/api/v1/content/") && path.hasSuffix("/reaction"):
            let id = String(path.dropFirst("/api/v1/content/".count).dropLast("/reaction".count))
            reactions.removeValue(forKey: id)
            return HTTPResponse(statusCode: 204)

        case ("GET", let path) where path.hasPrefix("/api/v1/content/") && path.hasSuffix("/comments"):
            let id = String(path.dropFirst("/api/v1/content/".count).dropLast("/comments".count))
            return try jsonResponse(KeysetPage(items: comments[id] ?? [], nextCursor: nil))

        case ("POST", let path) where path.hasPrefix("/api/v1/content/") && path.hasSuffix("/comments"):
            let id = String(path.dropFirst("/api/v1/content/".count).dropLast("/comments".count))
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(NewCommentRequest.self, from: body)
            let created = CommentView(
                id: "cm-\(Int.random(in: 100...9999))",
                targetId: id,
                parentId: req.parentId,
                author: ActivityActor(id: "7", displayNameRaw: "Ada Lovelace", handle: "ada"),
                body: req.body,
                createdAt: "2026-12-07T00:05:00Z"
            )
            comments[id, default: []].append(created)
            return try jsonResponse(created, status: 201)

        case ("GET", "/api/v1/notifications"):
            return try jsonResponse(KeysetPage(items: notifications, nextCursor: nil))

        case ("GET", "/api/v1/notifications/unread-count"):
            let count = Int64(notifications.filter { !$0.read }.count)
            return try jsonResponse(UnreadCountResponse(unread: count))

        case ("POST", "/api/v1/notifications/read"):
            for i in notifications.indices {
                notifications[i].read = true
            }
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/conversations"):
            return try jsonResponse(KeysetPage(items: conversations, nextCursor: nil))

        case ("GET", "/api/v1/me/messages/unread-count"):
            let count = Int64(conversations.filter { $0.unread > 0 }.count)
            return try jsonResponse(UnreadCountResponse(unread: count))

        case ("POST", "/api/v1/conversations"):
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(StartConversationRequest.self, from: body)
            guard let targetId = req.memberIds.first else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing member_ids")
            }
            if let existing = conversations.first(where: { c in c.members.contains(where: { $0.id == targetId }) }) {
                return try jsonResponse(existing)
            }
            let target = people.first(where: { $0.id == targetId }) ?? ProfileSummary(id: targetId, displayName: "Member")
            let created = ConversationView(
                id: "conv-\(Int.random(in: 100...9999))",
                kind: .known(.direct),
                members: [target, ProfileSummary(id: "7", handle: "ada", displayName: "Ada Lovelace")],
                memberCount: 2,
                unread: 0,
                createdAt: "2026-12-07T11:00:00Z",
                updatedAt: "2026-12-07T11:00:00Z"
            )
            conversations.insert(created, at: 0)
            messagesByConversationId[created.id] = []
            return try jsonResponse(created)

        case ("GET", let path) where path.hasPrefix("/api/v1/conversations/") && path.hasSuffix("/messages"):
            let id = String(path.dropFirst("/api/v1/conversations/".count).dropLast("/messages".count))
            return try jsonResponse(KeysetPage(items: messagesByConversationId[id] ?? [], nextCursor: nil))

        case ("POST", let path) where path.hasPrefix("/api/v1/conversations/") && path.hasSuffix("/messages"):
            let id = String(path.dropFirst("/api/v1/conversations/".count).dropLast("/messages".count))
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(SendMessageRequest.self, from: body)
            let attachedMedia = (req.mediaIds ?? []).compactMap { mediaItems[$0] }
            let textVal = req.text ?? ""
            let created = ChatMessageView(
                id: "msg-\(Int.random(in: 100...9999))",
                conversationId: id,
                author: ProfileSummary(id: "7", handle: "ada", displayName: "Ada Lovelace"),
                text: textVal,
                media: attachedMedia,
                createdAt: "2026-12-07T11:05:00Z"
            )
            messagesByConversationId[id, default: []].append(created)
            if let idx = conversations.firstIndex(where: { $0.id == id }) {
                conversations[idx].lastMessage = ConversationLastMessage(
                    id: created.id,
                    authorId: "7",
                    text: textVal.isEmpty ? "Sent an attachment" : textVal,
                    createdAt: created.createdAt
                )
                conversations[idx].updatedAt = created.createdAt
            }
            return try jsonResponse(created, status: 201)

        case ("POST", let path) where path.hasPrefix("/api/v1/conversations/") && path.hasSuffix("/read"):
            let id = String(path.dropFirst("/api/v1/conversations/".count).dropLast("/read".count))
            if let idx = conversations.firstIndex(where: { $0.id == id }) {
                conversations[idx].unread = 0
            }
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/people"):
            return try jsonResponse(KeysetPage(items: people, nextCursor: nil))

        case ("GET", "/api/v1/search/people"):
            let q = (request.query.first(where: { $0.0 == "q" })?.1 ?? "").lowercased()
            let hits = people.filter {
                q.isEmpty || $0.displayName.lowercased().contains(q) || ($0.handle?.lowercased().contains(q) == true)
            }
            return try jsonResponse(KeysetPage(items: hits, nextCursor: nil))

        case ("GET", "/api/v1/search/content"):
            let q = (request.query.first(where: { $0.0 == "q" })?.1 ?? "").lowercased()
            let hits = feed.compactMap { act -> SearchContentHit? in
                let title = act.cardTitle ?? ""
                let body = act.cardBody ?? ""
                guard q.isEmpty || title.lowercased().contains(q) || body.lowercased().contains(q) else { return nil }
                return SearchContentHit(
                    id: act.contentId,
                    kind: act.objectKind ?? "feed_post",
                    author: act.actor.map { ProfileSummary(id: $0.id, handle: $0.handle, displayName: $0.displayName) },
                    card: SearchContentCard(title: act.cardTitle, text: act.cardBody),
                    publishedAt: act.createdAt
                )
            }
            return try jsonResponse(KeysetPage(items: hits, nextCursor: nil))

        case ("GET", let path) where path.hasPrefix("/api/v1/profiles/") && path.hasSuffix("/connections"):
            let id = String(path.dropFirst("/api/v1/profiles/".count).dropLast("/connections".count))
            let conn = connectionsByProfileId[id] ?? ProfileConnections(followers: 0, following: 0, friends: 0, canContact: true, viewer: ProfileRelation())
            return try jsonResponse(conn)

        case ("POST", let path) where path.hasPrefix("/api/v1/profiles/") && path.hasSuffix("/follow"):
            let id = String(path.dropFirst("/api/v1/profiles/".count).dropLast("/follow".count))
            var conn = connectionsByProfileId[id] ?? ProfileConnections(canContact: true, viewer: ProfileRelation())
            if conn.viewer?.following != true {
                conn.followers += 1
                var rel = conn.viewer ?? ProfileRelation()
                rel.following = true
                conn.viewer = rel
                connectionsByProfileId[id] = conn
            }
            return HTTPResponse(statusCode: 204)

        case ("DELETE", let path) where path.hasPrefix("/api/v1/profiles/") && path.hasSuffix("/follow"):
            let id = String(path.dropFirst("/api/v1/profiles/".count).dropLast("/follow".count))
            var conn = connectionsByProfileId[id] ?? ProfileConnections(canContact: true, viewer: ProfileRelation())
            if conn.viewer?.following == true {
                conn.followers = max(0, conn.followers - 1)
                var rel = conn.viewer ?? ProfileRelation()
                rel.following = false
                conn.viewer = rel
                connectionsByProfileId[id] = conn
            }
            return HTTPResponse(statusCode: 204)

        case ("POST", let path) where path.hasPrefix("/api/v1/profiles/") && path.hasSuffix("/friend"):
            let id = String(path.dropFirst("/api/v1/profiles/".count).dropLast("/friend".count))
            var conn = connectionsByProfileId[id] ?? ProfileConnections(canContact: true, viewer: ProfileRelation())
            var rel = conn.viewer ?? ProfileRelation()
            rel.requestSent = true
            conn.viewer = rel
            connectionsByProfileId[id] = conn
            return try jsonResponse(FriendResult(status: .known(.requested)))

        case ("DELETE", let path) where path.hasPrefix("/api/v1/profiles/") && path.hasSuffix("/friend"):
            let id = String(path.dropFirst("/api/v1/profiles/".count).dropLast("/friend".count))
            var conn = connectionsByProfileId[id] ?? ProfileConnections(canContact: true, viewer: ProfileRelation())
            var rel = conn.viewer ?? ProfileRelation()
            rel.friends = false
            rel.requestSent = false
            conn.viewer = rel
            connectionsByProfileId[id] = conn
            return HTTPResponse(statusCode: 204)

        case ("GET", let path) where path.hasPrefix("/api/v1/profiles/"):
            let id = String(path.dropFirst("/api/v1/profiles/".count))
            if let p = people.first(where: { $0.id == id }) {
                return try jsonResponse(p)
            }
            return try problemResponse(status: 404, code: "not_found", detail: "Profile not found")

        case ("PATCH", let path) where path.hasPrefix("/api/v1/profiles/"):
            let id = String(path.dropFirst("/api/v1/profiles/".count))
            guard let body = request.body,
                  let idx = people.firstIndex(where: { $0.id == id })
            else {
                return try problemResponse(status: 404, code: "not_found", detail: "Profile not found")
            }
            let req = try JSONDecoder.una.decode(UpdateProfileRequest.self, from: body)
            if let name = req.displayName, !name.isEmpty { people[idx].displayNameRaw = name }
            if let handle = req.handle { people[idx].handle = handle }
            if let about = req.about { people[idx].about = about }
            return try jsonResponse(people[idx])

        case ("PATCH", "/api/v1/me"):
            return try jsonResponse(ViewerAccount(id: "7", email: "ada@example.com", emailVerified: true, locale: "en"))

        case ("GET", "/api/v1/groups"):
            return try jsonResponse(KeysetPage(items: groups, nextCursor: nil))

        case ("POST", let path) where path.hasPrefix("/api/v1/groups/") && path.hasSuffix("/membership"):
            let id = String(path.dropFirst("/api/v1/groups/".count).dropLast("/membership".count))
            guard let idx = groups.firstIndex(where: { $0.id == id }) else {
                return try problemResponse(status: 404, code: "not_found", detail: "Group not found")
            }
            let nextStatus: MemberStatus = groups[idx].joinPolicy == .known(.open) ? .known(.active) : .known(.pending)
            if groups[idx].viewer == nil && nextStatus == .known(.active) {
                groups[idx].memberCount += 1
            }
            groups[idx].viewer = GroupViewerMembership(status: nextStatus)
            return try jsonResponse(JoinGroupResult(status: nextStatus))

        case ("DELETE", let path) where path.hasPrefix("/api/v1/groups/") && path.hasSuffix("/membership"):
            let id = String(path.dropFirst("/api/v1/groups/".count).dropLast("/membership".count))
            if let idx = groups.firstIndex(where: { $0.id == id }) {
                if groups[idx].viewer?.status == .known(.active) {
                    groups[idx].memberCount = max(0, groups[idx].memberCount - 1)
                }
                groups[idx].viewer = nil
            }
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/events"):
            return try jsonResponse(KeysetPage(items: events, nextCursor: nil))

        case ("PUT", let path) where path.hasPrefix("/api/v1/events/") && path.hasSuffix("/rsvp"):
            let id = String(path.dropFirst("/api/v1/events/".count).dropLast("/rsvp".count))
            guard let body = request.body,
                  let idx = events.firstIndex(where: { $0.id == id })
            else {
                return try problemResponse(status: 404, code: "not_found", detail: "Event not found")
            }
            let req = try JSONDecoder.una.decode(EventRsvpRequest.self, from: body)
            let prev = events[idx].viewer?.rsvp
            if prev != .known(.going) && req.status == .known(.going) {
                events[idx].goingCount += 1
            } else if prev == .known(.going) && req.status != .known(.going) {
                events[idx].goingCount = max(0, events[idx].goingCount - 1)
            }
            events[idx].viewer = EventViewerState(rsvp: req.status)
            return try jsonResponse(events[idx])

        case ("DELETE", let path) where path.hasPrefix("/api/v1/events/") && path.hasSuffix("/rsvp"):
            let id = String(path.dropFirst("/api/v1/events/".count).dropLast("/rsvp".count))
            if let idx = events.firstIndex(where: { $0.id == id }) {
                if events[idx].viewer?.rsvp == .known(.going) {
                    events[idx].goingCount = max(0, events[idx].goingCount - 1)
                }
                events[idx].viewer = EventViewerState(rsvp: nil)
            }
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/discussions"):
            return try jsonResponse(KeysetPage(items: discussions, nextCursor: nil))

        case ("POST", "/api/v1/discussions"):
            guard let body = request.body else {
                return try problemResponse(status: 422, code: "invalid_input", detail: "Missing body")
            }
            let req = try JSONDecoder.una.decode(NewDiscussionRequest.self, from: body)
            let stripped = req.bodyHtml.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
            let created = DiscussionView(
                id: "disc-\(Int.random(in: 2000...9999))",
                title: req.title,
                excerpt: stripped,
                bodyHtml: req.bodyHtml,
                author: ProfileSummary(id: "7", handle: "ada", displayName: "Ada Lovelace"),
                lastActivityAt: "2026-12-08T00:00:00Z",
                createdAt: "2026-12-08T00:00:00Z"
            )
            discussions.insert(created, at: 0)
            return try jsonResponse(created, status: 201)

        case ("GET", "/api/v1/admin/agents/approvals"):
            let pending = approvals.filter { $0.status == .known(.pending) }
            return try jsonResponse(KeysetPage(items: pending, nextCursor: nil))

        case ("POST", let path) where path.hasPrefix("/api/v1/admin/agents/approvals/") && path.hasSuffix("/decide"):
            let id = String(path.dropFirst("/api/v1/admin/agents/approvals/".count).dropLast("/decide".count))
            guard let body = request.body,
                  let idx = approvals.firstIndex(where: { $0.id == id })
            else {
                return try problemResponse(status: 404, code: "not_found", detail: "Approval not found")
            }
            let decision = try JSONDecoder.una.decode(AgentApprovalDecisionRequest.self, from: body)
            guard decision.digest == approvals[idx].digest else {
                return try problemResponse(status: 409, code: "digest_mismatch", detail: "Digest mismatch")
            }
            approvals[idx].status = decision.approve ? .known(.approved) : .known(.rejected)
            if decision.approve && approvals[idx].toolName == "type_publish" {
                publishHotModeRevision(
                    adding: ClientTypeInfo(
                        typeKey: "kb_article",
                        version: 1,
                        labelEn: "Knowledge article",
                        labelRu: "Статья базы знаний",
                        pluralEn: "Knowledge articles",
                        pluralRu: "База знаний",
                        icon: "book-open",
                        fieldCount: 2
                    ),
                    fullType: PublicTypeInfo(
                        typeKey: "kb_article",
                        version: 1,
                        labelEn: "Knowledge article",
                        labelRu: "Статья базы знаний",
                        pluralEn: "Knowledge articles",
                        pluralRu: "База знаний",
                        descriptionEn: "Structured documentation articles.",
                        descriptionRu: "Структурированные статьи базы знаний.",
                        icon: "book-open",
                        fields: [
                            TypeFieldSpec(name: "category", labelEn: "Category", labelRu: "Категория", kind: .known(.text), required: true, slot: "text_slot_1")
                        ]
                    )
                )
            }
            return try jsonResponse(approvals[idx])

        default:
            return try problemResponse(status: 404, code: "not_found", detail: "Unmatched fixture route \(request.method) \(request.path)")
        }
    }

    private func jsonResponse<T: Encodable>(
        _ value: T,
        status: Int = 200,
        headers: [String: String] = [:]
    ) throws -> HTTPResponse {
        var allHeaders = headers
        allHeaders["Content-Type"] = "application/json"
        let data = try JSONEncoder.una.encode(value)
        return HTTPResponse(statusCode: status, headers: allHeaders, body: data)
    }

    private func problemResponse(status: Int, code: String, detail: String) throws -> HTTPResponse {
        let problem = ProblemDocument(status: status, code: code, detail: detail)
        return try jsonResponse(problem, status: status, headers: ["Content-Type": "application/problem+json"])
    }
}
