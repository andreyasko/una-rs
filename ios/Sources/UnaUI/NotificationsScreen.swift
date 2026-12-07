#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct NotificationsScreen: View {
    public let session: AppSessionModel

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                if session.currentUser == nil {
                    ContentUnavailableView(
                        "Sign in for notifications",
                        systemImage: "bell",
                        description: Text("Sign in on the Home tab to receive real-time comments, reactions, and mentions.")
                    )
                    .padding(.top, UnaMetrics.space8)
                } else if session.notifications.isEmpty && !session.isLoading {
                    ContentUnavailableView(
                        "All caught up",
                        systemImage: "bell.badge",
                        description: Text("New replies, likes, and mentions will appear here live.")
                    )
                    .padding(.top, UnaMetrics.space8)
                } else {
                    ForEach(session.notifications) { note in
                        HStack(alignment: .top, spacing: UnaMetrics.space3) {
                            ZStack(alignment: .topTrailing) {
                                Circle()
                                    .fill(Color.accentColor.opacity(0.16))
                                    .frame(width: UnaMetrics.avatarMD, height: UnaMetrics.avatarMD)
                                    .overlay {
                                        Text(initials(for: note))
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(.tint)
                                    }
                                if !note.read {
                                    Circle()
                                        .fill(Color.accentColor)
                                        .frame(width: 10, height: 10)
                                }
                            }
                            .accessibilityHidden(true)

                            VStack(alignment: .leading, spacing: UnaMetrics.space1) {
                                Text(note.actionSummary)
                                    .font(.subheadline.weight(note.read ? .regular : .semibold))
                                    .fixedSize(horizontal: false, vertical: true)
                                if let title = note.item?.title, !title.isEmpty {
                                    Text(title)
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(2)
                                }
                                Text(String(note.updatedAt.prefix(10)))
                                    .font(.caption2)
                                    .foregroundStyle(.tertiary)
                            }

                            Spacer(minLength: 0)
                        }
                        .unaCard()
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
        .refreshable {
            await session.loadNotifications()
        }
        .toolbar {
            if session.currentUser != nil && session.unreadNotificationsCount > 0 {
                ToolbarItem(placement: .automatic) {
                    Button("Mark read") {
                        Task { await session.markAllNotificationsRead() }
                    }
                }
            }
        }
    }

    private func initials(for note: NotificationView) -> String {
        let name = note.actor?.displayName ?? "U"
        return String(name.replacingOccurrences(of: "@", with: "").prefix(2)).uppercased()
    }
}
#endif
