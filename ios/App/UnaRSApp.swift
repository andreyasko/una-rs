import SwiftUI
import UnaCore
import UnaUI

@main
struct UnaRSApp: App {
    @State private var session: AppSessionModel

    init() {
        let args = ProcessInfo.processInfo.arguments
        let env = ProcessInfo.processInfo.environment
        let useFixture = args.contains("--fixture") || env["UNA_IOS_FIXTURE"] == "1"
        let serverURL = env["UNA_IOS_SERVER_URL"] ?? "http://127.0.0.1:8090"
        let tokenStore: any TokenStore = useFixture ? InMemoryTokenStore() : KeychainTokenStore()
        _session = State(
            initialValue: AppSessionModel(
                serverURLString: serverURL,
                useFixtureMode: useFixture,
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
