import Foundation

/// Source of the active `ClientConfiguration`.
public enum ConfigSource: String, Sendable, Equatable {
    case bundled
    case diskCache
    case live
}

/// Persisted snapshot stored atomically on disk for instant cold start.
public struct CachedClientConfig: Codable, Equatable, Sendable {
    public var configuration: ClientConfiguration
    public var etag: String?
    public var fetchedAtEpochSeconds: Int64

    public init(configuration: ClientConfiguration, etag: String?, fetchedAtEpochSeconds: Int64) {
        self.configuration = configuration
        self.etag = etag
        self.fetchedAtEpochSeconds = fetchedAtEpochSeconds
    }
}

/// Four-tier Hot Mode client configuration store:
/// 1. Disk cache (`client-config.json` + saved ETag)
/// 2. Bundled defaults (`ClientConfiguration.bundledDefault`)
/// 3. Live refresh (`GET /api/v1/configuration/client` with `If-None-Match` / `304`)
/// 4. Realtime `config.changed` Hot Mode updates without restarting the app.
public actor AppConfigStore {
    private let client: UnaAPIClient
    private let cacheURL: URL?
    private var currentConfig: ClientConfiguration
    private var currentETag: String?
    private var currentSource: ConfigSource

    public init(
        client: UnaAPIClient,
        cacheURL: URL? = nil,
        bundledDefault: ClientConfiguration = .bundledDefault
    ) {
        self.client = client
        self.cacheURL = cacheURL
        if let cacheURL,
           let data = try? Data(contentsOf: cacheURL),
           let cached = try? JSONDecoder.una.decode(CachedClientConfig.self, from: data)
        {
            self.currentConfig = cached.configuration
            self.currentETag = cached.etag
            self.currentSource = .diskCache
        } else {
            self.currentConfig = bundledDefault
            self.currentETag = nil
            self.currentSource = .bundled
        }
    }

    public var configuration: ClientConfiguration { currentConfig }
    public var source: ConfigSource { currentSource }
    public var etag: String? { currentETag }

    /// Fetches the latest client configuration using `If-None-Match` so unchanged
    /// revisions settle with `304 Not Modified` and zero disk writes.
    @discardableResult
    public func refresh(force: Bool = false) async throws -> Bool {
        let tag = force ? nil : currentETag
        let result = try await client.fetchClientConfiguration(ifNoneMatch: tag)
        switch result {
        case .notModified:
            return false
        case .modified(let config, let etag):
            let changed = config != currentConfig || etag != currentETag
            self.currentConfig = config
            self.currentETag = etag
            self.currentSource = .live
            persist(configuration: config, etag: etag)
            return changed
        }
    }

    /// Handles a server realtime frame; triggers an immediate Hot Mode refresh
    /// whenever `config.changed` announces a newer revision (or omits revision).
    @discardableResult
    public func handleRealtimeFrame(_ frame: RealtimeFrame) async throws -> Bool {
        guard frame.type == .known(.configChanged) else {
            return false
        }
        if let incoming = frame.effectiveRevision, incoming <= currentConfig.revision {
            return false
        }
        return try await refresh(force: true)
    }

    private func persist(configuration: ClientConfiguration, etag: String?) {
        guard let cacheURL else { return }
        let snapshot = CachedClientConfig(
            configuration: configuration,
            etag: etag,
            fetchedAtEpochSeconds: Int64(Date().timeIntervalSince1970)
        )
        guard let data = try? JSONEncoder.una.encode(snapshot) else { return }
        let dir = cacheURL.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? data.write(to: cacheURL, options: .atomic)
    }
}
