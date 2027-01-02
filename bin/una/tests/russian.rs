//! The Russian catalog the server ships: every module's English keys have
//! a Russian message, so a later key can't ship without one, and the
//! emails that carry a count read right for 1, 2, 5 and 21, which take
//! three different forms in Russian.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_mail::{EmailItem, SendEmail, SentEmail};
use una_testkit::{Member, TestApp};

/// Messages that read the same in Russian as in English: a word Russian
/// borrowed as it is written, and messages that are arguments alone. A
/// key is listed here only when its Russian message is meant to be the
/// English one; anything else that is the same was left untranslated.
const SAME_AS_ENGLISH: &[&str] = &[
    "form.identity.email",
    // An example address, the same in every language.
    "form.identity.email.placeholder",
    // A file's name, `robots.txt`, in every language.
    "form.web.robots_txt",
    "menu.copyright_short",
    "menu.settings.email",
    "messages.notification.mention.push.title",
    "messages.notification.message.push.body",
    "messages.notification.message.push.title",
    "notify.channel.email",
    "notify.channel.push",
    // A group member's first name and their last message, "Bo: hi".
    "web.messages.excerpt.member",
    // A reaction's name and its count, "Like: 2", "Нравится: 2".
    "web.reactors.kind",
];

async fn server(pool: &PgPool) -> TestApp {
    let app = TestApp::with_modules(pool, modules::all(), |_| {}).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

/// A site that switched Russian on, and its admin.
async fn russian_site(pool: &PgPool) -> (TestApp, Member) {
    let app = server(pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let on = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    (app, boss)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_english_message_has_a_russian_one(pool: PgPool) {
    let app = server(&pool).await;
    let i18n = app.state().i18n();
    let english = i18n.catalog("en");
    assert!(
        english.len() > 700,
        "every module's keys: {}",
        english.len()
    );

    let mut missing = Vec::new();
    let mut same = Vec::new();
    let mut uncounted = Vec::new();
    for (key, message) in &english {
        let Some(russian) = i18n.own_builtin_message("ru", key) else {
            missing.push(key.as_str());
            continue;
        };
        if russian == message {
            same.push(key.as_str());
        }
        // Where English chooses words by a number, Russian must: its
        // forms differ for 1, 2 and 5.
        if message.contains(", plural,") && !russian.contains(", plural,") {
            uncounted.push(key.as_str());
        }
    }
    assert!(
        missing.is_empty(),
        "built-in English keys without a Russian message; add them to the `ru.json` beside the `en.json` that has them: {missing:#?}"
    );
    assert_eq!(
        same, SAME_AS_ENGLISH,
        "Russian messages that are the English ones: translate them, or list here the ones that are meant to be the same"
    );
    assert!(
        uncounted.is_empty(),
        "Russian messages without the plural their English one has: {uncounted:#?}"
    );
    assert_eq!(i18n.coverage("ru"), (english.len(), english.len()));
    // Nothing in the catalog a Russian reader is served is borrowed from
    // English, so no plural of it is counted by English's rules.
    let (messages, plurals) = i18n.catalog_with_plurals("ru");
    assert_eq!(messages.len(), english.len());
    assert!(plurals.is_empty(), "{plurals:?}");
}

const LINK: &str = "https://app.example/there";
const FOOTER: &str = "Это письмо отправлено с сайта UNA.";

/// Sends `template` to a reader whose stored language is `locale`, and
/// answers the email as it went out.
async fn sent(
    app: &TestApp,
    locale: &str,
    template: &str,
    args: &[(&str, &str)],
    items: Vec<EmailItem>,
) -> SentEmail {
    let mut args: BTreeMap<String, String> = args
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    args.insert("link".to_owned(), LINK.to_owned());
    let email = SendEmail {
        to: "reader@example.com".into(),
        locale: locale.into(),
        template: template.into(),
        args,
        items,
        ..SendEmail::default()
    };
    let mut tx = app.state().db().rw().begin().await.unwrap();
    email.queue(&mut tx, app.state().ids()).await.unwrap();
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    app.emails()
        .await
        .into_iter()
        .rev()
        .find(|e| e.to == "reader@example.com")
        .expect("the email went out")
}

/// The plain-text part of a system email with `body`.
fn text(body: &str) -> String {
    format!("{body}\n\n--\n{FOOTER}")
}

/// The digest of notifications, the digest of messages and the invitation
/// for a Russian reader, with 1, 2, 5 and 21 of what each counts.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn russian_emails_count_in_russian(pool: PgPool) {
    let (app, _boss) = russian_site(&pool).await;

    for (count, notifications) in [
        ("1", "1 новое уведомление"),
        ("2", "2 новых уведомления"),
        ("5", "5 новых уведомлений"),
        ("21", "21 новое уведомление"),
    ] {
        let email = sent(
            &app,
            "ru",
            "notify.email.digest",
            &[("count", count)],
            Vec::new(),
        )
        .await;
        assert_eq!(email.subject, format!("{notifications} на сайте UNA"));
        assert_eq!(
            email.body,
            text(&format!(
                "Здравствуйте!\n\nУ вас {notifications} на сайте UNA.\n\n{LINK}"
            )),
            "{count}"
        );
    }

    for (count, conversations) in [
        ("1", "1 переписке"),
        ("2", "2 переписках"),
        ("5", "5 переписках"),
        ("21", "21 переписке"),
    ] {
        let email = sent(
            &app,
            "ru",
            "messages.notification.message.digest",
            &[("count", count)],
            Vec::new(),
        )
        .await;
        assert_eq!(
            email.subject,
            format!("Новые сообщения в {conversations} на сайте UNA")
        );
        assert_eq!(
            email.body,
            text(&format!(
                "Здравствуйте!\n\nУ вас новые сообщения в {conversations} на сайте UNA.\n\n{LINK}"
            )),
            "{count}"
        );
    }

    for (days, lasts) in [
        ("1", "1 день"),
        ("2", "2 дня"),
        ("5", "5 дней"),
        ("21", "21 день"),
    ] {
        let email = sent(
            &app,
            "ru",
            "invites.email.invite",
            &[("inviter", "Анна Иванова"), ("days", days)],
            Vec::new(),
        )
        .await;
        assert_eq!(email.subject, "Анна Иванова приглашает вас на сайт UNA");
        assert_eq!(
            email.body,
            text(&format!(
                "Здравствуйте!\n\nАнна Иванова приглашает вас на сайт UNA:\n\n{LINK}\n\nПриглашение действует {lasts}."
            )),
            "{days}"
        );
        let workspace = sent(
            &app,
            "ru",
            "workspaces.email.invitation",
            &[
                ("inviter", "Анна Иванова"),
                ("workspace", "Кафе"),
                ("days", days),
            ],
            Vec::new(),
        )
        .await;
        assert_eq!(workspace.subject, "Анна Иванова приглашает вас в Кафе");
        assert_eq!(
            workspace.body,
            text(&format!(
                "Здравствуйте!\n\nАнна Иванова приглашает вас в рабочее пространство Кафе на сайте UNA:\n\n{LINK}\n\nПриглашение только для этого адреса и действует {lasts}."
            )),
            "{days}"
        );
        let approved = sent(
            &app,
            "ru",
            "invites.email.site_invite",
            &[("name", "Пётр"), ("days", days)],
            Vec::new(),
        )
        .await;
        assert_eq!(approved.subject, "Ваше приглашение на сайт UNA");
        assert_eq!(
            approved.body,
            text(&format!(
                "Здравствуйте, Пётр!\n\nВаш запрос приглашения на сайт UNA одобрен. Создайте аккаунт по ссылке:\n\n{LINK}\n\nПриглашение действует {lasts}."
            )),
            "{days}"
        );
    }
    // The button and what is under it are worded too.
    let invitation = sent(
        &app,
        "ru",
        "invites.email.invite",
        &[("inviter", "Анна"), ("days", "7")],
        Vec::new(),
    )
    .await;
    assert!(
        invitation.html.contains(r#"<html lang="ru" dir="ltr">"#),
        "{}",
        invitation.html
    );
    assert!(invitation.html.contains(">Принять приглашение</a>"));
    assert!(
        invitation
            .html
            .contains("Если кнопка не работает, откройте эту ссылку:")
    );
}

/// A digest's lines: who did what, however many they were, and how many
/// more there are than the email lists.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_russian_digest_lists_what_happened(pool: PgPool) {
    let (app, _boss) = russian_site(&pool).await;
    let i18n = app.state().i18n();
    let named = |others: &str| {
        i18n.translate(
            "ru",
            "notify.email.actor_and_others",
            &[("actor", "Анна"), ("others", others)],
        )
    };
    assert_eq!(named("2"), "Анна и ещё 2 человека");
    assert_eq!(named("5"), "Анна и ещё 5 человек");
    assert_eq!(named("21"), "Анна и ещё 21 человек");
    assert_eq!(
        i18n.translate("ru", "notify.email.actor_and_one", &[("actor", "Анна")]),
        "Анна и ещё один человек"
    );

    let line = |template: &str, args: &[(&str, &str)]| EmailItem {
        template: template.to_owned(),
        args: args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        link: None,
    };
    let several = named("2");
    let email = sent(
        &app,
        "ru",
        "notify.email.digest",
        &[("count", "24")],
        vec![
            line(
                "social.notification.comment.email.subject",
                &[("actor", &several), ("title", "Поездка в Крым")],
            ),
            line(
                "graph.notification.followed.email.subject",
                &[("actor", "Пётр")],
            ),
            line(
                "groups.notification.invited.email.subject",
                &[("actor", "Ольга"), ("title", "Любители кошек")],
            ),
            line("notify.email.digest.more", &[("more", "21")]),
        ],
    )
    .await;
    assert_eq!(email.subject, "24 новых уведомления на сайте UNA");
    assert_eq!(
        email.body,
        text(&format!(
            "Здравствуйте!\n\nУ вас 24 новых уведомления на сайте UNA.\n\n\
             - Анна и ещё 2 человека: новый комментарий — Поездка в Крым\n\
             - Пётр теперь в ваших подписчиках\n\
             - Ольга: приглашение в группу «Любители кошек»\n\
             - И ещё 21 уведомление\n\n{LINK}"
        ))
    );
    for (more, said) in [
        ("1", "И ещё 1 уведомление"),
        ("2", "И ещё 2 уведомления"),
        ("5", "И ещё 5 уведомлений"),
    ] {
        assert_eq!(
            i18n.translate("ru", "notify.email.digest.more", &[("more", more)]),
            said
        );
    }
}

/// A reader is written to in Russian by the tag stored for them, a
/// region's too, and only while the site serves Russian.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reader_is_written_to_in_russian_while_the_site_serves_it(pool: PgPool) {
    let app = server(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let digest = |locale: &'static str| {
        let app = &app;
        async move {
            sent(
                app,
                locale,
                "notify.email.digest",
                &[("count", "5")],
                Vec::new(),
            )
            .await
            .subject
        }
    };
    // The catalog ships with the server; the site hasn't switched it on.
    assert_eq!(digest("ru").await, "5 new notifications on UNA");
    assert_eq!(digest("ru-RU").await, "5 new notifications on UNA");

    let switch = |enabled: bool| {
        let app = &app;
        let boss = &boss;
        async move {
            let reply = app
                .patch(
                    "/api/v1/admin/i18n/languages/ru",
                    &boss.auth,
                    json!({ "enabled": enabled }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        }
    };
    switch(true).await;
    assert_eq!(digest("ru").await, "5 новых уведомлений на сайте UNA");
    assert_eq!(digest("ru-RU").await, "5 новых уведомлений на сайте UNA");
    assert_eq!(digest("ru_RU").await, "5 новых уведомлений на сайте UNA");
    assert_eq!(digest("de").await, "5 new notifications on UNA");

    switch(false).await;
    assert_eq!(digest("ru-RU").await, "5 new notifications on UNA");
}

async fn follow(app: &TestApp, fan: &Member, star: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", star.profile_id),
            &fan.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
}

/// Ends every hold on notification emails and sends what was waiting.
async fn hold_over(app: &TestApp) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Emails to `name` other than the one confirming the address.
async fn inbox(app: &TestApp, name: &str) -> Vec<SentEmail> {
    app.kernel.run_pending().await.unwrap();
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == format!("{name}@example.com"))
        .filter(|e| !e.subject.starts_with("Confirm") && !e.subject.starts_with("Подтвердите"))
        .collect()
}

/// The whole way: a member whose account holds `ru-RU`, as a device sent
/// it before languages were checked, is told of a follower in Russian,
/// with nothing in the sentence that depends on who the follower is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_with_a_russian_region_gets_russian_notifications(pool: PgPool) {
    let (app, _boss) = russian_site(&pool).await;
    let (anna, bob) = (app.member("anna").await, app.member("bob").await);
    sqlx::query("UPDATE accounts SET locale = 'ru-RU' WHERE email = 'anna@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let me = app.get("/api/v1/me", &anna.auth).await;
    assert_eq!(me.body["account"]["locale"], "ru", "what she is worded in");

    follow(&app, &bob, &anna).await;
    hold_over(&app).await;
    let got = inbox(&app, "anna").await;
    assert_eq!(got.len(), 1, "{got:?}");
    let email = &got[0];
    assert_eq!(email.subject, "bob теперь в ваших подписчиках");
    let profile = format!("https://app.example/people/{}", bob.profile_id);
    assert!(
        email.body.starts_with(&format!(
            "Здравствуйте!\n\nbob теперь в ваших подписчиках на сайте UNA.\n\n{profile}\n\n--\n\
             Вы получили это письмо, потому что в вашем аккаунте на сайте UNA включены уведомления по email.\n"
        )),
        "{}",
        email.body
    );
    assert!(email.body.contains("\nНастройки уведомлений: "));
    assert!(email.body.contains("\nОтписаться: "));
    assert!(email.html.contains(">Открыть на сайте UNA</a>"));

    // Several at once are gathered into one sentence, which reads right
    // for any number of them.
    sqlx::query("UPDATE notifications SET read_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    for name in ["cyd", "dee", "eve"] {
        let fan = app.member(name).await;
        follow(&app, &fan, &anna).await;
    }
    hold_over(&app).await;
    let got = inbox(&app, "anna").await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(
        got[1].subject,
        "eve и ещё 2 человека теперь в ваших подписчиках"
    );

    // Bob, whose language is English, is written to in English.
    follow(&app, &anna, &bob).await;
    hold_over(&app).await;
    let got = inbox(&app, "bob").await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].subject, "anna started following you");
}

