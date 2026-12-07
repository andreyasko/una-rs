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
                NotificationsScreen(session: session)
                    .navigationTitle("Alerts")
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label("Alerts", systemImage: UnaIcons.sfSymbol(for: "bell"))
            }
            .badge(session.unreadNotificationsCount)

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
        if let user = session.currentUser {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: UnaMetrics.space4) {
                    SignedInBannerCard(user: user)

                    if let page = session.homePage {
                        let nonLoginBlocks = page.cells.flatMap(\.blocks).filter { block in
                            block.endpoint != "/api/v1/forms/identity.login"
                        }
                        if !nonLoginBlocks.isEmpty {
                            ForEach(nonLoginBlocks) { block in
                                BlockContentView(block: block) { spec, values in
                                    try await session.submitForm(spec: spec, values: values)
                                }
                            }
                        }
                    }

                    if !session.feed.isEmpty {
                        Text("Recent activity")
                            .font(.headline)
                            .padding(.top, UnaMetrics.space1)
                        ForEach(session.feed.prefix(10)) { item in
                            FeedActivityCard(activity: item)
                        }
                    }
                }
                .padding(UnaMetrics.space4)
            }
            .background(Color.unaCanvas)
            .refreshable {
                await session.forceHotModeRefresh()
            }
        } else if let page = session.homePage {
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

private struct SignedInBannerCard: View {
    let user: ViewerMe

    var body: some View {
        HStack(spacing: UnaMetrics.space3) {
            ZStack {
                Circle()
                    .fill(Color.accentColor.opacity(0.16))
                Text(String(user.displayName.prefix(2)).uppercased())
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.tint)
            }
            .frame(width: UnaMetrics.avatarLG, height: UnaMetrics.avatarLG)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text("Welcome, \(user.displayName)")
                    .font(.headline)
                if let handle = user.activeProfile?.handle, !handle.isEmpty {
                    Text("@\(handle) · \(user.account.email)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    Text(user.account.email)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            Spacer(minLength: 0)
        }
        .unaCard()
    }
}

private struct SettingsOverviewView: View {
    let session: AppSessionModel

    var body: some View {
        List {
            if let user = session.currentUser {
                Section("Account") {
                    LabeledContent("Profile", value: user.displayName)
                    if let handle = user.activeProfile?.handle, !handle.isEmpty {
                        LabeledContent("Handle", value: "@\(handle)")
                    }
                    LabeledContent("Email", value: user.account.email)
                    if !user.studioRoles.isEmpty {
                        LabeledContent("Studio Roles", value: user.studioRoles.joined(separator: ", "))
                    }
                    Button("Sign out", role: .destructive) {
                        Task { await session.signOut() }
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                }
            }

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
