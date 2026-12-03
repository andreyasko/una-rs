//! `content.json` in a member's export: what the account's profiles wrote
//! and marked. Every item of every kind with its card (title and text, as
//! feeds show it; kinds whose whole body a card doesn't carry add it in
//! their own part), its tags, its poll and whom it was shown to; their
//! comments; the reactions, votes, favorites and poll answers they gave;
//! the reports they made; and their default audience. Others' items appear
//! by id only, as what was commented on, reacted to or reported.

use std::collections::HashMap;

use futures::future::BoxFuture;
use una_content::Cards;
use una_core::{Id, Result};
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

/// Cards read in one go.
const CARD_PAGE: usize = 500;

pub(crate) struct ContentExport;

impl ExportSource for ContentExport {
    fn name(&self) -> &'static str {
        "content"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            let (items, people) = written(state, &profiles).await?;
            let comments = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', c.id::text, 'profile', c.author_id::text, 'on', m.target_id::text,
                       'reply_to', m.parent_id::text, 'body', m.body, 'state', c.state,
                       'created_at', c.created_at, 'edited_at', m.edited_at
                   ) ORDER BY c.id), '[]') AS "rows!"
                   FROM content c JOIN comments m ON m.id = c.id
                   WHERE c.author_id = ANY($1) AND m.erased_at IS NULL"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let marks = marks_given(state, &profiles).await?;
            // What they reported and why; not what moderators decided by
            // name, which is theirs.
            let reports = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'profile', reporter_id::text, 'subject_type', subject_type,
                       'subject', target_id::text, 'reason', reason, 'note', note,
                       'status', status, 'at', created_at, 'handled_at', handled_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM reports WHERE reporter_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let defaults = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'audience', audience, 'since', updated_at
                   ) ORDER BY profile_id), '[]') AS "rows!"
                   FROM content_defaults WHERE profile_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({
                    "items": items,
                    "comments": comments,
                    "reactions": marks["reactions"],
                    "votes": marks["votes"],
                    "favorites": marks["favorites"],
                    "poll_answers": marks["poll_answers"],
                    "reports": reports,
                    "default_audience": defaults,
                }),
                people,
                files: Vec::new(),
            })
        })
    }
}

/// The items `profiles` wrote, each with its card, and the people they
/// were shown to.
async fn written(state: &AppState, profiles: &[i64]) -> Result<(Vec<serde_json::Value>, Vec<Id>)> {
    let items = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.kind, jsonb_build_object(
                       'id', c.id::text, 'kind', c.kind, 'profile', c.author_id::text,
                       'anonymous', c.anonymous, 'in', c.context_id::text, 'audience', c.audience,
                       'state', c.state, 'moderation', c.moderation, 'publish_at', c.publish_at,
                       'published_at', c.published_at, 'comments_enabled', c.comments_enabled,
                       'created_at', c.created_at, 'updated_at', c.updated_at,
                       'shown_to_roles', c.selected_roles,
                       'shown_to', (SELECT coalesce(jsonb_agg(k.profile_id::text ORDER BY k.profile_id), '[]')
                                    FROM content_picks k WHERE k.content_id = c.id),
                       'tags', (SELECT coalesce(jsonb_agg(t.name ORDER BY t.name), '[]')
                                FROM content_tags ct JOIN tags t ON t.id = ct.tag_id
                                WHERE ct.content_id = c.id),
                       'poll', (SELECT jsonb_build_object(
                                    'question', p.question, 'voters', p.voters,
                                    'options', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                                    'id', o.id::text, 'title', o.title, 'votes', o.votes
                                                ) ORDER BY o.position), '[]')
                                                FROM poll_options o WHERE o.poll_id = p.id))
                                FROM polls p WHERE p.content_id = c.id)
                   ) AS "row!"
                   FROM content c
                   WHERE c.author_id = ANY($1) AND c.kind <> 'comment'
                   ORDER BY c.id"#,
        profiles,
    )
    .fetch_all(state.db().rw())
    .await?;
    let cards = state.ext::<Cards>();
    let mut card_of = HashMap::new();
    let keyed: Vec<(Id, String)> = items.iter().map(|i| (i.id, i.kind.clone())).collect();
    for page in keyed.chunks(CARD_PAGE) {
        card_of.extend(cards.load_fresh(state, page).await?);
    }
    let mut people = Vec::new();
    let items: Vec<serde_json::Value> = items
        .into_iter()
        .map(|item| {
            let mut row = item.row;
            people.extend(
                row["shown_to"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|id| id.as_str()?.parse::<Id>().ok()),
            );
            if let (Some(card), Some(object)) = (card_of.remove(&item.id), row.as_object_mut()) {
                object.insert("title".into(), card.title.into());
                object.insert("text".into(), card.text.into());
                object.insert("body_html".into(), card.body_html.into());
            }
            row
        })
        .collect();
    Ok((items, people))
}

/// The reactions, votes, favorites and poll answers `profiles` gave.
async fn marks_given(state: &AppState, profiles: &[i64]) -> Result<serde_json::Value> {
    Ok(sqlx::query_scalar!(
        r#"SELECT jsonb_build_object(
                       'reactions', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                         'profile', profile_id::text, 'on', target_id::text,
                                         'reaction', kind, 'at', created_at
                                     ) ORDER BY created_at), '[]')
                                     FROM reactions WHERE profile_id = ANY($1)),
                       'votes', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                     'profile', profile_id::text, 'on', target_id::text,
                                     'value', value, 'at', created_at
                                 ) ORDER BY created_at), '[]')
                                 FROM votes WHERE profile_id = ANY($1)),
                       'favorites', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                         'profile', profile_id::text, 'item', content_id::text,
                                         'at', created_at
                                     ) ORDER BY created_at), '[]')
                                     FROM favorites WHERE profile_id = ANY($1)),
                       'poll_answers', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                            'profile', v.profile_id::text, 'item', p.content_id::text,
                                            'option', v.option_id::text, 'at', v.created_at
                                        ) ORDER BY v.created_at), '[]')
                                        FROM poll_votes v JOIN polls p ON p.id = v.poll_id
                                        WHERE v.profile_id = ANY($1))
                   ) AS "marks!""#,
        profiles,
    )
    .fetch_one(state.db().rw())
    .await?)
}
