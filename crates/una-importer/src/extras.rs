//! What UNA attaches to items, and its invitations: polls with their votes,
//! link previews, invitations and requests for one.
//!
//! - UNA lets an item carry several polls; una-rs keeps one, the first, and
//!   counts the rest as skipped. Counts are recomputed from the imported
//!   votes, one per voter.
//! - Link previews keep UNA's title and text. Their pictures are UNA
//!   storage files, which aren't imported yet, so imported previews have
//!   none; nothing is fetched during an import.
//! - Invitation codes are stored hashed, so links already sent keep
//!   working. UNA's shareable links work any number of times; here every
//!   invitation is used once, which the report notes.

use std::collections::{BTreeSet, HashSet};

use anyhow::Context as _;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_core::Id;

use crate::map::Entity;
use crate::source::{clip, count_if_installed, int, missing_table, rows_if_installed, text, time};
use crate::{BATCH, Import};

/// The modules whose items carry polls and links, with their tables.
struct Source {
    target: Entity,
    /// Distinguishes the modules' poll ids, which overlap.
    key: i64,
    polls: &'static str,
    answers: &'static str,
    votes: &'static str,
    links: &'static str,
    /// Table and item column joining links to items.
    link_items: (&'static str, &'static str),
    /// How many votes and links UNA has.
    votes_count: &'static str,
    links_count: &'static str,
}

const SOURCES: [Source; 3] = [
    Source {
        target: Entity::Post,
        key: 0,
        polls: "bx_posts_polls",
        answers: "bx_posts_polls_answers",
        votes: "bx_posts_polls_answers_votes_track",
        links: "bx_posts_links",
        link_items: ("bx_posts_links2content", "content_id"),
        votes_count: "SELECT COUNT(*) FROM bx_posts_polls_answers_votes_track",
        links_count: "SELECT COUNT(*) FROM bx_posts_links2content",
    },
    Source {
        target: Entity::FeedPost,
        key: 1,
        polls: "bx_timeline_polls",
        answers: "bx_timeline_polls_answers",
        votes: "bx_timeline_polls_answers_votes_track",
        links: "bx_timeline_links",
        link_items: ("bx_timeline_links2events", "event_id"),
        votes_count: "SELECT COUNT(*) FROM bx_timeline_polls_answers_votes_track",
        links_count: "SELECT COUNT(*) FROM bx_timeline_links2events",
    },
    Source {
        target: Entity::Discussion,
        key: 2,
        polls: "bx_forum_polls",
        answers: "bx_forum_polls_answers",
        votes: "bx_forum_polls_answers_votes_track",
        links: "bx_forum_links",
        link_items: ("bx_forum_links2content", "content_id"),
        votes_count: "SELECT COUNT(*) FROM bx_forum_polls_answers_votes_track",
        links_count: "SELECT COUNT(*) FROM bx_forum_links2content",
    },
];

/// What one module's keys span.
const KEYS: i64 = 10_000_000_000;

/// Legacy keys of one module's rows, apart from the others'.
fn keyed(source: &Source, legacy: i64) -> i64 {
    source.key * KEYS + legacy
}

/// Whether `key` is of one of this module's rows.
fn of(source: &Source, key: i64) -> bool {
    key / KEYS == source.key
}

/// Where the rows' `column` names something of `entity` brought before.
fn remembered(
    import: &Import<'_>,
    entity: Entity,
    source: &Source,
    rows: &[MySqlRow],
    column: &str,
) -> Vec<i64> {
    rows.iter()
        .filter_map(|r| import.id(entity, keyed(source, int(r, column))))
        .map(Id::get)
        .collect()
}

/// Of the items the rows' `column` names, those deleted here.
async fn gone_items(
    import: &Import<'_>,
    target: Entity,
    rows: &[MySqlRow],
    column: &str,
) -> anyhow::Result<HashSet<Id>> {
    let items: Vec<i64> = rows
        .iter()
        .filter_map(|r| import.id(target, int(r, column)))
        .map(Id::get)
        .collect();
    crate::content::gone(import, &items).await
}

/// Of the polls brought before, those with no row: taken off their item
/// here, or erased with it. A full run forgets the ones it removes.
async fn gone_polls(import: &Import<'_>, polls: &[i64]) -> anyhow::Result<HashSet<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT u.id AS "id!: Id" FROM UNNEST($1::bigint[]) AS u (id)
           WHERE NOT EXISTS (SELECT 1 FROM polls p WHERE p.id = u.id)"#,
        polls,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .collect())
}

