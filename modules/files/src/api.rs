use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize_within};
use una_content::{Audience, ContentState, ItemPublished, Moderation, NewContent, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Valid};
use una_kernel::{AppState, publish};
use una_media::events::VideoProcessed;
use una_media::{MediaKind, MediaState};
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::Family;
use crate::view::{self, FileItem};

const MAX_TEXT: usize = 50_000;

fn yes() -> bool {
    true
}

/// Photos to add, one for each upload.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewPhotos {
    /// Uploaded images, in order. Each becomes a photo.
    pub media_ids: Vec<Id>,
    /// Every photo's title; each upload's file name when absent.
    pub title: Option<String>,
    /// Rich text; sanitized to an allowlist of formatting tags.
    pub text_html: Option<String>,
    /// Absent: the author's default (`getContentDefaults`). With
    /// `context_id`, the group's visibility may narrow this to its
    /// members, and absent it is `public` there before it does.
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

/// Files to add, one for each upload.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFiles {
    /// Uploads of any kind, in order. Each becomes a file.
    pub media_ids: Vec<Id>,
    /// Every file's title; each upload's file name when absent.
    pub title: Option<String>,
    pub text_html: Option<String>,
    /// Absent: the author's default (`getContentDefaults`), or `public`
    /// in a group before its visibility narrows it.
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to.
    #[serde(default)]
    pub selected_profiles: Vec<Id>,
    /// With the audience `selected`: roles whose holders see it
    /// (`listAudienceRoles`).
    #[serde(default)]
    pub selected_roles: Vec<String>,
    pub context_id: Option<Id>,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub comments_enabled: bool,
}

/// A video: an upload, or a link to a video on another site.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewVideo {
    /// An uploaded video. Published once it's transcoded.
    pub media_id: Option<Id>,
    /// Instead of an upload: an `http(s)` address of a video elsewhere.
    pub embed_url: Option<String>,
    /// The upload's file name when absent.
    pub title: Option<String>,
    pub text_html: Option<String>,
    /// Absent: the author's default (`getContentDefaults`), or `public`
    /// in a group before its visibility narrows it.
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to.
    #[serde(default)]
    pub selected_profiles: Vec<Id>,
    /// With the audience `selected`: roles whose holders see it
    /// (`listAudienceRoles`).
    #[serde(default)]
    pub selected_roles: Vec<String>,
    pub context_id: Option<Id>,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub comments_enabled: bool,
}

/// Fields to change; omitted ones stay. The upload itself can't be
/// replaced: add a new item instead.
#[derive(Debug, Deserialize, ToSchema)]
pub struct FileItemChanges {
    pub title: Option<String>,
    pub text_html: Option<String>,
    /// Album media follow their album's audience and refuse this.
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to,
    /// in place of those picked before. Omitted: the picks stay. Album
    /// media refuse this too.
    pub selected_profiles: Option<Vec<Id>>,
    /// With the audience `selected`: roles whose holders see it, in place
    /// of those picked before. Omitted: the picks stay. Album media refuse
    /// this too.
    pub selected_roles: Option<Vec<String>>,
    pub comments_enabled: Option<bool>,
}

/// What a create request asks for, whatever the family.
struct Draft {
    family: Family,
    media: Vec<Id>,
    media_field: &'static str,
    embed_url: Option<String>,
    title: Option<String>,
    text_html: Option<String>,
    audience: Option<Audience>,
    selected_profiles: Vec<Id>,
    selected_roles: Vec<String>,
    context_id: Option<Id>,
    comments_enabled: bool,
}

struct Text {
    title: Option<String>,
    body: RichText,
}

fn validate_text(
    title: Option<&str>,
    text_html: Option<&str>,
) -> std::result::Result<Text, Vec<FieldError>> {
    let mut errors = Vec::new();
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    if title.is_some_and(|t| t.chars().count() > 200) {
        errors.push(FieldError::new(
            "title",
            "too_long",
            "Use at most 200 characters.",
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
            title: title.map(str::to_owned),
            body: body.unwrap_or_default(),
        })
    } else {
        Err(errors)
    }
}

