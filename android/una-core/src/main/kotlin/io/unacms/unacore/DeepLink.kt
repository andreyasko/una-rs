package io.unacms.unacore

import java.net.URI
import java.net.URLDecoder
import java.nio.charset.StandardCharsets

/**
 * Universal deep-link target for `una-rs://` custom URL schemes and `https://<host>/...`
 * universal links (including push notification tap payloads).
 */
sealed interface UnaDeepLink {
    data object Home : UnaDeepLink
    data object Feed : UnaDeepLink
    data object ChatInbox : UnaDeepLink
    data class ChatThread(val conversationId: String) : UnaDeepLink
    data class Profile(val profileId: String) : UnaDeepLink
    data class CustomType(val typeKey: String) : UnaDeepLink
    data class Explore(val query: String? = null) : UnaDeepLink
    data object Alerts : UnaDeepLink
    data object Settings : UnaDeepLink

    companion object {
        fun parse(rawUrl: String): UnaDeepLink? {
            val uri = runCatching { URI(rawUrl.trim()) }.getOrNull() ?: return null
            val segments = mutableListOf<String>()
            if (uri.scheme.equals("una-rs", ignoreCase = true)) {
                val host = uri.host
                if (!host.isNullOrEmpty()) segments.add(host)
            }
            val path = uri.path.orEmpty()
            path.split('/').filter { it.isNotEmpty() }.forEach { segments.add(it) }

            val first = segments.firstOrNull()?.lowercase() ?: return Home
            return when (first) {
                "home" -> Home
                "feed", "timeline" -> Feed
                "chat", "messages", "conversations" ->
                    if (segments.size >= 2) ChatThread(segments[1]) else ChatInbox
                "profile", "profiles", "people", "u" ->
                    if (segments.size >= 2) Profile(segments[1]) else Explore(null)
                "type", "types" ->
                    if (segments.size >= 2) CustomType(segments[1]) else Explore(null)
                "explore", "search" -> Explore(queryParam(uri.rawQuery, "q"))
                "alerts", "notifications" -> Alerts
                "settings" -> Settings
                else -> null
            }
        }

        private fun queryParam(rawQuery: String?, key: String): String? {
            if (rawQuery.isNullOrEmpty()) return null
            for (pair in rawQuery.split('&')) {
                val idx = pair.indexOf('=')
                if (idx <= 0) continue
                val k = URLDecoder.decode(pair.substring(0, idx), StandardCharsets.UTF_8)
                if (k == key) {
                    val v = URLDecoder.decode(pair.substring(idx + 1), StandardCharsets.UTF_8).trim()
                    return v.ifEmpty { null }
                }
            }
            return null
        }
    }
}
