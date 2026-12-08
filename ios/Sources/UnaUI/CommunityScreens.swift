#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct GroupRowCard: View {
    public let group: GroupView
    public let session: AppSessionModel

    @State private var isActing = false

    public init(group: GroupView, session: AppSessionModel) {
        self.group = group
        self.session = session
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            HStack(spacing: UnaMetrics.space3) {
                UnaAvatarView(url: nil, fallbackName: group.displayName, size: UnaMetrics.avatarLG)

                VStack(alignment: .leading, spacing: 2) {
                    Text(group.displayName)
                        .font(.headline)
                        .lineLimit(1)
                    HStack(spacing: UnaMetrics.space2) {
                        Text("\(group.memberCount) \(session.t("groups.members"))")
                        Text("·")
                        Text(group.visibility.rawValue.capitalized)
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }

                Spacer(minLength: 0)

                if session.currentUser != nil {
                    let membership = group.viewer?.status
                    let label = membership == .known(.active)
                        ? session.t("groups.leave")
                        : (membership == .known(.pending) ? session.t("groups.requested") : session.t("groups.join"))
                    Button {
                        Task { await toggleMembership() }
                    } label: {
                        Text(label)
                            .font(.caption.weight(.semibold))
                            .frame(minHeight: UnaMetrics.controlSmall)
                    }
                    .buttonStyle(.bordered)
                    .disabled(isActing)
                }
            }

            if !group.about.isEmpty {
                Text(group.about)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .unaCard()
    }

    private func toggleMembership() async {
        isActing = true
        defer { isActing = false }
        try? await session.toggleGroupMembership(group)
    }
}

public struct EventRowCard: View {
    public let event: EventView
    public let session: AppSessionModel

    @State private var isActing = false

    public init(event: EventView, session: AppSessionModel) {
        self.event = event
        self.session = session
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            if let cover = event.cover {
                UnaMediaGalleryView(items: [cover], resolveURL: { session.resolveURL($0) }, compact: true)
            }

            HStack(spacing: UnaMetrics.space2) {
                Label(String(event.startsAt.prefix(16)).replacingOccurrences(of: "T", with: " "), systemImage: "calendar")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.tint)
                Spacer()
                Label("\(event.goingCount)", systemImage: "person.2.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Text(event.title)
                .font(.headline)

            if !event.summary.isEmpty {
                Text(event.summary)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }

            if let location = event.location, !location.isEmpty {
                Label(location, systemImage: "mappin.and.ellipse")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            if session.currentUser != nil {
                let currentRsvp = event.viewer?.rsvp
                HStack(spacing: UnaMetrics.space2) {
                    Button {
                        Task { await updateRsvp(currentRsvp == .known(.going) ? nil : .known(.going)) }
                    } label: {
                        Label(session.t("events.going"), systemImage: currentRsvp == .known(.going) ? "checkmark.circle.fill" : "checkmark.circle")
                            .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlSmall)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(currentRsvp == .known(.going) ? .accentColor : .secondary.opacity(0.35))
                    .disabled(isActing)

                    Button {
                        Task { await updateRsvp(currentRsvp == .known(.maybe) ? nil : .known(.maybe)) }
                    } label: {
                        Text(currentRsvp == .known(.maybe) ? session.t("events.cancel_rsvp") : session.t("events.maybe"))
                            .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlSmall)
                    }
                    .buttonStyle(.bordered)
                    .disabled(isActing)
                }
                .padding(.top, UnaMetrics.space1)
            }
        }
        .unaCard()
    }

    private func updateRsvp(_ status: EventRsvpStatus?) async {
        isActing = true
        defer { isActing = false }
        try? await session.setEventRsvp(event, status: status)
    }
}

public struct DiscussionRowCard: View {
    public let discussion: DiscussionView
    public let session: AppSessionModel
    public let onOpen: () -> Void

    public init(discussion: DiscussionView, session: AppSessionModel, onOpen: @escaping () -> Void) {
        self.discussion = discussion
        self.session = session
        self.onOpen = onOpen
    }

    public var body: some View {
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                HStack(spacing: UnaMetrics.space2) {
                    if discussion.pinned {
                        Text(session.t("discussions.pinned"))
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(.tint)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 2)
                            .background(Color.accentColor.opacity(0.14), in: Capsule())
                    }
                    if discussion.resolved {
                        Text(session.t("discussions.resolved"))
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(.green)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 2)
                            .background(Color.green.opacity(0.14), in: Capsule())
                    }
                    Spacer()
                    Text("\(discussion.stats.replies) \(session.t("discussions.replies"))")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                Text(discussion.title)
                    .font(.headline)
                    .foregroundStyle(.primary)
                    .multilineTextAlignment(.leading)

                if !discussion.excerpt.isEmpty {
                    Text(discussion.excerpt)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }

                HStack(spacing: UnaMetrics.space2) {
                    if let author = discussion.author {
                        UnaAvatarView(url: session.resolveURL(author.avatar), fallbackName: author.displayName, size: UnaMetrics.avatarSM)
                        Text(author.displayName)
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(String(discussion.lastActivityAt.prefix(10)))
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }
            }
            .unaCard()
        }
        .buttonStyle(.plain)
    }
}