/// The codes a settings group's `validate` sends at a field have words
/// (`problem.<code>`, English here and Russian by the test above), so
/// Studio's settings forms say what's wrong at the field rather than
/// quoting a code. It reads each `validate(&self)` in the crates and
/// modules: a lowercase literal followed by a message (`"invalid_id",
/// "1 to 64 …"`) is a code, unless the file names it as a field.
#[test]
fn settings_field_codes_are_worded() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut english = std::collections::BTreeSet::new();
    let mut sources = Vec::new();
    for top in ["crates", "modules"] {
        for entry in std::fs::read_dir(root.join(top)).unwrap() {
            let dir = entry.unwrap().path();
            if let Ok(text) = std::fs::read_to_string(dir.join("i18n/en.json")) {
                let catalog: BTreeMap<String, serde_json::Value> =
                    serde_json::from_str(&text).unwrap();
                english.extend(catalog.into_keys());
            }
            rust_files(&dir.join("src"), &mut sources);
        }
    }
    let mut codes = BTreeMap::<String, String>::new();
    for path in &sources {
        let text = std::fs::read_to_string(path).unwrap();
        if !text.contains("SettingsGroup for") {
            continue;
        }
        let fields: Vec<&str> = text
            .split("pub ")
            .skip(1)
            .filter_map(|rest| rest.split_once(':').map(|(name, _)| name))
            .filter(|name| name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .collect();
        for body in validate_bodies(&text) {
            for code in codes_in(body) {
                if !fields.contains(&code) {
                    codes
                        .entry(code.to_owned())
                        .or_insert_with(|| path.display().to_string());
                }
            }
        }
    }
    assert!(
        codes.contains_key("out_of_range") && codes.contains_key("invalid_redirect_uri"),
        "{codes:?}"
    );
    let unworded: Vec<String> = codes
        .iter()
        .filter(|(code, _)| !english.contains(&format!("problem.{code}")))
        .map(|(code, at)| format!("{code} ({at})"))
        .collect();
    assert!(
        unworded.is_empty(),
        "field codes settings groups send without problem.<code> in any en.json: {unworded:#?}"
    );
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The bodies of every `fn validate(&self)` in a file, by matching braces.
fn validate_bodies(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices("fn validate(&self)") {
        let Some(open) = text[at..].find('{').map(|i| at + i + 1) else {
            continue;
        };
        let mut depth = 1;
        for (i, c) in text[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                out.push(&text[open..open + i]);
                break;
            }
        }
    }
    out
}

/// Lowercase string literals followed by a comma and a message literal
/// that starts with a capital or a digit.
fn codes_in(body: &str) -> Vec<&str> {
    let literals: Vec<(usize, usize)> = {
        let mut spans = Vec::new();
        let mut start = None;
        let mut escaped = false;
        for (i, c) in body.char_indices() {
            match (start, c) {
                (Some(_), '\\') if !escaped => escaped = true,
                (Some(s), '"') if !escaped => {
                    spans.push((s, i));
                    start = None;
                }
                (None, '"') => start = Some(i + 1),
                _ => escaped = false,
            }
        }
        spans
    };
    literals
        .windows(2)
        .filter_map(|pair| {
            let (code, next) = (pair[0], pair[1]);
            let word = &body[code.0..code.1];
            let between = body[code.1 + 1..next.0 - 1].trim();
            let message = body[next.0..next.1].chars().next();
            let is_code = !word.is_empty()
                && word.starts_with(|c: char| c.is_ascii_lowercase())
                && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            (is_code
                && between == ","
                && message.is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
            .then_some(word)
        })
        .collect()
}
