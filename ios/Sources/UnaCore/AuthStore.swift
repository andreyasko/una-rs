import Foundation
#if canImport(Security)
import Security
#endif

public protocol TokenStore: Sendable {
    func accessToken() async -> String?
    func saveAccessToken(_ token: String?) async throws
}

public actor InMemoryTokenStore: TokenStore {
    private var token: String?

    public init(token: String? = nil) {
        self.token = token
    }

    public func accessToken() async -> String? { token }

    public func saveAccessToken(_ token: String?) async throws {
        self.token = token
    }
}

#if canImport(Security)
public actor KeychainTokenStore: TokenStore {
    private let service: String
    private let account: String

    public init(service: String = "io.unacms.unars", account: String = "bearer_token") {
        self.service = service
        self.account = account
    }

    public func accessToken() async -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess, let data = result as? Data else {
            return nil
        }
        return String(data: data, encoding: .utf8)
    }

    public func saveAccessToken(_ token: String?) async throws {
        let baseQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(baseQuery as CFDictionary)
        guard let token, !token.isEmpty else { return }
        var insert = baseQuery
        insert[kSecValueData as String] = Data(token.utf8)
        insert[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(insert as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw UnaAPIError.transportError("Keychain write failed with status \(status)")
        }
    }
}
#endif
