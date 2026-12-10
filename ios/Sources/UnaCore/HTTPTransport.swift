import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public struct HTTPRequest: Sendable, Equatable {
    public var method: String
    public var path: String
    public var query: [(String, String)]
    public var headers: [String: String]
    public var body: Data?

    public init(
        method: String = "GET",
        path: String,
        query: [(String, String)] = [],
        headers: [String: String] = [:],
        body: Data? = nil
    ) {
        self.method = method
        self.path = path
        self.query = query
        self.headers = headers
        self.body = body
    }

    public static func == (lhs: HTTPRequest, rhs: HTTPRequest) -> Bool {
        lhs.method == rhs.method
            && lhs.path == rhs.path
            && lhs.query.count == rhs.query.count
            && zip(lhs.query, rhs.query).allSatisfy { $0.0 == $1.0 && $0.1 == $1.1 }
            && lhs.headers == rhs.headers
            && lhs.body == rhs.body
    }
}

public struct HTTPResponse: Sendable, Equatable {
    public var statusCode: Int
    public var headers: [String: String]
    public var body: Data

    public init(statusCode: Int, headers: [String: String] = [:], body: Data = Data()) {
        self.statusCode = statusCode
        self.headers = headers
        self.body = body
    }

    public func header(_ name: String) -> String? {
        let needle = name.lowercased()
        return headers.first(where: { $0.key.lowercased() == needle })?.value
    }
}

public protocol HTTPTransport: Sendable {
    func send(_ request: HTTPRequest, baseURL: URL) async throws -> HTTPResponse
}

public enum UnaAPIError: Error, Equatable, Sendable {
    case invalidURL(String)
    case problem(ProblemDocument)
    case unexpectedStatus(Int, String)
    case decodingFailed(String)
    case transportError(String)
}

public struct URLSessionTransport: HTTPTransport {
    public init() {}

    public func send(_ request: HTTPRequest, baseURL: URL) async throws -> HTTPResponse {
        guard var components = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else {
            throw UnaAPIError.invalidURL(baseURL.absoluteString)
        }
        let basePath = components.path.hasSuffix("/") ? String(components.path.dropLast()) : components.path
        let reqPath = request.path.hasPrefix("/") ? request.path : "/\(request.path)"
        components.path = basePath + reqPath
        if !request.query.isEmpty {
            components.queryItems = request.query.map { URLQueryItem(name: $0.0, value: $0.1) }
        }
        guard let url = components.url else {
            throw UnaAPIError.invalidURL(reqPath)
        }

        var urlRequest = URLRequest(url: url)
        urlRequest.timeoutInterval = 15
        urlRequest.httpMethod = request.method
        urlRequest.httpBody = request.body
        for (key, value) in request.headers {
            urlRequest.setValue(value, forHTTPHeaderField: key)
        }

        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await URLSession.shared.data(for: urlRequest)
        } catch {
            throw UnaAPIError.transportError(error.localizedDescription)
        }

        guard let http = response as? HTTPURLResponse else {
            throw UnaAPIError.transportError("Non-HTTP response")
        }
        var mappedHeaders: [String: String] = [:]
        for (k, v) in http.allHeaderFields {
            mappedHeaders[String(describing: k)] = String(describing: v)
        }
        return HTTPResponse(statusCode: http.statusCode, headers: mappedHeaders, body: data)
    }
}

public struct UnaAPIClient: Sendable {
    public let baseURL: URL
    public let transport: any HTTPTransport
    public let tokenStore: any TokenStore

    public init(
        baseURL: URL,
        transport: any HTTPTransport = URLSessionTransport(),
        tokenStore: any TokenStore = InMemoryTokenStore()
    ) {
        self.baseURL = baseURL
        self.transport = transport
        self.tokenStore = tokenStore
    }

    public enum ConditionalResult<T: Sendable>: Sendable {
        case modified(T, etag: String?)
        case notModified
    }

