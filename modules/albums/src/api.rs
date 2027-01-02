use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use una_acl::Acl;
use una_content::html::{RichText, sanitize_within};
use una_content::{Audience, ContentState, NewContent, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_files::{AlbumPlacement, FileItem};
use una_identity::row_actions::lists;
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::view::{self, Album};
use crate::{AlbumsSettings, KIND, SPEC, permissions};

const MAX_TEXT: usize = 50_000;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_album))
        .routes(routes!(get_album, update_album, delete_album))
        .routes(routes!(add_items))
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAlbum {
    pub title: String,
    /// Rich text; sanitized to an allowlist of formatting tags.
    pub text_html: Option<String>,
    /// Uploaded images and videos, in order; each becomes a photo or a
    /// video in the album.
    #[serde(default)]
    pub media_ids: Vec<Id>,
    /// Absent: the author's default (`getContentDefaults`). With
    /// `context_id`, the group's visibility may narrow this to its
    /// members, and absent it is `public` there before it does. The
    /// album's media share it.
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to.
    #[serde(default)]
    pub selected_profiles: Vec<Id>,
    /// With the audience `selected`: roles whose holders see it
    /// (`listAudienceRoles`).
    #[serde(default)]
    pub selected_roles: Vec<String>,
    /// A group to post into; the author must be allowed to post there.
    pub context_id: Option<Id>,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub comments_enabled: bool,
}

/// Fields to change; omitted ones stay. A new audience applies to the
/// album's media too.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AlbumChanges {
    pub title: Option<String>,
    pub text_html: Option<String>,
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to,
    /// in place of those picked before. Omitted: the picks stay.
    pub selected_profiles: Option<Vec<Id>>,
    /// With the audience `selected`: roles whose holders see it, in place
    /// of those picked before. Omitted: the picks stay.
    pub selected_roles: Option<Vec<String>>,
    pub comments_enabled: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddToAlbum {
    /// Uploaded images and videos, added at the end in this order.
    pub media_ids: Vec<Id>,
}

pub struct Text {
    title: String,
    body: RichText,
}

/// A new album that has passed its own rules, its text sanitized.
pub struct CheckedAlbum {
    input: NewAlbum,
    text: Text,
}

impl Validate for NewAlbum {
    type Checked = CheckedAlbum;

    fn validate(self) -> std::result::Result<CheckedAlbum, Vec<FieldError>> {
        let text = validate_text(&self.title, self.text_html.as_deref())?;
        Ok(CheckedAlbum { input: self, text })
    }
}

impl Validate for AddToAlbum {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.media_ids.is_empty(),
            "media_ids",
            "empty",
            "Choose at least one upload.",
        );
        checks.finish(self)
    }
}

fn validate_text(
    title: &str,
    text_html: Option<&str>,
) -> std::result::Result<Text, Vec<FieldError>> {
    let mut errors = Vec::new();
    let title = title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    let body = sanitize_within(text_html.unwrap_or_default(), MAX_TEXT);
    if body.is_none() {
        errors.push(FieldError::new(
            "text_html",
            "too_long",
            "The description is too long.",
        ));
    }
    if errors.is_empty() {
        Ok(Text {
            title,
            body: body.unwrap_or_default(),
        })
    } else {
        Err(errors)
    }
}

fn document(text: &Text) -> String {
    format!("{}\n{}", text.title, text.body.text)
}

fn check_count(settings: &AlbumsSettings, existing: i64, adding: usize) -> Result<()> {
    if adding > settings.max_per_upload as usize {
        return Err(Error::invalid(
            "media_ids",
            "too_many",
            format!("Add at most {} at once.", settings.max_per_upload),
        ));
    }
    if existing + adding as i64 > i64::from(settings.max_items) {
        return Err(Error::invalid(
            "media_ids",
            "album_full",
            format!("An album holds at most {}.", settings.max_items),
        ));
    }
    Ok(())
}