/// An item's title and text after an edit. A new item without a title is
/// named after its file; one that is there keeps a title of its own.
fn changed_text(changes: &FileItemChanges, current: &view::Row) -> Result<Text> {
    let title = changes.title.as_deref();
    if title.is_some_and(|t| t.trim().is_empty()) {
        return Err(Error::invalid(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    let text_html = changes.text_html.as_deref();
    validate_text(
        Some(title.unwrap_or(&current.title)),
        Some(text_html.unwrap_or(&current.text_html)),
    )
    .map_err(Error::Invalid)
}

/// An `http(s)` address with a host, no spaces and no credentials. The
/// link preview fetcher checks where it really leads.
fn check_embed(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let valid = url.len() <= 2_000
        && !host.is_empty()
        && host.contains('.')
        && !host.contains('@')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    valid.then(|| url.to_owned())
}

/// A create request that has passed its own rules.
pub struct CheckedDraft {
    draft: Draft,
    text: Text,
    embed_url: Option<String>,
}

/// The rules every family's create request shares; how many uploads a
/// site takes at once is checked with its settings in `create`.
fn check_draft(draft: Draft) -> std::result::Result<CheckedDraft, Vec<FieldError>> {
    let mut checks = Checks::default();
    let text = checks.take(validate_text(
        draft.title.as_deref(),
        draft.text_html.as_deref(),
    ));
    let embed_url = match draft.embed_url.as_deref() {
        None => Ok(None),
        Some(url) => check_embed(url).map(Some).ok_or(()),
    };
    match (draft.family, draft.media.len(), &embed_url) {
        (_, _, Err(())) => checks.fail(
            "embed_url",
            "invalid_url",
            "Use the video's http or https address.",
        ),
        (Family::Video, 0, Ok(Some(_))) | (Family::Video, 1, Ok(None)) => {}
        (Family::Video, _, _) => checks.fail(
            "media_id",
            "upload_or_link",
            "Upload a video or give its address, not both.",
        ),
        (_, 0, _) => checks.fail(draft.media_field, "empty", "Choose at least one upload."),
        _ => {}
    }
    let text = checks.finish_taken(text)?;
    Ok(CheckedDraft {
        draft,
        text,
        embed_url: embed_url.unwrap_or_default(),
    })
}

impl Validate for NewPhotos {
    type Checked = CheckedDraft;

    fn validate(self) -> std::result::Result<CheckedDraft, Vec<FieldError>> {
        check_draft(Draft {
            family: Family::Photo,
            media: self.media_ids,
            media_field: "media_ids",
            embed_url: None,
            title: self.title,
            text_html: self.text_html,
            audience: self.audience,
            selected_profiles: self.selected_profiles,
            selected_roles: self.selected_roles,
            context_id: self.context_id,
            comments_enabled: self.comments_enabled,
        })
    }
}

impl Validate for NewFiles {
    type Checked = CheckedDraft;

    fn validate(self) -> std::result::Result<CheckedDraft, Vec<FieldError>> {
        check_draft(Draft {
            family: Family::File,
            media: self.media_ids,
            media_field: "media_ids",
            embed_url: None,
            title: self.title,
            text_html: self.text_html,
            audience: self.audience,
            selected_profiles: self.selected_profiles,
            selected_roles: self.selected_roles,
            context_id: self.context_id,
            comments_enabled: self.comments_enabled,
        })
    }
}

impl Validate for NewVideo {
    type Checked = CheckedDraft;

    fn validate(self) -> std::result::Result<CheckedDraft, Vec<FieldError>> {
        check_draft(Draft {
            family: Family::Video,
            media: self.media_id.into_iter().collect(),
            media_field: "media_id",
            embed_url: self.embed_url.filter(|u| !u.trim().is_empty()),
            title: self.title,
            text_html: self.text_html,
            audience: self.audience,
            selected_profiles: self.selected_profiles,
            selected_roles: self.selected_roles,
            context_id: self.context_id,
            comments_enabled: self.comments_enabled,
        })
    }
}

/// A title from an upload's file name: without its extension, at most 200
/// characters, `Untitled` when nothing is left.
fn title_from_name(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => stem,
        _ => name,
    };
    let title: String = stem.trim().chars().take(200).collect();
    if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title
    }
}

/// The text an item is searched, tagged and checked by.
fn document(title: &str, body: &RichText, embed_url: Option<&str>) -> String {
    let mut doc = format!("{title}\n{}", body.text);
    if let Some(url) = embed_url {
        doc.push('\n');
        doc.push_str(url);
    }
    doc
}

struct Upload {
    id: Id,
    kind: MediaKind,
    state: MediaState,
    original_name: String,
}

/// The account's unattached uploads among `ids`, in that order, locked
/// until the transaction ends: a video finishing meanwhile waits and then
/// sees the item it's attached to.
async fn lock_uploads(
    conn: &mut PgConnection,
    account: Id,
    ids: &[Id],
    field: &'static str,
) -> Result<Vec<Upload>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let found = sqlx::query!(
        r#"SELECT id AS "id: Id", kind AS "kind: MediaKind", state AS "state: MediaState", original_name
           FROM media WHERE id = ANY($1) AND account_id = $2 AND content_id IS NULL AND state <> 'failed'
           ORDER BY id FOR UPDATE"#,
        &raw,
        account.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut uploads = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(row) = found.iter().find(|r| r.id == *id) else {
            return Err(Error::invalid(
                field,
                "unknown_media",
                "One of the uploads doesn't exist or is already used.",
            ));
        };
        if uploads.iter().any(|u: &Upload| u.id == *id) {
            return Err(Error::invalid(
                field,
                "duplicate_media",
                "The same upload is listed twice.",
            ));
        }
        uploads.push(Upload {
            id: row.id,
            kind: row.kind,
            state: row.state,
            original_name: row.original_name.clone(),
        });
    }
    Ok(uploads)
}

