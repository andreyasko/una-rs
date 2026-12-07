#if canImport(SwiftUI)
import SwiftUI

/// Unified UNA sizing grid for iOS (touch-safe Standard density: 44 pt anchor).
public enum UnaMetrics {
    // 5-step control heights (+8 pt ladder)
    public static let controlMini: CGFloat = 28
    public static let controlSmall: CGFloat = 36
    public static let controlRegular: CGFloat = 44
    public static let controlLarge: CGFloat = 52
    public static let controlXLarge: CGFloat = 60
    public static let minTouchTarget: CGFloat = 44

    // 8-step avatar scale
    public static let avatarXS: CGFloat = 20
    public static let avatarSM: CGFloat = 28
    public static let avatarMD: CGFloat = 36
    public static let avatarLG: CGFloat = 44
    public static let avatarXL: CGFloat = 64
    public static let avatar2XL: CGFloat = 96
    public static let avatar3XL: CGFloat = 160
    public static let avatar4XL: CGFloat = 320

    // 4 pt spacing scale
    public static let space1: CGFloat = 4
    public static let space2: CGFloat = 8
    public static let space3: CGFloat = 12
    public static let space4: CGFloat = 16
    public static let space6: CGFloat = 24
    public static let space8: CGFloat = 32
    public static let space12: CGFloat = 48

    // Radii
    public static let radiusSmall: CGFloat = 8
    public static let radiusCard: CGFloat = 14
    public static let radiusPill: CGFloat = 999
}

public extension Color {
    static var unaSurface: Color {
        #if os(iOS)
        Color(uiColor: .secondarySystemGroupedBackground)
        #else
        Color(nsColor: .controlBackgroundColor)
        #endif
    }

    static var unaCanvas: Color {
        #if os(iOS)
        Color(uiColor: .systemGroupedBackground)
        #else
        Color(nsColor: .windowBackgroundColor)
        #endif
    }

    static var unaBorder: Color {
        #if os(iOS)
        Color(uiColor: .separator).opacity(0.45)
        #else
        Color(nsColor: .separatorColor).opacity(0.45)
        #endif
    }
}

public struct UnaCardModifier: ViewModifier {
    public func body(content: Content) -> some View {
        content
            .padding(UnaMetrics.space4)
            .background(Color.unaSurface)
            .clipShape(RoundedRectangle(cornerRadius: UnaMetrics.radiusCard, style: .continuous))
    }
}

public extension View {
    func unaCard() -> some View {
        modifier(UnaCardModifier())
    }
}
#endif
