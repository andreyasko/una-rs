package io.unacms.unacore

/**
 * Maps server-supplied Lucide icon names onto canonical Material icon keys
 * with a safe fallback for unknown or future server icon names.
 */
object UnaIcons {
    private val table = mapOf(
        "home" to "home",
        "user" to "person",
        "users" to "group",
        "user-round-key" to "key",
        "file-text" to "description",
        "briefcase" to "work",
        "book-open" to "menu_book",
        "message" to "chat",
        "message-circle" to "chat",
        "bell" to "notifications",
        "search" to "search",
        "settings" to "settings",
        "shield" to "shield",
        "sparkles" to "auto_awesome",
        "calendar" to "calendar_today",
        "image" to "photo",
        "plus" to "add",
        "check" to "check_circle",
        "alert-triangle" to "warning",
        "flame" to "local_fire_department",
        "layers" to "layers",
        "terminal" to "terminal",
        "lock" to "lock",
    )

    fun materialKey(serverIcon: String?): String {
        val normalized = serverIcon?.trim()?.lowercase()
        if (normalized.isNullOrEmpty()) return "widgets"
        return table[normalized] ?: "widgets"
    }
}
