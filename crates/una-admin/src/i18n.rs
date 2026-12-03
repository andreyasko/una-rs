//! The site's languages and its own wording (UNA's Polyglot): which
//! languages it serves, every message key with what each language says
//! for it, overrides of the built-in message catalogs per locale and key,
//! keys of the site's own under `custom.`, and a translator's file out
//! and in. Every server picks a change up from the database's
//! announcement, `GET /i18n/{locale}` answers with it, and emails are
//! written with it.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_kernel::i18n::{
    self, Direction, KeyFilter, KeyKind, KeyState, Language, LanguageChange, MessageKey,
    MessageSource, ModuleKeys, StoredMessage,
};
use una_kernel::{AppState, SettingsGroup, SiteSettings};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{NEEDS_ADMIN, audit_in, require_admin, require_admin_change};

const NEEDS_CONFIRMED_ADMIN: &str =
    "`permission_denied`, `two_factor_required` or `confirmation_required`.";

/// Most messages one translator's file may carry.
const MAX_IMPORT_ENTRIES: usize = 5_000;
/// Longest search text, in characters.
const MAX_SEARCH_CHARS: usize = 200;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_overrides))
        .routes(routes!(list_languages, add_language))
        .routes(routes!(order_languages))
        .routes(routes!(update_language, delete_language))
        .routes(routes!(list_keys))
        .routes(routes!(list_key_modules))
        .routes(routes!(export_messages))
        .routes(routes!(import_messages))
        .routes(routes!(delete_override_by_key))
        .routes(routes!(set_override, delete_override))
}

/// `site`'s settings as they may be stored, and the language the change
/// takes for the site, if it takes one. `SettingsGroup::validate` sees
/// only the value, so the settings route asks here.
///
/// A default language the request names is one whose row is switched on,
/// English without a row, or a built-in language without a row, which
/// becoming the default takes: the route writes its row, switched on,
/// with the setting. One whose row says off is refused, English too,
/// whatever the site would fall back to. The tag is written as it is
/// served.
///
/// A request that leaves `default_locale` out keeps the one stored: the
/// rest of the group may be saved without saying the language again, and
/// saving the site's name never turns the site to English.
pub(crate) fn check_site_settings(
    state: &AppState,
    key: &str,
    mut value: Value,
) -> Result<(Value, Option<Language>), Error> {
    if key != SiteSettings::KEY {
        return Ok((value, None));
    }
    let configured = match value.get("default_locale") {
        Some(Value::String(locale)) => i18n::normalize(locale),
        None => {
            let stored = state.settings().get::<SiteSettings>();
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "default_locale".into(),
                    Value::String(stored.default_locale.clone()),
                );
            }
            return Ok((value, None));
        }
        // Anything else is refused as malformed by the settings themselves.
        Some(_) => return Ok((value, None)),
    };
    let taken = match state.i18n().as_default(&configured) {
        Some(i18n::AsDefault::Served) => None,
        Some(i18n::AsDefault::Offered(language)) => Some(language),
        None => {
            return Err(Error::invalid(
                "default_locale",
                "locale_not_served",
                "The default language is one the site serves, or a built-in language it hasn't switched off (`GET /admin/i18n/languages`).",
            ));
        }
    };
    if let Some(object) = value.as_object_mut() {
        object.insert("default_locale".into(), Value::String(configured));
    }
    Ok((value, taken))
}

/// Gives a built-in language the site is taking its row, switched on, in
/// the caller's transaction, and records it.
pub(crate) async fn take_language(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: una_core::Id,
    ip: ClientIp,
    language: &Language,
) -> Result<(), Error> {
    let on = LanguageChange {
        enabled: Some(true),
        ..LanguageChange::default()
    };
    i18n::save_language(conn, language, &on).await?;
    audit_in(
        conn,
        state,
        account,
        ip,
        "i18n.language_update",
        &language.locale,
        json!({
            "locale": language.locale,
            "title": null,
            "direction": null,
            "enabled": true,
            "position": null,
        }),
    )
    .await
}

/// One of the site's languages, as an admin manages it.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLanguage {
    /// Lower case: `pt-br`.
    pub locale: String,
    /// The language's own name, as its speakers write it.
    pub title: String,
    pub direction: Direction,
    /// Whether the site serves it. A language switched off keeps its
    /// messages and can still be worded, to be ready before it goes
    /// public; nobody is shown it or written to in it meanwhile: members
    /// who chose it are worded in the site's default language, and their
    /// choice answers again once it is switched on. A built-in language
    /// other than English starts `false`: the server ships its catalog,
    /// and the site serves it once it is switched on here
    /// (`PATCH` with `enabled: true`) or made the default language.
    pub enabled: bool,
    /// Languages are listed by this, then by locale. A built-in language
    /// the site hasn't taken has the place after the site's last.
    pub position: i32,
    /// Whether a catalog built into the server has it. Such a language
    /// is always listed, and can be switched on and off but not deleted.
    pub builtin: bool,
    /// Whether the site has taken the language up: it serves it, or has
    /// decided about it (switched it off, renamed it). `false` only for a
    /// built-in language the site is offered and hasn't touched: it is
    /// listed after the others, `PUT /admin/i18n/languages/order` gives
    /// it no place, and the site's profile fields aren't labelled in it.
    /// Switching it on, changing its name or direction, switching it off
    /// or making it the default language takes it.
    pub taken: bool,
    /// Whether it is the site's default language.
    pub default: bool,
    /// How many of the `total` built-in English keys this language words
    /// itself, in its built-in catalog or by the site's own wording.
    pub translated: usize,
    pub total: usize,
    /// The forms a plural written in this language has, of `zero`, `one`,
    /// `two`, `few`, `many`, `other` and in that order: the categories
    /// the server's plural rules give the whole numbers 0 to 200 and a
    /// million in it, and `other`, which every plural has. `["one",
    /// "few", "many", "other"]` for Russian; `["other"]` alone for a
    /// language that has one form, or whose rules the server lacks. The
    /// server words emails and pushes by these, so a translator's tool
    /// offers them rather than its own runtime's, which can differ.
    pub plural_forms: Vec<String>,
}