/// Of the poll options brought before, those that went with their poll.
async fn gone_options(conn: &mut PgConnection, options: &[i64]) -> anyhow::Result<HashSet<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT u.id AS "id!: Id" FROM UNNEST($1::bigint[]) AS u (id)
           WHERE NOT EXISTS (SELECT 1 FROM poll_options o WHERE o.id = u.id)"#,
        options,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect())
}

pub(crate) async fn polls(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Poll.name();
    for source in &SOURCES {
        let mark = format!("{}:id", source.polls);
        let mut after = import.mark(&mark).await?;
        let sql = format!(
            "SELECT id, content_id, text FROM {} WHERE id > ? ORDER BY id LIMIT ?",
            source.polls
        );
        loop {
            // The table comes from the list above; it may not exist.
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await;
            let rows = rows_if_installed(rows)?;
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            let items = gone_items(import, source.target, &rows, "content_id").await?;
            let brought = remembered(import, Entity::Poll, source, &rows, "id");
            let gone = gone_polls(import, &brought).await?;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts(name).read += 1;
                let legacy = keyed(source, int(row, "id"));
                let Some(item) = import.id(source.target, int(row, "content_id")) else {
                    import.report.skip(name, "no_item");
                    continue;
                };
                let poll = import.id(Entity::Poll, legacy);
                if items.contains(&item) || poll.is_some_and(|p| gone.contains(&p)) {
                    import.report.skip(name, "deleted_in_una_rs");
                    continue;
                }
                let question = clip(text(row, "text").trim(), 300);
                if question.is_empty() {
                    import.report.skip(name, "empty");
                    continue;
                }
                let id = Entity::Poll.id(legacy, 0);
                let kept = sqlx::query_scalar!(
                    r#"INSERT INTO polls (id, content_id, question) VALUES ($1, $2, $3)
                       ON CONFLICT (content_id) DO UPDATE SET question = EXCLUDED.question
                       WHERE polls.id = EXCLUDED.id
                       RETURNING id"#,
                    id.get(),
                    item.get(),
                    question,
                )
                .fetch_optional(&mut *tx)
                .await?;
                if kept.is_none() {
                    import.report.skip(name, "second_poll_on_item");
                    continue;
                }
                import.remember(Entity::Poll, legacy, id);
                import.report.counts(name).imported += 1;
            }
            tx.commit().await?;
            import.flush().await?;
        }
        import.set_mark(&mark, after).await?;
        answers(import, source).await?;
        votes(import, source).await?;
    }
    recount_polls(import).await?;
    remove_polls(import).await
}

