import Foundation

/// Universal deep-link target for `una-rs://` custom URL schemes and `https://<host>/...`
/// universal links (including push notification tap payloads).
public enum UnaDeepLink: Equatable, Sendable {
    case home
    case feed
    case chatInbox
    case chatThread(conversationId: String)
    case profile(profileId: String)
    case customType(typeKey: String)
    case explore(query: String?)
    case alerts
    case settings

    public static func parse(_ url: URL) -> UnaDeepLink? {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return nil
        }
        let queryValue: (String) -> String? = { name in
            components.queryItems?.first(where: { $0.name == name })?.value
        }

        // Normalize both `una-rs://chat/conv-1` (host = "chat", path = "/conv-1")
        // and `https://example.com/messages/conv-1` (path = "/messages/conv-1").
        var segments: [String] = []
        if components.scheme?.lowercased() == "una-rs" {
            if let host = components.host, !host.isEmpty {
                segments.append(host.lowercased())
            }
        }
        segments.append(
            contentsOf: components.path
                .split(separator: "/")
                .map(String.init)
                .filter { !$0.isEmpty }
        )

        guard let first = segments.first?.lowercased() else {
            return .home
        }

        switch first {
        case "home":
            return .home
        case "feed", "timeline":
            return .feed
        case "chat", "messages", "conversations":
            if segments.count >= 2 {
                return .chatThread(conversationId: segments[1])
            }
            return .chatInbox
        case "profile", "profiles", "people", "u":
            if segments.count >= 2 {
                return .profile(profileId: segments[1])
            }
            return .explore(query: nil)
        case "type", "types":
            if segments.count >= 2 {
                return .customType(typeKey: segments[1])
            }
            return .explore(query: nil)
        case "explore", "search":
            let q = queryValue("q")?.trimmingCharacters(in: .whitespacesAndNewlines)
            return .explore(query: (q?.isEmpty == false) ? q : nil)
        case "alerts", "notifications":
            return .alerts
        case "settings":
            return .settings
        default:
            return nil
        }
    }
}