impl AdminLanguage {
    fn of(state: &AppState, language: Language, default: &str) -> Self {
        let (translated, total) = state.i18n().coverage(&language.locale);
        let plural_forms = state.i18n().plural_forms(&language.locale);
        Self {
            plural_forms: plural_forms.into_iter().map(str::to_owned).collect(),
            default: language.locale == default,
            taken: language.adopted(),
            locale: language.locale,
            title: language.title,
            direction: language.direction,
            enabled: language.enabled,
            position: language.position,
            builtin: language.builtin,
            translated,
            total,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLanguages {
    /// The site's default language, always one it serves:
    /// `configured_default` when the site serves that, else `en`, else
    /// the first language it serves.
    pub default: String,
    /// `site.default_locale` as the settings have it. It differs from
    /// `default` when the site doesn't serve it.
    pub configured_default: String,
    /// Every language the site knows, served or not: the built-in ones,
    /// switched on or not, and at most 50 besides.
    pub languages: Vec<AdminLanguage>,
}

fn site_default(state: &AppState) -> String {
    state.site_locale()
}

/// The site's languages: those built into the server and those the site
/// added, with how much of the catalogs each words. A built-in language
/// the site hasn't switched on is listed with `enabled: false`.
#[utoipa::path(
    get, path = "/admin/i18n/languages", tag = "admin", operation_id = "listAdminLanguages", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    responses(
        (status = 200, body = AdminLanguages),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_languages(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<AdminLanguages>> {
    require_admin(&state, &viewer, crate::permissions::APPEARANCE).await?;
    Ok(Json(admin_languages(&state, state.languages())))
}

/// `languages`, in their order, as the admin list answers them.
fn admin_languages(state: &AppState, languages: Vec<Language>) -> AdminLanguages {
    let default = site_default(state);
    AdminLanguages {
        configured_default: state
            .settings()
            .get::<SiteSettings>()
            .default_locale
            .clone(),
        languages: languages
            .into_iter()
            .map(|l| AdminLanguage::of(state, l, &default))
            .collect(),
        default,
    }
}

/// A language's title as it is stored (`i18n::check_title`).
fn check_title(checks: &mut Checks, title: &str) -> Option<String> {
    let checked = i18n::check_title(title);
    checks.fail_if(
        checked.is_none(),
        "title",
        "invalid_length",
        "The language's own name: 1 to 60 characters, none of them a control or a format character.",
    );
    checked
}

/// This server answers with a change to the languages at once. The others
/// hear of it from the table's trigger, and so does this one: a re-read
/// that fails here is only logged.
pub(crate) async fn reread_languages(state: &AppState) {
    if let Err(e) = state.i18n().reload_languages(state.db()).await {
        tracing::warn!(error = %e, "failed to re-read the languages after changing them");
    }
}

/// The same for one message this server just wrote or removed: its next
/// answer (the keys, a catalog, a count) has the change, whenever the
/// announcement arrives.
async fn reread_message(state: &AppState, locale: &str, key: &str) {
    if let Err(e) = state.i18n().reload_one(state.db(), locale, key).await {
        tracing::warn!(error = %e, "failed to re-read a message after changing it");
    }
}

/// And for a translator's file, which may have changed any of them.
async fn reread_messages(state: &AppState) {
    if let Err(e) = state.i18n().reload_all(state.db()).await {
        tracing::warn!(error = %e, "failed to re-read the messages after storing a file");
    }
}

/// One change to the languages at a time, until the caller's transaction
/// ends: a count or a list read under it holds.
async fn hold_languages(conn: &mut sqlx::PgConnection) -> Result<(), Error> {
    sqlx::query_scalar!(
        r#"SELECT true AS "locked!" FROM pg_advisory_xact_lock(hashtextextended('i18n_languages', 0))"#,
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

/// Refuses one more language than a site may add. Rows of built-in
/// languages (renamed, moved, switched off) aren't ones it added.
async fn room_for_a_language(state: &AppState, conn: &mut sqlx::PgConnection) -> Result<(), Error> {
    hold_languages(conn).await?;
    let builtin: Vec<String> = state
        .languages()
        .iter()
        .filter(|l| l.builtin)
        .map(|l| l.locale.clone())
        .collect();
    let added = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM i18n_languages WHERE locale <> ALL($1)"#,
        &builtin,
    )
    .fetch_one(conn)
    .await?;
    if added >= i18n::MAX_LANGUAGES {
        return Err(Error::conflict("language_limit"));
    }
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewLanguage {
    /// BCP 47 language tag, for example `ru` or `pt-BR`.
    #[schema(example = "pt-BR")]
    pub locale: String,
    /// The language's own name, 1 to 60 characters; absent takes the name
    /// the server knows the language by, else the tag.
    pub title: Option<String>,
    /// Absent is the direction the language is written in.
    pub direction: Option<Direction>,
    /// Whether the site serves it at once; absent is `true`. Add it
    /// switched off to word it first.
    pub enabled: Option<bool>,
}

/// A new language that has passed its own rules: its tag normalized and
/// its name settled.
pub struct CheckedLanguage {
    request: NewLanguage,
    locale: String,
    title: String,
}

impl Validate for NewLanguage {
    type Checked = CheckedLanguage;

    fn validate(self) -> std::result::Result<CheckedLanguage, Vec<FieldError>> {
        let mut checks = Checks::default();
        let locale = i18n::normalize(&self.locale);
        let well_formed = i18n::well_formed_locale(&locale);
        checks.fail_if(
            !well_formed,
            "locale",
            "invalid_locale",
            "A BCP 47 language tag, for example `en` or `pt-BR`.",
        );
        let title = match self.title.as_deref() {
            Some(title) => check_title(&mut checks, title),
            None => well_formed.then(|| i18n::default_title(&locale)),
        };
        let title = checks.finish_taken(title)?;
        Ok(CheckedLanguage {
            request: self,
            locale,
            title,
        })
    }
}

/// Adds a language no built-in catalog has. Unless added switched off,
/// the site serves it at once, with the fallbacks' messages until it is
/// worded (`/admin/i18n/keys`, or a translator's file). A site adds at
/// most 50 to the built-in ones. A language the server ships a catalog
/// for is the site's already (`language_exists`): it is switched on with
/// `PATCH /admin/i18n/languages/{locale}`.
#[utoipa::path(
    post, path = "/admin/i18n/languages", tag = "admin", operation_id = "addLanguage", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    request_body = NewLanguage,
    responses(
        (status = 201, body = AdminLanguage),
        (status = 403, description = NEEDS_CONFIRMED_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`language_exists`: the site has that language, built in or added. `language_limit`: it has added 50 already.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the tag is malformed (`invalid_locale`), or the title is empty, too long or has a control or format character.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn add_language(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedLanguage {
        request,
        locale,
        title,
    }): Valid<NewLanguage>,
) -> ApiResult<(StatusCode, Json<AdminLanguage>)> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let languages = state.languages();
    if languages.iter().any(|l| l.locale == locale) {
        return Err(Error::conflict("language_exists").into());
    }
    let language = Language {
        direction: request
            .direction
            .unwrap_or_else(|| i18n::default_direction(&locale)),
        title,
        enabled: request.enabled.unwrap_or(true),
        // After the site's others; a built-in language it hasn't taken
        // is listed after them all, whatever comes.
        position: languages
            .iter()
            .filter(|l| l.adopted())
            .map(|l| l.position)
            .max()
            .map_or(0, |last| (last + 1).min(i18n::MAX_POSITION)),
        builtin: false,
        stored: true,
        locale,
    };
    let mut tx = state.db().rw().begin().await?;
    room_for_a_language(&state, &mut tx).await?;
    i18n::add_language(&mut tx, &language)
        .await
        .map_err(|e| Error::taken(e, "language_exists"))?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "i18n.language_add",
        &language.locale,
        json!({
            "locale": language.locale,
            "title": language.title,
            "direction": language.direction,
            "enabled": language.enabled,
        }),
    )
    .await?;
    tx.commit().await?;
    reread_languages(&state).await;
    let default = site_default(&state);
    Ok((
        StatusCode::CREATED,
        Json(AdminLanguage::of(&state, language, &default)),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LanguageOrder {
    /// Every language the site has taken up, served or switched off, once
    /// each, in the order they are to be listed in. A built-in language
    /// the site hasn't taken (no row; `enabled: false`) may be named too,
    /// anywhere, or left out: it has no place to change.
    pub locales: Vec<String>,
}

/// Puts the site's languages in order, all at once: each gets its place
/// in `locales` as its `position`. The list names every language the
/// site has taken up exactly once, so that no change made meanwhile is
/// lost in it. The default language is still listed first for members,
/// wherever it is here. A built-in language the site hasn't taken stays
/// after them all and isn't taken by being named: ordering the list
/// never switches a language on or off, nor decides about one.
#[utoipa::path(
    put, path = "/admin/i18n/languages/order", tag = "admin", operation_id = "orderLanguages", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    request_body = LanguageOrder,
    responses(
        (status = 200, body = AdminLanguages),
        (status = 403, description = NEEDS_CONFIRMED_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: under `locales.<n>`, a tag that isn't one (`invalid_locale`), isn't a language of the site's (`unserved_locale`) or is named twice (`duplicate`); under `locales`, a language the list leaves out (`incomplete`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn order_languages(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<LanguageOrder>,
) -> ApiResult<Json<AdminLanguages>> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let known = state.languages();
    let mut errors = Vec::new();
    // The site's languages in the order asked, and every tag named.
    let mut ordered: Vec<Language> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    // No more names than there are languages are looked at.
    for (n, locale) in request.locales.iter().take(known.len() + 1).enumerate() {
        let at = format!("locales.{n}");
        let normalized = i18n::normalize(locale);
        if !i18n::well_formed_locale(&normalized) {
            errors.push(FieldError::new(
                at,
                "invalid_locale",
                "A BCP 47 language tag, for example `en` or `pt-BR`.",
            ));
        } else if named.contains(&normalized) {
            errors.push(FieldError::new(at, "duplicate", "Name each language once."));
        } else if let Some(language) = known.iter().find(|l| l.locale == normalized) {
            named.push(normalized);
            // An offered language gets no place and no row: placing the
            // others isn't deciding about it.
            if language.adopted() {
                ordered.push(Language {
                    position: ordered.len() as i32,
                    stored: true,
                    ..language.clone()
                });
            }
        } else {
            errors.push(FieldError::new(
                at,
                "unserved_locale",
                "The site has no such language.",
            ));
        }
    }
    let incomplete = |missing: &str| {
        FieldError::new(
            "locales",
            "incomplete",
            format!("Name every language of the site's: `{missing}` is missing."),
        )
    };
    if let Some(missing) = known
        .iter()
        .filter(|l| l.adopted())
        .find(|l| !ordered.iter().any(|o| o.locale == l.locale))
    {
        errors.push(incomplete(&missing.locale));
    }
    if !errors.is_empty() {
        return Err(Error::Invalid(errors).into());
    }
    let mut tx = state.db().rw().begin().await?;
    // A language added since this server last heard is one the list
    // leaves out as well.
    hold_languages(&mut tx).await?;
    let stored = sqlx::query_scalar!("SELECT locale FROM i18n_languages")
        .fetch_all(&mut *tx)
        .await?;
    if let Some(missing) = stored
        .iter()
        .find(|locale| !ordered.iter().any(|o| o.locale == **locale))
    {
        return Err(Error::Invalid(vec![incomplete(missing)]).into());
    }
    i18n::order_languages(&mut tx, &ordered).await?;
    let locales: Vec<&str> = ordered.iter().map(|l| l.locale.as_str()).collect();
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "i18n.language_order",
        "languages",
        json!({ "locales": locales }),
    )
    .await?;
    tx.commit().await?;
    reread_languages(&state).await;
    // The offered ones after them, as they are listed.
    let after = (ordered.len() as i32).min(i18n::MAX_POSITION);
    let offered: Vec<Language> = known
        .iter()
        .filter(|l| !l.adopted())
        .map(|l| Language {
            position: after,
            ..l.clone()
        })
        .collect();
    ordered.extend(offered);
    Ok(Json(admin_languages(&state, ordered)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LanguageUpdate {
    /// The language's own name, 1 to 60 characters.
    pub title: Option<String>,
    pub direction: Option<Direction>,
    /// Whether the site serves it. The default language stays on, and so
    /// the last one served does: a site always serves a language.
    pub enabled: Option<bool>,
    /// 0 to 10000.
    pub position: Option<i32>,
}

/// The change, its name checked.
impl Validate for LanguageUpdate {
    type Checked = LanguageChange;

    fn validate(self) -> std::result::Result<LanguageChange, Vec<FieldError>> {
        let mut checks = Checks::default();
        let title = self
            .title
            .as_deref()
            .map(|title| check_title(&mut checks, title));
        checks.fail_if(
            self.position
                .is_some_and(|p| !(0..=i18n::MAX_POSITION).contains(&p)),
            "position",
            "out_of_range",
            "0 to 10000.",
        );
        checks.finish(LanguageChange {
            title: title.flatten(),
            direction: self.direction,
            enabled: self.enabled,
            position: self.position,
        })
    }
}

/// Changes a language: its name, direction, place in the list, or whether
/// the site serves it. Absent fields stay as they are. A built-in language
/// can be changed too, and this is how the site takes one other than
/// English: `enabled: true` serves it with the catalog the server ships,
/// and a change of its name or direction, or `enabled: false`, takes it
/// switched off, to label the site's profile fields in it before it goes
/// public. A `position` alone doesn't take it: until it is taken it is
/// listed after the site's languages. English switched off still answers
/// as the last fallback where a language has no words of its own, and can
/// still be worded.
#[utoipa::path(
    patch, path = "/admin/i18n/languages/{locale}", tag = "admin", operation_id = "updateLanguage", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(("locale" = String, Path, description = "One of the site's languages.")),
    request_body = LanguageUpdate,
    responses(
        (status = 200, body = AdminLanguage),
        (status = 403, description = NEEDS_CONFIRMED_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such language.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`language_is_default`: the site's default language can't be switched off, nor the only one it serves; choose another default first.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_language(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(locale): Path<String>,
    Valid(change): Valid<LanguageUpdate>,
) -> ApiResult<Json<AdminLanguage>> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let language = state
        .language(&locale)
        .ok_or(Error::not_found("language"))?;
    let default = site_default(&state);
    // The default is always served, so the last language served is it:
    // either way the site would be left serving nothing it says it does.
    let last_served =
        language.enabled && state.languages().iter().filter(|l| l.enabled).count() == 1;
    if change.enabled == Some(false) && (language.locale == default || last_served) {
        return Err(Error::conflict("language_is_default").into());
    }
    // A built-in language the site hasn't taken has no place to move
    // from: it is listed after the site's own until it is taken, and a
    // place alone doesn't take it.
    let no_place = !language.adopted() && change.enabled != Some(true);
    if change.title.is_none()
        && change.direction.is_none()
        && change.enabled.is_none()
        && (change.position.is_none() || no_place)
    {
        // Nothing to change: no row is made for it.
        return Ok(Json(AdminLanguage::of(&state, language, &default)));
    }
    // A row for a built-in language isn't a language the site added: the
    // bound on those doesn't apply to it.
    let mut tx = state.db().rw().begin().await?;
    i18n::save_language(&mut tx, &language, &change).await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "i18n.language_update",
        &language.locale,
        json!({
            "locale": language.locale,
            "title": change.title,
            "direction": change.direction,
            "enabled": change.enabled,
            "position": change.position,
        }),
    )
    .await?;
    tx.commit().await?;
    reread_languages(&state).await;
    let saved = Language {
        title: change.title.unwrap_or(language.title),
        direction: change.direction.unwrap_or(language.direction),
        enabled: change.enabled.unwrap_or(language.enabled),
        position: change.position.unwrap_or(language.position),
        stored: true,
        ..language
    };
    Ok(Json(AdminLanguage::of(&state, saved, &default)))
}

/// Deletes a language the site added, with every message stored for it:
/// its wording of the catalogs, its custom keys and its labels of profile
/// fields, and those of its regions that aren't languages themselves.
/// Members who chose it keep their choice and are worded in the site's
/// default language. A built-in language is switched off instead.
#[utoipa::path(
    delete, path = "/admin/i18n/languages/{locale}", tag = "admin", operation_id = "deleteLanguage", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(("locale" = String, Path, description = "One of the site's languages.")),
    responses(
        (status = 204),
        (status = 403, description = NEEDS_CONFIRMED_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The site has no such language.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`language_builtin`: a catalog built into the server has it; switch it off instead. `language_is_default`: it is the site's default language.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_language(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(locale): Path<String>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let language = state
        .language(&locale)
        .ok_or(Error::not_found("language"))?;
    if language.builtin {
        return Err(Error::conflict("language_builtin").into());
    }
    if language.locale == site_default(&state) {
        return Err(Error::conflict("language_is_default").into());
    }
    let known: Vec<String> = state.languages().iter().map(|l| l.locale.clone()).collect();
    let mut tx = state.db().rw().begin().await?;
    let (removed, messages) = i18n::remove_language(&mut tx, &language.locale, &known).await?;
    if removed {
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "i18n.language_delete",
            &language.locale,
            json!({ "locale": language.locale, "messages": messages }),
        )
        .await?;
    }
    tx.commit().await?;
    reread_languages(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KeysQuery {
    /// The language whose messages are listed: exactly one of the site's
    /// languages, served or not. Needed unless `state` is `orphaned`,
    /// which without it lists the orphans of every locale, and with it
    /// those of any locale, a language of the site's or not.
    pub locale: Option<String>,
    /// Part of the key, of the English message or of this language's
    /// own, whatever its case. At most 200 characters.
    pub q: Option<String>,
    /// Only keys this module's catalog declares (`GET
    /// /admin/i18n/modules`) or words as labels; `custom` for the site's
    /// own.
    pub module: Option<String>,
    /// `missing` is the translator's worklist; `orphaned` is what to
    /// clean up; absent is `all`.
    #[param(inline)]
    pub state: Option<KeyState>,
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// A well-formed language tag, normalized.
fn well_formed(locale: &str) -> Result<String, Error> {
    let normalized = i18n::normalize(locale);
    if i18n::well_formed_locale(&normalized) {
        Ok(normalized)
    } else {
        Err(Error::invalid(
            "locale",
            "invalid_locale",
            "A BCP 47 language tag, for example `en` or `pt-BR`.",
        ))
    }
}

/// A language's tag as the key routes take it: exactly one of the site's
/// languages, whether it is served or not.
fn listed_locale(state: &AppState, locale: &str) -> Result<String, Error> {
    state
        .i18n()
        .check_locale(locale)
        .map_err(|e| Error::Invalid(vec![e]))
}

/// Where a page of keys ends: its last locale and key.
#[derive(Debug, Serialize, Deserialize)]
struct KeyCursor(String, String);

/// Every message key, by key, with what one language says for it: the
/// built-in English message, the language's own built-in one, and the
/// site's wording. Search it, narrow it to a module, or to what's left to
/// translate. Keys of the site's own are under `custom.`; set one with
/// `PUT /admin/i18n/{locale}/{key}`. A stored message that names an
/// argument its key doesn't take is `stale`.
///
/// `state=orphaned` lists the stored messages nothing answers with: a key
/// that is neither built in, nor custom, nor a module's label (a release
/// renamed it), or a locale that isn't one of the site's languages. They
/// are in no catalog; `DELETE /admin/i18n/{locale}/{key}` removes one.
/// Without `locale` it lists them for every locale, by locale and key.
#[utoipa::path(
    get, path = "/admin/i18n/keys", tag = "admin", operation_id = "listMessageKeys", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(KeysQuery),
    responses(
        (status = 200, body = Page<MessageKey>),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `locale` is missing (`required`) or the site has no such language (`unserved_locale`), or the search text is too long.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_keys(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<KeysQuery>,
) -> ApiResult<Json<Page<MessageKey>>> {
    require_admin(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let wanted = query.state.unwrap_or_default();
    let locale = match (query.locale.as_deref(), wanted) {
        // Orphans are of any locale, known or not.
        (Some(locale), KeyState::Orphaned) => Some(well_formed(locale)?),
        (Some(locale), _) => Some(listed_locale(&state, locale)?),
        (None, KeyState::Orphaned) => None,
        (None, _) => {
            return Err(Error::invalid(
                "locale",
                "required",
                "The language whose messages to list.",
            )
            .into());
        }
    };
    if query
        .q
        .as_deref()
        .is_some_and(|q| q.chars().count() > MAX_SEARCH_CHARS)
    {
        return Err(Error::invalid("q", "too_long", "At most 200 characters.").into());
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after = request.after::<KeyCursor>()?;
    let limit = request.fetch_limit() as usize;
    // From the catalogs and the overrides this server keeps: no query.
    let keys = match &locale {
        Some(locale) => state.i18n().keys(
            locale,
            &KeyFilter {
                q: query.q.as_deref(),
                module: query.module.as_deref(),
                state: wanted,
                after: after.as_ref().map(|c| c.1.as_str()),
                limit,
            },
        ),
        None => state
            .i18n()
            .orphans(after.as_ref().map(|c| (c.0.as_str(), c.1.as_str())), limit),
    };
    Ok(Json(Page::from_overfetch(
        keys,
        request.limit(),
        |k: &MessageKey| KeyCursor(k.locale.clone(), k.key.clone()),
    )))
}

/// The modules whose catalogs declare message keys, each with how many,
/// for narrowing `GET /admin/i18n/keys`; and `custom` with the site's own
/// keys once it has any.
#[utoipa::path(
    get, path = "/admin/i18n/modules", tag = "admin", operation_id = "listMessageKeyModules", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    responses(
        (status = 200, body = Vec<ModuleKeys>),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_key_modules(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ModuleKeys>>> {
    require_admin(&state, &viewer, crate::permissions::APPEARANCE).await?;
    Ok(Json(state.i18n().key_modules()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    /// Instead of the language's messages, the keys it lacks, each with
    /// the text to translate: the English message, or for a custom key
    /// English doesn't word, the default language's. A file to translate
    /// and send back.
    pub missing: Option<bool>,
}

/// A language's own messages as one flat object of key to message, for a
/// translator: what its built-in catalog and the site's wording say for
/// the built-in and custom keys, without fallbacks, so a key it doesn't
/// word is left out. `PUT /admin/i18n/languages/{locale}/import` takes
/// the same shape back.
#[utoipa::path(
    get, path = "/admin/i18n/languages/{locale}/export", tag = "admin", operation_id = "exportMessages", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(
        ("locale" = String, Path, description = "Exactly one of the site's languages, served or not."),
        ExportQuery,
    ),
    responses(
        (status = 200, body = BTreeMap<String, String>),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the site has no such language (`unserved_locale`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn export_messages(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(locale): Path<String>,
    Query(query): Query<ExportQuery>,
) -> ApiResult<Json<BTreeMap<String, String>>> {
    require_admin(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let locale = listed_locale(&state, &locale)?;
    Ok(Json(state.i18n().export(
        &locale,
        query.missing.unwrap_or(false),
        &state.site_locale(),
    )))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportedMessages {
    /// Messages stored: new ones and ones that now say something else.
    pub set: u64,
    /// The site's wording removed where the file says what the built-in
    /// message says.
    pub removed: u64,
    /// Entries that changed nothing.
    pub unchanged: u64,
}

/// A translator's file: messages by key. The document describes it as
/// the map it is.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct MessageFile(BTreeMap<String, String>);

/// The entries, at most 5000 of them.
impl Validate for MessageFile {
    type Checked = BTreeMap<String, String>;

    fn validate(self) -> std::result::Result<BTreeMap<String, String>, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.0.len() > MAX_IMPORT_ENTRIES,
            "messages",
            "too_many_entries",
            "At most 5000 messages in one file.",
        );
        checks.finish(self.0)
    }
}

/// Stores a translator's file: a flat object of key to message for one
/// language, at most 5000 entries, each checked as `PUT
/// /admin/i18n/{locale}/{key}` checks one. All of it or none: if any entry
/// is refused, nothing is stored and the answer lists each refused key
/// under `errors`, the key as `field`. An entry that says what the
/// language's built-in message says is not stored, and removes the site's
/// wording of that key. Keys the file doesn't name stay as they are. The
/// language needn't be served yet.
#[utoipa::path(
    put, path = "/admin/i18n/languages/{locale}/import", tag = "admin", operation_id = "importMessages", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(("locale" = String, Path, description = "Exactly one of the site's languages, served or not.")),
    request_body = BTreeMap<String, String>,
    responses(
        (status = 200, body = ImportedMessages),
        (status = 403, description = NEEDS_CONFIRMED_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the site has no such language (`unserved_locale`), there are more than 5000 entries (`too_many_entries`), the file would give the language more than 2000 custom keys (`too_many`, under `custom`), or entries are refused, each under its key with the code a single message would get (`unknown_key`, `invalid_key`, `required`, `too_long`, `invalid_characters`, `invalid_placeholder`, `invalid_plural`, `unknown_argument`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn import_messages(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(locale): Path<String>,
    Valid(entries): Valid<MessageFile>,
) -> ApiResult<Json<ImportedMessages>> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let locale = state
        .i18n()
        .check_locale(&locale)
        .map_err(|e| Error::Invalid(vec![e]))?;
    let checked = state
        .i18n()
        .check_import(&locale, &entries)
        .map_err(Error::Invalid)?;
    let mut tx = state.db().rw().begin().await?;
    let outcome = i18n::import_messages(&mut tx, &locale, &checked, MessageSource::Admin).await?;
    let result = ImportedMessages {
        set: outcome.set,
        removed: outcome.removed,
        unchanged: (entries.len() as u64).saturating_sub(outcome.set + outcome.removed),
    };
    // What changed and how much, not the words; with the change or not
    // at all.
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "i18n.import",
        &locale,
        json!({
            "locale": locale,
            "entries": entries.len(),
            "set": result.set,
            "removed": result.removed,
            "unchanged": result.unchanged,
        }),
    )
    .await?;
    tx.commit().await?;
    if result.set + result.removed > 0 {
        reread_messages(&state).await;
    }
    Ok(Json(result))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageOverride {
    /// Lower case, as catalogs are looked up: `pt-br`.
    pub locale: String,
    pub key: String,
    /// What the site shows instead of the built-in message. Arguments are
    /// written `{name}`.
    pub message: String,
    /// What the key says without the override, fallbacks applied; `null`
    /// for a key no built-in catalog defines, as imported ones may be.
    pub builtin: Option<String>,
    pub source: MessageSource,
    pub updated_at: DateTime<Utc>,
}

impl MessageOverride {
    fn of(state: &AppState, stored: StoredMessage) -> Self {
        Self {
            builtin: state
                .i18n()
                .builtin_message(&stored.locale, &stored.key)
                .map(str::to_owned),
            locale: stored.locale,
            key: stored.key,
            message: stored.message,
            source: stored.source,
            updated_at: stored.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OverridesQuery {
    /// Only this locale's overrides.
    pub locale: Option<String>,
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

struct Row {
    locale: String,
    key: String,
    message: String,
    source: String,
    updated_at: DateTime<Utc>,
}

/// Where a page ends: its last locale and key.
#[derive(Debug, Serialize, Deserialize)]
struct Cursor(String, String);

/// The site's message overrides, by locale and then key.
#[utoipa::path(
    get, path = "/admin/i18n", tag = "admin", operation_id = "listMessageOverrides", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(OverridesQuery),
    responses(
        (status = 200, body = Page<MessageOverride>),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_overrides(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<OverridesQuery>,
) -> ApiResult<Json<Page<MessageOverride>>> {
    require_admin(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    // An empty pair sorts before every stored locale and key.
    let Cursor(after_locale, after_key) = request
        .after::<Cursor>()?
        .unwrap_or(Cursor(String::new(), String::new()));
    let db = state.db().ro();
    // Both walk the primary key from the cursor.
    let rows = match query.locale.as_deref().map(i18n::normalize) {
        Some(locale) => {
            sqlx::query_as!(
                Row,
                r#"SELECT locale, key, message, source, updated_at FROM i18n_messages
               WHERE locale = $1 AND (locale, key) > ($2, $3)
               ORDER BY locale, key LIMIT $4"#,
                locale,
                after_locale,
                after_key,
                request.fetch_limit(),
            )
            .fetch_all(db)
            .await
        }
        None => {
            sqlx::query_as!(
                Row,
                r#"SELECT locale, key, message, source, updated_at FROM i18n_messages
               WHERE (locale, key) > ($1, $2)
               ORDER BY locale, key LIMIT $3"#,
                after_locale,
                after_key,
                request.fetch_limit(),
            )
            .fetch_all(db)
            .await
        }
    }?;
    let items = rows
        .into_iter()
        .map(|r| {
            MessageOverride::of(
                &state,
                StoredMessage {
                    locale: r.locale,
                    key: r.key,
                    message: r.message,
                    source: MessageSource::from_column(&r.source),
                    updated_at: r.updated_at,
                },
            )
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |o: &MessageOverride| Cursor(o.locale.clone(), o.key.clone()),
    )))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetMessageRequest {
    /// 1 to 10000 characters of plain text. Arguments are written
    /// `{name}` and may be only those the built-in message takes; words
    /// that follow a number are written `{name, plural, one {…} other
    /// {…}}` on one of those arguments, with the forms the language has
    /// and always `other`; a literal brace is `{{`. No control characters
    /// but line breaks and tabs.
    pub message: String,
}

/// Sets the site's wording for one message in one locale. The locale is
/// exactly one of the site's languages, served or not: a language is
/// worded before it is switched on, and English even while it is off. The
/// key is one a built-in catalog defines, or one of the site's own: any
/// name under `custom.`, for the titles and labels of the pages, menus
/// and blocks a site composes (their `title_key` and `label_key`); a
/// custom message takes no arguments, and a locale has at most 2000 of
/// them. Every server shows it once the change reaches it, a moment
/// later.
///
/// A message that says what the locale's own built-in message says is
/// not stored, as a translator's file isn't for it: the site's wording
/// of the key, if any, is removed, and the answer is `204`.
#[utoipa::path(
    put, path = "/admin/i18n/{locale}/{key}", tag = "admin", operation_id = "setMessageOverride", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(
        ("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`."),
        ("key" = String, Path, description = "The message key, for example `identity.email.verify.subject`."),
    ),
    request_body = SetMessageRequest,
    responses(
        (status = 200, body = MessageOverride),
        (status = 204, description = "The message is the locale's built-in one: nothing is stored, and the site's wording of the key is removed."),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the locale isn't exactly one of the site's languages (`unserved_locale`; a region of one isn't), no catalog defines the key and it isn't a custom one (`unknown_key`, which a module's label and an orphan get too; `invalid_key` for a malformed custom key; `too_many` custom keys), or the message is empty, too long, has a control character (`invalid_characters`), a broken placeholder (`invalid_placeholder`), a malformed plural (`invalid_plural`, its message says what is wrong) or names an argument the message doesn't take (`unknown_argument`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_override(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((locale, key)): Path<(String, String)>,
    Json(request): Json<SetMessageRequest>,
) -> ApiResult<Response> {
    let account = require_admin_change(&state, &viewer, crate::permissions::APPEARANCE).await?;
    let locale = state
        .i18n()
        .check_override(&locale, &key, &request.message)
        .map_err(Error::Invalid)?;
    // What the locale's built-in message says needs no override.
    if state.i18n().own_builtin_message(&locale, &key) == Some(request.message.as_str()) {
        remove_override(&state, account, ip, &locale, &key).await?;
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    if i18n::is_custom_key(&key)
        && !state.i18n().has_override(&locale, &key)
        && state.i18n().custom_keys(&locale) >= i18n::MAX_CUSTOM_KEYS
    {
        return Err(
            Error::invalid("key", "too_many", "A locale has at most 2000 custom keys.").into(),
        );
    }
    let mut tx = state.db().rw().begin().await?;
    let stored = i18n::set_message(
        &mut tx,
        &locale,
        &key,
        &request.message,
        MessageSource::Admin,
    )
    .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "i18n.set",
        &format!("{locale}:{key}"),
        json!({ "locale": locale, "key": key, "message": request.message }),
    )
    .await?;
    tx.commit().await?;
    reread_message(&state, &locale, &key).await;
    Ok(Json(MessageOverride::of(&state, stored)).into_response())
}

/// Removes one stored message and records it, when there was one.
async fn remove_override(
    state: &AppState,
    account: una_core::Id,
    ip: ClientIp,
    locale: &str,
    key: &str,
) -> Result<(), Error> {
    let mut tx = state.db().rw().begin().await?;
    let removed = i18n::remove_message(&mut tx, locale, key).await?;
    if removed {
        audit_in(
            &mut tx,
            state,
            account,
            ip,
            "i18n.delete",
            &format!("{locale}:{key}"),
            json!({ "locale": locale, "key": key }),
        )
        .await?;
    }
    tx.commit().await?;
    if removed {
        reread_message(state, locale, key).await;
    }
    Ok(())
}

/// Removes the site's wording for one message in one locale, so the
/// built-in message shows again; a custom key's message is gone.
/// Removing one that isn't there does nothing. An orphan (`GET
/// /admin/i18n/keys?state=orphaned`) is removed the same way, whatever
/// its locale; one whose key is `.` or `..` by `DELETE
/// /admin/i18n/{locale}?key=`. A label a module words in one of the site's languages (a
/// profile field's) is not: it is removed where it was made.
#[utoipa::path(
    delete, path = "/admin/i18n/{locale}/{key}", tag = "admin", operation_id = "deleteMessageOverride", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(
        ("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`."),
        ("key" = String, Path),
    ),
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the key is a label a module words through its own API (`unknown_key`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_override(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((locale, key)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    delete_message(&state, &viewer, ip, &locale, &key).await
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteKeyQuery {
    /// The message key.
    pub key: String,
}

/// `DELETE /admin/i18n/{locale}/{key}` with the key in the query, for a
/// key a URL's path can't carry: `.` and `..`, which a client or a proxy
/// resolves away before the request is sent. Only an orphan has such a
/// key; any other key works here too.
#[utoipa::path(
    delete, path = "/admin/i18n/{locale}", tag = "admin", operation_id = "deleteMessageOverrideByKey", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(
        ("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`."),
        DeleteKeyQuery,
    ),
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the key is a label a module words through its own API (`unknown_key`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_override_by_key(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(locale): Path<String>,
    Query(query): Query<DeleteKeyQuery>,
) -> ApiResult<StatusCode> {
    delete_message(&state, &viewer, ip, &locale, &query.key).await
}

async fn delete_message(
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    locale: &str,
    key: &str,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(state, viewer, crate::permissions::APPEARANCE).await?;
    let locale = i18n::normalize(locale);
    if matches!(state.i18n().key_kind(key), KeyKind::Label(_)) && state.i18n().knows(&locale) {
        return Err(Error::Invalid(vec![FieldError::new(
            "key",
            "unknown_key",
            "A module words that key through its own API; change it there.",
        )])
        .into());
    }
    remove_override(state, account, ip, &locale, key).await?;
    Ok(StatusCode::NO_CONTENT)
}
