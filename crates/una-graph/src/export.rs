//! `graph.json` in a member's export: the ties of the account's profiles.
//! Whom they follow and who follows them, their friends and friend requests
//! either way, and whom they block and mute. Never who blocks or mutes
//! them: that is the other person's choice, kept from them in the app too.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource, ids_at};
use una_kernel::AppState;

pub(crate) struct GraphExport;

impl ExportSource for GraphExport {
    fn name(&self) -> &'static str {
        "graph"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            let following = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', follower_id::text, 'follows', followee_id::text, 'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM follows WHERE follower_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let followers = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', followee_id::text, 'follower', follower_id::text, 'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM follows WHERE followee_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let friends = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', CASE WHEN a_id = ANY($1) THEN a_id ELSE b_id END::text,
                       'friend', CASE WHEN a_id = ANY($1) THEN b_id ELSE a_id END::text,
                       'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM friendships WHERE a_id = ANY($1) OR b_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let requests = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'from', from_id::text, 'to', to_id::text,
                       'sent', from_id = ANY($1), 'at', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM friend_requests WHERE from_id = ANY($1) OR to_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let blocks = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', blocker_id::text, 'blocked', blocked_id::text, 'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM blocks WHERE blocker_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let mutes = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', muter_id::text, 'muted', muted_id::text, 'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM mutes WHERE muter_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let mut people = ids_at(&following, "follows");
            people.extend(ids_at(&followers, "follower"));
            people.extend(ids_at(&friends, "friend"));
            people.extend(ids_at(&requests, "from"));
            people.extend(ids_at(&requests, "to"));
            people.extend(ids_at(&blocks, "blocked"));
            people.extend(ids_at(&mutes, "muted"));
            Ok(ExportPart {
                data: serde_json::json!({
                    "following": following,
                    "followers": followers,
                    "friends": friends,
                    "friend_requests": requests,
                    "blocked": blocks,
                    "muted": mutes,
                }),
                people,
                files: Vec::new(),
            })
        })
    }
}
