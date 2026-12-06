import Foundation

/// Maps server-supplied Lucide icon names from menus, blocks, and custom types
/// onto native SF Symbols, with a safe fallback for unknown or future names.
public enum UnaIcons {
    private static let table: [String: String] = [
        "home": "house",
        "user": "person",
        "users": "person.2",
        "user-round-key": "person.badge.key",
        "file-text": "doc.text",
        "briefcase": "briefcase",
        "book-open": "book",
        "message-circle": "bubble.left.and.bubble.right",
        "bell": "bell",
        "search": "magnifyingglass",
        "settings": "gearshape",
        "shield": "shield",
        "sparkles": "sparkles",
        "calendar": "calendar",
        "image": "photo",
        "plus": "plus",
        "check": "checkmark.circle",
        "alert-triangle": "exclamationmark.triangle",
        "compass": "safari",
        "flame": "flame",
        "layers": "square.stack.3d.up",
        "terminal": "terminal",
        "lock": "lock",
        "globe": "globe",
        "tag": "tag",
    ]

    public static func sfSymbol(for serverIcon: String?) -> String {
        guard let raw = serverIcon?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
              !raw.isEmpty
        else {
            return "square.grid.2x2"
        }
        return table[raw] ?? "square.grid.2x2"
    }
}
