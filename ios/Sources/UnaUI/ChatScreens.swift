#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct ChatInboxScreen: View {
    public let session: AppSessionModel

    @State private var showNewChatPicker = false

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                if session.currentUser == nil {
                    ContentUnavailableView {
                        Label("Sign in to message", systemImage: "bubble.left.and.bubble.right")
                    } description: {
                        Text("Sign in on the Home tab to send and receive direct messages in real time.")
                    } actions: {
                        Button("Go to Home") {
                            session.selectedTab = 0
                        }
                        .buttonStyle(.borderedProminent)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    }
                    .padding(.top, UnaMetrics.space8)
                } else if session.conversations.isEmpty && !session.isLoading {
                    ContentUnavailableView {
                        Label("No conversations yet", systemImage: "bubble.left.and.bubble.right")
                    } description: {
                        Text("Start a direct conversation with anyone in your community.")
                    } actions: {
                        Button("New Message") {
                            showNewChatPicker = true
                        }
                        .buttonStyle(.borderedProminent)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    }
                    .padding(.top, UnaMetrics.space8)
                } else {
                    ForEach(session.conversations) { conversation in
                        NavigationLink {
                            ChatThreadView(conversation: conversation, session: session)
                        } label: {
                            ConversationRowCard(
                                conversation: conversation,
                                viewerProfileId: session.currentUser?.activeProfile?.id
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
        .refreshable {
            await session.loadConversations()
        }
        .toolbar {
            if session.currentUser != nil {
                ToolbarItem(placement: .automatic) {
                    Button {
                        showNewChatPicker = true
                    } label: {
                        Label("New Message", systemImage: "square.and.pencil")
                    }
                    .accessibilityLabel("New Message")
                }
            }
        }
        .sheet(isPresented: $showNewChatPicker) {
            NewChatPickerSheet(session: session) { created in
                session.activeChatConversation = created
            }
        }
    }
}

private struct ConversationRowCard: View {
    let conversation: ConversationView
    let viewerProfileId: String?

    var body: some View {
        let title = conversation.displayTitle(viewerProfileId: viewerProfileId)
        HStack(spacing: UnaMetrics.space3) {
            ZStack {
                Circle()
                    .fill(Color.accentColor.opacity(0.16))
                Text(String(title.replacingOccurrences(of: "@", with: "").prefix(2)).uppercased())
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.tint)
            }
            .frame(width: UnaMetrics.avatarLG, height: UnaMetrics.avatarLG)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline) {
                    Text(title)
                        .font(.headline)
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Spacer(minLength: UnaMetrics.space2)
                    Text(String(conversation.updatedAt.prefix(10)))
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }

                HStack(spacing: UnaMetrics.space2) {
                    Text(previewText)
                        .font(.subheadline)
                        .foregroundStyle(conversation.unread > 0 ? .primary : .secondary)
                        .fontWeight(conversation.unread > 0 ? .medium : .regular)
                        .lineLimit(2)
                    Spacer(minLength: 0)
                    if conversation.unread > 0 {
                        Text("\(conversation.unread)")
                            .font(.caption2.weight(.bold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(Color.accentColor, in: Capsule())
                    }
                }
            }
        }
        .unaCard()
    }

    private var previewText: String {
        guard let last = conversation.lastMessage else {
            return "No messages yet"
        }
        if last.deleted {
            return "Message deleted"
        }
        return last.text.isEmpty ? "New message" : last.text
    }
}

public struct ChatThreadView: View {
    public let conversation: ConversationView
    public let session: AppSessionModel

    @State private var messages: [ChatMessageView] = []
    @State private var draft = ""
    @State private var isLoading = true
    @State private var isSending = false
    @State private var errorMessage: String?

    public init(conversation: ConversationView, session: AppSessionModel) {
        self.conversation = conversation
        self.session = session
    }

    private var viewerProfileId: String? {
        session.currentUser?.activeProfile?.id
    }

    private var orderedMessages: [ChatMessageView] {
        messages.sorted { lhs, rhs in
            if lhs.createdAt == rhs.createdAt {
                return lhs.id < rhs.id
            }
            return lhs.createdAt < rhs.createdAt
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: UnaMetrics.space2) {
                        if let errorMessage {
                            Label(errorMessage, systemImage: "exclamationmark.triangle")
                                .font(.footnote)
                                .foregroundStyle(.red)
                                .unaCard()
                        }

                        if isLoading && messages.isEmpty {
                            ProgressView()
                                .frame(maxWidth: .infinity)
                                .padding(.top, UnaMetrics.space8)
                        } else if orderedMessages.isEmpty {
                            ContentUnavailableView(
                                "Say hello",
                                systemImage: "paperplane",
                                description: Text("Messages in this conversation sync live.")
                            )
                            .padding(.top, UnaMetrics.space8)
                        } else {
                            ForEach(orderedMessages) { msg in
                                MessageBubbleRow(
                                    message: msg,
                                    isMine: msg.author?.id == viewerProfileId
                                )
                                .id(msg.id)
                            }
                        }
                    }
                    .padding(UnaMetrics.space4)
                }
                .background(Color.unaCanvas)
                .onChange(of: orderedMessages.last?.id) { _, lastId in
                    if let lastId {
                        withAnimation(.easeOut(duration: 0.2)) {
                            proxy.scrollTo(lastId, anchor: .bottom)
                        }
                    }
                }
            }

            Divider()
            HStack(spacing: UnaMetrics.space2) {
                TextField("Message…", text: $draft, axis: .vertical)
                    .lineLimit(1...4)
                    .textFieldStyle(.roundedBorder)
                    .frame(minHeight: UnaMetrics.controlRegular)

                Button {
                    Task { await send() }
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
                .accessibilityLabel("Send message")
            }
            .padding(.horizontal, UnaMetrics.space4)
            .padding(.vertical, UnaMetrics.space2)
            .background(Color.unaSurface)
        }
        .navigationTitle(conversation.displayTitle(viewerProfileId: viewerProfileId))
        .task {
            await loadMessages()
        }
        .onChange(of: session.messageEventTick) { _, _ in
            if session.lastMessageEventConversationId == nil
                || session.lastMessageEventConversationId == conversation.id
            {
                Task { await loadMessages() }
            }
        }
    }

    private func loadMessages() async {
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            let loaded = try await session.fetchMessages(conversationId: conversation.id)
            self.messages = loaded
            if let newest = orderedMessages.last {
                await session.markConversationRead(conversationId: conversation.id, messageId: newest.id)
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func send() async {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        isSending = true
        errorMessage = nil
        defer { isSending = false }
        do {
            let sent = try await session.sendMessage(conversationId: conversation.id, text: trimmed)
            messages.append(sent)
            draft = ""
        } catch {
            errorMessage = "Queued offline or failed: \(error.localizedDescription)"
        }
    }
}

private struct MessageBubbleRow: View {
    let message: ChatMessageView
    let isMine: Bool

    var body: some View {
        HStack {
            if isMine { Spacer(minLength: 48) }

            VStack(alignment: isMine ? .trailing : .leading, spacing: 4) {
                if !isMine, let authorName = message.author?.displayName {
                    Text(authorName)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 4)
                }

                Text(message.deleted ? "Message deleted" : message.text)
                    .font(.body)
                    .italic(message.deleted)
                    .foregroundStyle(isMine ? .white : .primary)
                    .padding(.horizontal, UnaMetrics.space3)
                    .padding(.vertical, UnaMetrics.space2)
                    .background(
                        RoundedRectangle(cornerRadius: UnaMetrics.radiusCard, style: .continuous)
                            .fill(isMine ? Color.accentColor : Color.unaSurface)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: UnaMetrics.radiusCard, style: .continuous)
                            .stroke(isMine ? Color.clear : Color.unaBorder, lineWidth: 1)
                    )

                Text(shortTime)
                    .font(.caption2)
                    .foregroundStyle(.tertiary)
                    .padding(.horizontal, 4)
            }

            if !isMine { Spacer(minLength: 48) }
        }
    }

    private var shortTime: String {
        if message.createdAt.count >= 16 {
            let start = message.createdAt.index(message.createdAt.startIndex, offsetBy: 11)
            let end = message.createdAt.index(message.createdAt.startIndex, offsetBy: 16)
            return String(message.createdAt[start..<end])
        }
        return String(message.createdAt.prefix(10))
    }
}