public struct NewDiscussionSheet: View {
    public let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var bodyText = ""
    @State private var isPublishing = false
    @State private var errorMessage: String?

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Title", text: $title)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    TextEditor(text: $bodyText)
                        .frame(minHeight: 140)
                }
                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle(session.t("discussions.new"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Publish") {
                        Task { await publish() }
                    }
                    .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || bodyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isPublishing)
                }
            }
        }
    }

    private func publish() async {
        isPublishing = true
        errorMessage = nil
        defer { isPublishing = false }
        do {
            _ = try await session.createDiscussion(
                title: title.trimmingCharacters(in: .whitespacesAndNewlines),
                body: bodyText.trimmingCharacters(in: .whitespacesAndNewlines)
            )
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}

public struct DiscussionRepliesSheet: View {
    public let discussion: DiscussionView
    public let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var replies: [CommentView] = []
    @State private var draft = ""
    @State private var isLoading = true
    @State private var isSending = false

    public init(discussion: DiscussionView, session: AppSessionModel) {
        self.discussion = discussion
        self.session = session
    }

    public var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                            Text(discussion.title)
                                .font(.title3.weight(.bold))
                            if !discussion.excerpt.isEmpty {
                                Text(discussion.excerpt)
                                    .font(.body)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .unaCard()

                        if isLoading && replies.isEmpty {
                            ProgressView().frame(maxWidth: .infinity).padding()
                        } else if replies.isEmpty {
                            Text("No replies yet.")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(replies) { reply in
                                VStack(alignment: .leading, spacing: UnaMetrics.space1) {
                                    HStack {
                                        Text(reply.author?.displayName ?? "Member")
                                            .font(.subheadline.weight(.semibold))
                                        Spacer()
                                        Text(String(reply.createdAt.prefix(10)))
                                            .font(.caption2)
                                            .foregroundStyle(.tertiary)
                                    }
                                    Text(reply.body)
                                        .font(.body)
                                }
                                .unaCard()
                            }
                        }
                    }
                    .padding(UnaMetrics.space4)
                }
                .background(Color.unaCanvas)

                if session.currentUser != nil && !discussion.locked {
                    Divider()
                    HStack(spacing: UnaMetrics.space2) {
                        TextField("Write a reply…", text: $draft, axis: .vertical)
                            .lineLimit(1...4)
                            .textFieldStyle(.roundedBorder)
                            .frame(minHeight: UnaMetrics.controlRegular)

                        Button {
                            Task { await sendReply() }
                        } label: {
                            Image(systemName: "arrow.up.circle.fill")
                                .font(.title2)
                        }
                        .frame(minWidth: UnaMetrics.minTouchTarget, minHeight: UnaMetrics.minTouchTarget)
                        .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isSending)
                    }
                    .padding(.horizontal, UnaMetrics.space4)
                    .padding(.vertical, UnaMetrics.space2)
                    .background(Color.unaSurface)
                }
            }
            .navigationTitle(session.t("explore.discussions"))
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task {
                isLoading = true
                replies = (try? await session.fetchComments(contentId: discussion.id)) ?? []
                isLoading = false
            }
        }
    }

    private func sendReply() async {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        isSending = true
        defer { isSending = false }
        if let created = try? await session.postComment(contentId: discussion.id, body: trimmed) {
            replies.append(created)
            draft = ""
        }
    }
}

public struct EditProfileSheet: View {
    public let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var displayName = ""
    @State private var handle = ""
    @State private var about = ""
    @State private var isSaving = false
    @State private var errorMessage: String?

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        NavigationStack {
            Form {
                Section(session.t("profile.edit")) {
                    TextField(session.t("profile.display_name"), text: $displayName)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    TextField(session.t("profile.handle"), text: $handle)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()
                        .frame(minHeight: UnaMetrics.controlRegular)
                    TextField(session.t("profile.about"), text: $about, axis: .vertical)
                        .lineLimit(3...6)
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle(session.t("profile.edit"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(session.t("profile.save")) {
                        Task { await save() }
                    }
                    .disabled(displayName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isSaving)
                }
            }
            .task {
                if let active = session.currentUser?.activeProfile {
                    displayName = active.displayName
                    handle = active.handle ?? ""
                    if let full = try? await session.fetchProfile(id: active.id) {
                        about = full.about ?? ""
                    }
                }
            }
        }
    }

    private func save() async {
        isSaving = true
        errorMessage = nil
        defer { isSaving = false }
        do {
            try await session.updateActiveProfile(displayName: displayName, handle: handle, about: about)
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
