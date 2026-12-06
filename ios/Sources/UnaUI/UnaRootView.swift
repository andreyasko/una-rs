#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct UnaRootView: View {
    @Bindable public var session: AppSessionModel
    @Environment(\.scenePhase) private var scenePhase

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        TabView {
            NavigationStack {
                homeTabContent
                    .navigationTitle(session.config.site.name)
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label("Home", systemImage: UnaIcons.sfSymbol(for: "home"))
            }

            NavigationStack {
                FeedScreen(session: session)
                    .navigationTitle("Feed")
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label("Feed", systemImage: UnaIcons.sfSymbol(for: "flame"))
            }

            NavigationStack {
                CustomTypesScreen(session: session)
                    .navigationTitle("Types")
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label("Types", systemImage: UnaIcons.sfSymbol(for: "briefcase"))
            }
            .badge(session.config.types.count)

            NavigationStack {
                SettingsOverviewView(session: session)
                    .navigationTitle("Settings")
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label("Settings", systemImage: UnaIcons.sfSymbol(for: "settings"))
            }
        }
        .onDeviceShake {
            session.showOperatorConsole = true
        }
        .sheet(isPresented: $session.showOperatorConsole) {
            OperatorConsoleView(session: session)
        }
        .task {
            await session.bootstrap()
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .active {
                Task { await session.retryIfNeededOnForeground() }
            }
        }
    }

    @ViewBuilder
    private var homeTabContent: some View {
        if let page = session.homePage {
            UNAPageView(page: page) { spec, values in
                try await session.submitForm(spec: spec, values: values)
            }
            .refreshable {
                await session.forceHotModeRefresh()
            }
        } else if session.isLoading {
            ProgressView("Connecting to \(session.config.site.name)…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.unaCanvas)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: UnaMetrics.space4) {
                    VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                        Label(session.config.site.name, systemImage: "sparkles")
                            .font(.title3.weight(.semibold))
                        Text("Connected to una-rs \(session.config.server) · config revision v\(session.config.revision) (\(session.configSource.rawValue))")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        if let error = session.lastError {
                            Text(error)
                                .font(.footnote)
                                .foregroundStyle(.red)
                        }
                    }
                    .unaCard()

                    Button {
                        session.showOperatorConsole = true
                    } label: {
                        Label("Open Operator Console", systemImage: "terminal")
                            .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
                    }
                    .buttonStyle(.borderedProminent)
                }
                .padding(UnaMetrics.space4)
            }
            .background(Color.unaCanvas)
            .refreshable {
                await session.forceHotModeRefresh()
            }
        }
    }

    @ToolbarContentBuilder
    private var operatorToolbar: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button {
                session.showOperatorConsole = true
            } label: {
                Image(systemName: UnaIcons.sfSymbol(for: "terminal"))
            }
            .accessibilityLabel("Operator Console")
        }
    }
}

private struct SettingsOverviewView: View {
    let session: AppSessionModel

    var body: some View {
        List {
            Section("Server") {
                LabeledContent("Endpoint", value: session.useFixtureMode ? "Fixture Platform" : session.serverURLString)
                LabeledContent("Version", value: session.config.server)
                LabeledContent("Config Revision", value: "v\(session.config.revision)")
                LabeledContent("Config Source", value: session.configSource.rawValue)
            }

            Section("Feature Switches") {
                featureRow("Comments", enabled: session.config.features.commentsEnabled)
                featureRow("Reactions", enabled: session.config.features.reactionsEnabled)
                featureRow("Uploads", enabled: session.config.features.uploadsEnabled)
                featureRow("Reports", enabled: session.config.features.reportsEnabled)
                featureRow("Member Agents", enabled: session.config.features.memberAgentsEnabled)
                featureRow("Invite-Only Signup", enabled: session.config.features.inviteOnlySignup)
            }

            Section("Operator Tools") {
                Button {
                    session.showOperatorConsole = true
                } label: {
                    Label("Operator Console (or Shake Device)", systemImage: "terminal")
                }
            }
        }
    }

    private func featureRow(_ title: String, enabled: Bool) -> some View {
        HStack {
            Text(title)
            Spacer()
            Text(enabled ? "On" : "Off")
                .font(.caption.weight(.semibold))
                .foregroundStyle(enabled ? .green : .secondary)
        }
    }
}
#endif