    public func fetchClientConfiguration(ifNoneMatch: String? = nil) async throws -> ConditionalResult<ClientConfiguration> {
        var headers = ["Accept": "application/json"]
        if let etag = ifNoneMatch, !etag.isEmpty {
            headers["If-None-Match"] = etag
        }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/configuration/client", headers: headers)
        )
        if response.statusCode == 304 {
            return .notModified
        }
        let decoded: ClientConfiguration = try decodeResponse(response)
        return .modified(decoded, etag: response.header("ETag"))
    }

    public func fetchNavigation() async throws -> Navigation {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/layout/navigation", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func resolvePage(path: String) async throws -> ResolvedPage {
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/layout/resolve",
                query: [("path", path)],
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func fetchForm(name: String) async throws -> FormSpec {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/forms/\(name)", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchPublicTypes() async throws -> [PublicTypeInfo] {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/types", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchPublicType(key: String) async throws -> PublicTypeInfo {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/types/\(key)", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchTypeItems(key: String, cursor: String? = nil, limit: Int = 20) async throws -> KeysetPage<TypeItemView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty {
            query.append(("cursor", cursor))
        }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/types/\(key)/items", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func createTypeItem(
        key: String,
        request: CreateTypeItemRequest,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> TypeItemView {
        let body = try JSONEncoder.una.encode(request)
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/types/\(key)/items",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    public func fetchPublicFeed(cursor: String? = nil, limit: Int = 20) async throws -> KeysetPage<Activity> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty {
            query.append(("cursor", cursor))
        }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/feeds/public", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchHomeFeed(cursor: String? = nil, limit: Int = 20) async throws -> KeysetPage<Activity> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty {
            query.append(("cursor", cursor))
        }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/feeds/home", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchMe() async throws -> ViewerMe {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/me", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func logout() async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/auth/logout",
                headers: ["Accept": "application/json"]
            )
        )
        if !(200...299).contains(response.statusCode) && response.statusCode != 401 {
            throw parseError(response)
        }
    }

    public func verifyTwoFactor(
        challenge: String,
        code: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> LoginResult {
        let payload = try JSONEncoder.una.encode(TwoFactorVerifyRequest(challenge: challenge, code: code))
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/auth/2fa/verify",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func resolveURL(_ path: String?) -> URL? {
        guard let raw = path?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        if raw.hasPrefix("http://") || raw.hasPrefix("https://") {
            return URL(string: raw)
        }
        return URL(string: raw, relativeTo: baseURL)?.absoluteURL
    }

    public func createFeedPost(
        text: String?,
        mediaIds: [String]? = nil,
        audience: String? = "public",
        idempotencyKey: String = UUID().uuidString
    ) async throws -> Activity {
        let body = try JSONEncoder.una.encode(
            NewFeedPostRequest.fromPlainText(text, mediaIds: mediaIds, audience: audience)
        )
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/feed-posts",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    // MARK: - Media Uploads (/uploads, /media/*)

    public func uploadMedia(
        data: Data,
        filename: String,
        mimeType: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> MediaView {
        let boundary = "UnaBoundary-\(UUID().uuidString)"
        let safeName = filename
            .replacingOccurrences(of: "\"", with: "")
            .replacingOccurrences(of: "\r", with: "")
            .replacingOccurrences(of: "\n", with: "")
        var body = Data()
        body.append(Data("--\(boundary)\r\n".utf8))
        body.append(Data("Content-Disposition: form-data; name=\"file\"; filename=\"\(safeName)\"\r\n".utf8))
        body.append(Data("Content-Type: \(mimeType)\r\n\r\n".utf8))
        body.append(data)
        body.append(Data("\r\n--\(boundary)--\r\n".utf8))

        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/uploads",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "multipart/form-data; boundary=\(boundary)",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    public func fetchMedia(id: String) async throws -> MediaView {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/media/\(id)", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func deleteMedia(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/media/\(id)",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
    }

    // MARK: - Push Device Registration (/me/push-devices)

    public func registerPushDevice(
        _ request: RegisterPushDeviceRequest,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> PushDeviceView {
        let payload = try JSONEncoder.una.encode(request)
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/me/push-devices",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func unregisterPushDevice(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/me/push-devices/\(id)",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) && response.statusCode != 404 {
            throw parseError(response)
        }
    }

    public func setReaction(
        contentId: String,
        kind: String = "like",
        idempotencyKey: String = UUID().uuidString
    ) async throws {
        let body = try JSONEncoder.una.encode(ReactRequest(kind: kind))
        let response = try await rawRequest(
            HTTPRequest(
                method: "PUT",
                path: "/api/v1/content/\(contentId)/reaction",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
    }

    public func removeReaction(
        contentId: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/content/\(contentId)/reaction",
                headers: [
                    "Accept": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ]
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
    }

    public func fetchComments(contentId: String, cursor: String? = nil, limit: Int = 30) async throws -> KeysetPage<CommentView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty {
            query.append(("cursor", cursor))
        }
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/content/\(contentId)/comments",
                query: query,
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func createComment(
        contentId: String,
        body: String,
        parentId: String? = nil,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> CommentView {
        let payload = try JSONEncoder.una.encode(NewCommentRequest(body: body, parentId: parentId))
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/content/\(contentId)/comments",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func fetchNotifications(cursor: String? = nil, limit: Int = 30) async throws -> KeysetPage<NotificationView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty {
            query.append(("cursor", cursor))
        }
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/notifications",
                query: query,
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func fetchUnreadNotificationCount() async throws -> Int {
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/notifications/unread-count",
                headers: ["Accept": "application/json"]
            )
        )
        let decoded: UnreadCountResponse = try decodeResponse(response)
        return Int(decoded.unread)
    }

    public func markNotificationsRead(
        ids: [String]? = nil,
        idempotencyKey: String = UUID().uuidString
    ) async throws {
        let payload = try JSONEncoder.una.encode(MarkNotificationsReadRequest(ids: ids))
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/notifications/read",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
    }

    // MARK: - Messenger / Conversations

    public func fetchConversations(cursor: String? = nil, limit: Int = 30) async throws -> KeysetPage<ConversationView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/conversations", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchUnreadMessagesCount() async throws -> Int {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/me/messages/unread-count", headers: ["Accept": "application/json"])
        )
        let decoded: UnreadCountResponse = try decodeResponse(response)
        return Int(decoded.unread)
    }

    public func startDirectConversation(
        profileId: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> ConversationView {
        let payload = try JSONEncoder.una.encode(StartConversationRequest(memberIds: [profileId]))
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/conversations",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func fetchMessages(conversationId: String, cursor: String? = nil, limit: Int = 40) async throws -> KeysetPage<ChatMessageView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/conversations/\(conversationId)/messages",
                query: query,
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func sendMessage(
        conversationId: String,
        text: String? = nil,
        mediaIds: [String]? = nil,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> ChatMessageView {
        let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines)
        let ids = (mediaIds?.isEmpty == false) ? mediaIds : nil
        let payload = try JSONEncoder.una.encode(
            SendMessageRequest(text: (trimmed?.isEmpty == false) ? trimmed : nil, mediaIds: ids)
        )
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/conversations/\(conversationId)/messages",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func markConversationRead(
        conversationId: String,
        messageId: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws {
        let payload = try JSONEncoder.una.encode(ConversationReadRequest(messageId: messageId))
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/conversations/\(conversationId)/read",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
    }

    // MARK: - Profiles, Graph & Global Search

    public func fetchPeople(cursor: String? = nil, limit: Int = 25) async throws -> KeysetPage<ProfileSummary> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/people", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchProfile(id: String) async throws -> ProfileSummary {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/profiles/\(id)", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func fetchProfileConnections(id: String) async throws -> ProfileConnections {
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/profiles/\(id)/connections", headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func followProfile(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/profiles/\(id)/follow",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    public func unfollowProfile(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/profiles/\(id)/follow",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    public func befriendProfile(id: String, idempotencyKey: String = UUID().uuidString) async throws -> FriendResult {
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/profiles/\(id)/friend",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        return try decodeResponse(response)
    }

    public func unfriendProfile(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/profiles/\(id)/friend",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    public func searchPeople(query: String, limit: Int = 20) async throws -> KeysetPage<ProfileSummary> {
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/search/people",
                query: [("q", query), ("limit", String(limit))],
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func searchContent(query: String, limit: Int = 20) async throws -> KeysetPage<SearchContentHit> {
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/search/content",
                query: [("q", query), ("limit", String(limit))],
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    // MARK: - Groups, Events, Discussions & Profile Editing

    public func fetchGroups(cursor: String? = nil, limit: Int = 25) async throws -> KeysetPage<GroupView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/groups", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func joinGroup(id: String, idempotencyKey: String = UUID().uuidString) async throws -> JoinGroupResult {
        let body = try JSONEncoder.una.encode(JoinGroupRequest())
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/groups/\(id)/membership",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    public func leaveGroup(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/groups/\(id)/membership",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    public func fetchEvents(cursor: String? = nil, limit: Int = 25) async throws -> KeysetPage<EventView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/events", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func rsvpEvent(
        id: String,
        status: EventRsvpStatus,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> EventView {
        let body = try JSONEncoder.una.encode(EventRsvpRequest(status: status))
        let response = try await rawRequest(
            HTTPRequest(
                method: "PUT",
                path: "/api/v1/events/\(id)/rsvp",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    public func cancelEventRsvp(id: String, idempotencyKey: String = UUID().uuidString) async throws {
        let response = try await rawRequest(
            HTTPRequest(
                method: "DELETE",
                path: "/api/v1/events/\(id)/rsvp",
                headers: ["Accept": "application/json", "Idempotency-Key": idempotencyKey]
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    public func fetchDiscussions(cursor: String? = nil, limit: Int = 25) async throws -> KeysetPage<DiscussionView> {
        var query = [("limit", String(limit))]
        if let cursor, !cursor.isEmpty { query.append(("cursor", cursor)) }
        let response = try await rawRequest(
            HTTPRequest(method: "GET", path: "/api/v1/discussions", query: query, headers: ["Accept": "application/json"])
        )
        return try decodeResponse(response)
    }

    public func createDiscussion(
        title: String,
        body: String,
        audience: String? = "public",
        idempotencyKey: String = UUID().uuidString
    ) async throws -> DiscussionView {
        let payload = try JSONEncoder.una.encode(
            NewDiscussionRequest.fromPlainText(title: title, body: body, audience: audience)
        )
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/discussions",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func updateProfile(
        id: String,
        request: UpdateProfileRequest,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> ProfileSummary {
        let payload = try JSONEncoder.una.encode(request)
        let response = try await rawRequest(
            HTTPRequest(
                method: "PATCH",
                path: "/api/v1/profiles/\(id)",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        return try decodeResponse(response)
    }

    public func updateAccountLocale(
        locale: String,
        idempotencyKey: String = UUID().uuidString
    ) async throws {
        let payload = try JSONEncoder.una.encode(UpdateAccountRequest(locale: locale))
        let response = try await rawRequest(
            HTTPRequest(
                method: "PATCH",
                path: "/api/v1/me",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: payload
            )
        )
        if !(200...299).contains(response.statusCode) { throw parseError(response) }
    }

    /// Replays a queued `OfflineSyncStore` write verbatim with its original `Idempotency-Key`.
    public func replayQueuedWrite(_ write: PendingSyncWrite) async throws -> Int {
        var headers: [String: String] = [
            "Accept": "application/json",
            "Idempotency-Key": write.key,
        ]
        let bodyData = write.body.map { Data($0.utf8) }
        if bodyData != nil {
            headers["Content-Type"] = "application/json"
        }
        let response = try await rawRequest(
            HTTPRequest(
                method: write.method,
                path: write.path,
                headers: headers,
                body: bodyData
            )
        )
        return response.statusCode
    }

    public func submitForm(
        method: String,
        action: String,
        values: [String: JSONValue],
        idempotencyKey: String = UUID().uuidString
    ) async throws -> HTTPResponse {
        let body = try JSONEncoder.una.encode(values)
        let response = try await rawRequest(
            HTTPRequest(
                method: method,
                path: action,
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        if !(200...299).contains(response.statusCode) {
            throw parseError(response)
        }
        return response
    }

    public func fetchPendingApprovals() async throws -> KeysetPage<AgentApprovalInfo> {
        let response = try await rawRequest(
            HTTPRequest(
                method: "GET",
                path: "/api/v1/admin/agents/approvals",
                query: [("status", "pending")],
                headers: ["Accept": "application/json"]
            )
        )
        return try decodeResponse(response)
    }

    public func decideApproval(
        id: String,
        decision: AgentApprovalDecisionRequest,
        idempotencyKey: String = UUID().uuidString
    ) async throws -> AgentApprovalInfo {
        let body = try JSONEncoder.una.encode(decision)
        let response = try await rawRequest(
            HTTPRequest(
                method: "POST",
                path: "/api/v1/admin/agents/approvals/\(id)/decide",
                headers: [
                    "Accept": "application/json",
                    "Content-Type": "application/json",
                    "Idempotency-Key": idempotencyKey,
                ],
                body: body
            )
        )
        return try decodeResponse(response)
    }

    private func rawRequest(_ request: HTTPRequest) async throws -> HTTPResponse {
        var enriched = request
        if let token = await tokenStore.accessToken(), !token.isEmpty {
            enriched.headers["Authorization"] = "Bearer \(token)"
        }
        return try await transport.send(enriched, baseURL: baseURL)
    }

    private func decodeResponse<T: Decodable>(_ response: HTTPResponse) throws -> T {
        guard (200...299).contains(response.statusCode) else {
            throw parseError(response)
        }
        do {
            return try JSONDecoder.una.decode(T.self, from: response.body)
        } catch {
            throw UnaAPIError.decodingFailed(String(describing: error))
        }
    }

    private func parseError(_ response: HTTPResponse) -> UnaAPIError {
        if let problem = try? JSONDecoder.una.decode(ProblemDocument.self, from: response.body) {
            return .problem(problem)
        }
        let bodyText = String(data: response.body, encoding: .utf8) ?? ""
        return .unexpectedStatus(response.statusCode, bodyText)
    }
}
