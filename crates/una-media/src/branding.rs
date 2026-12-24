//! What brands the site, as UNA's Studio Designer sets it: the logo and the
//! mark (short logo), each for light and dark schemes, the app icon and the
//! default cover, plus the logo's alternative text and the installed app's
//! name and colours. Everyone reads it from `GET /branding`; NEO uses it
//! instead of its build-time files when an image is set.
//!
//! UNA stored the image ids in its options table and its own storages. Here
//! each image is an admin's upload claimed by a slot, so it no longer
//! expires, and it's served from the stable image route.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_admin::{NEEDS_ADMIN, audit_in, require_admin_change};
use una_core::{Error, FieldError, Id};
use una_identity::{ImagePath, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, SettingsGroup, SiteSettings};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// Where a branding image goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// The full logo, for light schemes.
    Logo,
    /// The full logo, for dark schemes.
    LogoDark,
    /// The mark (a square, short logo), for light schemes.
    Mark,
    MarkDark,
    /// The app icon, at least 512 pixels square.
    Icon,
    /// The cover profiles get until they choose their own.
    Cover,
}

impl Slot {
    fn as_str(self) -> &'static str {
        match self {
            Self::Logo => "logo",
            Self::LogoDark => "logo_dark",
            Self::Mark => "mark",
            Self::MarkDark => "mark_dark",
            Self::Icon => "icon",
            Self::Cover => "cover",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "logo" => Self::Logo,
            "logo_dark" => Self::LogoDark,
            "mark" => Self::Mark,
            "mark_dark" => Self::MarkDark,
            "icon" => Self::Icon,
            "cover" => Self::Cover,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct BrandingSettings {
    /// Read aloud for the logo; the site's name when empty.
    pub logo_alt: String,
    /// The installed app's name; the site's name when empty.
    pub app_name: String,
    /// Under the icon on a home screen (at most 12 characters); the app
    /// name when empty.
    pub app_short_name: String,
    /// Browser and system bars around the app, `#rrggbb`.
    pub theme_color: String,
    /// Behind the app while it starts, `#rrggbb`.
    pub background_color: String,
    /// Buttons and links in emails and in the web app, `#rrggbb`: the web
    /// app makes its accent's step scale from it (web/src/app/site.ts).
    pub accent_color: String,
}

impl Default for BrandingSettings {
    fn default() -> Self {
        Self {
            logo_alt: String::new(),
            app_name: String::new(),
            app_short_name: String::new(),
            // The page's background in light schemes, as UNA's and NEO's (zinc-100); the web app keeps
            // dark schemes' bars to their own background.
            theme_color: "#f4f4f5".into(),
            background_color: "#f4f4f5".into(),
            accent_color: una_mail::DEFAULT_ACCENT.into(),
        }
    }
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

impl SettingsGroup for BrandingSettings {
    const KEY: &'static str = "branding";
    /// Designer's, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.appearance");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        for (field, value) in [
            ("theme_color", &self.theme_color),
            ("background_color", &self.background_color),
            ("accent_color", &self.accent_color),
        ] {
            if !is_hex_color(value) {
                errors.push(FieldError::new(
                    field,
                    "invalid_color",
                    "A colour like #1a2b3c.",
                ));
            }
        }
        for (field, value, max) in [
            ("logo_alt", &self.logo_alt, 200),
            ("app_name", &self.app_name, 60),
            ("app_short_name", &self.app_short_name, 12),
        ] {
            if value.chars().count() > max {
                errors.push(FieldError::new(
                    field,
                    "too_long",
                    format!("At most {max} characters."),
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// The site's branding, for everyone.
#[derive(Debug, Serialize, ToSchema)]
pub struct Branding {
    pub name: String,
    /// Images that are set, by slot, as stable paths on this server.
    #[schema(value_type = BTreeMap<String, String>)]
    pub images: BTreeMap<Slot, ImagePath>,
    pub logo_alt: String,
    pub app_name: String,
    pub app_short_name: String,
    pub theme_color: String,
    pub background_color: String,
    /// Buttons and links in emails and in the web app.
    pub accent_color: String,
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_branding))
        .routes(routes!(set_image, clear_image))
}

async fn load(state: &AppState) -> una_core::Result<Branding> {
    let rows = sqlx::query!(r#"SELECT slot, media_id AS "media_id: Id" FROM site_images"#)
        .fetch_all(state.db().ro())
        .await?;
    let site = state.settings().get::<SiteSettings>();
    let settings = state.settings().get::<BrandingSettings>();
    let app_name = if settings.app_name.is_empty() {
        site.name.clone()
    } else {
        settings.app_name.clone()
    };
    Ok(Branding {
        name: site.name.clone(),
        images: rows
            .into_iter()
            .filter_map(|r| Some((Slot::parse(&r.slot)?, ImagePath(r.media_id))))
            .collect(),
        logo_alt: if settings.logo_alt.is_empty() {
            site.name.clone()
        } else {
            settings.logo_alt.clone()
        },
        app_short_name: if settings.app_short_name.is_empty() {
            app_name.chars().take(12).collect()
        } else {
            settings.app_short_name.clone()
        },
        app_name,
        theme_color: settings.theme_color.clone(),
        background_color: settings.background_color.clone(),
        accent_color: settings.accent_color.clone(),
    })
}

/// What emails are branded with: the site's name, its logo for light
/// backgrounds and its accent colour.
pub(crate) struct EmailBrand;

impl una_mail::BrandSource for EmailBrand {
    fn brand<'a>(
        &'a self,
        state: &'a AppState,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<una_mail::Brand>> {
        Box::pin(async move {
            let logo = sqlx::query_scalar!(
                r#"SELECT media_id AS "media_id: Id" FROM site_images WHERE slot = 'logo'"#
            )
            .fetch_optional(state.db().ro())
            .await?;
            let api = state.config().http.public_url.trim_end_matches('/');
            Ok(una_mail::Brand {
                name: state.settings().get::<SiteSettings>().name.clone(),
                logo_url: logo.map(|id| format!("{api}/api/v1/images/{id}")),
                accent: state
                    .settings()
                    .get::<BrandingSettings>()
                    .accent_color
                    .clone(),
            })
        })
    }
}

/// The site's name, logos, icon, cover and app colours.
#[utoipa::path(
    get, path = "/branding", tag = "media", operation_id = "getBranding", security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = Branding)),
)]
async fn get_branding(State(state): State<AppState>) -> ApiResult<Json<Branding>> {
    Ok(Json(load(&state).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BrandingImageRequest {
    /// An image the admin uploaded and hasn't attached to anything else.
    pub media_id: Id,
}

/// Puts an upload in a branding slot. The image that was there is let go
/// and expires like any unattached upload.
#[utoipa::path(
    put, path = "/admin/branding/{slot}", tag = "media", operation_id = "setBrandingImage", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(("slot" = String, Path, description = "`logo`, `logo_dark`, `mark`, `mark_dark`, `icon` or `cover`.")), request_body = BrandingImageRequest,
    responses(
        (status = 200, body = Branding),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown_media` or `not_an_image`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_image(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(slot): Path<Slot>,
    Json(request): Json<BrandingImageRequest>,
) -> ApiResult<Json<Branding>> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::APPEARANCE).await?;
    let mut tx = state.db().rw().begin().await?;
    let media = sqlx::query!(
        r#"SELECT kind::text AS "kind!", mime FROM media
           WHERE id = $1 AND account_id = $2 AND content_id IS NULL AND state <> 'failed' FOR UPDATE"#,
        request.media_id.get(),
        account.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::invalid("media_id", "unknown_media", "No such upload of yours."))?;
    if media.kind != "image" || media.mime == "image/svg+xml" {
        return Err(Error::invalid(
            "media_id",
            "not_an_image",
            "Upload a PNG, JPEG, GIF or WebP image.",
        )
        .into());
    }
    let previous = sqlx::query_scalar!(
        r#"SELECT media_id AS "media_id: Id" FROM site_images WHERE slot = $1 FOR UPDATE"#,
        slot.as_str(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE media SET expires_at = NULL WHERE id = $1",
        request.media_id.get()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO site_images (slot, media_id) VALUES ($1, $2)
         ON CONFLICT (slot) DO UPDATE SET media_id = EXCLUDED.media_id, updated_at = now()",
        slot.as_str(),
        request.media_id.get(),
    )
    .execute(&mut *tx)
    .await?;
    if let Some(old) = previous {
        release(&mut tx, old).await?;
    }
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "media.branding_set",
        slot.as_str(),
        json!({ "media_id": request.media_id }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(load(&state).await?))
}

/// Empties a branding slot; NEO falls back to its own file.
#[utoipa::path(
    delete, path = "/admin/branding/{slot}", tag = "media", operation_id = "clearBrandingImage", extensions(("x-una-permission" = json!(["studio.appearance"]))),
    params(("slot" = String, Path, description = "`logo`, `logo_dark`, `mark`, `mark_dark`, `icon` or `cover`.")),
    responses((status = 204), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn clear_image(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(slot): Path<Slot>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::APPEARANCE).await?;
    let mut tx = state.db().rw().begin().await?;
    let removed = sqlx::query_scalar!(
        r#"DELETE FROM site_images WHERE slot = $1 RETURNING media_id AS "media_id: Id""#,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(media) = removed {
        release(&mut tx, media).await?;
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "media.branding_cleared",
            slot.as_str(),
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets a picture go from where it was shown, to expire like any unattached
/// upload, unless a profile, a slot, a page or a section still shows it.
pub(crate) async fn release(conn: &mut PgConnection, media: Id) -> una_core::Result<()> {
    // Locked in a statement of its own: the next one then sees the place
    // that whoever held the row gave it, or took from it.
    sqlx::query_scalar!("SELECT id FROM media WHERE id = $1 FOR UPDATE", media.get())
        .fetch_optional(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE media SET expires_at = now() + interval '1 hour'
         WHERE id = $1 AND content_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM profiles WHERE avatar_media_id = $1)
           AND NOT EXISTS (SELECT 1 FROM profiles WHERE cover_media_id = $1)
           AND NOT EXISTS (SELECT 1 FROM site_images WHERE media_id = $1)
           AND NOT EXISTS (SELECT 1 FROM pages WHERE cover_media_id = $1)
           AND NOT EXISTS (SELECT 1 FROM page_sections WHERE cover_media_id = $1)",
        media.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}
