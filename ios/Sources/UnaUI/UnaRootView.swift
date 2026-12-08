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
        TabView(selection: $session.selectedTab) {
            NavigationStack {
                homeTabContent
                    .navigationTitle(session.config.site.name)
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label(session.t("tab.home"), systemImage: UnaIcons.sfSymbol(for: "home"))
            }
            .tag(0)

            NavigationStack {
                FeedScreen(session: session)
                    .navigationTitle(session.t("tab.feed"))
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label(session.t("tab.feed"), systemImage: UnaIcons.sfSymbol(for: "flame"))
            }
            .tag(1)

            NavigationStack {
                ChatInboxScreen(session: session)
                    .navigationTitle(session.t("tab.chat"))
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label(session.t("tab.chat"), systemImage: "bubble.left.and.bubble.right")
            }
            .badge(session.unreadMessagesCount)
            .tag(2)

            NavigationStack {
                ExploreScreen(session: session)
                    .navigationTitle(session.t("tab.explore"))
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label(session.t("tab.explore"), systemImage: "magnifyingglass")
            }
            .tag(3)

            NavigationStack {
                SettingsOverviewView(session: session)
                    .navigationTitle(session.t("tab.settings"))
                    .toolbar { operatorToolbar }
            }
            .tabItem {
                Label(session.t("tab.settings"), systemImage: UnaIcons.sfSymbol(for: "settings"))
            }
            .tag(4)
        }
        .onDeviceShake {
            session.showOperatorConsole = true
        }
        .sheet(isPresented: $session.showOperatorConsole) {
            OperatorConsoleView(session: session)
        }
        .sheet(isPresented: $session.showNotificationsSheet) {
            NavigationStack {
                NotificationsScreen(session: session)
                    .navigationTitle(session.t("nav.alerts"))
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { session.showNotificationsSheet = false }
                        }
                    }
            }
        }
        .sheet(isPresented: $session.showEditProfileSheet) {
            EditProfileSheet(session: session)
        }
        .sheet(item: Binding(
            get: { session.selectedProfileId.map(ProfileSheetID.init) },
            set: { session.selectedProfileId = $0?.id }
        )) { sheetId in
            ProfileDetailSheet(profileId: sheetId.id, session: session)
        }
        .sheet(item: $session.activeChatConversation) { convo in
            NavigationStack {
                ChatThreadView(conversation: convo, session: session)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { session.activeChatConversation = nil }
                        }
                    }
            }
        }
        .sheet(item: Binding(
            get: { session.pendingTwoFactorChallenge.map(ProfileSheetID.init) },
            set: { if $0 == nil { session.cancelTwoFactor() } }
        )) { _ in
            TwoFactorChallengeSheet(session: session)
        }
        .sheet(item: $session.deepLinkedType) { typeInfo in
            NavigationStack {
                CustomTypeDetailView(typeSummary: typeInfo, session: session)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { session.deepLinkedType = nil }
                        }
                    }
            }
        }
        .onOpenURL { url in
            Task { await session.handleDeepLink(url) }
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
                    SignedInBannerCard(user: user, avatarURL: session.resolveURL(user.activeProfile?.avatar))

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
                            FeedActivityCard(
                                activity: item,
                                resolveURL: { session.resolveURL($0) },
                                isLiked: session.isLiked(item),
                                reactionCount: session.displayedReactionCount(for: item),
                                canInteract: session.config.features.reactionsEnabled,
                                canComment: false,
                                onLike: { Task { await session.toggleReaction(for: item) } },
                                onOpenProfile: { profileId in session.selectedProfileId = profileId }
                            )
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
        ToolbarItem(placement: .automatic) {
            Button {
                session.showNotificationsSheet = true
            } label: {
                Image(systemName: session.unreadNotificationsCount > 0 ? "bell.badge.fill" : UnaIcons.sfSymbol(for: "bell"))
            }
            .accessibilityLabel(session.unreadNotificationsCount > 0 ? "Alerts (\(session.unreadNotificationsCount) unread)" : "Alerts")
        }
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

private struct ProfileSheetID: Identifiable {
    let id: String
}

private struct TwoFactorChallengeSheet: View {
    let session: AppSessionModel

    @State private var code = ""
    @State private var isVerifying = false
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text("Enter the 6-digit code from your authenticator app, or a recovery code.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    TextField("123456 or recovery code", text: $code)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .textContentType(.oneTimeCode)
                        #endif
                        .autocorrectionDisabled()
                        .font(.body.monospaced())
                        .frame(minHeight: UnaMetrics.controlRegular)
                } header: {
                    Text("Verification Code")
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }

                Section {
                    Button {
                        Task { await verify() }
                    } label: {
                        HStack {
                            Spacer()
                            if isVerifying {
                                ProgressView().controlSize(.small)
                            }
                            Text("Verify & Sign In")
                                .fontWeight(.semibold)
                            Spacer()
                        }
                        .frame(minHeight: UnaMetrics.controlRegular)
                    }
                    .disabled(code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isVerifying)
                }
            }
            .navigationTitle("Two-Factor Verification")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") {
                        session.cancelTwoFactor()
                    }
                }
            }
        }
    }

    private func verify() async {
        isVerifying = true
        errorMessage = nil
        defer { isVerifying = false }
        do {
            try await session.verifyTwoFactor(code: code)
        } catch let apiError as UnaAPIError {
            switch apiError {
            case .problem(let doc):
                errorMessage = doc.detail ?? (doc.code == "invalid_code" ? "Invalid verification code. Try again." : doc.code)
            default:
                errorMessage = "Verification failed. Please check the code and try again."
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}

private struct SignedInBannerCard: View {
    let user: ViewerMe
    let avatarURL: URL?

    var body: some View {
        HStack(spacing: UnaMetrics.space3) {
            UnaAvatarView(url: avatarURL, fallbackName: user.displayName, size: UnaMetrics.avatarLG)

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
                Section(session.t("settings.account")) {
                    LabeledContent("Profile", value: user.displayName)
                    if let handle = user.activeProfile?.handle, !handle.isEmpty {
                        LabeledContent("Handle", value: "@\(handle)")
                    }
                    LabeledContent("Email", value: user.account.email)
                    if !user.studioRoles.isEmpty {
                        LabeledContent("Studio Roles", value: user.studioRoles.joined(separator: ", "))
                    }
                    Button {
                        session.showEditProfileSheet = true
                    } label: {
                        Label(session.t("profile.edit"), systemImage: "pencil")
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                    Button(session.t("settings.sign_out"), role: .destructive) {
                        Task { await session.signOut() }
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                }
            }

            Section(session.t("settings.language")) {
                Picker(
                    session.t("settings.language"),
                    selection: Binding(
                        get: { session.locale },
                        set: { next in Task { await session.setLocale(next) } }
                    )
                ) {
                    Text("English").tag("en")
                    Text("Русский").tag("ru")
                }
                .pickerStyle(.segmented)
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

            Section("Push Notifications") {
                let providers = session.config.push.providers
                LabeledContent("Server Providers", value: providers.isEmpty ? "None configured" : providers.joined(separator: ", "))
                LabeledContent("Device Status", value: session.registeredPushDevice != nil ? "Registered" : "Not registered")
                if session.currentUser != nil && providers.contains("apns") {
                    if session.registeredPushDevice != nil {
                        Button("Unregister This Device", role: .destructive) {
                            Task { await session.unregisterPushDevice() }
                        }
                    } else {
                        Button("Register APNs Device") {
                            Task {
                                _ = try? await session.registerPushDevice(
                                    token: "apns-\(UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased())",
                                    provider: .known(.apns)
                                )
                            }
                        }
                    }
                }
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
