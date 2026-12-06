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
    public private(set) var pendingApprovals: [AgentApprovalInfo] = []
    public private(set) var pendingWritesCount: Int = 0
    public private(set) var isLoading: Bool = false
    public private(set) var lastError: String?
    public var showOperatorConsole: Bool = false

    private var apiClient: UnaAPIClient
    private var configStore: AppConfigStore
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
        self.tokenStore = tokenStore
        self.fixturePlatform = FixturePlatform()
        self.cacheURL = cacheURL

        let url = URL(string: serverURLString) ?? URL(filePath: "/")
        let transport: any HTTPTransport = useFixtureMode ? fixturePlatform : URLSessionTransport()
        let client = UnaAPIClient(baseURL: url, transport: transport, tokenStore: tokenStore)
        self.apiClient = client
        self.configStore = AppConfigStore(client: client, cacheURL: cacheURL)
    }

    public static func defaultCacheURL() -> URL? {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
            .appendingPathComponent("UnaRS", isDirectory: true)
            .appendingPathComponent("client-config.json")
    }

    public static let savedServerURLKey = "una.ios.serverURL"
    public static let savedFixtureModeKey = "una.ios.useFixtureMode"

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
        await bootstrap()
    }

    /// Retries loading when returning to foreground (for example, right after
    /// dismissing the iOS Local Network permission dialog on first launch).
    public func retryIfNeededOnForeground() async {
        if configSource == .bundled || lastError != nil || feed.isEmpty {
            await bootstrap()
        }
    }

    public func bootstrap() async {
        isLoading = true
        lastError = nil
        defer { isLoading = false }

        // Read cached/bundled config immediately for instant UI shell
        self.config = await configStore.configuration
        self.configSource = await configStore.source
        self.configETag = await configStore.etag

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
        if let token = await tokenStore.accessToken(), !token.isEmpty {
            if let me = try? await apiClient.fetchMe() {
                self.currentUser = me
            } else {
                self.currentUser = nil
            }
        } else {
            self.currentUser = nil
        }

        async let navTask: Navigation? = try? apiClient.fetchNavigation()
        async let pageTask: ResolvedPage? = try? apiClient.resolvePage(path: "/")
        async let approvalsTask: KeysetPage<AgentApprovalInfo>? = try? apiClient.fetchPendingApprovals()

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
            if let data = try? JSONEncoder.una.encode(feedPage.items),
               let json = String(data: data, encoding: .utf8)
            {
                _ = try? await syncStore.keep(list: "public_feed", entitiesJSON: json, fresh: true)
            }
        }
        if let approvalsPage = await approvalsTask {
            self.pendingApprovals = approvalsPage.items
        }
        self.pendingWritesCount = (try? await syncStore.pendingWrites().count) ?? 0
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
                try await tokenStore.saveAccessToken(token)
                await forceHotModeRefresh()
            case .known(.twoFactorRequired):
                throw UnaAPIError.problem(
                    ProblemDocument(
                        status: 200,
                        code: "two_factor_required",
                        detail: "Two-factor verification is required for this account."
                    )
                )
            case .unknown(let other):
                throw UnaAPIError.problem(
                    ProblemDocument(status: 200, code: other, detail: "Sign-in returned status: \(other).")
                )
            }
        }
    }

    public func signOut() async {
        try? await apiClient.logout()
        try? await tokenStore.saveAccessToken(nil)
        self.currentUser = nil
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
