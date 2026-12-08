package io.unacms.unacore

/**
 * Built-in bilingual EN/RU interface strings for native clients, aligned with
 * the UNA Russian glossary (`Лента`, `Чаты`, `Группы`, `События`, `Обсуждения`).
 */
object UnaStrings {
    fun normalizedLocale(raw: String?): String {
        val lower = (raw ?: "en").trim().lowercase()
        return if (lower.startsWith("ru")) "ru" else "en"
    }

    fun text(key: String, locale: String): String {
        val lang = normalizedLocale(locale)
        if (lang == "ru") {
            ruTable[key]?.let { return it }
        }
        return enTable[key] ?: key
    }

    private val enTable = mapOf(
        "tab.home" to "Home",
        "tab.feed" to "Feed",
        "tab.chat" to "Chat",
        "tab.explore" to "Explore",
        "tab.settings" to "Settings",
        "nav.alerts" to "Alerts",
        "explore.search_placeholder" to "Search people and posts…",
        "explore.all" to "All",
        "explore.groups" to "Groups",
        "explore.events" to "Events",
        "explore.discussions" to "Discussions",
        "explore.people" to "People",
        "explore.spaces_types" to "Spaces & Types",
        "groups.join" to "Join",
        "groups.requested" to "Requested",
        "groups.leave" to "Leave",
        "groups.members" to "members",
        "groups.empty" to "No groups yet",
        "events.going" to "Going",
        "events.maybe" to "Maybe",
        "events.cancel_rsvp" to "Cancel RSVP",
        "events.empty" to "No upcoming events",
        "discussions.new" to "New Discussion",
        "discussions.replies" to "replies",
        "discussions.resolved" to "Resolved",
        "discussions.pinned" to "Pinned",
        "discussions.empty" to "No discussions yet",
        "profile.edit" to "Edit Profile",
        "profile.display_name" to "Display Name",
        "profile.handle" to "Handle",
        "profile.about" to "About",
        "profile.save" to "Save",
        "settings.language" to "Language",
        "settings.account" to "Account",
        "settings.sign_out" to "Sign out",
    )

    private val ruTable = mapOf(
        "tab.home" to "Главная",
        "tab.feed" to "Лента",
        "tab.chat" to "Чаты",
        "tab.explore" to "Обзор",
        "tab.settings" to "Настройки",
        "nav.alerts" to "Уведомления",
        "explore.search_placeholder" to "Поиск людей и записей…",
        "explore.all" to "Всё",
        "explore.groups" to "Группы",
        "explore.events" to "События",
        "explore.discussions" to "Обсуждения",
        "explore.people" to "Участники",
        "explore.spaces_types" to "Разделы и типы",
        "groups.join" to "Вступить",
        "groups.requested" to "Запрос отправлен",
        "groups.leave" to "Покинуть",
        "groups.members" to "участн.",
        "groups.empty" to "Групп пока нет",
        "events.going" to "Пойду",
        "events.maybe" to "Возможно",
        "events.cancel_rsvp" to "Отменить",
        "events.empty" to "Событий пока нет",
        "discussions.new" to "Новое обсуждение",
        "discussions.replies" to "ответов",
        "discussions.resolved" to "Решено",
        "discussions.pinned" to "Закреплено",
        "discussions.empty" to "Обсуждений пока нет",
        "profile.edit" to "Редактировать профиль",
        "profile.display_name" to "Имя",
        "profile.handle" to "Псевдоним",
        "profile.about" to "О себе",
        "profile.save" to "Сохранить",
        "settings.language" to "Язык",
        "settings.account" to "Аккаунт",
        "settings.sign_out" to "Выйти",
    )
}