pub(crate) async fn load_album(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
    with_text: bool,
) -> Result<Album> {
    let opened = kind::opened(state, ctx, &SPEC, id).await?;
    let mut album = view::hydrate(state, ctx, view::rows(state, &[id]).await?, with_text)
        .await?
        .pop()
        .ok_or(Error::not_found("album"))?;
    if !opened.take_part {
        una_social::rows::for_reading(&mut album.actions, &[]);
    }
    Ok(album)
}

/// Creates an album, with its first photos and videos when given.
#[utoipa::path(
    post, path = "/albums", tag = "albums", operation_id = "createAlbum", request_body = NewAlbum,
    responses(
        (status = 201, body = Album),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_album(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedAlbum { input, text }): Valid<NewAlbum>,
) -> ApiResult<(StatusCode, Json<Album>)> {
    let author = viewer.require_profile()?;
    let settings = state.settings().get::<AlbumsSettings>();
    check_count(&settings, 0, input.media_ids.len())?;
    let shared = kind::resolve_audience(
        &state,
        &SPEC,
        author,
        input.context_id,
        input.audience,
        kind::Requested {
            profiles: &input.selected_profiles,
            roles: &input.selected_roles,
        },
    )
    .await?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    let moderation = kind::check_new(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        kind::NewItem {
            spec: &SPEC,
            id,
            text: &document(&text),
            review_new: settings.moderate_new_albums,
        },
    )
    .await?;
    let new = NewContent {
        kind: KIND,
        author_id: author,
        anonymous: false,
        context_id: input.context_id,
        audience: shared.audience,
        state: ContentState::Published,
        moderation,
        publish_at: None,
        comments_enabled: input.comments_enabled,
    };
    una_content::insert(&mut tx, id, &new).await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
    sqlx::query!(
        "INSERT INTO albums (id, title, text_html, text) VALUES ($1, $2, $3, $4)",
        id.get(),
        text.title,
        text.body.html,
        text.body.text,
    )
    .execute(&mut *tx)
    .await?;
    let placement = AlbumPlacement {
        album_id: id,
        audience: shared.audience,
        context_id: input.context_id,
        moderation,
        comments_enabled: input.comments_enabled,
        first_position: 0,
    };
    una_files::add_to_album(&mut tx, &state, &viewer, placement, &input.media_ids).await?;
    una_social::index_text(&mut tx, &state, id, author, &document(&text)).await?;
    una_content::announce(&mut tx, &state, id, &new).await?;
    tx.commit().await?;

    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    Ok((
        StatusCode::CREATED,
        Json(load_album(&state, &ctx, id, true).await?),
    ))
}

/// An album the viewer may see, with its description.
#[utoipa::path(
    get, path = "/albums/{id}", tag = "albums", operation_id = "getAlbum", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Album), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_album(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Album>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    Ok(Json(load_album(&state, &ctx, id, true).await?))
}

/// The album, if the viewer may change it: its author, or staff with
/// `albums.edit_any`.
async fn editable(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let item = kind::visible(state, ctx, &SPEC, id).await?;
    kind::require_edit(state, viewer, ctx, &SPEC, &item).await?;
    Ok(item)
}

/// Edits an album: its author, or staff with `albums.edit_any`.
#[utoipa::path(
    patch, path = "/albums/{id}", tag = "albums", operation_id = "updateAlbum",
    params(("id" = Id, Path)), request_body = AlbumChanges,
    responses((status = 200, body = Album), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_album(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<AlbumChanges>,
) -> ApiResult<Json<Album>> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let item = editable(&state, &viewer, &ctx, id).await?;
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("album"))?;
    let text_changed = changes.title.is_some() || changes.text_html.is_some();
    let text = validate_text(
        changes.title.as_deref().unwrap_or(&current.title),
        Some(changes.text_html.as_deref().unwrap_or(&current.text_html)),
    )
    .map_err(Error::Invalid)?;
    let shared = kind::resolve_change(
        &state,
        &SPEC,
        &item,
        changes.audience,
        changes.selected_profiles.as_deref(),
        changes.selected_roles.as_deref(),
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    // Before any other row of the album: changing one also writes the
    // album's prebuilt document, which a delete, an approval and a takedown
    // take after the shared row.
    una_content::hold(&mut tx, id).await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Edit,
    )
    .await?;
    sqlx::query!(
        "UPDATE albums SET title = $2, text_html = $3, text = $4 WHERE id = $1",
        id.get(),
        text.title,
        text.body.html,
        text.body.text,
    )
    .execute(&mut *tx)
    .await?;
    kind::save_shared(
        &mut tx,
        &state,
        id,
        shared.as_ref(),
        changes.comments_enabled,
    )
    .await?;
    // The album's media share its audience and picks.
    let items: Vec<Id> = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM file_items WHERE album_id = $1"#,
        id.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    una_content::copy_shared(&mut tx, id, &items).await?;
    if text_changed {
        kind::check_edit(&mut tx, &state, &viewer, ip.0, &SPEC, id, &document(&text)).await?;
        una_social::index_text(&mut tx, &state, id, item.author_id, &document(&text)).await?;
    }
    tx.commit().await?;
    Ok(Json(load_album(&state, &ctx, id, true).await?))
}

