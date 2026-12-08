import Foundation

/// Built-in bilingual EN/RU interface strings for native clients, aligned with
/// the UNA Russian glossary (`Лента`, `Чаты`, `Группы`, `События`, `Обсуждения`).
public enum UnaStrings {
    public static func normalizedLocale(_ raw: String?) -> String {
        let lower = (raw ?? "en").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if lower.hasPrefix("ru") { return "ru" }
        return "en"
    }

    public static func text(_ key: String, locale: String) -> String {
        let lang = normalizedLocale(locale)
        if lang == "ru", let ru = ruTable[key] {
            return ru
        }
        return enTable[key] ?? key
    }

    private static let enTable: [String: String] = [
        "tab.home": "Home",
        "tab.feed": "Feed",
        "tab.chat": "Chat",
        "tab.explore": "Explore",
        "tab.settings": "Settings",
        "nav.alerts": "Alerts",
        "explore.search_placeholder": "Search people and posts…",
        "explore.all": "All",
        "explore.groups": "Groups",
        "explore.events": "Events",
        "explore.discussions": "Discussions",
        "explore.people": "People",
        "explore.spaces_types": "Spaces & Types",
        "groups.join": "Join",
        "groups.requested": "Requested",
        "groups.leave": "Leave",
        "groups.members": "members",
        "groups.empty": "No groups yet",
        "events.going": "Going",
        "events.maybe": "Maybe",
        "events.cancel_rsvp": "Cancel RSVP",
        "events.empty": "No upcoming events",
        "discussions.new": "New Discussion",
        "discussions.replies": "replies",
        "discussions.resolved": "Resolved",
        "discussions.pinned": "Pinned",
        "discussions.empty": "No discussions yet",
        "profile.edit": "Edit Profile",
        "profile.display_name": "Display Name",
        "profile.handle": "Handle",
        "profile.about": "About",
        "profile.save": "Save",
        "settings.language": "Language",
        "settings.account": "Account",
        "settings.sign_out": "Sign out",
    ]

    private static let ruTable: [String: String] = [
        "tab.home": "Главная",
        "tab.feed": "Лента",
        "tab.chat": "Чаты",
        "tab.explore": "Обзор",
        "tab.settings": "Настройки",
        "nav.alerts": "Уведомления",
        "explore.search_placeholder": "Поиск людей и записей…",
        "explore.all": "Всё",
        "explore.groups": "Группы",
        "explore.events": "События",
        "explore.discussions": "Обсуждения",
        "explore.people": "Участники",
        "explore.spaces_types": "Разделы и типы",
        "groups.join": "Вступить",
        "groups.requested": "Запрос отправлен",
        "groups.leave": "Покинуть",
        "groups.members": "участн.",
        "groups.empty": "Групп пока нет",
        "events.going": "Пойду",
        "events.maybe": "Возможно",
        "events.cancel_rsvp": "Отменить",
        "events.empty": "Событий пока нет",
        "discussions.new": "Новое обсуждение",
        "discussions.replies": "ответов",
        "discussions.resolved": "Решено",
        "discussions.pinned": "Закреплено",
        "discussions.empty": "Обсуждений пока нет",
        "profile.edit": "Редактировать профиль",
        "profile.display_name": "Имя",
        "profile.handle": "Псевдоним",
        "profile.about": "О себе",
        "profile.save": "Сохранить",
        "settings.language": "Язык",
        "settings.account": "Аккаунт",
        "settings.sign_out": "Выйти",
    ]
}