async fn answers(import: &mut Import<'_>, source: &Source) -> anyhow::Result<()> {
    let name = Entity::PollOption.name();
    let mark = format!("{}:id", source.answers);
    let mut after = import.mark(&mark).await?;
    let sql = format!(
        "SELECT id, poll_id, title FROM {} WHERE id > ? ORDER BY id LIMIT ?",
        source.answers
    );
    loop {
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await;
        let rows = rows_if_installed(rows)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let polls = remembered(import, Entity::Poll, source, &rows, "poll_id");
        let gone = gone_polls(import, &polls).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = keyed(source, int(row, "id"));
            let Some(poll) = import.id(Entity::Poll, keyed(source, int(row, "poll_id"))) else {
                import.report.skip(name, "no_poll");
                continue;
            };
            if gone.contains(&poll) {
                import.report.skip(name, "deleted_in_una_rs");
                continue;
            }
            let title = clip(text(row, "title").trim(), 200);
            if title.is_empty() {
                import.report.skip(name, "empty");
                continue;
            }
            let id = Entity::PollOption.id(legacy, 0);
            // Answers come in id order, which is the order they were added;
            // a new one goes last.
            sqlx::query!(
                "INSERT INTO poll_options (id, poll_id, position, title)
                 VALUES ($1, $2, (SELECT count(*) FROM poll_options WHERE poll_id = $2)::smallint, $3)
                 ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title",
                id.get(),
                poll.get(),
                title,
            )
            .execute(&mut *tx)
            .await?;
            import.remember(Entity::PollOption, legacy, id);
            import.report.counts(name).imported += 1;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark(&mark, after).await
}

/// What votes and links are counted as.
const VOTE: &str = "poll_vote";
const LINK: &str = "link";

async fn votes(import: &mut Import<'_>, source: &Source) -> anyhow::Result<()> {
    // The votes this run read: one that is here already is a second one of
    // the member's only when the run brought it, or found it, before.
    let mut seen: HashSet<(Id, Id)> = HashSet::new();
    let mark = format!("{}:id", source.votes);
    let mut after = import.mark(&mark).await?;
    let sql = format!(
        "SELECT id, object_id, author_id, date FROM {} WHERE id > ? ORDER BY id LIMIT ?",
        source.votes
    );
    loop {
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await;
        let rows = rows_if_installed(rows)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        let voters: Vec<i64> = rows
            .iter()
            .filter_map(|r| import.id(Entity::Profile, int(r, "author_id")))
            .map(Id::get)
            .collect();
        let gone = crate::people::gone(&mut *tx, &voters).await?;
        let options = remembered(import, Entity::PollOption, source, &rows, "object_id");
        let options = gone_options(&mut tx, &options).await?;
        for row in &rows {
            import.report.counts(VOTE).read += 1;
            let option = import.id(Entity::PollOption, keyed(source, int(row, "object_id")));
            let voter = import.id(Entity::Profile, int(row, "author_id"));
            let (Some(option), Some(voter)) = (option, voter) else {
                import.report.skip(VOTE, "no_option_or_voter");
                continue;
            };
            if gone.contains(&voter) || options.contains(&option) {
                import.report.skip("poll_vote", "deleted_in_una_rs");
                continue;
            }
            // One vote per voter and poll, as una-rs counts them.
            // `held`: this very vote was here before.
            let vote = sqlx::query!(
                r#"WITH added AS (
                     INSERT INTO poll_votes (poll_id, profile_id, option_id, created_at)
                     SELECT poll_id, $2, id, COALESCE($3, now()) FROM poll_options WHERE id = $1
                     ON CONFLICT DO NOTHING RETURNING 1)
                   SELECT EXISTS (SELECT 1 FROM added) AS "added!",
                          EXISTS (SELECT 1 FROM poll_votes WHERE option_id = $1 AND profile_id = $2) AS "held!""#,
                option.get(),
                voter.get(),
                time(int(row, "date")),
            )
            .fetch_one(&mut *tx)
            .await?;
            if vote.added {
                import.report.counts(VOTE).imported += 1;
                seen.insert((option, voter));
            } else if !vote.held || !seen.insert((option, voter)) {
                import.report.skip(VOTE, "already_voted");
            }
        }
        tx.commit().await?;
    }
    import.set_mark(&mark, after).await
}

/// Votes and voters of imported polls, from their votes.
async fn recount_polls(import: &mut Import<'_>) -> anyhow::Result<()> {
    let ids: Vec<i64> = import
        .legacy_ids(Entity::Poll)
        .into_iter()
        .map(|(_, id)| id.get())
        .collect();
    sqlx::query!(
        "UPDATE poll_options o SET votes = (SELECT count(*) FROM poll_votes v WHERE v.option_id = o.id)
         WHERE o.poll_id = ANY($1)",
        &ids
    )
    .execute(import.state.db().rw())
    .await?;
    sqlx::query!(
        "UPDATE polls p SET voters = (SELECT count(*) FROM poll_votes v WHERE v.poll_id = p.id) WHERE p.id = ANY($1)",
        &ids
    )
    .execute(import.state.db().rw())
    .await?;
    Ok(())
}

/// On a full run, polls the source no longer has.
async fn remove_polls(import: &mut Import<'_>) -> anyhow::Result<()> {
    if !import.full {
        return Ok(());
    }
    let brought = import.legacy_ids(Entity::Poll);
    let mut present = BTreeSet::new();
    for source in &SOURCES {
        let sql = format!("SELECT CAST(id AS SIGNED) FROM {}", source.polls);
        match sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
            .fetch_all(&import.source)
            .await
        {
            Ok(ids) => present.extend(ids.into_iter().map(|id| keyed(source, id))),
            // A site without the module, unless polls of it were brought:
            // then the run stops here and deletes none of them.
            Err(e) if missing_table(&e) && !brought.iter().any(|b| of(source, b.0)) => {}
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("reading which of `{}` UNA still has", source.polls));
            }
        }
    }
    let gone: Vec<(i64, Id)> = brought
        .into_iter()
        .filter(|(legacy, _)| !present.contains(legacy))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
    sqlx::query!("DELETE FROM polls WHERE id = ANY($1)", &ids)
        .execute(import.state.db().rw())
        .await?;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.report.counts(Entity::Poll.name()).removed += legacy.len() as u64;
    import.forget(Entity::Poll, &legacy).await
}