/// One item's row, in the caller's transaction.
struct NewItem<'a> {
    id: Id,
    family: Family,
    author: Id,
    account: Id,
    upload: Option<&'a Upload>,
    embed_url: Option<&'a str>,
    title: String,
    body: &'a RichText,
    audience: Audience,
    picks: &'a una_content::Picks,
    context_id: Option<Id>,
    moderation: Moderation,
    comments_enabled: bool,
    album: Option<(Id, i32)>,
}

/// Writes one item. Returns whether it's published now; a video is
/// published once transcoded.
async fn insert_item(conn: &mut PgConnection, state: &AppState, item: NewItem<'_>) -> Result<bool> {
    let processing = item.family == Family::Video
        && item
            .upload
            .is_some_and(|u| u.state == MediaState::Processing);
    let content_state = if processing {
        ContentState::Processing
    } else {
        ContentState::Published
    };
    una_content::insert(
        &mut *conn,
        item.id,
        &NewContent {
            kind: item.family.kind(),
            author_id: item.author,
            anonymous: false,
            context_id: item.context_id,
            audience: item.audience,
            state: content_state,
            moderation: item.moderation,
            publish_at: None,
            comments_enabled: item.comments_enabled,
        },
    )
    .await?;
    una_content::insert_picks(&mut *conn, item.id, item.picks).await?;
    if let Some(upload) = item.upload {
        una_media::attach(&mut *conn, item.account, item.id, &[upload.id]).await?;
    }
    sqlx::query!(
        "INSERT INTO file_items (id, title, text_html, text, media_id, embed_url, album_id, album_position)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        item.id.get(),
        item.title,
        item.body.html,
        item.body.text,
        item.upload.map(|u| u.id.get()),
        item.embed_url,
        item.album.map(|(album, _)| album.get()),
        item.album.map_or(0, |(_, position)| position),
    )
    .execute(&mut *conn)
    .await?;
    una_social::index_text(
        &mut *conn,
        state,
        item.id,
        item.author,
        &document(&item.title, item.body, item.embed_url),
    )
    .await?;
    Ok(!processing)
}