/// Deletes an album and its photos and videos: its author, a moderator of
/// its group, or staff with `albums.delete_any`.
#[utoipa::path(delete, path = "/albums/{id}", tag = "albums", operation_id = "deleteAlbum", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_album(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_delete(&state, &viewer, &ctx, &SPEC, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Delete,
    )
    .await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    crate::delete_items(&mut tx, id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Adds uploaded images and videos to the end of an album. Only its
/// author adds, acting as the album's profile: album media share the
/// album's author.
#[utoipa::path(
    post, path = "/albums/{id}/items", tag = "albums", operation_id = "addToAlbum",
    params(("id" = Id, Path)), request_body = AddToAlbum,
    responses(
        (status = 201, body = Vec<FileItem>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn add_items(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(input): Valid<AddToAlbum>,
) -> ApiResult<(StatusCode, Json<Vec<FileItem>>)> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    if viewer.profile_id != Some(item.author_id) {
        return Err(Error::forbidden("not_album_author").into());
    }
    kind::check_author(&state, &viewer, &SPEC, &item).await?;
    let settings = state.settings().get::<AlbumsSettings>();
    let mut tx = state.db().rw().begin().await?;
    // So concurrent additions take distinct positions, and an album taken
    // down since it was read takes its new photos along.
    let moderation = una_content::hold(&mut tx, id).await?.moderation;
    let used = sqlx::query!(
        r#"SELECT count(*) AS "n!", COALESCE(max(f.album_position) + 1, 0) AS "next!"
           FROM file_items f JOIN content c ON c.id = f.id
           WHERE f.album_id = $1 AND c.state <> 'deleted'"#,
        id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    check_count(&settings, used.n, input.media_ids.len())?;
    let placement = AlbumPlacement {
        album_id: id,
        audience: item.audience,
        context_id: item.context_id,
        moderation,
        comments_enabled: item.comments_enabled,
        first_position: used.next,
    };
    let ids =
        una_files::add_to_album(&mut tx, &state, &viewer, placement, &input.media_ids).await?;
    sqlx::query!(
        "UPDATE content SET updated_at = now() WHERE id = $1",
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let items = una_files::items(&state, &ctx, &ids, lists::ALBUM_ITEMS).await?;
    Ok((StatusCode::CREATED, Json(items)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let errors = validate_text("Title", Some(body)).err().unwrap_or_default();
        errors.into_iter().map(|e| e.code).collect()
    }

    /// The limit is the column's, so what is kept is held to it too: escapes
    /// and links' `rel` are written by the sanitizer.
    #[test]
    fn a_body_its_column_cannot_hold_is_too_long() {
        for body in [
            "a".repeat(MAX_TEXT + 1),
            "&".repeat(MAX_TEXT / 5 + 1),
            "<a href=/x>a</a>".repeat(MAX_TEXT / 50),
            // Not read at all, so not found empty either.
            "<p></p>".repeat(MAX_TEXT / 7 + 1),
        ] {
            assert_eq!(codes(&body), ["too_long"]);
        }
        assert!(codes(&"a".repeat(MAX_TEXT)).is_empty());
    }
}