pub(crate) async fn links(import: &mut Import<'_>) -> anyhow::Result<()> {
    for source in &SOURCES {
        let (joins, item_column) = source.link_items;
        let mark = format!("{joins}:id");
        let mut after = import.mark(&mark).await?;
        // The links this run read, as `votes` keeps its votes.
        let mut seen: HashSet<(Id, i64)> = HashSet::new();
        let sql = format!(
            "SELECT j.id, j.{item_column} AS item_id, l.url, l.title, l.text, l.added
             FROM {joins} j LEFT JOIN {} l ON l.id = j.link_id
             WHERE j.id > ? ORDER BY j.id LIMIT ?",
            source.links
        );
        loop {
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await;
            let rows = rows_if_installed(rows)?;
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            let gone = gone_items(import, source.target, &rows, "item_id").await?;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts(LINK).read += 1;
                let Some(item) = import.id(source.target, int(row, "item_id")) else {
                    import.report.skip(LINK, "no_item");
                    continue;
                };
                if gone.contains(&item) {
                    import.report.skip("link", "deleted_in_una_rs");
                    continue;
                }
                let Some(url) = una_social::extract_urls(&text(row, "url"), 1).pop() else {
                    import.report.skip(LINK, "not_a_web_address");
                    continue;
                };
                let title = clip(text(row, "title").trim(), 300);
                let description =
                    clip(&una_content::html::sanitize(&text(row, "text")).text, 1_000);
                let added = time(int(row, "added"));
                // A preview una-rs fetched itself is kept as it is, and one
                // that is there isn't written: an update, even of nothing,
                // makes the cards of every item that shows it again.
                let link = sqlx::query_scalar!(
                    r#"WITH added AS (
                           INSERT INTO link_previews (id, url, state, title, description, fetched_at)
                           VALUES ($1, $2, 'ready', $3, $4, COALESCE($5, now()))
                           ON CONFLICT (url) DO NOTHING
                           RETURNING id)
                       SELECT id AS "id!" FROM added
                       UNION ALL SELECT id FROM link_previews WHERE url = $2
                       LIMIT 1"#,
                    import.state.new_id()?.get(),
                    url,
                    title,
                    description.trim(),
                    added,
                )
                .fetch_one(&mut *tx)
                .await?;
                let shown = sqlx::query!(
                    "INSERT INTO content_links (content_id, link_id, position)
                     VALUES ($1, $2, (SELECT count(*) FROM content_links WHERE content_id = $1)::smallint)
                     ON CONFLICT DO NOTHING",
                    item.get(),
                    link,
                )
                .execute(&mut *tx)
                .await?;
                if !seen.insert((item, link)) {
                    import.report.skip(LINK, "same_link");
                } else if shown.rows_affected() > 0 {
                    import.report.counts(LINK).imported += 1;
                }
            }
            tx.commit().await?;
        }
        import.set_mark(&mark, after).await?;
    }
    Ok(())
}

/// Counts the votes and links UNA has, and those of imported polls and
/// items here.
pub(crate) async fn totals(import: &mut Import<'_>) -> anyhow::Result<()> {
    let (mut votes, mut links) = (0, 0);
    for source in &SOURCES {
        votes += count_if_installed(&import.source, source.votes_count).await?;
        links += count_if_installed(&import.source, source.links_count).await?;
    }
    let voted = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM poll_votes v
           JOIN import_ids i ON i.entity = $1 AND i.id = v.poll_id"#,
        Entity::Poll.name(),
    )
    .fetch_one(import.state.db().rw())
    .await?;
    let items: Vec<String> = SOURCES.iter().map(|s| s.target.name().to_owned()).collect();
    let shown = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM content_links l
           JOIN import_ids i ON i.entity = ANY($1) AND i.id = l.content_id"#,
        &items,
    )
    .fetch_one(import.state.db().rw())
    .await?;
    import.report.hold(VOTE, votes, voted);
    import.report.hold(LINK, links, shown);
    Ok(())
}

