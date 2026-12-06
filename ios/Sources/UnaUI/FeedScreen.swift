#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct FeedScreen: View {
    public let session: AppSessionModel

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
    }
}

public struct FeedActivityCard: View {
    public let activity: Activity

    public init(activity: Activity) {
        self.activity = activity
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
            HStack(spacing: UnaMetrics.space3) {
                ZStack {
                    Circle()
                        .fill(Color.accentColor.opacity(0.16))
                    Text(initials)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.tint)
                }
                .frame(width: UnaMetrics.avatarMD, height: UnaMetrics.avatarMD)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: UnaMetrics.space2) {
                        Text(activity.actor?.displayName ?? "Community Member")
                            .font(.subheadline.weight(.semibold))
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

            HStack(spacing: UnaMetrics.space4) {
                if let stats = activity.statsSummary {
                    Label("\(stats.reactions)", systemImage: "heart")
                    Label("\(stats.comments)", systemImage: "bubble.right")
                    Label("\(stats.reposts)", systemImage: "arrow.2.squarepath")
                }
                Spacer(minLength: 0)
                Text(shortDate)
            }
            .font(.caption2)
            .foregroundStyle(.secondary)
        }
        .unaCard()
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
#endif
