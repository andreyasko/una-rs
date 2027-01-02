//! Threads: a group's channels, where a message starts a thread and every
//! reply can be answered in turn, heading a thread of its own.
//!
//! - **A message is an item** (`content`), so reactions, mentions, uploads,
//!   reports, the moderation queue, the spam check and erasure work on it as
//!   on any other. Who reads it is the channel's to say: it is behind the
//!   gate `threads` ([`gate`]), so no feed, search or profile lists it, and
//!   a change to the channel or the group rewrites none of its messages.
//! - **Its place in the tree is its own row** (`thread_messages`), without
//!   words or names, and stays while replies are under it. Deleting a
//!   message, or erasing its author, takes what it said and leaves the
//!   conversation others had.
//! - **Counts follow the item** by trigger, whoever changes it: its author,
//!   a moderator, a report, an erasure.
//! - **Every edit is kept** (`thread_revisions`), and names the revision it
//!   was made from, so two people, or a person and an agent, never overwrite
//!   each other unseen. Whoever may read a message may read what it said.
//! - **People are told where they take part** ([`follows`]): of replies under
//!   what they wrote or answered, and of new threads in a channel they
//!   follow. What they were told of and haven't read is marked ([`marks`]).
//! - **One list for all of a member's groups** ([`list`]), and both it and
//!   the messages on screen are kept current by the change stream
//!   ([`stream`]).
//! - **A deleted group's channels go with it**, a batch at a time
//!   ([`removal`]).

mod channels;
pub mod events;
mod export;
mod follows;
mod gate;
mod list;
mod marks;
mod messages;
mod removal;
mod stream;
mod view;

pub use stream::ThreadsSync;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_content::{Card, CardSource, Cards, ContentMeta, Contexts, Gates};
use una_core::validate::Checks;
use una_core::{FieldError, Id, Result};
use una_groups::events::GroupDeleted;
use una_kernel::{
    AppState, Envelope, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use una_social::kind::KindSpec;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub const KIND: &str = "thread_message";

pub mod permissions {
    pub const POST: &str = "threads.post";
    pub const EDIT_ANY: &str = "threads.edit_any";
    pub const DELETE_ANY: &str = "threads.delete_any";
}

/// Messages as the rules every kind shares see them.
pub(crate) const SPEC: KindSpec = KindSpec {
    kind: KIND,
    noun: "message",
    plural: "messages",
    create: permissions::POST,
    edit_any: permissions::EDIT_ANY,
    delete_any: permissions::DELETE_ANY,
    spam_kind: "forum-post",
    review_exempt: una_social::permissions::MODERATE,
    path: "/threads/{id}",
};

pub struct ThreadsModule;

impl Module for ThreadsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "threads",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media", "notify", "realtime", "groups"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<Cards>();
        r.requires::<Contexts>();
        r.requires::<Gates>();
        r.requires::<una_groups::Dependents>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_realtime::SyncSources>();
        r.requires::<una_social::ModerationRegistry>();
        r.settings::<ThreadsSettings>();
        install(r);
        declare_permissions(r);
        r.on(
            "delete_context",
            |state: AppState, e: Envelope<GroupDeleted>| async move {
                Ok(removal::queue(&state, e.event.group_id).await?)
            },
        );
        r.job::<removal::DeleteContext>();
        follows::register(r);
        marks::register(r);
        stream::register(r);
        r.routes(
            OpenApiRouter::new()
                .merge(channels::routes())
                .merge(messages::routes())
                .merge(follows::routes())
                .merge(marks::routes())
                .merge(list::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        let contexts = state.ext::<Contexts>();
        state
            .ext::<Gates>()
            .install(Arc::new(gate::Channels { contexts }));
        state.ext::<Cards>().install(KIND, Arc::new(MessageCards));
        state
            .ext::<una_social::ModerationRegistry>()
            .install(KIND, Arc::new(Posted));
        state
            .ext::<una_groups::Dependents>()
            .install(Arc::new(removal::ChannelsOfGroups));
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::ThreadsExport))?;
        state
            .ext::<una_realtime::SyncSources>()
            .install(Arc::new(stream::ThreadsSync));
        una_social::kind::install_path(&state, &SPEC);
        Ok(())
    });
}

fn declare_permissions(r: &mut Registrar<'_>) {
    let permission = |key, description, granted_to, quota| PermissionSpec {
        key,
        description,
        granted_to,
        quota,
        sensitive: false,
    };
    r.permission(permission(
        permissions::POST,
        "Start threads and reply in the channels of their groups.",
        roles::PARTICIPANTS,
        Some(Quota {
            count: 600,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::EDIT_ANY,
        "Edit any message in threads.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::DELETE_ANY,
        "Delete any message in threads.",
        roles::STAFF,
        None,
    ));
}

/// A message held for a moderator is posted once it is approved, and not
/// again when an edit had it held once more. It isn't announced as other
/// items are: no feed shows it.
struct Posted;

impl una_social::ModerationHooks for Posted {
    fn approved<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let place = sqlx::query!(
                r#"SELECT channel_id AS "channel_id: Id", parent_id AS "parent_id: Id"
                   FROM thread_messages WHERE id = $1 AND posted_at = now()"#,
                item.id.get(),
            )
            .fetch_optional(&mut *conn)
            .await?;
            // The approval, in this transaction, was what showed it first.
            if let Some(place) = place {
                let posted = events::MessagePosted {
                    message_id: item.id,
                    channel_id: place.channel_id,
                    parent_id: place.parent_id,
                    author_id: item.author_id,
                };
                una_kernel::publish(conn, state.ids(), &posted).await?;
            }
            Ok(false)
        })
    }
}

/// The start of a message, for what shows one outside its channel to those
/// who may read it: a notification, a report. No feed holds one, so none is
/// kept.
struct MessageCards;

impl CardSource for MessageCards {
    fn table(&self) -> &'static str {
        "thread_messages"
    }

    fn cacheable(&self) -> bool {
        false
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT m.id AS "id: Id", left(r.body_text, 280) AS "text!"
                   FROM thread_messages m
                   JOIN thread_revisions r ON r.message_id = m.content_id AND r.revision = m.revision
                   WHERE m.id = ANY($1)"#,
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        text: r.text,
                        ..Card::default()
                    };
                    (r.id, card)
                })
                .collect())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ThreadsSettings {
    /// The most channels a group has, the archived ones counted.
    pub max_channels: u32,
    /// How many levels of replies a thread goes down.
    pub max_depth: u32,
    /// The most uploads a message shows.
    pub max_media: u32,
    /// Hold new messages until a moderator approves them.
    pub review_new: bool,
}

impl Default for ThreadsSettings {
    fn default() -> Self {
        Self {
            max_channels: 100,
            max_depth: 50,
            max_media: 20,
            review_new: false,
        }
    }
}

impl SettingsGroup for ThreadsSettings {
    const KEY: &'static str = "threads";
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut checks = Checks::default();
        for (field, value, range) in [
            ("max_channels", self.max_channels, 1..=500),
            ("max_depth", self.max_depth, 1..=100),
            ("max_media", self.max_media, 0..=50),
        ] {
            checks.fail_if(
                !range.contains(&value),
                field,
                "out_of_range",
                format!("Must be {} to {}.", range.start(), range.end()),
            );
        }
        checks.finish(())
    }
}
