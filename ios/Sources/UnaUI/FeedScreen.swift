#if canImport(SwiftUI)
import SwiftUI
#if os(iOS) && canImport(PhotosUI)
import PhotosUI
#endif
import UnaCore

public struct FeedScreen: View {
    public let session: AppSessionModel

    @State private var showComposer = false
    @State private var selectedActivity: Activity?

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                if session.pendingWritesCount > 0 {
                    HStack(spacing: UnaMetrics.space2) {
                        Image(systemName: "arrow.triangle.2.circlepath")
                            .foregroundStyle(.orange)
                        Text("\(session.pendingWritesCount) offline write(s) queued")
                            .font(.subheadline.weight(.medium))
                        Spacer(minLength: 0)
                        Button("Retry") {
                            Task { _ = await session.drainOutbox() }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                    .unaCard()
                }

                if session.feed.isEmpty && !session.isLoading {
                    ContentUnavailableView {
                        Label("No activity yet", systemImage: "flame")
                    } description: {
                        Text(session.lastError ?? "Pull to refresh or check your server connection.")
                    } actions: {
                        Button("Retry") {
                            Task { await session.forceHotModeRefresh() }
                        }
                        .buttonStyle(.borderedProminent)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    }
                    .padding(.top, UnaMetrics.space8)
                } else {
                    ForEach(session.feed) { item in
                        FeedActivityCard(
                            activity: item,
                            resolveURL: { session.resolveURL($0) },
                            isLiked: session.isLiked(item),
                            reactionCount: session.displayedReactionCount(for: item),
                            canInteract: session.currentUser != nil && session.config.features.reactionsEnabled,
                            canComment: session.config.features.commentsEnabled,
                            onLike: { Task { await session.toggleReaction(for: item) } },
                            onOpenComments: { selectedActivity = item },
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
        .toolbar {
            if session.currentUser != nil {
                ToolbarItem(placement: .automatic) {
                    Button {
                        showComposer = true
                    } label: {
                        Label("New Post", systemImage: "square.and.pencil")
                    }
                    .accessibilityLabel("New Post")
                }
            }
        }
        .sheet(isPresented: $showComposer) {
            PostComposerSheet(session: session)
        }
        .sheet(item: $selectedActivity) { activity in
            PostDetailSheet(activity: activity, session: session)
        }
    }
}

public struct FeedActivityCard: View {
    public let activity: Activity
    public let resolveURL: (String?) -> URL?
    public let isLiked: Bool
    public let reactionCount: Int64
    public let canInteract: Bool
    public let canComment: Bool
    public let onLike: (() -> Void)?
    public let onOpenComments: (() -> Void)?
    public let onOpenProfile: ((String) -> Void)?

    public init(
        activity: Activity,
        resolveURL: @escaping (String?) -> URL? = { _ in nil },
        isLiked: Bool = false,
        reactionCount: Int64? = nil,
        canInteract: Bool = false,
        canComment: Bool = true,
        onLike: (() -> Void)? = nil,
        onOpenComments: (() -> Void)? = nil,
        onOpenProfile: ((String) -> Void)? = nil
    ) {
        self.activity = activity
        self.resolveURL = resolveURL
        self.isLiked = isLiked
        self.reactionCount = reactionCount ?? (activity.statsSummary?.reactions ?? 0)
        self.canInteract = canInteract
        self.canComment = canComment
        self.onLike = onLike
        self.onOpenComments = onOpenComments
        self.onOpenProfile = onOpenProfile
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            if let actorId = activity.actor?.id, let onOpenProfile {
                Button {
                    onOpenProfile(actorId)
                } label: {
                    actorHeaderRow
                }
                .buttonStyle(.plain)
            } else {
                actorHeaderRow
            }

            if let title = activity.cardTitle {
                Text(title)
                    .font(.headline)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if let body = activity.cardBody {
                Text(body)
                    .font(.body)
                    .foregroundStyle(activity.cardTitle == nil ? .primary : .secondary)
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
            } else if activity.cardTitle == nil {
                Text(activity.summaryText)
                    .font(.body)
                    .fixedSize(horizontal: false, vertical: true)
            }

            let media = activity.mediaAttachments
            if !media.isEmpty {
                UnaMediaGalleryView(items: media, resolveURL: resolveURL)
            }

            HStack(spacing: UnaMetrics.space4) {
                if let onLike, canInteract {
                    Button(action: onLike) {
                        Label("\(reactionCount)", systemImage: isLiked ? "heart.fill" : "heart")
                            .foregroundStyle(isLiked ? .red : .secondary)
                    }
                    .buttonStyle(.plain)
                    .frame(minHeight: UnaMetrics.controlSmall)
                    .accessibilityLabel(isLiked ? "Unlike post" : "Like post")
                } else {
                    Label("\(reactionCount)", systemImage: "heart")
                        .foregroundStyle(.secondary)
                }

                let commentCount = activity.statsSummary?.comments ?? 0
                if let onOpenComments, canComment {
                    Button(action: onOpenComments) {
                        Label("\(commentCount)", systemImage: "bubble.right")
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .frame(minHeight: UnaMetrics.controlSmall)
                    .accessibilityLabel("Comments")
                } else {
                    Label("\(commentCount)", systemImage: "bubble.right")
                        .foregroundStyle(.secondary)
                }

                if let reposts = activity.statsSummary?.reposts {
                    Label("\(reposts)", systemImage: "arrow.2.squarepath")
                        .foregroundStyle(.secondary)
                }

                Spacer(minLength: 0)
                Text(shortDate)
                    .foregroundStyle(.secondary)
            }
            .font(.caption)
        }
        .unaCard()
    }

    private var actorHeaderRow: some View {
        HStack(spacing: UnaMetrics.space3) {
            UnaAvatarView(
                url: resolveURL(activity.actor?.resolvedAvatarPath),
                fallbackName: activity.actor?.displayName ?? "U",
                size: UnaMetrics.avatarMD
            )

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: UnaMetrics.space2) {
                    Text(activity.actor?.displayName ?? "Community Member")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.primary)
                    if activity.pinned {
                        Label("Pinned", systemImage: "pin.fill")
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(.tint)
                    }
                }
                HStack(spacing: UnaMetrics.space1) {
                    if let handle = activity.actor?.handle, !handle.isEmpty {
                        Text("@\(handle)")
                    }
                    Text("·")
                    Text(activity.verb.rawValue)
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            Spacer(minLength: 0)
        }
    }

    private var initials: String {
        let name = activity.actor?.displayName ?? "U"
        let trimmed = name.replacingOccurrences(of: "@", with: "")
        return String(trimmed.prefix(2)).uppercased()
    }

    private var shortDate: String {
        String(activity.createdAt.prefix(10))
    }
}

private struct PostComposerSheet: View {
    let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var audience = "public"
    @State private var uploadedMedia: [MediaView] = []
    @State private var isUploadingMedia = false
    @State private var isPublishing = false
    @State private var errorMessage: String?
    #if os(iOS) && canImport(PhotosUI)
    @State private var pickedPhoto: PhotosPickerItem?
    #endif

    private var canSubmit: Bool {
        let hasText = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return (hasText || !uploadedMedia.isEmpty) && !isPublishing && !isUploadingMedia
    }

    var body: some View {
        NavigationStack {
            Form {
                Section("What's new?") {
                    TextEditor(text: $text)
                        .frame(minHeight: 120)
                }

                if session.config.features.uploadsEnabled {
                    Section("Media") {
                        #if os(iOS) && canImport(PhotosUI)
                        PhotosPicker(selection: $pickedPhoto, matching: .images) {
                            Label(
                                isUploadingMedia ? "Uploading…" : "Add Photo",
                                systemImage: "photo.badge.plus"
                            )
                            .frame(minHeight: UnaMetrics.controlRegular)
                        }
                        .disabled(isUploadingMedia)
                        .onChange(of: pickedPhoto) { _, item in
                            guard let item else { return }
                            Task { await uploadPickedPhoto(item) }
                        }
                        #endif

                        if !uploadedMedia.isEmpty {
                            UnaMediaGalleryView(
                                items: uploadedMedia,
                                resolveURL: { session.resolveURL($0) },
                                compact: true
                            )
                            Button("Clear attachments", role: .destructive) {
                                uploadedMedia.removeAll()
                            }
                        }
                    }
                }

                Section("Audience") {
                    Picker("Visible to", selection: $audience) {
                        Text("Public").tag("public")
                        Text("Members").tag("members")
                        Text("Friends").tag("friends")
                    }
                    .pickerStyle(.segmented)
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle("New Post")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Post") {
                        Task { await publish() }
                    }
                    .disabled(!canSubmit)
                }
            }
        }
    }

    #if os(iOS) && canImport(PhotosUI)
    private func uploadPickedPhoto(_ item: PhotosPickerItem) async {
        isUploadingMedia = true
        errorMessage = nil
        defer {
            isUploadingMedia = false
            pickedPhoto = nil
        }
        do {
            guard let data = try await item.loadTransferable(type: Data.self) else {
                errorMessage = "Could not read selected image."
                return
            }
            let uploaded = try await session.uploadMedia(data: data, filename: "photo.jpg", mimeType: "image/jpeg")
            uploadedMedia.append(uploaded)
        } catch {
            errorMessage = "Upload failed: \(error.localizedDescription)"
        }
    }
    #endif

    private func publish() async {
        isPublishing = true
        errorMessage = nil
        defer { isPublishing = false }
        do {
            try await session.publishFeedPost(
                text: text.trimmingCharacters(in: .whitespacesAndNewlines),
                mediaIds: uploadedMedia.map(\.id),
                audience: audience
            )
            dismiss()
        } catch {
            errorMessage = "Queued offline or failed: \(error.localizedDescription)"
        }
    }
}

private struct PostDetailSheet: View {
    let activity: Activity
    let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var comments: [CommentView] = []
    @State private var draft = ""
    @State private var isLoading = true
    @State private var isSending = false
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                        FeedActivityCard(
                            activity: activity,
                            resolveURL: { session.resolveURL($0) },
                            isLiked: session.isLiked(activity),
                            reactionCount: session.displayedReactionCount(for: activity),
                            canInteract: session.currentUser != nil && session.config.features.reactionsEnabled,
                            canComment: false,
                            onLike: { Task { await session.toggleReaction(for: activity) } }
                        )

                        Text("Comments (\(comments.count))")
                            .font(.headline)
                            .padding(.top, UnaMetrics.space1)

                        if let errorMessage {
                            Text(errorMessage)
                                .font(.footnote)
                                .foregroundStyle(.red)
                        }

                        if isLoading && comments.isEmpty {
                            ProgressView()
                                .frame(maxWidth: .infinity)
                                .padding()
                        } else if comments.isEmpty {
                            Text("No comments yet. Start the conversation.")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(comments) { comment in
                                VStack(alignment: .leading, spacing: UnaMetrics.space1) {
                                    HStack {
                                        Text(comment.author?.displayName ?? "Member")
                                            .font(.subheadline.weight(.semibold))
                                        Spacer()
                                        Text(String(comment.createdAt.prefix(10)))
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                    Text(comment.body)
                                        .font(.body)
                                }
                                .unaCard()
                            }
                        }
                    }
                    .padding(UnaMetrics.space4)
                }
                .background(Color.unaCanvas)

                if session.currentUser != nil && session.config.features.commentsEnabled {
                    Divider()
                    HStack(spacing: UnaMetrics.space2) {
                        TextField("Write a comment…", text: $draft, axis: .vertical)
                            .lineLimit(1...4)
                            .textFieldStyle(.roundedBorder)
                            .frame(minHeight: UnaMetrics.controlRegular)

                        Button {
                            Task { await sendComment() }
                        } label: {
                            if isSending {
                                ProgressView().controlSize(.small)
                            } else {
                                Image(systemName: "arrow.up.circle.fill")
                                    .font(.title2)
                            }
                        }
                        .frame(minWidth: UnaMetrics.minTouchTarget, minHeight: UnaMetrics.minTouchTarget)
                        .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isSending)
                        .accessibilityLabel("Send comment")
                    }
                    .padding(.horizontal, UnaMetrics.space4)
                    .padding(.vertical, UnaMetrics.space2)
                    .background(Color.unaSurface)
                }
            }
            .navigationTitle("Discussion")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task {
                await loadComments()
            }
        }
    }

    private func loadComments() async {
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            comments = try await session.fetchComments(contentId: activity.contentId)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func sendComment() async {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        isSending = true
        errorMessage = nil
        defer { isSending = false }
        do {
            let created = try await session.postComment(contentId: activity.contentId, body: trimmed)
            comments.append(created)
            draft = ""
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
