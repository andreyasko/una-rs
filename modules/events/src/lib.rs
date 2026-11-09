//! Events: titled content with a start, an optional end, a place or a
//! link, and members who say they're going.
//!
//! An event is a content kind like a post: it has the same audience,
//! groups, moderation, comments, reactions, search and timeline entry.
//! Publishing announces the shared `ItemPublished`, which the timeline
//! records.
//!
//! Deliberate differences from UNA, whose events were profiles:
//! - No event feed, repeating intervals, questionnaires, sessions or paid
//!   tickets.
//! - Joining is an answer, `going` or `maybe`, that needs no approval. A
//!   `capacity` caps who's going; nobody's refused a `maybe`.
//! - Answers close once the event is over.

mod api;
mod attendance;
mod browse;
mod dashboard;
pub mod events;
mod view;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_content::{Card, CardSource, Cards, ContentState, ItemPublished};
use una_core::{FieldError, Id};
use una_kernel::{
    AppState, BlockSpec, FieldHint, FormMethod, FormSpec, ItemListParams, ItemParams, Manifest,
    Module, PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use attendance::{Attendee, RsvpStatus};
pub use view::Event;

pub const KIND: &str = "event";

pub mod permissions {
    pub const CREATE: &str = "events.create";
    pub const EDIT_ANY: &str = "events.edit_any";
    pub const DELETE_ANY: &str = "events.delete_any";
}

pub struct EventsModule;

impl Module for EventsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "events",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<EventsSettings>();
        r.extension(|state: AppState| async move {
            state.ext::<Cards>().install(KIND, Arc::new(EventCards));
            state
                .ext::<una_social::ModerationRegistry>()
                .install(KIND, Arc::new(EventModeration));
            Ok(EventsInstalled)
        });
        let permission = |key, description, granted_to, quota| PermissionSpec {
            key,
            description,
            granted_to,
            quota,
        };
        r.permission(permission(
            permissions::CREATE,
            "Create events.",
            roles::MEMBERS,
            Some(Quota {
                count: 30,
                period_secs: 3_600,
            }),
        ));
        r.permission(permission(
            permissions::EDIT_ANY,
            "Edit anyone's events.",
            roles::STAFF,
            None,
        ));
        r.permission(permission(
            permissions::DELETE_ANY,
            "Delete anyone's events.",
            roles::STAFF,
            None,
        ));
        r.block(BlockSpec::new::<browse::ListBlock>(
            "events.list",
            "Upcoming or past events, by author or group.",
            "/events",
            true,
        ));
        r.block(BlockSpec::new::<ItemParams>(
            "events.view",
            "One event with its description.",
            "/events/{id}",
            false,
        ));
        r.block(BlockSpec::new::<ItemListParams>(
            "events.attendees",
            "Who's going to an event, or may go.",
            "/events/{id}/attendees",
            true,
        ));
        r.form(FormSpec::new::<api::NewEvent>(
            "events.new",
            "Create an event.",
            FormMethod::Post,
            "/events",
            Some(permissions::CREATE),
            const {
                &[
                    FieldHint::new("title", Widget::Text),
                    FieldHint::new("summary", Widget::Textarea),
                    FieldHint::new("body_html", Widget::RichText),
                    FieldHint::new("cover_media_id", Widget::Media),
                    FieldHint::new("media_ids", Widget::Media),
                    FieldHint::new("starts_at", Widget::DateTime),
                    FieldHint::new("ends_at", Widget::DateTime),
                    FieldHint::new("all_day", Widget::Toggle),
                    FieldHint::new("timezone", Widget::Text),
                    FieldHint::new("location", Widget::Text),
                    FieldHint::new("online_url", Widget::Text),
                    FieldHint::new("capacity", Widget::Number),
                    FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("status", Widget::Select),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        ));
        r.form(
            FormSpec::new::<api::EventChanges>(
                "events.edit",
                "Edit an event.",
                FormMethod::Patch,
                "/events/{id}",
                None,
                const {
                    &[
                        FieldHint::new("title", Widget::Text),
                        FieldHint::new("summary", Widget::Textarea),
                        FieldHint::new("body_html", Widget::RichText),
                        FieldHint::new("cover_media_id", Widget::Media),
                        FieldHint::new("media_ids", Widget::Media),
                        FieldHint::new("starts_at", Widget::DateTime),
                        FieldHint::new("ends_at", Widget::DateTime),
                        FieldHint::new("all_day", Widget::Toggle),
                        FieldHint::new("timezone", Widget::Text),
                        FieldHint::new("location", Widget::Text),
                        FieldHint::new("online_url", Widget::Text),
                        FieldHint::new("capacity", Widget::Number),
                        FieldHint::new("audience", Widget::Select),
                        FieldHint::new("status", Widget::Select).from("state"),
                        FieldHint::new("comments_enabled", Widget::Toggle),
                    ]
                },
            )
            .source("/events/{id}"),
        );
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(browse::routes())
                .merge(attendance::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        dashboard::install(r);
    }
}

/// Marker extension: the card source is installed.
pub struct EventsInstalled;

/// A held event approved in the shared queue is announced, once it's
/// published.
struct EventModeration;

impl una_social::ModerationHooks for EventModeration {
    fn approved<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(async move {
            if item.state != ContentState::Published {
                return Ok(());
            }
            let event = ItemPublished {
                item_id: item.id,
                author_id: item.author_id,
                anonymous: false,
                context_id: item.context_id,
            };
            una_kernel::publish(conn, state.ids(), &event).await?;
            Ok(())
        })
    }
}

/// Feeds show an event's title and summary.
struct EventCards;

impl CardSource for EventCards {
    fn table(&self) -> &'static str {
        "events"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", title, summary FROM events WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: Some(r.title),
                        text: r.summary,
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
pub struct EventsSettings {
    /// New events wait for a moderator before others can see them.
    pub moderate_new_events: bool,
    /// Uploads one event may have, its cover included.
    pub max_attachments: u32,
}

impl Default for EventsSettings {
    fn default() -> Self {
        Self {
            moderate_new_events: false,
            max_attachments: 20,
        }
    }
}

impl SettingsGroup for EventsSettings {
    const KEY: &'static str = "events";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        if (1..=100).contains(&self.max_attachments) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_attachments",
                "out_of_range",
                "Must be 1 to 100.",
            )])
        }
    }
}
