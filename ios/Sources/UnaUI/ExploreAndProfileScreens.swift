#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public enum ExploreFilter: String, CaseIterable, Identifiable {
    case all
    case groups
    case events
    case discussions
    case people

    public var id: String { rawValue }
}

public struct ExploreScreen: View {
    public let session: AppSessionModel

    @State private var query = ""
    @State private var selectedFilter: ExploreFilter = .all
    @State private var peopleResults: [ProfileSummary] = []
    @State private var contentResults: [SearchContentHit] = []
    @State private var isSearching = false
    @State private var searchError: String?
    @State private var showNewDiscussion = false
    @State private var selectedDiscussion: DiscussionView?

    public init(session: AppSessionModel) {
        self.session = session
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space4) {
                searchField

                if !trimmedQuery.isEmpty {
                    searchResultsSection
                } else {
                    filterPills
                    switch selectedFilter {
                    case .all:
                        customTypesSection
                        groupsSection(limit: 4)
                        eventsSection(limit: 4)
                        discussionsSection(limit: 4)
                        peopleDirectorySection
                    case .groups:
                        groupsSection(limit: nil)
                    case .events:
                        eventsSection(limit: nil)
                    case .discussions:
                        discussionsSection(limit: nil)
                    case .people:
                        peopleDirectorySection
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
        .refreshable {
            await session.forceHotModeRefresh()
        }
        .sheet(isPresented: $showNewDiscussion) {
            NewDiscussionSheet(session: session)
        }
        .sheet(item: $selectedDiscussion) { disc in
            DiscussionRepliesSheet(discussion: disc, session: session)
        }
        .task(id: trimmedQuery) {
            await runSearch(for: trimmedQuery)
        }
        .onChange(of: session.deepLinkedSearchQuery) { _, incoming in
            if let incoming, !incoming.isEmpty {
                query = incoming
                session.deepLinkedSearchQuery = nil
            }
        }
        .onAppear {
            if let incoming = session.deepLinkedSearchQuery, !incoming.isEmpty {
                query = incoming
                session.deepLinkedSearchQuery = nil
            }
        }
    }

    private var searchField: some View {
        HStack(spacing: UnaMetrics.space2) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField(session.t("explore.search_placeholder"), text: $query)
                .textFieldStyle(.plain)
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .frame(minWidth: UnaMetrics.controlSmall, minHeight: UnaMetrics.controlSmall)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, UnaMetrics.space3)
        .frame(minHeight: UnaMetrics.controlRegular)
        .background(Color.unaSurface, in: RoundedRectangle(cornerRadius: UnaMetrics.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: UnaMetrics.radiusCard, style: .continuous)
                .stroke(Color.unaBorder, lineWidth: 1)
        )
    }

    @ViewBuilder
    private var searchResultsSection: some View {
        if isSearching && peopleResults.isEmpty && contentResults.isEmpty {
            ProgressView("Searching…")
                .frame(maxWidth: .infinity)
                .padding(.top, UnaMetrics.space6)
        } else if let searchError {
            Label(searchError, systemImage: "exclamationmark.triangle")
                .font(.footnote)
                .foregroundStyle(.red)
                .unaCard()
        } else if peopleResults.isEmpty && contentResults.isEmpty {
            ContentUnavailableView.search(text: trimmedQuery)
                .padding(.top, UnaMetrics.space6)
        } else {
            if !peopleResults.isEmpty {
                Text("People (\(peopleResults.count))")
                    .font(.headline)
                ForEach(peopleResults) { person in
                    ProfileRowCard(person: person, avatarURL: session.resolveURL(person.avatar)) {
                        session.selectedProfileId = person.id
                    }
                }
            }

            if !contentResults.isEmpty {
                Text("Content (\(contentResults.count))")
                    .font(.headline)
                    .padding(.top, UnaMetrics.space1)
                ForEach(contentResults) { hit in
                    SearchHitCard(hit: hit) { authorId in
                        session.selectedProfileId = authorId
                    }
                }
            }
        }
    }

    private var filterPills: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: UnaMetrics.space2) {
                ForEach(ExploreFilter.allCases) { filter in
                    let isSelected = selectedFilter == filter
                    Button {
                        selectedFilter = filter
                    } label: {
                        Text(filterLabel(filter))
                            .font(.subheadline.weight(isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? .white : .primary)
                            .padding(.horizontal, UnaMetrics.space3)
                            .frame(minHeight: UnaMetrics.controlSmall)
                            .background(
                                isSelected ? Color.accentColor : Color.unaSurface,
                                in: Capsule()
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func filterLabel(_ filter: ExploreFilter) -> String {
        switch filter {
        case .all: return session.t("explore.all")
        case .groups: return session.t("explore.groups")
        case .events: return session.t("explore.events")
        case .discussions: return session.t("explore.discussions")
        case .people: return session.t("explore.people")
        }
    }

    @ViewBuilder
    private func groupsSection(limit: Int?) -> some View {
        let items = limit.map { Array(session.groups.prefix($0)) } ?? session.groups
        if !items.isEmpty || limit == nil {
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                Text(session.t("explore.groups"))
                    .font(.headline)
                if items.isEmpty {
                    Text(session.t("groups.empty"))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .unaCard()
                } else {
                    ForEach(items) { group in
                        GroupRowCard(group: group, session: session)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func eventsSection(limit: Int?) -> some View {
        let items = limit.map { Array(session.events.prefix($0)) } ?? session.events
        if !items.isEmpty || limit == nil {
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                Text(session.t("explore.events"))
                    .font(.headline)
                if items.isEmpty {
                    Text(session.t("events.empty"))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .unaCard()
                } else {
                    ForEach(items) { event in
                        EventRowCard(event: event, session: session)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func discussionsSection(limit: Int?) -> some View {
        let items = limit.map { Array(session.discussions.prefix($0)) } ?? session.discussions
        if !items.isEmpty || limit == nil {
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                HStack {
                    Text(session.t("explore.discussions"))
                        .font(.headline)
                    Spacer()
                    if session.currentUser != nil {
                        Button {
                            showNewDiscussion = true
                        } label: {
                            Label(session.t("discussions.new"), systemImage: "plus")
                                .font(.caption.weight(.semibold))
                        }
                    }
                }
                if items.isEmpty {
                    Text(session.t("discussions.empty"))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .unaCard()
                } else {
                    ForEach(items) { disc in
                        DiscussionRowCard(discussion: disc, session: session) {
                            selectedDiscussion = disc
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var customTypesSection: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            HStack {
                Text(session.t("explore.spaces_types"))
                    .font(.headline)
                Spacer()
                if !session.config.types.isEmpty {
                    Text("\(session.config.types.count)")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                }
            }

            if session.config.types.isEmpty {
                Text("Publish a custom type or install an App Pack in Studio, then pull to refresh.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .unaCard()
            } else {
                ForEach(session.config.types) { typeInfo in
                    NavigationLink {
                        CustomTypeDetailView(typeSummary: typeInfo, session: session)
                    } label: {
                        HStack(spacing: UnaMetrics.space3) {
                            ZStack {
                                RoundedRectangle(cornerRadius: UnaMetrics.radiusSmall, style: .continuous)
                                    .fill(Color.accentColor.opacity(0.14))
                                Image(systemName: UnaIcons.sfSymbol(for: typeInfo.icon))
                                    .foregroundStyle(.tint)
                            }
                            .frame(width: UnaMetrics.avatarLG, height: UnaMetrics.avatarLG)

                            VStack(alignment: .leading, spacing: 2) {
                                Text(typeInfo.localizedPlural())
                                    .font(.headline)
                                    .foregroundStyle(.primary)
                                Text("\(typeInfo.typeKey) · v\(typeInfo.version) · \(typeInfo.fieldCount) fields")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }

                            Spacer(minLength: 0)
                            Image(systemName: "chevron.right")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.tertiary)
                        }
                        .unaCard()
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    @ViewBuilder
    private var peopleDirectorySection: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            Text("People")
                .font(.headline)

            if session.people.isEmpty {
                Text("Pull to refresh to discover community members.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .unaCard()
            } else {
                ForEach(session.people) { person in
                    ProfileRowCard(person: person, avatarURL: session.resolveURL(person.avatar)) {
                        session.selectedProfileId = person.id
                    }
                }
            }
        }
    }

    private func runSearch(for term: String) async {
        guard !term.isEmpty else {
            peopleResults = []
            contentResults = []
            searchError = nil
            return
        }
        try? await Task.sleep(nanoseconds: 220_000_000)
        if Task.isCancelled { return }
        isSearching = true
        searchError = nil
        defer { isSearching = false }
        do {
            async let peopleTask = session.searchPeople(query: term)
            async let contentTask = session.searchContent(query: term)
            self.peopleResults = try await peopleTask
            self.contentResults = try await contentTask
        } catch {
            if !Task.isCancelled {
                searchError = error.localizedDescription
            }
        }
    }
}

private struct ProfileRowCard: View {
    let person: ProfileSummary
    let avatarURL: URL?
    let onTap: () -> Void

    var body: some View {
        Button(action: onTap) {
            HStack(spacing: UnaMetrics.space3) {
                UnaAvatarView(url: avatarURL, fallbackName: person.displayName, size: UnaMetrics.avatarMD)

                VStack(alignment: .leading, spacing: 2) {
                    Text(person.displayName)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.primary)
                    if let handle = person.handle, !handle.isEmpty {
                        Text("@\(handle)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    if let about = person.about, !about.isEmpty {
                        Text(about)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }

                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
            .unaCard()
        }
        .buttonStyle(.plain)
    }
}

private struct SearchHitCard: View {
    let hit: SearchContentHit
    let onOpenAuthor: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            HStack {
                Text(hit.kind.replacingOccurrences(of: "_", with: " ").capitalized)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.tint)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.accentColor.opacity(0.12), in: Capsule())

                Spacer()
                if let published = hit.publishedAt {
                    Text(String(published.prefix(10)))
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }
            }

            Text(hit.displayTitle)
                .font(.headline)
                .fixedSize(horizontal: false, vertical: true)

            if let text = hit.card?.text, !text.isEmpty, text != hit.displayTitle {
                Text(text)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(3)
            }

            if let author = hit.author {
                Button {
                    onOpenAuthor(author.id)
                } label: {
                    Text("By \(author.displayName)")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.tint)
                }
                .buttonStyle(.plain)
            }
        }
        .unaCard()
    }
}

public struct ProfileDetailSheet: View {
    public let profileId: String
    public let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var profile: ProfileSummary?
    @State private var connections: ProfileConnections?
    @State private var isLoading = true
    @State private var isActing = false
    @State private var errorMessage: String?

    public init(profileId: String, session: AppSessionModel) {
        self.profileId = profileId
        self.session = session
    }

    private var isSelf: Bool {
        session.currentUser?.activeProfile?.id == profileId
    }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: UnaMetrics.space4) {
                    if let errorMessage {
                        Label(errorMessage, systemImage: "exclamationmark.triangle")
                            .font(.footnote)
                            .foregroundStyle(.red)
                            .unaCard()
                    }

                    if isLoading && profile == nil {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .padding(.top, UnaMetrics.space8)
                    } else if let profile {
                        VStack(spacing: UnaMetrics.space3) {
                            UnaAvatarView(
                                url: session.resolveURL(profile.avatar),
                                fallbackName: profile.displayName,
                                size: UnaMetrics.avatarXL
                            )

                            VStack(spacing: 4) {
                                Text(profile.displayName)
                                    .font(.title3.weight(.bold))
                                if let handle = profile.handle, !handle.isEmpty {
                                    Text("@\(handle)")
                                        .font(.subheadline)
                                        .foregroundStyle(.secondary)
                                }
                            }

                            if let about = profile.about, !about.isEmpty {
                                Text(about)
                                    .font(.body)
                                    .multilineTextAlignment(.center)
                                    .foregroundStyle(.secondary)
                            }

                            if let connections {
                                HStack(spacing: UnaMetrics.space6) {
                                    statColumn(value: connections.followers, label: "Followers")
                                    statColumn(value: connections.following, label: "Following")
                                    statColumn(value: connections.friends, label: "Friends")
                                }
                                .padding(.top, UnaMetrics.space2)
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .unaCard()

                        if session.currentUser != nil && !isSelf {
                            actionButtons
                        } else if session.currentUser != nil && isSelf {
                            Button {
                                dismiss()
                                session.showEditProfileSheet = true
                            } label: {
                                Label(session.t("profile.edit"), systemImage: "pencil")
                                    .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
                            }
                            .buttonStyle(.borderedProminent)
                        } else if session.currentUser == nil {
                            Text("Sign in on the Home tab to follow, friend, or message this member.")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .unaCard()
                        }
                    }
                }
                .padding(UnaMetrics.space4)
            }
            .background(Color.unaCanvas)
            .navigationTitle(profile?.displayName ?? "Profile")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task {
                await load()
            }
        }
    }

    @ViewBuilder
    private var actionButtons: some View {
        let relation = connections?.viewer
        let isFollowing = relation?.following ?? false
        let isFriends = relation?.friends ?? false
        let isRequested = relation?.requestSent ?? false
        let friendLabel = isFriends ? "Friends" : (isRequested ? "Requested" : "Add Friend")

        VStack(spacing: UnaMetrics.space2) {
            HStack(spacing: UnaMetrics.space2) {
                Button {
                    Task { await toggleFollow(currentlyFollowing: isFollowing) }
                } label: {
                    Label(isFollowing ? "Following" : "Follow", systemImage: isFollowing ? "checkmark" : "person.badge.plus")
                        .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
                }
                .buttonStyle(.borderedProminent)
                .tint(isFollowing ? .secondary : .accentColor)
                .disabled(isActing)

                Button {
                    Task { await toggleFriend(currentlyActive: isFriends || isRequested) }
                } label: {
                    Label(friendLabel, systemImage: isFriends ? "person.2.fill" : "person.2")
                        .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
                }
                .buttonStyle(.bordered)
                .disabled(isActing)
            }

            Button {
                Task { await openDirectMessage() }
            } label: {
                Label("Message", systemImage: "bubble.left.and.bubble.right.fill")
                    .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
            }
            .buttonStyle(.borderedProminent)
            .disabled(isActing)
        }
    }

    private func statColumn(value: Int, label: String) -> some View {
        VStack(spacing: 2) {
            Text("\(value)")
                .font(.headline)
            Text(label)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private func load() async {
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            async let profileTask = session.fetchProfile(id: profileId)
            async let connectionsTask = session.fetchProfileConnections(id: profileId)
            self.profile = try await profileTask
            self.connections = try await connectionsTask
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func toggleFollow(currentlyFollowing: Bool) async {
        isActing = true
        errorMessage = nil
        defer { isActing = false }
        do {
            try await session.toggleFollow(profileId: profileId, currentlyFollowing: currentlyFollowing)
            self.connections = try await session.fetchProfileConnections(id: profileId)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func toggleFriend(currentlyActive: Bool) async {
        isActing = true
        errorMessage = nil
        defer { isActing = false }
        do {
            _ = try await session.toggleFriend(profileId: profileId, currentlyFriendsOrRequested: currentlyActive)
            self.connections = try await session.fetchProfileConnections(id: profileId)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func openDirectMessage() async {
        isActing = true
        errorMessage = nil
        defer { isActing = false }
        do {
            let convo = try await session.startDirectChat(profileId: profileId)
            dismiss()
            session.activeChatConversation = convo
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
