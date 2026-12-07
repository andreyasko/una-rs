import Foundation

public enum RealtimeConnectionState: Equatable, Sendable {
    case disconnected
    case connecting
    case connected
    case reconnecting(attempt: Int)

    public var label: String {
        switch self {
        case .disconnected: return "Disconnected"
        case .connecting: return "Connecting…"
        case .connected: return "Connected"
        case .reconnecting(let attempt): return "Reconnecting (#\(attempt))…"
        }
    }
}

public enum RealtimeCloseAction: Equatable, Sendable {
    case reconnect
    case reconnectImmediately
    case stopSessionEnded
    case stopUnsupportedProtocol
}

/// Live WebSocket client for `GET /api/v1/realtime` (`protocol: 1`), handling
/// `hello` handshake, `config.changed` Hot Mode broadcasts, `sync` frames, `me` updates,
/// server close codes (`4400`/`4401`/`4403`/`1012`/`1013`), and capped exponential backoff.
public actor RealtimeClient {
    public static func webSocketURL(baseURL: URL, path: String = "/api/v1/realtime") -> URL? {
        guard var components = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else {
            return nil
        }
        switch components.scheme?.lowercased() {
        case "https": components.scheme = "wss"
        case "http": components.scheme = "ws"
        case "wss", "ws": break
        default: return nil
        }
        let basePath = components.path.hasSuffix("/") ? String(components.path.dropLast()) : components.path
        let reqPath = path.hasPrefix("/") ? path : "/\(path)"
        components.path = basePath + reqPath
        return components.url
    }

    public static func helloPayload(cursor: String? = nil) -> String {
        let cursorJSON = cursor.map { "\"\($0)\"" } ?? "null"
        return #"{"type":"hello","protocol":1,"cursor":\#(cursorJSON),"holds":[],"heads":{}}"#
    }

    public static func closeAction(for closeCode: Int) -> RealtimeCloseAction {
        switch closeCode {
        case 4401: return .stopSessionEnded
        case 4400: return .stopUnsupportedProtocol
        case 4403: return .reconnectImmediately
        default: return .reconnect
        }
    }

    public static func backoffNanoseconds(attempt: Int) -> UInt64 {
        let clamped = max(1, min(attempt, 5))
        let seconds = min(30, 1 << (clamped - 1))
        return UInt64(seconds) * 1_000_000_000
    }

    private var runTask: Task<Void, Never>?

    public init() {}

    public func stop() {
        runTask?.cancel()
        runTask = nil
    }

    public func start(
        baseURL: URL,
        path: String = "/api/v1/realtime",
        tokenStore: any TokenStore,
        cursorProvider: @escaping @Sendable () async -> String?,
        onState: @escaping @Sendable (RealtimeConnectionState) async -> Void,
        onFrame: @escaping @Sendable (RealtimeFrame) async -> Void,
        onSessionEnded: @escaping @Sendable () async -> Void
    ) {
        stop()
        #if !os(Linux)
        runTask = Task {
            var attempt = 0
            while !Task.isCancelled {
                guard let token = await tokenStore.accessToken(), !token.isEmpty else {
                    await onState(.disconnected)
                    return
                }
                guard let wsURL = Self.webSocketURL(baseURL: baseURL, path: path) else {
                    await onState(.disconnected)
                    return
                }

                await onState(attempt == 0 ? .connecting : .reconnecting(attempt: attempt))

                var request = URLRequest(url: wsURL)
                request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

                let socket = URLSession.shared.webSocketTask(with: request)
                socket.resume()

                var closeCode = 1006
                do {
                    let cursor = await cursorProvider()
                    try await socket.send(.string(Self.helloPayload(cursor: cursor)))
                    attempt = 0
                    await onState(.connected)

                    while !Task.isCancelled {
                        let message = try await socket.receive()
                        let text: String?
                        switch message {
                        case .string(let s): text = s
                        case .data(let d): text = String(data: d, encoding: .utf8)
                        @unknown default: text = nil
                        }
                        if let text, let data = text.data(using: .utf8),
                           let frame = try? JSONDecoder.una.decode(RealtimeFrame.self, from: data)
                        {
                            await onFrame(frame)
                        }
                    }
                } catch {
                    closeCode = socket.closeCode.rawValue
                }

                socket.cancel(with: .goingAway, reason: nil)
                if Task.isCancelled {
                    await onState(.disconnected)
                    return
                }

                switch Self.closeAction(for: closeCode) {
                case .stopSessionEnded:
                    await onState(.disconnected)
                    await onSessionEnded()
                    return
                case .stopUnsupportedProtocol:
                    await onState(.disconnected)
                    return
                case .reconnectImmediately:
                    attempt = 1
                    continue
                case .reconnect:
                    attempt += 1
                    await onState(.reconnecting(attempt: attempt))
                    try? await Task.sleep(nanoseconds: Self.backoffNanoseconds(attempt: attempt))
                }
            }
            await onState(.disconnected)
        }
        #else
        Task { await onState(.disconnected) }
        #endif
    }
}
