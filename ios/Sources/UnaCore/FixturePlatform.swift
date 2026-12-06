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
                actor: ActivityActor(id: "7", name: "Ada Lovelace", handle: "ada"),
                object: .object(["title": .string("Shipping una-rs native Hot Mode")]),
                pinned: true
            ),
            Activity(
                id: "9002",
                verb: .unknown("celebrated"),
                createdAt: "2026-12-06T09:30:00Z",
                actor: ActivityActor(id: "8", name: "Grace Hopper", handle: "grace"),
                object: .object(["text": .string("Zero-DDL runtime types are live on iOS.")])
            ),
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

        case ("POST", "/api/v1/auth/logout"):
            return HTTPResponse(statusCode: 204)

        case ("GET", "/api/v1/me"):
            if request.headers["Authorization"]?.hasPrefix("Bearer ") == true {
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