async fn create(
    state: &AppState,
    viewer: Viewer,
    ip: ClientIp,
    checked: CheckedDraft,
) -> Result<Vec<FileItem>> {
    let CheckedDraft {
        draft,
        text,
        embed_url,
    } = checked;
    let author = viewer.require_profile()?;
    let family = draft.family;
    let (moderate_new, max) = family.limits(state);
    if draft.media.len() > max as usize {
        return Err(Error::invalid(
            draft.media_field,
            "too_many",
            format!("Add at most {max} at once."),
        ));
    }
    let shared = kind::resolve_audience(
        state,
        &family.spec(),
        author,
        draft.context_id,
        draft.audience,
        kind::Requested {
            profiles: &draft.selected_profiles,
            roles: &draft.selected_roles,
        },
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    let uploads = take_uploads(&mut tx, state, &viewer, &draft, family).await?;
    let ids = (0..uploads.len().max(1))
        .map(|_| state.new_id())
        .collect::<una_core::Result<Vec<Id>>>()?;
    // A description is checked once for the whole upload; titles alone
    // (often file names) aren't.
    let mut moderation = Moderation::Approved;
    if !text.body.text.is_empty() || embed_url.is_some() {
        let checked = una_social::Checked {
            viewer: &viewer,
            text: &document(
                text.title.as_deref().unwrap_or_default(),
                &text.body,
                embed_url.as_deref(),
            ),
            content_id: ids[0],
            edit: false,
            ip: ip.0,
            kind: family.spam_kind(),
        };
        moderation = una_social::check_content(&mut tx, state, checked).await?;
    }
    if moderate_new && !una_social::may_moderate(state, &viewer.roles) {
        moderation = Moderation::Pending;
    }
    for (i, id) in ids.iter().enumerate() {
        let upload = uploads.get(i);
        let title = title_of(&text, upload);
        let published = insert_item(
            &mut tx,
            state,
            NewItem {
                id: *id,
                family,
                author,
                account: viewer.account_id,
                upload,
                embed_url: embed_url.as_deref(),
                title,
                body: &text.body,
                audience: shared.audience,
                picks: &shared.picks,
                context_id: draft.context_id,
                moderation,
                comments_enabled: draft.comments_enabled,
                album: None,
            },
        )
        .await?;
        if published && moderation == Moderation::Approved {
            let event = ItemPublished::new(family.kind(), *id, author, false, draft.context_id);
            publish(&mut tx, state.ids(), &event).await?;
        }
    }
    tx.commit().await?;

    let ctx = ViewerCtx::load(state, &MaybeViewer(Some(viewer))).await?;
    view::hydrate(
        state,
        &ctx,
        view::rows(state, &ids).await?,
        true,
        family.list(),
    )
    .await
}

/// Locks the draft's uploads, checks they are what the family takes, and
/// counts the items against the creator's quota.
async fn take_uploads(
    tx: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    draft: &Draft,
    family: Family,
) -> Result<Vec<Upload>> {
    let uploads = lock_uploads(tx, viewer.account_id, &draft.media, draft.media_field).await?;
    if uploads.iter().any(|u| !family.accepts(u.kind)) {
        let message = match family {
            Family::Photo => "Choose images.",
            Family::Video => "Choose a video.",
            Family::File => "Choose files.",
        };
        return Err(Error::invalid(draft.media_field, "wrong_kind", message));
    }
    // The quota counts items, as UNA counted entries, once the uploads are
    // known to be good.
    let acl = state.ext::<Acl>();
    let permission = family.permissions().create;
    for _ in 0..draft.media.len().max(1) {
        acl.consume_in(tx, viewer.account_id, &viewer.roles, permission)
            .await?;
    }
    Ok(uploads)
}

/// The title given, or one made from the upload's file name.
fn title_of(text: &Text, upload: Option<&Upload>) -> String {
    text.title.clone().unwrap_or_else(|| {
        upload.map_or_else(
            || "Untitled".to_owned(),
            |u| title_from_name(&u.original_name),
        )
    })
}

/// Where album media go: the album's audience, group and moderation.
#[derive(Debug, Clone, Copy)]
pub struct AlbumPlacement {
    pub album_id: Id,
    pub audience: Audience,
    pub context_id: Option<Id>,
    pub moderation: Moderation,
    pub comments_enabled: bool,
    /// The position the first new item takes; the rest follow.
    pub first_position: i32,
}

/// Adds the viewer's uploads to an album as photos and videos (by their
/// kind), in its transaction. The albums module has checked the album is
/// theirs. Album media announce nothing of their own.
pub async fn add_to_album(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    album: AlbumPlacement,
    media_ids: &[Id],
) -> Result<Vec<Id>> {
    let author = viewer.require_profile()?;
    let uploads = lock_uploads(&mut *conn, viewer.account_id, media_ids, "media_ids").await?;
    let mut ids = Vec::with_capacity(uploads.len());
    let empty = RichText::default();
    // The album's picks are copied below, with its audience.
    let no_picks = una_content::Picks::default();
    let families = uploads
        .iter()
        .map(|upload| {
            Family::for_album(upload.kind).ok_or_else(|| {
                Error::invalid("media_ids", "wrong_kind", "Albums take images and videos.")
            })
        })
        .collect::<Result<Vec<Family>>>()?;
    // An album's photos and videos count against their own quotas, each
    // count locked until the transaction ends: in one order, whatever order
    // the uploads are in, or two additions could wait for each other.
    let acl = state.ext::<Acl>();
    for family in Family::ALL {
        for _ in families.iter().filter(|f| **f == family) {
            acl.consume_in(
                &mut *conn,
                viewer.account_id,
                &viewer.roles,
                family.permissions().create,
            )
            .await?;
        }
    }
    for (i, (upload, family)) in uploads.iter().zip(families).enumerate() {
        let id = state.new_id()?;
        insert_item(
            &mut *conn,
            state,
            NewItem {
                id,
                family,
                author,
                account: viewer.account_id,
                upload: Some(upload),
                embed_url: None,
                title: title_from_name(&upload.original_name),
                body: &empty,
                audience: album.audience,
                picks: &no_picks,
                context_id: album.context_id,
                moderation: album.moderation,
                comments_enabled: album.comments_enabled,
                album: Some((album.album_id, album.first_position + i as i32)),
            },
        )
        .await?;
        ids.push(id);
    }
    una_content::copy_shared(&mut *conn, album.album_id, &ids).await?;
    Ok(ids)
}

/// Locks the shared row of the album item `id` is in, if any. Before the
/// item's own: a change to that writes the album's prebuilt document, and
/// what changes the whole album locks the album, writes its document and only
/// then takes its items.
pub(crate) async fn hold_album(conn: &mut PgConnection, id: Id) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT a.id FROM content a JOIN file_items f ON f.album_id = a.id
         WHERE f.id = $1 FOR NO KEY UPDATE OF a",
        id.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(())
}

