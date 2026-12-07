#if canImport(SwiftUI)
import SwiftUI
import UnaCore

/// Renders a profile avatar image via `AsyncImage` when a valid URL is available,
/// falling back cleanly to a tinted initials circle on the unified UNA avatar scale.
public struct UnaAvatarView: View {
    public let url: URL?
    public let fallbackName: String
    public let size: CGFloat

    public init(url: URL?, fallbackName: String, size: CGFloat = UnaMetrics.avatarMD) {
        self.url = url
        self.fallbackName = fallbackName
        self.size = size
    }

    private var initials: String {
        let trimmed = fallbackName
            .replacingOccurrences(of: "@", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return String((trimmed.isEmpty ? "U" : trimmed).prefix(2)).uppercased()
    }

    private var initialsFont: Font {
        if size >= UnaMetrics.avatarXL { return .title2.weight(.bold) }
        if size >= UnaMetrics.avatarLG { return .subheadline.weight(.semibold) }
        return .caption.weight(.semibold)
    }

    public var body: some View {
        ZStack {
            Circle()
                .fill(Color.accentColor.opacity(0.16))
            Text(initials)
                .font(initialsFont)
                .foregroundStyle(.tint)

            if let url {
                AsyncImage(url: url) { phase in
                    if case .success(let image) = phase {
                        image
                            .resizable()
                            .scaledToFill()
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .accessibilityHidden(true)
    }
}

/// Displays image, video, and file attachments on feed cards and chat messages,
/// with tap-to-zoom full-screen lightbox preview for images.
public struct UnaMediaGalleryView: View {
    public let items: [MediaView]
    public let resolveURL: (String?) -> URL?
    public let compact: Bool

    @State private var lightboxItem: MediaView?

    public init(items: [MediaView], resolveURL: @escaping (String?) -> URL?, compact: Bool = false) {
        self.items = items
        self.resolveURL = resolveURL
        self.compact = compact
    }

    public var body: some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                let visualItems = items.filter { $0.isImage || $0.isVideo }
                let fileItems = items.filter { !$0.isImage && !$0.isVideo }

                if visualItems.count == 1, let single = visualItems.first {
                    mediaTile(single, height: compact ? 160 : 220)
                } else if !visualItems.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: UnaMetrics.space2) {
                            ForEach(visualItems) { item in
                                mediaTile(item, height: compact ? 132 : 168)
                                    .frame(width: compact ? 180 : 220)
                            }
                        }
                    }
                }

                ForEach(fileItems) { file in
                    HStack(spacing: UnaMetrics.space2) {
                        Image(systemName: "doc.fill")
                            .foregroundStyle(.tint)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(file.originalName)
                                .font(.subheadline.weight(.medium))
                                .lineLimit(1)
                            Text(ByteCountFormatter.string(fromByteCount: file.size, countStyle: .file))
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(UnaMetrics.space2)
                    .background(Color.unaCanvas, in: RoundedRectangle(cornerRadius: UnaMetrics.radiusSmall, style: .continuous))
                }
            }
            .sheet(item: $lightboxItem) { item in
                MediaLightboxSheet(item: item, imageURL: resolveURL(item.fullPath))
            }
        }
    }

    @ViewBuilder
    private func mediaTile(_ item: MediaView, height: CGFloat) -> some View {
        let previewURL = resolveURL(item.previewPath)
        Button {
            if item.isImage {
                lightboxItem = item
            }
        } label: {
            ZStack(alignment: .bottomTrailing) {
                RoundedRectangle(cornerRadius: UnaMetrics.radiusSmall, style: .continuous)
                    .fill(Color.unaCanvas)
                    .frame(maxWidth: .infinity)
                    .frame(height: height)
                    .overlay {
                        if let previewURL {
                            AsyncImage(url: previewURL) { phase in
                                switch phase {
                                case .success(let image):
                                    image
                                        .resizable()
                                        .scaledToFill()
                                case .failure:
                                    Image(systemName: item.isVideo ? "video.fill" : "photo")
                                        .font(.title2)
                                        .foregroundStyle(.secondary)
                                case .empty:
                                    ProgressView()
                                @unknown default:
                                    EmptyView()
                                }
                            }
                        } else {
                            Image(systemName: item.isVideo ? "video.fill" : "photo")
                                .font(.title2)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .clipped()
                    .clipShape(RoundedRectangle(cornerRadius: UnaMetrics.radiusSmall, style: .continuous))

                if item.isVideo {
                    HStack(spacing: 4) {
                        Image(systemName: "play.fill")
                        if let ms = item.durationMs, ms > 0 {
                            let secs = ms / 1000
                            Text(String(format: "%d:%02d", secs / 60, secs % 60))
                        } else {
                            Text("Video")
                        }
                    }
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Color.black.opacity(0.68), in: Capsule())
                    .padding(8)
                }
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(item.isVideo ? "Video attachment \(item.originalName)" : "Image attachment \(item.originalName)")
    }
}

private struct MediaLightboxSheet: View {
    let item: MediaView
    let imageURL: URL?

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ZStack {
                Color.black.ignoresSafeArea()
                if let imageURL {
                    AsyncImage(url: imageURL) { phase in
                        switch phase {
                        case .success(let image):
                            image
                                .resizable()
                                .scaledToFit()
                        case .failure:
                            Label("Unable to load image", systemImage: "exclamationmark.triangle")
                                .foregroundStyle(.white)
                        case .empty:
                            ProgressView().tint(.white)
                        @unknown default:
                            EmptyView()
                        }
                    }
                }
            }
            .navigationTitle(item.originalName)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
#endif
