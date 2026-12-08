//! The few words the app itself says, outside the web app's pages (which the server's catalog words): the tray's
//! menu and the system notifications, in English and Russian by the system's language (docs/i18n-russian.md).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    /// The first of the system's languages the app has words for; English otherwise.
    pub fn system() -> Self {
        Self::from_tags(sys_locale::get_locales())
    }

    pub fn from_tags(tags: impl IntoIterator<Item = String>) -> Self {
        for tag in tags {
            let tag = tag.to_ascii_lowercase();
            if tag == "ru" || tag.starts_with("ru-") || tag.starts_with("ru_") {
                return Self::Ru;
            }
            if tag == "en" || tag.starts_with("en-") || tag.starts_with("en_") {
                return Self::En;
            }
        }
        Self::En
    }
}

/// The Russian plural form for `n`: `one` (1, 21), `few` (2–4, 22–24), `many` (the rest).
fn ru_form(n: u64) -> usize {
    match (n % 10, n % 100) {
        (1, r) if r != 11 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    }
}

pub struct Words(pub Lang);

impl Words {
    pub fn open(&self) -> &'static str {
        match self.0 {
            Lang::En => "Open una-rs",
            Lang::Ru => "Открыть una-rs",
        }
    }

    pub fn change_server(&self) -> &'static str {
        match self.0 {
            Lang::En => "Change server…",
            Lang::Ru => "Сменить сервер…",
        }
    }

    pub fn quit(&self) -> &'static str {
        match self.0 {
            Lang::En => "Quit",
            Lang::Ru => "Выйти",
        }
    }

    /// The tray's tooltip with nothing unread, and with `n`.
    pub fn unread(&self, n: u64) -> String {
        match (self.0, n) {
            (Lang::En, 0) => "una-rs".to_owned(),
            (Lang::En, 1) => "una-rs: 1 unread".to_owned(),
            (Lang::En, n) => format!("una-rs: {n} unread"),
            (Lang::Ru, 0) => "una-rs".to_owned(),
            (Lang::Ru, n) => format!(
                "una-rs: {n} {}",
                ["непрочитанное", "непрочитанных", "непрочитанных"][ru_form(n)]
            ),
        }
    }

    /// A system notification's title for `n` new notifications.
    pub fn new_notifications(&self, n: u64) -> String {
        match (self.0, n) {
            (Lang::En, 1) => "A new notification".to_owned(),
            (Lang::En, n) => format!("{n} new notifications"),
            (Lang::Ru, 1) => "Новое уведомление".to_owned(),
            (Lang::Ru, n) => format!(
                "{n} {}",
                [
                    "новое уведомление",
                    "новых уведомления",
                    "новых уведомлений"
                ][ru_form(n)]
            ),
        }
    }

    /// A system notification's title for `n` conversations with new messages.
    pub fn new_messages(&self, n: u64) -> String {
        match (self.0, n) {
            (Lang::En, 1) => "A new message".to_owned(),
            (Lang::En, n) => format!("New messages in {n} conversations"),
            (Lang::Ru, 1) => "Новое сообщение".to_owned(),
            (Lang::Ru, n) => format!(
                "Новые сообщения в {n} {}",
                ["разговоре", "разговорах", "разговорах"][ru_form(n)]
            ),
        }
    }

    /// A menu bar menu's title (menu.rs): `file`, `edit`, `view`, `go`, `window`.
    pub fn menu(&self, which: &str) -> &'static str {
        match (self.0, which) {
            (Lang::En, "file") => "File",
            (Lang::En, "edit") => "Edit",
            (Lang::En, "view") => "View",
            (Lang::En, "go") => "Go",
            (Lang::En, _) => "Window",
            (Lang::Ru, "file") => "Файл",
            (Lang::Ru, "edit") => "Правка",
            (Lang::Ru, "view") => "Вид",
            (Lang::Ru, "go") => "Переход",
            (Lang::Ru, _) => "Окно",
        }
    }

    /// The line under either: where to read it.
    pub fn open_to_read(&self) -> &'static str {
        match self.0 {
            Lang::En => "Open una-rs to read it.",
            Lang::Ru => "Откройте una-rs, чтобы прочитать.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_counts_take_their_form() {
        let ru = Words(Lang::Ru);
        assert_eq!(ru.new_notifications(1), "Новое уведомление");
        assert_eq!(ru.new_notifications(2), "2 новых уведомления");
        assert_eq!(ru.new_notifications(5), "5 новых уведомлений");
        assert_eq!(ru.new_notifications(11), "11 новых уведомлений");
        assert_eq!(ru.new_notifications(21), "21 новое уведомление");
        assert_eq!(ru.new_notifications(22), "22 новых уведомления");
        assert_eq!(ru.new_messages(3), "Новые сообщения в 3 разговорах");
        assert_eq!(ru.unread(1), "una-rs: 1 непрочитанное");
        assert_eq!(Words(Lang::En).new_notifications(3), "3 new notifications");
    }

    #[test]
    fn the_system_language_picks_the_words() {
        let tags = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(Lang::from_tags(tags(&["ru-RU", "en-US"])), Lang::Ru);
        assert_eq!(Lang::from_tags(tags(&["de-DE", "en-GB"])), Lang::En);
        assert_eq!(Lang::from_tags(tags(&["fr"])), Lang::En);
    }
}
