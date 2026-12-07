import SwiftUI
import UnaCore
import UnaUI

@main
struct UnaRSApp: App {
    @State private var session: AppSessionModel

    init() {
        let args = ProcessInfo.processInfo.arguments
        let env = ProcessInfo.processInfo.environment
        let defaults = UserDefaults.standard

        let useFixture: Bool
        if args.contains("--fixture") || env["UNA_IOS_FIXTURE"] == "1" {
            useFixture = true
        } else if env["UNA_IOS_SERVER_URL"] != nil {
            useFixture = false
            defaults.set(false, forKey: AppSessionModel.savedFixtureModeKey)
        } else {
            useFixture = defaults.bool(forKey: AppSessionModel.savedFixtureModeKey)
        }

        let serverURL: String
        if let envURL = env["UNA_IOS_SERVER_URL"], !envURL.isEmpty {
            serverURL = envURL
            defaults.set(envURL, forKey: AppSessionModel.savedServerURLKey)
        } else if let savedURL = defaults.string(forKey: AppSessionModel.savedServerURLKey), !savedURL.isEmpty {
            serverURL = savedURL
        } else {
            serverURL = "http://127.0.0.1:8090"
        }

        let tokenStore: any TokenStore = useFixture ? InMemoryTokenStore() : KeychainTokenStore()
        let syncStore: any OfflineSyncStore = useFixture
            ? InMemorySyncStore()
            : PersistentSyncStoreFactory.openDefault()
        _session = State(
            initialValue: AppSessionModel(
                serverURLString: serverURL,
                useFixtureMode: useFixture,
                syncStore: syncStore,
                tokenStore: tokenStore
            )
        )
    }

    var body: some Scene {
        WindowGroup {
            UnaRootView(session: session)
        }
    }
}