/// Publishes a video once una-media has transcoded it, or hides it when
/// it couldn't; repeating it does nothing.
pub(crate) async fn video_processed(
    state: &AppState,
    event: &VideoProcessed,
) -> anyhow::Result<()> {
    let Some(content_id) = event.content_id else {
        return Ok(());
    };
    let mut tx = state.db().rw().begin().await?;
    hold_album(&mut tx, content_id).await?;
    let Some(item) = sqlx::query!(
        r#"SELECT c.state AS "state: ContentState", c.moderation AS "moderation: Moderation",
                  c.author_id AS "author_id: Id", c.context_id AS "context_id: Id", f.album_id AS "album_id: Id"
           FROM content c JOIN file_items f ON f.id = c.id
           WHERE c.id = $1 AND c.kind = 'video' FOR UPDATE OF c"#,
        content_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    if item.state != ContentState::Processing {
        return Ok(());
    }
    if event.ready {
        una_content::set_state(&mut tx, content_id, ContentState::Published).await?;
        if item.moderation == Moderation::Approved && item.album_id.is_none() {
            let published =
                ItemPublished::new("video", content_id, item.author_id, false, item.context_id);
            publish(&mut tx, state.ids(), &published).await?;
        }
    } else {
        una_content::set_state(&mut tx, content_id, ContentState::Hidden).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The item if the viewer may see it and it's of `family`.
async fn load_item(
    state: &AppState,
    ctx: &ViewerCtx,
    family: Family,
    id: Id,
    with_text: bool,
) -> Result<FileItem> {
    let opened = kind::opened(state, ctx, &family.spec(), id).await?;
    let mut item = view::hydrate(
        state,
        ctx,
        view::rows(state, &[id]).await?,
        with_text,
        family.list(),
    )
    .await?
    .pop()
    .ok_or(Error::not_found(family.kind()))?;
    if !opened.take_part {
        una_social::rows::for_reading(&mut item.actions, &[]);
    }
    Ok(item)
}

async fn get(state: &AppState, viewer: &MaybeViewer, family: Family, id: Id) -> Result<FileItem> {
    let ctx = ViewerCtx::load(state, viewer).await?;
    load_item(state, &ctx, family, id, true).await
}

async fn update(
    state: &AppState,
    viewer: Viewer,
    ip: ClientIp,
    family: Family,
    id: Id,
    changes: FileItemChanges,
) -> Result<FileItem> {
    let spec = family.spec();
    let (_, ctx) = kind::viewer_ctx(state, &viewer).await?;
    let item = kind::visible(state, &ctx, &spec, id).await?;
    kind::require_edit(state, &viewer, &ctx, &spec, &item).await?;
    let current = view::rows(state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found(family.kind()))?;
    let text_changed = changes.title.is_some() || changes.text_html.is_some();
    let text = changed_text(&changes, &current)?;
    let title = text.title.clone().unwrap_or(current.title);
    if current.album_id.is_some()
        && (changes.audience.is_some()
            || changes.selected_profiles.is_some()
            || changes.selected_roles.is_some())
    {
        return Err(Error::invalid(
            "audience",
            "follows_album",
            "Album media share the album's audience; change it on the album.",
        ));
    }
    let shared = kind::resolve_change(
        state,
        &spec,
        &item,
        changes.audience,
        changes.selected_profiles.as_deref(),
        changes.selected_roles.as_deref(),
    )
    .await?;

    let mut tx = state.db().rw().begin().await?;
    hold_album(&mut tx, id).await?;
    una_content::hold(&mut tx, id).await?;
    kind::audit_staff_change_in(
        &mut tx,
        state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Edit,
    )
    .await?;
    sqlx::query!(
        "UPDATE file_items SET title = $2, text_html = $3, text = $4 WHERE id = $1",
        id.get(),
        title,
        text.body.html,
        text.body.text,
    )
    .execute(&mut *tx)
    .await?;
    kind::save_shared(
        &mut tx,
        state,
        id,
        shared.as_ref(),
        changes.comments_enabled,
    )
    .await?;
    if text_changed {
        let doc = document(&title, &text.body, current.embed_url.as_deref());
        if !text.body.text.is_empty() {
            una_social::check_edit(
                &mut tx,
                state,
                una_social::Checked {
                    viewer: &viewer,
                    text: &doc,
                    content_id: id,
                    edit: true,
                    ip: ip.0,
                    kind: family.spam_kind(),
                },
            )
            .await?;
        }
        una_social::index_text(&mut tx, state, id, item.author_id, &doc).await?;
    }
    tx.commit().await?;
    load_item(state, &ctx, family, id, true).await
}

async fn delete(
    state: &AppState,
    viewer: Viewer,
    ip: ClientIp,
    family: Family,
    id: Id,
) -> Result<()> {
    let spec = family.spec();
    let (_, ctx) = kind::viewer_ctx(state, &viewer).await?;
    let item = kind::visible(state, &ctx, &spec, id).await?;
    kind::require_delete(state, &viewer, &ctx, &spec, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    hold_album(&mut tx, id).await?;
    kind::audit_staff_change_in(
        &mut tx,
        state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Delete,
    )
    .await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    tx.commit().await?;
    Ok(())
}

/// The routes of one family. Paths and operation ids are literals for the
/// API document, so each family has its own thin handlers.
pub(crate) fn routes(family: Family) -> OpenApiRouter<AppState> {
    match family {
        Family::Photo => OpenApiRouter::new()
            .routes(routes!(create_photos))
            .routes(routes!(get_photo, update_photo, delete_photo)),
        Family::Video => OpenApiRouter::new()
            .routes(routes!(create_video))
            .routes(routes!(get_video, update_video, delete_video)),
        Family::File => OpenApiRouter::new()
            .routes(routes!(create_files))
            .routes(routes!(get_file, update_file, delete_file)),
    }
}

/// Adds photos, one for each uploaded image.
#[utoipa::path(
    post, path = "/photos", tag = "photos", operation_id = "createPhotos", request_body = NewPhotos,
    responses(
        (status = 201, body = Vec<FileItem>),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_photos(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(checked): Valid<NewPhotos>,
) -> ApiResult<(StatusCode, Json<Vec<FileItem>>)> {
    let items = create(&state, viewer, ip, checked).await?;
    Ok((StatusCode::CREATED, Json(items)))
}

/// Adds files, one for each upload.
#[utoipa::path(
    post, path = "/files", tag = "files", operation_id = "createFiles", request_body = NewFiles,
    responses(
        (status = 201, body = Vec<FileItem>),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_files(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(checked): Valid<NewFiles>,
) -> ApiResult<(StatusCode, Json<Vec<FileItem>>)> {
    let items = create(&state, viewer, ip, checked).await?;
    Ok((StatusCode::CREATED, Json(items)))
}

/// Adds a video. An upload stays `processing`, seen only by its author,
/// until it's transcoded; a link is published at once.
#[utoipa::path(
    post, path = "/videos", tag = "videos", operation_id = "createVideo", request_body = NewVideo,
    responses(
        (status = 201, body = FileItem),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_video(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(checked): Valid<NewVideo>,
) -> ApiResult<(StatusCode, Json<FileItem>)> {
    let item = create(&state, viewer, ip, checked)
        .await?
        .pop()
        .ok_or(Error::not_found("video"))?;
    Ok((StatusCode::CREATED, Json(item)))
}

/// A photo the viewer may see, with its description.
#[utoipa::path(
    get, path = "/photos/{id}", tag = "photos", operation_id = "getPhoto", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_photo(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(get(&state, &viewer, Family::Photo, id).await?))
}

/// A video the viewer may see, with its description.
#[utoipa::path(
    get, path = "/videos/{id}", tag = "videos", operation_id = "getVideo", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_video(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(get(&state, &viewer, Family::Video, id).await?))
}

/// A file the viewer may see, with its description and download.
#[utoipa::path(
    get, path = "/files/{id}", tag = "files", operation_id = "getFileItem", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_file(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(get(&state, &viewer, Family::File, id).await?))
}

/// Edits a photo: its author, or staff with `photos.edit_any`.
#[utoipa::path(
    patch, path = "/photos/{id}", tag = "photos", operation_id = "updatePhoto",
    params(("id" = Id, Path)), request_body = FileItemChanges,
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_photo(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<FileItemChanges>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(
        update(&state, viewer, ip, Family::Photo, id, changes).await?,
    ))
}

/// Edits a video: its author, or staff with `videos.edit_any`.
#[utoipa::path(
    patch, path = "/videos/{id}", tag = "videos", operation_id = "updateVideo",
    params(("id" = Id, Path)), request_body = FileItemChanges,
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_video(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<FileItemChanges>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(
        update(&state, viewer, ip, Family::Video, id, changes).await?,
    ))
}

/// Edits a file: its author, or staff with `files.edit_any`.
#[utoipa::path(
    patch, path = "/files/{id}", tag = "files", operation_id = "updateFileItem",
    params(("id" = Id, Path)), request_body = FileItemChanges,
    responses((status = 200, body = FileItem), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_file(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<FileItemChanges>,
) -> ApiResult<Json<FileItem>> {
    Ok(Json(
        update(&state, viewer, ip, Family::File, id, changes).await?,
    ))
}

/// Deletes a photo: its author, a moderator of its group, or staff with
/// `photos.delete_any`.
#[utoipa::path(delete, path = "/photos/{id}", tag = "photos", operation_id = "deletePhoto", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_photo(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    delete(&state, viewer, ip, Family::Photo, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a video: its author, a moderator of its group, or staff with
/// `videos.delete_any`.
#[utoipa::path(delete, path = "/videos/{id}", tag = "videos", operation_id = "deleteVideo", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_video(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    delete(&state, viewer, ip, Family::Video, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a file: its author, a moderator of its group, or staff with
/// `files.delete_any`.
#[utoipa::path(delete, path = "/files/{id}", tag = "files", operation_id = "deleteFileItem", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_file(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    delete(&state, viewer, ip, Family::File, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let errors = validate_text(Some("Title"), Some(body))
            .err()
            .unwrap_or_default();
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