pub(crate) async fn invites(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Invite.name();
    let mark = "bx_inv_invites:id";
    let mut after = import.mark(mark).await?;
    loop {
        // UNA keeps a code's expiry with the code in `sys_keys`. The row
        // comes whole: `multi` is UNA 15's, and one without it is used once.
        // The tables' collations can differ, which a plain join refuses.
        let rows = sqlx::query(
            "SELECT i.*, i.`key` AS code, k.expire
             FROM bx_inv_invites i LEFT JOIN sys_keys k
                 ON k.`key` = CONVERT(i.`key` USING utf8mb4) COLLATE utf8mb4_unicode_ci
             WHERE i.id > ? ORDER BY i.id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await;
        let rows = rows_if_installed(rows)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            let code = text(row, "code");
            if code.trim().is_empty() {
                import.report.skip(name, "no_code");
                continue;
            }
            let inviter = match int(row, "profile_id") {
                0 => None,
                p => match import.id(Entity::Profile, p) {
                    Some(id) => Some(id),
                    None => {
                        import.report.skip(name, "no_inviter");
                        continue;
                    }
                },
            };
            if int(row, "multi") != 0 {
                import.report.note(name, "shared_link_now_single_use");
            }
            let created = int(row, "date");
            let joined = time(int(row, "date_joined"));
            // A code UNA no longer holds has expired.
            let expires = time(int(row, "expire"))
                .or(time(created))
                .unwrap_or_else(chrono::Utc::now);
            let email = Some(text(row, "email").trim().to_owned()).filter(|e| e.contains('@'));
            let joined_account = match int(row, "joined_account_id") {
                0 => None,
                a => import.id(Entity::Account, a),
            };
            let id = Entity::Invite.id(legacy, created);
            sqlx::query!(
                "INSERT INTO invites (id, inviter_id, email, token_hash, expires_at, seen_at, joined_at, joined_account_id, created_at)
                 VALUES ($1, $2, $3::text, $4, $5, $6, $7, $8, COALESCE($9, now()))
                 ON CONFLICT (id) DO UPDATE SET seen_at = EXCLUDED.seen_at, joined_at = COALESCE(invites.joined_at, EXCLUDED.joined_at),
                     joined_account_id = COALESCE(invites.joined_account_id, EXCLUDED.joined_account_id)",
                id.get(),
                inviter.map(Id::get),
                email,
                Sha256::digest(code.trim().as_bytes()).to_vec(),
                expires,
                time(int(row, "date_seen")),
                joined,
                joined_account.map(Id::get),
                time(created),
            )
            .execute(&mut *tx)
            .await?;
            import.remember(Entity::Invite, legacy, id);
            import.report.counts(name).imported += 1;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark(mark, after).await?;
    invite_requests(import).await
}

async fn invite_requests(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::InviteRequest.name();
    let mark = "bx_inv_requests:id";
    let mut after = import.mark(mark).await?;
    loop {
        let rows = sqlx::query(
            "SELECT r.id, r.name, r.email, r.text, r.date, r.status, MIN(i.id) AS invite_id
             FROM bx_inv_requests r LEFT JOIN bx_inv_invites i ON i.request_id = r.id
             WHERE r.id > ? GROUP BY r.id ORDER BY r.id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await;
        let rows = rows_if_installed(rows)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            let email = text(row, "email").trim().to_owned();
            let person = clip(text(row, "name").trim(), 100);
            if !email.contains('@') || person.is_empty() {
                import.report.skip(name, "no_email_or_name");
                continue;
            }
            // 0 is new; 1 invited, 2 seen and 3 joined all followed an approval.
            let status = if int(row, "status") == 0 {
                "pending"
            } else {
                "approved"
            };
            let invite = import.id(Entity::Invite, int(row, "invite_id"));
            let created = int(row, "date");
            let id = Entity::InviteRequest.id(legacy, created);
            // A second open request from the same address isn't kept.
            let duplicate = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM invite_requests
                                  WHERE email = $1::text::citext AND status = 'pending' AND id <> $2) AS "e!""#,
                email,
                id.get(),
            )
            .fetch_one(&mut *tx)
            .await?;
            if duplicate && status == "pending" {
                import.report.skip(name, "duplicate_pending");
                continue;
            }
            sqlx::query!(
                "INSERT INTO invite_requests (id, name, email, note, status, invite_id, created_at)
                 VALUES ($1, $2, $3::text, $4, $5::text::invite_request_status,
                         -- An earlier run's may be gone since (`invites.prune`).
                         (SELECT id FROM invites WHERE id = $6), COALESCE($7, now()))
                 ON CONFLICT (id) DO UPDATE SET status = EXCLUDED.status, invite_id = EXCLUDED.invite_id",
                id.get(),
                person,
                email,
                clip(text(row, "text").trim(), 1_000),
                status,
                invite.map(Id::get),
                time(created),
            )
            .execute(&mut *tx)
            .await?;
            import.remember(Entity::InviteRequest, legacy, id);
            import.report.counts(name).imported += 1;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark(mark, after).await
}