private struct NewChatPickerSheet: View {
    let session: AppSessionModel
    let onStarted: (ConversationView) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var results: [ProfileSummary] = []
    @State private var isStarting = false
    @State private var errorMessage: String?

    private var displayedPeople: [ProfileSummary] {
        let myId = session.currentUser?.activeProfile?.id
        let source = query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? session.people : results
        return source.filter { $0.id != myId }
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: UnaMetrics.space2) {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(.secondary)
                        TextField("Search people…", text: $query)
                            .textFieldStyle(.plain)
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }

                Section("People") {
                    if displayedPeople.isEmpty {
                        Text("No members found.")
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(displayedPeople) { person in
                            Button {
                                Task { await startChat(with: person) }
                            } label: {
                                HStack(spacing: UnaMetrics.space3) {
                                    Circle()
                                        .fill(Color.accentColor.opacity(0.16))
                                        .frame(width: UnaMetrics.avatarMD, height: UnaMetrics.avatarMD)
                                        .overlay {
                                            Text(String(person.displayName.prefix(2)).uppercased())
                                                .font(.caption.weight(.semibold))
                                                .foregroundStyle(.tint)
                                        }
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(person.displayName)
                                            .font(.subheadline.weight(.semibold))
                                            .foregroundStyle(.primary)
                                        if let handle = person.handle, !handle.isEmpty {
                                            Text("@\(handle)")
                                                .font(.caption)
                                                .foregroundStyle(.secondary)
                                        }
                                    }
                                    Spacer()
                                    if isStarting {
                                        ProgressView().controlSize(.small)
                                    } else {
                                        Image(systemName: "bubble.right")
                                            .foregroundStyle(.tint)
                                    }
                                }
                                .frame(minHeight: UnaMetrics.controlRegular)
                            }
                            .disabled(isStarting)
                        }
                    }
                }
            }
            .navigationTitle("New Message")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
            .onChange(of: query) { _, newValue in
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else {
                    results = []
                    return
                }
                Task {
                    if let found = try? await session.searchPeople(query: trimmed) {
                        results = found
                    }
                }
            }
        }
    }

    private func startChat(with person: ProfileSummary) async {
        isStarting = true
        errorMessage = nil
        defer { isStarting = false }
        do {
            let convo = try await session.startDirectChat(profileId: person.id)
            dismiss()
            onStarted(convo)
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
