//! Guardrails for what keeps una-rs fast as modules are added (AGENTS.md,
//! "Performance rules"):
//!
//! - Every paginated route costs a fixed number of queries: a page of 3
//!   items makes as many as a page of 1, and no more than its budget, both
//!   with the caches on (as servers run) and off (what a cold server or a
//!   cache miss costs). A new list route fails here until it has an entry
//!   in [`BUDGETS`] and seeded data.
//! - Every card source that's kept in memory and in prebuilt documents has
//!   the triggers that keep those copies current.
//!
//! And for what the API promises its clients (docs/api-versioning.md): a
//! deprecated operation says when it was deprecated and when it stops
//! working, with at least six months between them.
//!
//! And for the access model (docs/access-model.md): checks ask for a
//! declared permission, never for a role by name, outside the files that
//! decide who holds roles ([`NAMES_ROLES`]), nor for the roles a
//! permission is granted to by default ([`READS_DEFAULTS`]).
//!
//! The checks are `una_testkit::guardrails`, which a site outside this
//! repository runs over the modules it adds. What is this repository's
//! own is here: the budgets, the short lists, the deprecations given short
//! notice and the world they are measured in.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::BTreeSet;
use std::io::Cursor;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_kernel::Registry;
use una_testkit::guardrails::{self, Guardrails};
use una_testkit::isolation;
use una_testkit::{Auth, Member, TestApp};

/// Who requests a route.
#[derive(Debug, Clone, Copy)]
enum As {
    Guest,
    /// A member with content, friends, groups, invites and agent chats.
    Ana,
    /// A member who reacted to, commented on and saved ana's posts.
    Bob,
    /// An admin.
    Boss,
}

/// A paginated route's query budget: at most `warm` queries per page with
/// the caches on and `cold` with them off, whatever the page size. They
/// are what the route costs today in the seeded world; lower them when a
/// route gets cheaper, and justify raising one in review.
struct Budget {
    operation: &'static str,
    viewer: As,
    path: fn(&World) -> String,
    warm: i64,
    cold: i64,
}

const BUDGETS: &[Budget] = &[
    Budget {
        operation: "listAccounts",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/accounts".into(),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listAgentRuns",
        viewer: As::Boss,
        path: |w| format!("/api/v1/admin/agents/{}/runs", w.agent),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAgentApprovals",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/agents/approvals".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAgentRules",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/agents/rules".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAudit",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/audit".into(),
        warm: 1,
        cold: 2,
    },
    // Everything recorded about one account (a data access request), and
    // one kind of change by one actor: each its own index. The subject
    // query records the lookup first (`audit.read`), one statement more.
    Budget {
        operation: "listAudit",
        viewer: As::Boss,
        path: |w| format!("/api/v1/admin/audit?subject_account={}", w.ana.account_id),
        warm: 2,
        cold: 3,
    },
    // A time range is an id range on the keyset (ids are time-ordered),
    // read from the primary key's index, not every newer row.
    Budget {
        operation: "listAudit",
        viewer: As::Boss,
        path: |_| {
            "/api/v1/admin/audit?until=2100-01-01T00%3A00%3A00Z&since=2000-01-02T00%3A00%3A00Z"
                .into()
        },
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAudit",
        viewer: As::Boss,
        path: |w| {
            format!(
                "/api/v1/admin/audit?action=role&actor={}",
                w.boss.account_id
            )
        },
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listJobs",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/jobs".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listWorkflows",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/workflows".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listConfigRevisions",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/revisions".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listTypeManifests",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/types".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAppPacks",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/packs".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listDeclaredSignals",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/signals".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listTypeItems",
        viewer: As::Guest,
        path: |_| "/api/v1/types/job_listing/items".into(),
        warm: 3,
        cold: 4,
    },
    Budget {
        operation: "listMessageOverrides",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/i18n".into(),
        warm: 1,
        cold: 2,
    },
    // Answered from the catalogs and overrides in memory: what's left is
    // the admin check, as `listMessageOverrides` shows beside its one query.
    Budget {
        operation: "listMessageKeys",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/i18n/keys?locale=en".into(),
        warm: 0,
        cold: 1,
    },
    Budget {
        operation: "listMyAgentThreads",
        viewer: As::Ana,
        path: |w| format!("/api/v1/agents/{}/threads", w.agent),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listAlbums",
        viewer: As::Guest,
        path: |_| "/api/v1/albums".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listAlbums",
        viewer: As::Guest,
        path: |_| "/api/v1/albums?q=trip+or+family+or+pets".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listAlbumItems",
        viewer: As::Guest,
        path: |w| format!("/api/v1/albums/{}/items", w.album),
        warm: 3,
        cold: 6,
    },
    Budget {
        operation: "listReplies",
        viewer: As::Guest,
        path: |w| format!("/api/v1/comments/{}/replies", w.comment),
        warm: 4,
        cold: 5,
    },
    Budget {
        operation: "listComments",
        viewer: As::Guest,
        path: |w| format!("/api/v1/content/{}/comments", w.post),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listReactions",
        viewer: As::Guest,
        path: |w| format!("/api/v1/content/{}/reactions", w.post),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listConversations",
        viewer: As::Ana,
        path: |_| "/api/v1/conversations".into(),
        // The page with each viewer's row and unread count, then the members shown.
        warm: 2,
        cold: 4,
    },
    // Found by title or member name (`eve`, and `Crew`), in the page's query.
    Budget {
        operation: "listConversations",
        viewer: As::Ana,
        path: |_| "/api/v1/conversations?q=e".into(),
        warm: 2,
        cold: 4,
    },
    // Those holding saved messages, hidden ones too: the page's ids, then
    // their rows, which the inbox's query reads in one.
    Budget {
        operation: "listConversations",
        viewer: As::Ana,
        path: |_| "/api/v1/conversations?filter=saved".into(),
        warm: 3,
        cold: 5,
    },
    // Membership, then the page with each one's moderation; members'
    // profiles are kept in memory (cold, one query for them, and the
    // session).
    Budget {
        operation: "listConversationMembers",
        viewer: As::Ana,
        path: |w| format!("/api/v1/conversations/{}/members", w.group_conversation),
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listDiscussions",
        viewer: As::Guest,
        path: |_| "/api/v1/discussions".into(),
        warm: 5,
        cold: 7,
    },
    // Searched: the words are in the page's query, and what is pinned isn't read apart.
    Budget {
        operation: "listDiscussions",
        viewer: As::Guest,
        path: |_| "/api/v1/discussions?q=question".into(),
        warm: 4,
        cold: 6,
    },
    Budget {
        operation: "listEvents",
        viewer: As::Guest,
        path: |_| "/api/v1/events".into(),
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listEvents",
        viewer: As::Guest,
        path: |_| "/api/v1/events?q=meetup".into(),
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listEventAttendees",
        viewer: As::Guest,
        path: |w| format!("/api/v1/events/{}/attendees", w.event),
        // The event's visibility, then the page; attendees' profiles are kept in memory.
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "forYouFeed",
        viewer: As::Ana,
        path: |_| "/api/v1/feeds/for-you".into(),
        warm: 4,
        cold: 9,
    },
    Budget {
        operation: "homeFeed",
        viewer: As::Ana,
        path: |_| "/api/v1/feeds/home".into(),
        warm: 3,
        cold: 8,
    },
    Budget {
        operation: "hotFeed",
        viewer: As::Guest,
        path: |_| "/api/v1/feeds/hot".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "publicFeed",
        viewer: As::Guest,
        path: |_| "/api/v1/feeds/public".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listFiles",
        viewer: As::Guest,
        path: |_| "/api/v1/files".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listFiles",
        viewer: As::Guest,
        path: |_| "/api/v1/files?q=doc".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listGroups",
        viewer: As::Guest,
        path: |_| "/api/v1/groups".into(),
        warm: 2,
        cold: 2,
    },
    // Signed in: and bob's membership of the page's groups, for each row's
    // Join (`group_row`), one query for the page.
    Budget {
        operation: "listGroups",
        viewer: As::Bob,
        path: |_| "/api/v1/groups".into(),
        warm: 3,
        cold: 4,
    },
    Budget {
        operation: "listPeople",
        viewer: As::Guest,
        path: |_| "/api/v1/people".into(),
        warm: 1,
        cold: 1,
    },
    // Searched: a query of its own in the list's place.
    Budget {
        operation: "listPeople",
        viewer: As::Guest,
        path: |_| "/api/v1/people?q=bo".into(),
        warm: 1,
        cold: 1,
    },
    // Filtered by a list value and an age: few people have either, so the
    // ones with the rarer are read and tested.
    Budget {
        operation: "listPeople",
        viewer: As::Guest,
        path: |_| "/api/v1/people?where=gender:eq:2&where=birthday:age:18..99".into(),
        warm: 1,
        cold: 1,
    },
    // Filtered by an age alone, signed in: read the same way, and the
    // rows' Follow (`profile_row`) reads bob's ties to the page's people.
    Budget {
        operation: "listPeople",
        viewer: As::Bob,
        path: |_| "/api/v1/people?where=birthday:age:18..99".into(),
        warm: 2,
        cold: 3,
    },
    // Signed in: the people, and bob's ties to them for each row's Follow
    // (`profile_row`), one query for the page.
    Budget {
        operation: "listPeople",
        viewer: As::Bob,
        path: |_| "/api/v1/people".into(),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listGroupContent",
        viewer: As::Guest,
        path: |w| format!("/api/v1/groups/{}/content", w.group),
        warm: 2,
        cold: 2,
    },
    Budget {
        operation: "listGroupMembers",
        viewer: As::Guest,
        path: |w| format!("/api/v1/groups/{}/members", w.group),
        warm: 2,
        cold: 3,
    },
    // Signed in: bob's own membership (what he may see of the group),
    // and his ties to the page's members for each row's Follow
    // (`profile_row`).
    Budget {
        operation: "listGroupMembers",
        viewer: As::Bob,
        path: |w| format!("/api/v1/groups/{}/members", w.group),
        warm: 4,
        cold: 6,
    },
    // Channels: what the viewer may do in the group, then the page.
    Budget {
        operation: "listThreadChannels",
        viewer: As::Bob,
        path: |w| format!("/api/v1/threads/channels?context_id={}", w.group),
        warm: 5,
        cold: 8,
    },
    // The viewer's groups that have channels, then the groups.
    Budget {
        operation: "listThreadGroups",
        viewer: As::Ana,
        path: |_| "/api/v1/threads/groups".into(),
        warm: 1,
        cold: 5,
    },
    // The threads of every group of the viewer's: which are on the page,
    // what each shows, and the people and groups in them.
    Budget {
        operation: "listThreads",
        viewer: As::Bob,
        path: |_| "/api/v1/threads".into(),
        warm: 2,
        cold: 6,
    },
    Budget {
        operation: "listThreads",
        viewer: As::Bob,
        path: |_| "/api/v1/threads?filter=following".into(),
        warm: 2,
        cold: 6,
    },
    // A search reads the messages with the words first.
    Budget {
        operation: "listThreads",
        viewer: As::Bob,
        path: |_| "/api/v1/threads?q=words".into(),
        warm: 3,
        cold: 7,
    },
    // Messages: the viewer's groups, the channel, the page with what each
    // says, then authors, uploads, links and the viewer's marks.
    Budget {
        operation: "listThreadMessages",
        viewer: As::Bob,
        path: |w| format!("/api/v1/threads/channels/{}/messages", w.channel),
        warm: 4,
        cold: 10,
    },
    Budget {
        operation: "listThreadMessages",
        viewer: As::Guest,
        path: |w| {
            format!(
                "/api/v1/threads/channels/{}/messages?sort=active",
                w.channel
            )
        },
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listThreadReplies",
        viewer: As::Bob,
        path: |w| format!("/api/v1/threads/messages/{}/replies", w.thread),
        warm: 5,
        cold: 11,
    },
    Budget {
        operation: "listThreadRevisions",
        viewer: As::Bob,
        path: |w| format!("/api/v1/threads/messages/{}/revisions", w.thread),
        warm: 2,
        cold: 7,
    },
    Budget {
        operation: "listMyInvites",
        viewer: As::Ana,
        path: |_| "/api/v1/invites".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listMyOrders",
        viewer: As::Ana,
        path: |_| "/api/v1/payments/orders".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listPaymentOrders",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/payment-orders".into(),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listMySubscriptions",
        viewer: As::Ana,
        path: |_| "/api/v1/payments/subscriptions".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listInviteRequests",
        viewer: As::Boss,
        path: |_| "/api/v1/invites/requests".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listBlocks",
        viewer: As::Bob,
        path: |_| "/api/v1/me/blocks".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listMutes",
        viewer: As::Bob,
        path: |_| "/api/v1/me/mutes".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listDismissed",
        viewer: As::Bob,
        path: |_| "/api/v1/me/dismissed".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listFavorites",
        viewer: As::Bob,
        path: |_| "/api/v1/me/favorites".into(),
        warm: 1,
        cold: 4,
    },
    Budget {
        operation: "listFriendRequests",
        viewer: As::Ana,
        path: |_| "/api/v1/me/friend-requests".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listMyPosts",
        viewer: As::Ana,
        path: |_| "/api/v1/me/posts?state=published".into(),
        warm: 6,
        cold: 12,
    },
    // The queue asks once which items' audiences leave the moderator out
    // (their standing, kept with caches on), to record reading those
    // (`moderation.read`, one statement when there are any).
    Budget {
        operation: "listPendingContent",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/pending".into(),
        warm: 2,
        cold: 7,
    },
    // A page asks each type of subject on it what to show of its subjects,
    // in a fixed number of queries a type, so a page costs at most the sum
    // of the rows below past the first query. The first page is items':
    // their rows and comments' items, which of them the moderator's
    // audience leaves out (recorded when any is), and their cards.
    Budget {
        operation: "listOpenReports",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/reports".into(),
        warm: 3,
        cold: 8,
    },
    // People: their rows, and the record of reading what a profile shows
    // only to some.
    Budget {
        operation: "listOpenReports",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/reports?subject_type=profile".into(),
        warm: 2,
        cold: 4,
    },
    // Groups: their rows with their owners and the moderator's
    // membership, and the record of reading a secret one.
    Budget {
        operation: "listOpenReports",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/reports?subject_type=group".into(),
        warm: 2,
        cold: 4,
    },
    // Messages: the moderator's elevation of `messages.moderate` when
    // they hold it, the rows, and under the elevation the conversations'
    // members and the record of the read.
    Budget {
        operation: "listOpenReports",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/reports?subject_type=message".into(),
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listMessages",
        viewer: As::Ana,
        path: |w| format!("/api/v1/conversations/{}/messages", w.conversation),
        // Membership, the page with replies, upload ids and reactions, then
        // the uploads.
        warm: 3,
        cold: 5,
    },
    // From a message, the newer way.
    Budget {
        operation: "listMessages",
        viewer: As::Ana,
        path: |w| {
            format!(
                "/api/v1/conversations/{}/messages?order=newer&from={}",
                w.conversation, w.first_message
            )
        },
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "searchMessages",
        viewer: As::Ana,
        path: |w| {
            format!(
                "/api/v1/conversations/{}/messages/search?q=message",
                w.conversation
            )
        },
        // Membership, the hits, the messages as listMessages reads them,
        // then the uploads.
        warm: 4,
        cold: 6,
    },
    Budget {
        operation: "listSavedMessages",
        viewer: As::Ana,
        path: |_| "/api/v1/me/saved-messages".into(),
        // The saves, the messages as listMessages reads them, then the
        // uploads.
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "listNotifications",
        viewer: As::Ana,
        path: |_| "/api/v1/notifications".into(),
        // The page, then what its items are, with the visibility rule in
        // that one query, so a row about an item the reader may no longer
        // see names nothing. Cold, also the reader's memberships and
        // profiles (kept by acting profile) and the cards of the page's
        // kinds (kept by item; one query a kind, posts alone here).
        warm: 2,
        cold: 7,
    },
    Budget {
        operation: "listPhotos",
        viewer: As::Guest,
        path: |_| "/api/v1/photos".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listPhotos",
        viewer: As::Guest,
        path: |_| "/api/v1/photos?q=photo".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listPosts",
        viewer: As::Guest,
        path: |_| "/api/v1/posts".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listPosts",
        viewer: As::Guest,
        path: |_| "/api/v1/posts?q=tip".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listFollowers",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/followers", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listFollowing",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/following", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listFriends",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/friends", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "profileTimeline",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/timeline", w.ana_profile),
        warm: 1,
        cold: 3,
    },
    // The same four for someone signed in, whose session is read when it
    // isn't kept: what [`CLOSED_BUDGETS`] is measured against.
    Budget {
        operation: "listFollowers",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/followers", w.ana_profile),
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "listFollowing",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/following", w.ana_profile),
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "listFriends",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/friends", w.ana_profile),
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "profileTimeline",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/timeline", w.ana_profile),
        warm: 2,
        cold: 7,
    },
    Budget {
        operation: "searchContent",
        viewer: As::Guest,
        path: |_| "/api/v1/search/content?q=rust".into(),
        // Hits carry cards (one query per kind) and authors, both kept in memory.
        warm: 1,
        cold: 3,
    },
    // People found by name, signed in: the profiles, and bob's ties to
    // them for each row's Follow (`profile_row`), one query for the page.
    Budget {
        operation: "searchPeople",
        viewer: As::Bob,
        path: |_| "/api/v1/search/people?q=kite".into(),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listTagged",
        viewer: As::Guest,
        path: |_| "/api/v1/tags/rust/content".into(),
        warm: 1,
        cold: 1,
    },
    Budget {
        operation: "listVideos",
        viewer: As::Guest,
        path: |_| "/api/v1/videos".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listVideos",
        viewer: As::Guest,
        path: |_| "/api/v1/videos?q=talk".into(),
        warm: 2,
        cold: 5,
    },
];

/// The lists of a workspace, which only somebody who acts in it asks for:
/// ana, once [`seed_workspace`] has her own one.
const WORKSPACE_BUDGETS: &[Budget] = &[
    Budget {
        operation: "listWorkspaceMembers",
        viewer: As::Ana,
        path: |_| "/api/v1/workspaces/2/members".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listWorkspaceInvitations",
        viewer: As::Ana,
        path: |_| "/api/v1/workspaces/2/invitations".into(),
        warm: 1,
        cold: 2,
    },
];

/// Ana, the owner of a workspace with three people and three invitations.
async fn seed_workspace(app: &TestApp, pool: &PgPool, world: &World) {
    open_to_all(app, world).await;
    sqlx::query("DELETE FROM rate_limits")
        .execute(pool)
        .await
        .unwrap();
    app.act_elsewhere(&world.ana, "anna").await;
    for name in ["ike", "jon"] {
        app.member_elsewhere(name).await;
    }
    sqlx::query("UPDATE profiles SET workspace_role = 'owner' WHERE handle = 'anna'")
        .execute(pool)
        .await
        .unwrap();
    app.sync().await;
    for _ in 0..3 {
        let path = "/api/v1/workspaces/2/invitations";
        let body = json!({ "role": "member" });
        let asked = app.post(path, &world.ana.auth, body).await;
        ok(app, asked, "workspace invitation").await;
    }
}

/// Ids the routes need, from [`seed`].
struct World {
    ana: Member,
    bob: Member,
    boss: Member,
    ana_profile: Id,
    post: String,
    comment: String,
    group: String,
    album: String,
    event: String,
    agent: String,
    conversation: String,
    /// The conversation's first message.
    first_message: String,
    /// A group conversation of three: Ana's, with Bob and Cyd.
    group_conversation: String,
    /// A channel of the group, open to everyone.
    channel: String,
    /// The message that started a thread in it, edited and answered.
    thread: String,
}

impl World {
    fn auth(&self, viewer: As) -> Auth {
        match viewer {
            As::Guest => Auth::None,
            As::Ana => self.ana.auth.clone(),
            As::Bob => self.bob.auth.clone(),
            As::Boss => self.boss.auth.clone(),
        }
    }
}

/// What a profile's lists cost a signed-in viewer once the profile isn't
/// open to the public (ana's, for her friends, of whom bob is one): each
/// exactly one query more than its row for bob in [`BUDGETS`], for his
/// ties to her. A guest, the owner and staff are never asked for theirs.
const CLOSED_BUDGETS: &[Budget] = &[
    Budget {
        operation: "listFollowers",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/followers", w.ana_profile),
        warm: 4,
        cold: 6,
    },
    Budget {
        operation: "listFollowing",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/following", w.ana_profile),
        warm: 4,
        cold: 6,
    },
    Budget {
        operation: "listFriends",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/friends", w.ana_profile),
        warm: 4,
        cold: 6,
    },
    Budget {
        operation: "profileTimeline",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/timeline", w.ana_profile),
        warm: 3,
        cold: 8,
    },
];

/// A list route fails here until it has an entry in [`BUDGETS`], with data
/// in `seed` so its page has at least 3 items.
#[test]
fn every_list_route_has_a_budget() {
    Guardrails::new(&modules::all())
        .list_routes_have_budgets(BUDGETS.iter().chain(WORKSPACE_BUDGETS).map(|b| b.operation));
}

/// GET routes that answer a bare array, each with what bounds it. A list
/// that grows with a site's people or content is a `Page<T>` with a cursor
/// and a query budget instead; an array is for a set the site's setup
/// fixes, or one capped where its handler reads it.
const SHORT_LISTS: &[(&str, &str)] = &[
    ("getMyDashboard", "a tile per enabled module"),
    ("listAdminDiscussionCategories", "set up by admins"),
    ("listAdminPostCategories", "set up by admins"),
    (
        "listAccountExternalIdentities",
        "one account's links: one per provider configured",
    ),
    ("listAgentProviders", "set up by admins"),
    ("listAgentTools", "compiled in"),
    ("listAppPackRecipes", "compiled-in starter App Pack recipes"),
    ("listAgents", "set up by admins"),
    ("listAudienceRoles", "the site's roles; set up by admins"),
    ("listBlockTypes", "compiled in"),
    ("listChatAgents", "set up by admins; at most 100"),
    (
        "listRoleOffers",
        "the active prices of the roles on sale; set up by admins, at most 20 a role",
    ),
    ("listRolePrices", "set up by admins; at most 20 a role"),
    ("listDiscussionCategories", "set up by admins"),
    ("listDiscussionParticipants", "the 20 most active"),
    (
        "listExternalIdentities",
        "the account's links: one per provider configured",
    ),
    ("listForms", "compiled in"),
    ("listMenus", "set up by admins"),
    (
        "listMessageKeyModules",
        "a module per catalog compiled in, and `custom`",
    ),
    ("listModules", "compiled in"),
    (
        "listNotificationDefaults",
        "a row per kind of notification; compiled in",
    ),
    (
        "getNotificationSettings",
        "a row per kind of notification; compiled in",
    ),
    ("listMessageReactions", "set by admins; at most 20"),
    ("listMyGroups", "capped at 500; to become a page"),
    ("listPages", "set up by admins"),
    ("listPageSections", "set up by admins"),
    ("listPermissions", "compiled in"),
    ("listPostCategories", "set up by admins"),
    ("listPostRevisions", "capped at 200; to become a page"),
    (
        "listProfileFields",
        "set up by admins; at most 100 per kind",
    ),
    (
        "listPublicTypes",
        "published runtime content types; set up by admins",
    ),
    ("listReactionKinds", "a setting"),
    ("listRoles", "set up by admins"),
    ("listMyWorkspaces", "one account's; at most 100"),
    ("listSessions", "one account's devices"),
    ("listSettings", "compiled in"),
    ("listStudioPermissions", "compiled in"),
    ("listStudioRoles", "set up by owners"),
    ("listSignInProviders", "configured in una.toml; at most 16"),
    ("searchProfiles", "suggestions; `limit` caps it"),
];

/// Every notification kind the app's list can hold and every sync type a
/// module declares is a member of the documented union, so generated
/// clients have a type for each, and every type a sync source sends is
/// declared. A kind that never goes out in the app isn't listed, so it has
/// no member.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn declared_payloads_are_documented(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let state = app.state();
    let notifications = una_api::listed_notifications(state.notifications());
    assert!(
        state
            .notifications()
            .iter()
            .any(|n| n.kind == "messages.message"),
        "messages.message is declared"
    );
    assert!(
        notifications.iter().all(|n| n.kind != "messages.message"),
        "a kind the app never lists is no member of the union"
    );
    for (base, declared) in [
        ("Notification", notifications.as_slice()),
        ("Change", state.sync_types()),
    ] {
        assert!(!declared.is_empty(), "{base}: nothing declared");
        let schema = &doc["components"]["schemas"][base];
        let mapping = schema["discriminator"]["mapping"].as_object().unwrap();
        let documented: BTreeSet<&str> = mapping.keys().map(String::as_str).collect();
        let declared: BTreeSet<&str> = declared.iter().map(|s| s.kind).collect();
        assert_eq!(documented, declared, "{base}");
        assert_eq!(schema["oneOf"].as_array().unwrap().len(), declared.len());
        for (kind, member) in mapping {
            let name = member.as_str().unwrap().rsplit('/').next().unwrap();
            let member = &doc["components"]["schemas"][name];
            assert!(member["properties"]["data"].is_object(), "{kind}: {name}");
        }
    }
    let sent: BTreeSet<&str> = state
        .ext::<una_realtime::SyncSources>()
        .sends()
        .into_iter()
        .collect();
    let declared: BTreeSet<&str> = state.sync_types().iter().map(|s| s.kind).collect();
    assert_eq!(sent, declared, "sync types sent and declared differ");
}

/// A new route answering a bare array goes in [`SHORT_LISTS`] with what
/// bounds it, or answers a page.
#[test]
fn every_bare_array_route_is_a_known_short_list() {
    Guardrails::new(&modules::all()).bare_arrays_are_short_lists(SHORT_LISTS);
}

fn jpeg(shade: u8) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(16, 12, image::Rgb([shade, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

fn pdf(n: u8) -> Vec<u8> {
    format!("%PDF-1.4\n% file {n}\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n")
        .into_bytes()
}

async fn ok(app: &TestApp, reply: una_testkit::Reply, what: &str) -> Value {
    let _ = app;
    assert!(
        reply.status.is_success(),
        "{what}: {} {}",
        reply.status,
        reply.body
    );
    reply.body
}

async fn upload(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let reply = app.upload(&who.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// A world in which every list route has at least 3 items for its viewer.
async fn seed(app: &TestApp, pool: &PgPool) -> World {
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
    let boss = app.member("boss").await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let cyd = app.member("cyd").await;
    let dan = app.member("dan").await;
    let eve = app.member("eve").await;
    let fay = app.member("fay").await;
    let gus = app.member("gus").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;

    // Changes about ana's account, for the audit log's subject query: a
    // role given and taken back, so she holds what she held.
    for _ in 0..2 {
        let role = format!("/api/v1/admin/accounts/{}/roles/premium", ana.account_id);
        ok(
            app,
            app.put(&role, &boss.auth, json!({})).await,
            "grant a role",
        )
        .await;
        ok(app, app.delete(&role, &boss.auth).await, "take it back").await;
    }

    // Gender and birthday searchable, for the filtered lists of people.
    for field in [1, 2] {
        ok(
            app,
            app.patch(
                &format!("/api/v1/admin/fields/{field}"),
                &boss.auth,
                json!({ "searchable": true }),
            )
            .await,
            "searchable field",
        )
        .await;
    }
    for x in [&bob, &cyd, &dan, &eve] {
        ok(
            app,
            app.patch(
                &format!("/api/v1/profiles/{}", x.profile_id),
                &x.auth,
                json!({ "fields": [
                    { "field": "gender", "value": { "type": "select", "value": "2" } },
                    { "field": "birthday", "value": { "type": "date", "value": "1990-04-05" } },
                ] }),
            )
            .await,
            "profile fields",
        )
        .await;
    }

    // Friends, followers and following; friend requests left open.
    for x in [&bob, &cyd, &dan] {
        let path = |m: &Member| format!("/api/v1/profiles/{}/friend", m.profile_id);
        ok(
            app,
            app.post(&path(x), &ana.auth, json!({})).await,
            "friend request",
        )
        .await;
        ok(
            app,
            app.post(&path(&ana), &x.auth, json!({})).await,
            "accept",
        )
        .await;
    }
    for x in [&eve, &fay, &gus] {
        let path = format!("/api/v1/profiles/{}/friend", ana.profile_id);
        ok(
            app,
            app.post(&path, &x.auth, json!({})).await,
            "friend request",
        )
        .await;
    }

    // Profiles bob blocks, none of whom he is tied to.
    for x in [&eve, &fay, &gus] {
        ok(
            app,
            app.post(
                &format!("/api/v1/profiles/{}/block", x.profile_id),
                &bob.auth,
                json!({}),
            )
            .await,
            "block",
        )
        .await;
    }

    // People bob mutes and hides from his People, whom no other list
    // needs: hiding anyone else would leave his People short. Cyd's
    // account makes them, a sign-up more being past the hour's limit.
    for name in ["hal", "ivy", "jon"] {
        let person = id(&ok(
            app,
            app.post(
                "/api/v1/profiles",
                &cyd.auth,
                json!({ "kind": "person", "display_name": name, "handle": name }),
            )
            .await,
            "person",
        )
        .await);
        for action in ["mute", "dismiss"] {
            ok(
                app,
                app.post(
                    &format!("/api/v1/profiles/{person}/{action}"),
                    &bob.auth,
                    json!({}),
                )
                .await,
                action,
            )
            .await;
        }
    }

    // Posts, also found by search and by tag.
    let mut posts = Vec::new();
    for n in 1..=3 {
        let body = json!({ "title": format!("Rust tip {n}"), "body_html": format!("<p>Tip number {n} about #rust</p>") });
        posts.push(id(&ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "post",
        )
        .await));
    }
    for n in 1..=3 {
        let body = json!({ "title": format!("Question {n}"), "body_html": format!("<p>About question {n}</p>") });
        ok(
            app,
            app.post("/api/v1/discussions", &ana.auth, body).await,
            "discussion",
        )
        .await;
    }
    // Organizations, which search finds by name a page at a time.
    for name in ["Kite Club North", "Kite Club South", "Kite Makers"] {
        ok(
            app,
            app.post(
                "/api/v1/profiles",
                &eve.auth,
                json!({ "kind": "organization", "display_name": name }),
            )
            .await,
            "organization",
        )
        .await;
    }
    let mut groups = Vec::new();
    for name in ["Club A", "Club B", "Club C"] {
        groups.push(id(&ok(
            app,
            app.post("/api/v1/groups", &ana.auth, json!({ "display_name": name }))
                .await,
            "group",
        )
        .await));
    }
    for x in [&bob, &cyd] {
        ok(
            app,
            app.post(
                &format!("/api/v1/groups/{}/membership", groups[0]),
                &x.auth,
                json!({}),
            )
            .await,
            "join",
        )
        .await;
    }
    for n in 1..=3 {
        let body = json!({ "title": format!("Club post {n}"), "body_html": format!("<p>Club news {n}</p>"), "context_id": groups[0] });
        ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "group post",
        )
        .await;
    }
    for _ in 0..3 {
        ok(
            app,
            app.post("/api/v1/invites", &ana.auth, json!({})).await,
            "invite",
        )
        .await;
    }
    // Subscriptions, ended ones so they don't count as live twice; written
    // by SQL, the guardrails having no payment provider.
    for n in 0..3 {
        let order = app.state().new_id().unwrap().get();
        sqlx::query(
            "INSERT INTO payment_orders
                 (id, account_id, profile_id, item_kind, item_id, title, amount, currency,
                  period_unit, period_count, provider, live, status, expires_at, recurring,
                  item_group)
             VALUES ($1, $2, $3, 'roles.price', $1, 'Premium', 999, 'EUR', 'month', 1, 'stripe',
                     false, 'paid', now(), true, 'premium')",
        )
        .bind(order)
        .bind(ana.account_id.get())
        .bind(ana.profile_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO payment_subscriptions
                 (id, order_id, account_id, profile_id, item_kind, item_id, item_group, title,
                  amount, currency, period_unit, period_count, provider, live, provider_ref,
                  status, current_period_end, ended_at)
             VALUES ($1, $2, $3, $4, 'roles.price', $2, 'premium', 'Premium', 999, 'EUR',
                     'month', 1, 'stripe', false, $5, 'ended', now(), now())",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(order)
        .bind(ana.account_id.get())
        .bind(ana.profile_id.get())
        .bind(format!("sub_guardrail_{n}"))
        .execute(app.state().db().rw())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO payment_refunds (id, order_id, provider, provider_ref, amount, currency, status)
             VALUES ($1, $2, 'stripe', $3, 100, 'EUR', 'succeeded')",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(order)
        .bind(format!("re_guardrail_{n}"))
        .execute(app.state().db().rw())
        .await
        .unwrap();
    }

    // Photos, files, videos and albums.
    let mut photos = Vec::new();
    for n in 0..3 {
        photos.push(upload(app, &ana, &format!("photo{n}.jpg"), &jpeg(10 + n)).await);
    }
    ok(
        app,
        app.post("/api/v1/photos", &ana.auth, json!({ "media_ids": photos }))
            .await,
        "photos",
    )
    .await;
    let mut files = Vec::new();
    for n in 0..3 {
        files.push(upload(app, &ana, &format!("doc{n}.pdf"), &pdf(n)).await);
    }
    ok(
        app,
        app.post("/api/v1/files", &ana.auth, json!({ "media_ids": files }))
            .await,
        "files",
    )
    .await;
    for n in 1..=3 {
        let body = json!({ "embed_url": format!("https://video.example.com/watch?v={n}"), "title": format!("Talk {n}") });
        ok(
            app,
            app.post("/api/v1/videos", &ana.auth, body).await,
            "video",
        )
        .await;
    }
    let mut shots = Vec::new();
    for n in 0..5 {
        shots.push(upload(app, &ana, &format!("shot{n}.jpg"), &jpeg(100 + n)).await);
    }
    let album = id(&ok(
        app,
        app.post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "media_ids": &shots[..3] }),
        )
        .await,
        "album",
    )
    .await);
    for (title, shot) in [("Family", &shots[3]), ("Pets", &shots[4])] {
        ok(
            app,
            app.post(
                "/api/v1/albums",
                &ana.auth,
                json!({ "title": title, "media_ids": [shot] }),
            )
            .await,
            "album",
        )
        .await;
    }

    // Events, and who's going to the first.
    let mut events = Vec::new();
    for n in 1..=3 {
        let body = json!({
            "title": format!("Meetup {n}"),
            "starts_at": format!("2099-01-0{n}T18:00:00Z"),
            "timezone": "Europe/Berlin",
            "location": format!("Room {n}"),
        });
        events.push(id(&ok(
            app,
            app.post("/api/v1/events", &ana.auth, body).await,
            "event",
        )
        .await));
    }
    for (x, status) in [(&bob, "going"), (&cyd, "maybe"), (&dan, "going")] {
        ok(
            app,
            app.put(
                &format!("/api/v1/events/{}/rsvp", events[0]),
                &x.auth,
                json!({ "status": status }),
            )
            .await,
            "rsvp",
        )
        .await;
    }

    // Reactions, comments, replies, favorites and reports.
    for x in [&bob, &cyd] {
        for p in &posts {
            ok(
                app,
                app.put(
                    &format!("/api/v1/content/{p}/reaction"),
                    &x.auth,
                    json!({ "kind": "like" }),
                )
                .await,
                "react",
            )
            .await;
        }
    }
    ok(
        app,
        app.put(
            &format!("/api/v1/content/{}/reaction", posts[0]),
            &dan.auth,
            json!({ "kind": "like" }),
        )
        .await,
        "react",
    )
    .await;
    let mut comment = String::new();
    for (n, x) in [&bob, &cyd, &dan].into_iter().enumerate() {
        let body = ok(
            app,
            app.post(
                &format!("/api/v1/content/{}/comments", posts[0]),
                &x.auth,
                json!({ "body": format!("Comment {n}") }),
            )
            .await,
            "comment",
        )
        .await;
        if comment.is_empty() {
            comment = id(&body);
        }
    }
    for (n, x) in [&ana, &cyd, &dan].into_iter().enumerate() {
        let body = json!({ "body": format!("Reply {n}"), "parent_id": comment });
        ok(
            app,
            app.post(
                &format!("/api/v1/content/{}/comments", posts[0]),
                &x.auth,
                body,
            )
            .await,
            "reply",
        )
        .await;
    }
    for p in &posts {
        ok(
            app,
            app.put(
                &format!("/api/v1/content/{p}/favorite"),
                &bob.auth,
                json!({}),
            )
            .await,
            "favorite",
        )
        .await;
        ok(
            app,
            app.post(
                &format!("/api/v1/content/{p}/report"),
                &eve.auth,
                json!({ "reason": "spam" }),
            )
            .await,
            "report",
        )
        .await;
    }

    // An agent with three of ana's chats; running one needs a model, so
    // the threads and runs are written directly.
    let provider = ok(app, app.post("/api/v1/admin/agents/providers", &boss.auth, json!({
        "name": "Claude", "kind": "anthropic", "base_url": "http://127.0.0.1:9", "model": "claude-opus-5-5",
    })).await, "provider").await;
    let agent = id(&ok(
        app,
        app.post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({
                "name": "Helper", "provider_id": provider["id"], "active": true,
            }),
        )
        .await,
        "agent",
    )
    .await);
    let agent_id: i64 = agent.parse().unwrap();
    for n in 0..3 {
        let thread = app.state().new_id().unwrap().get();
        sqlx::query("INSERT INTO agent_threads (id, agent_id, account_id, title, turns) VALUES ($1, $2, $3, $4, 1)")
            .bind(thread)
            .bind(agent_id)
            .bind(ana.account_id.get())
            .bind(format!("Chat {n}"))
            .execute(pool)
            .await
            .unwrap();
        let run_id = app.state().new_id().unwrap().get();
        sqlx::query(
            "INSERT INTO agent_runs (id, agent_id, trigger, thread_id, status, input, output, finished_at)
             VALUES ($1, $2, 'chat', $3, 'done', 'hi', 'hello', now())",
        )
        .bind(run_id)
        .bind(agent_id)
        .bind(thread)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO agent_approvals (id, run_id, agent_id, tool_name, severity, input_json, rehearsal_summary, digest, status)
             VALUES ($1, $2, $3, 'config_propose', 'high', '{}', 'Dry-run valid', repeat('a', 64), 'pending')",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(run_id)
        .bind(agent_id)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO agent_rules (id, name, mode, kind, config, guidance)
             VALUES ($1, $2, 'advisory', 'advisory', '{}'::jsonb, 'Be helpful')",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(format!("Rule {n}"))
        .execute(pool)
        .await
        .unwrap();
    }

    // The site's own wording for three messages.
    for key in [
        "identity.email.verify.subject",
        "identity.email.reset.subject",
        "problem.email_taken",
    ] {
        ok(
            app,
            app.put(
                &format!("/api/v1/admin/i18n/en/{key}"),
                &boss.auth,
                json!({ "message": "Our own words" }),
            )
            .await,
            "message override",
        )
        .await;
    }

    // Posts waiting for moderation.
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/posts",
            &boss.auth,
            json!({ "moderate_new_posts": true }),
        )
        .await,
        "moderate posts",
    )
    .await;
    for n in 1..=3 {
        let body =
            json!({ "title": format!("Review {n}"), "body_html": format!("<p>Waiting {n}</p>") });
        ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "pending post",
        )
        .await;
    }
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/posts",
            &boss.auth,
            json!({ "moderate_new_posts": false }),
        )
        .await,
        "moderate posts",
    )
    .await;

    // Requests to join, which open while joining is invite-only.
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/invites",
            &boss.auth,
            json!({ "invite_only": true }),
        )
        .await,
        "invite only",
    )
    .await;
    for n in 1..=3 {
        let body = json!({ "name": format!("Req {n}"), "email": format!("req{n}@example.org"), "note": "hi" });
        ok(
            app,
            app.post("/api/v1/invites/requests", &Auth::None, body)
                .await,
            "invite request",
        )
        .await;
    }

    // Conversations, a direct one with replies and an upload, and groups.
    let started = ok(
        app,
        app.post(
            "/api/v1/conversations",
            &ana.auth,
            json!({ "member_ids": [bob.profile_id], "text": "Hi Bob" }),
        )
        .await,
        "conversation",
    )
    .await;
    let direct = id(&started);
    let first_message = started["last_message"]["id"].as_str().unwrap().to_owned();
    let mut said = Vec::new();
    for (n, x) in [&bob, &ana, &bob].into_iter().enumerate() {
        let photo = upload(app, x, &format!("chat{n}.jpg"), &jpeg(200 + n as u8)).await;
        // Each mentions the other, so the pages read mentions too.
        let other = if n % 2 == 0 { "ana" } else { "bob" };
        let mut body = json!({ "text": format!("Message {n} for @{other}"), "media_ids": [photo] });
        if let Some(previous) = said.last() {
            body["reply_to_id"] = json!(previous);
        }
        said.push(id(&ok(
            app,
            app.post(
                &format!("/api/v1/conversations/{direct}/messages"),
                &x.auth,
                body,
            )
            .await,
            "message",
        )
        .await));
    }
    // Reactions on every message, two emoji on the newest: a page of one
    // and a page of three read them in the page's query.
    for (n, message) in said.iter().enumerate() {
        let mut reactions = vec![(&ana, "%F0%9F%91%8D"), (&bob, "%F0%9F%91%8D")];
        if n == said.len() - 1 {
            reactions.push((&ana, "%F0%9F%94%A5"));
        }
        for (x, emoji) in reactions {
            let reply = app
                .put(
                    &format!("/api/v1/messages/{message}/reactions/{emoji}"),
                    &x.auth,
                    json!({}),
                )
                .await;
            assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
        }
    }
    let mut welcomes = Vec::new();
    let mut group_conversations = Vec::new();
    for (title, members) in [("Crew", [&bob, &cyd]), ("Family", [&dan, &eve])] {
        let members: Vec<Id> = members.iter().map(|m| m.profile_id).collect();
        let group = ok(
            app,
            app.post(
                "/api/v1/conversations",
                &ana.auth,
                json!({ "member_ids": members, "title": title, "text": "Welcome @bob" }),
            )
            .await,
            "group conversation",
        )
        .await;
        welcomes.push(group["last_message"]["id"].as_str().unwrap().to_owned());
        group_conversations.push(id(&group));
    }
    // The first club's talk, in Ana's list of conversations with a
    // message of Bob's that mentions her.
    let club_talk = id(&ok(
        app,
        app.put(
            &format!("/api/v1/groups/{}/conversation", groups[0]),
            &ana.auth,
            json!({}),
        )
        .await,
        "group talk",
    )
    .await);
    ok(
        app,
        app.post(
            &format!("/api/v1/conversations/{club_talk}/messages"),
            &bob.auth,
            json!({ "text": "Club talk for @ana" }),
        )
        .await,
        "talk message",
    )
    .await;
    // Ana's saved messages: each group's welcome, then the direct
    // conversation's, so a page of one has an upload as a page of three.
    for message in welcomes.iter().chain(&said) {
        let reply = app
            .put(
                &format!("/api/v1/messages/{message}/save"),
                &ana.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }

    // Reports of each other type, after the posts' (the queue's first page
    // is theirs): three people, ana's three groups, and in the direct
    // conversation what each wrote the other.
    let mut reported: Vec<(&Member, &str, String)> = Vec::new();
    for x in [&ana, &bob, &cyd] {
        reported.push((&eve, "profile", x.profile_id.to_string()));
    }
    for g in &groups {
        reported.push((&eve, "group", g.clone()));
    }
    reported.push((&bob, "message", first_message.clone()));
    reported.push((&ana, "message", said[0].clone()));
    reported.push((&bob, "message", said[1].clone()));
    for (who, kind, subject) in reported {
        let reply = app
            .post(
                "/api/v1/reports",
                &who.auth,
                json!({ "subject_type": kind, "subject_id": subject, "reason": "spam" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::ACCEPTED, "{}", reply.body);
    }

    app.kernel.run_pending().await.unwrap();
    una_kernel::Job::run(una_timeline::RankHot, app.state().clone())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    // Seed three dead jobs after draining so `listJobs` pages at least three rows.
    sqlx::query(
        "INSERT INTO jobs (id, kind, status, attempts, max_attempts, last_error) VALUES
         (9001, 'mail.send', 'dead', 5, 5, 'smtp timeout'),
         (9002, 'mail.send', 'dead', 5, 5, 'smtp 550'),
         (9003, 'notify.email', 'dead', 3, 3, 'template error')",
    )
    .execute(pool)
    .await
    .unwrap();
    // Seed three workflows so `listWorkflows` pages at least three rows.
    sqlx::query(
        "INSERT INTO workflows (id, kind, status, input) VALUES
         (9101, 'kernel.sample', 'completed', '{}'::jsonb),
         (9102, 'kernel.sample', 'waiting', '{}'::jsonb),
         (9103, 'kernel.sample', 'failed', '{}'::jsonb)",
    )
    .execute(pool)
    .await
    .unwrap();
    // Seed three config revisions so `listConfigRevisions` pages at least three rows.
    sqlx::query(
        "INSERT INTO config_revisions (id, revision, base_revision, status, title, operations, digest) VALUES
         (9201, 1, 0, 'published', 'Initial switches', '[]'::jsonb, repeat('a', 64)),
         (9202, NULL, 1, 'draft', 'Pending switch change', '[]'::jsonb, repeat('b', 64)),
         (9203, NULL, 1, 'discarded', 'Abandoned change', '[]'::jsonb, repeat('c', 64))",
    )
    .execute(pool)
    .await
    .unwrap();
    // Seed a published runtime type manifest (+ draft + discarded) and three items for guardrails.
    let job_draft = ok(
        app,
        app.post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job listing",
                "label_ru": "Вакансия",
                "plural_en": "Job listings",
                "plural_ru": "Вакансии",
                "fields": [
                    { "name": "location", "label_en": "Location", "label_ru": "Локация", "kind": "text", "slot": "text_slot_1", "required": true }
                ]
            }),
        )
        .await,
        "draft job_listing",
    )
    .await;
    ok(
        app,
        app.post(
            &format!("/api/v1/admin/types/{}/publish", id(&job_draft)),
            &boss.auth,
            json!({ "digest": job_draft["digest"] }),
        )
        .await,
        "publish job_listing",
    )
    .await;
    let extra_draft = ok(
        app,
        app.post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "book_note",
                "label_en": "Book note",
                "label_ru": "Заметка о книге",
                "plural_en": "Book notes",
                "plural_ru": "Заметки о книгах",
                "fields": []
            }),
        )
        .await,
        "draft book_note",
    )
    .await;
    ok(
        app,
        app.post(
            &format!("/api/v1/admin/types/{}/discard", id(&extra_draft)),
            &boss.auth,
            json!({}),
        )
        .await,
        "discard book_note",
    )
    .await;
    ok(
        app,
        app.post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "gear_review",
                "label_en": "Gear review",
                "label_ru": "Обзор",
                "plural_en": "Gear reviews",
                "plural_ru": "Обзоры",
                "fields": []
            }),
        )
        .await,
        "draft gear_review",
    )
    .await;
    for idx in 1..=3 {
        ok(
            app,
            app.post(
                "/api/v1/types/job_listing/items",
                &ana.auth,
                json!({
                    "title": format!("Rust role {idx}"),
                    "summary": "Remote backend team",
                    "data_json": "{\"location\":\"Remote\"}"
                }),
            )
            .await,
            "seed type item",
        )
        .await;
    }

    for idx in 1..=3 {
        ok(
            app,
            app.post(
                "/api/v1/admin/signals",
                &boss.auth,
                json!({
                    "signal_key": format!("seed_signal_{idx}"),
                    "label_en": format!("Seed signal {idx}"),
                    "label_ru": format!("Сигнал {idx}"),
                    "event_type": "types.item_created",
                    "filter_type_key": "job_listing",
                    "action_kind": "log_metric",
                    "action_config_json": "{}",
                    "daily_budget": 100
                }),
            )
            .await,
            "seed declared signal",
        )
        .await;
        ok(
            app,
            app.post(
                "/api/v1/admin/packs",
                &boss.auth,
                json!({
                    "pack_key": format!("seed_pack_{idx}"),
                    "label_en": format!("Seed pack {idx}"),
                    "label_ru": format!("Пакет {idx}"),
                    "description_en": "Seeded pack draft",
                    "description_ru": "Черновик пакета",
                    "manifest": {
                        "types": [],
                        "signals": [{
                            "signal_key": format!("pack_sig_{idx}"),
                            "label_en": format!("Pack signal {idx}"),
                            "label_ru": format!("Сигнал пакета {idx}"),
                            "event_type": "types.item_created",
                            "action_kind": "log_metric",
                            "action_config_json": "{}",
                            "daily_budget": 50
                        }]
                    }
                }),
            )
            .await,
            "seed app pack",
        )
        .await;
    }

    let (channel, thread) = seed_channels(app, &groups[0], [&ana, &bob]).await;
    for group in &groups[1..] {
        let body = json!({ "context_id": group, "slug": "news", "name": "news" });
        let made = app.post("/api/v1/threads/channels", &ana.auth, body).await;
        ok(app, made, "channel").await;
    }

    World {
        ana_profile: ana.profile_id,
        ana,
        bob,
        boss,
        post: posts[0].clone(),
        comment,
        group: groups[0].clone(),
        album,
        event: events[0].clone(),
        agent,
        conversation: direct,
        first_message,
        group_conversation: group_conversations[0].clone(),
        channel,
        thread,
    }
}

/// Three channels in ana's `group`, and in the first, which everyone reads,
/// three threads of hers and bob's: one edited twice, with three replies.
/// Each message has a picture and mentions somebody.
async fn seed_channels(app: &TestApp, group: &str, people: [&Member; 2]) -> (String, String) {
    let [ana, bob] = people;
    let mut channels = Vec::new();
    for slug in ["news", "plans", "help"] {
        let body =
            json!({ "context_id": group, "slug": slug, "name": slug, "readers": "everyone" });
        let made = app.post("/api/v1/threads/channels", &ana.auth, body).await;
        channels.push(id(&ok(app, made, "channel").await));
    }
    let say = async |who: &Member, path: String, shade: u8| {
        let picture = upload(app, who, "said.jpg", &jpeg(shade)).await;
        let body =
            json!({ "body_html": format!("<p>@bob, words {shade}</p>"), "media_ids": [picture] });
        let said = app.post(&path, &who.auth, body).await;
        id(&ok(app, said, "message").await)
    };
    let mut threads = Vec::new();
    for (who, shade) in [(ana, 201), (bob, 202), (ana, 203)] {
        let path = format!("/api/v1/threads/channels/{}/messages", channels[0]);
        threads.push(say(who, path, shade).await);
    }
    for thread in &threads {
        let path = format!("/api/v1/threads/messages/{thread}/follow");
        let reply = app.put(&path, &bob.auth, json!({})).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    for (who, shade) in [(bob, 204), (ana, 205), (bob, 206)] {
        let path = format!("/api/v1/threads/messages/{}/replies", threads[0]);
        say(who, path, shade).await;
    }
    for revision in 1..=2 {
        let body = json!({ "expected_revision": revision, "body_html": format!("<p>Said {revision}</p>") });
        let path = format!("/api/v1/threads/messages/{}", threads[0]);
        ok(app, app.patch(&path, &ana.auth, body).await, "edit").await;
    }
    (channels.swap_remove(0), threads.swap_remove(0))
}

/// Checks every budget with the caches as `config` leaves them. `warm`
/// picks which budget applies.
async fn check_budgets(app: &TestApp, pool: &PgPool, warm: bool) {
    let world = seed(app, pool).await;
    budgets_hold(app, &world, BUDGETS, warm).await;
    seed_workspace(app, pool, &world).await;
    budgets_hold(app, &world, WORKSPACE_BUDGETS, warm).await;
}

/// The caches at the longest lives a server may give them. A slow run
/// outlasts the default ones, and what expired between asking for a page
/// and counting it would be counted as the page's own query.
fn keep_caches_warm(config: &mut una_kernel::Config) {
    config.cache.sessions_seconds = 300;
    config.cache.items_seconds = 3_600;
}

/// Closes ana's profile to all but her friends.
async fn close_ana(app: &TestApp, world: &World) {
    ok(
        app,
        app.patch(
            &format!("/api/v1/profiles/{}", world.ana_profile),
            &world.ana.auth,
            json!({ "visible_to": "friends" }),
        )
        .await,
        "closed profile",
    )
    .await;
}

/// Checks [`CLOSED_BUDGETS`] and [`CLOSED_ITEM_BUDGETS`], and that every
/// one of them is its open row's and one query more.
async fn check_closed_budgets(app: &TestApp, pool: &PgPool, warm: bool) {
    for closed in CLOSED_BUDGETS {
        let open = BUDGETS
            .iter()
            .find(|b| b.operation == closed.operation && matches!(b.viewer, As::Bob))
            .unwrap_or_else(|| panic!("{} has no row for bob in BUDGETS", closed.operation));
        assert_eq!(
            (closed.warm, closed.cold),
            (open.warm + 1, open.cold + 1),
            "{}: a closed profile costs the viewer's ties and nothing else",
            closed.operation
        );
    }
    let world = seed(app, pool).await;
    seed_profile_fields(app, &world).await;
    close_ana(app, &world).await;
    budgets_hold(app, &world, CLOSED_BUDGETS, warm).await;
    item_budgets_hold(app, &world, CLOSED_ITEM_BUDGETS, warm).await;
}

async fn budgets_hold(app: &TestApp, world: &World, budgets: &[Budget], warm: bool) {
    let budgets: Vec<guardrails::Budget> = budgets
        .iter()
        .map(|budget| guardrails::Budget {
            operation: budget.operation,
            path: (budget.path)(world),
            auth: world.auth(budget.viewer),
            warm: budget.warm,
            cold: budget.cold,
        })
        .collect();
    guardrails::budgets_hold(app, &budgets, warm).await;
}

/// A gate that opens to everyone, so that what keeps an item behind it out
/// of the lists is the lists' own rule.
struct OpenGate;

impl una_content::Gate for OpenGate {
    fn name(&self) -> &'static str {
        "open"
    }

    fn push_opens(
        &self,
        query: &mut sqlx::QueryBuilder<sqlx::Postgres>,
        _item: &str,
        _viewer: una_content::ViewerValues<'_>,
    ) {
        query.push("TRUE");
    }

    fn context_of<'a>(
        &'a self,
        _conn: &'a mut sqlx::PgConnection,
        _item: Id,
    ) -> futures::future::BoxFuture<'a, una_core::Result<Option<Id>>> {
        Box::pin(async { Ok(None) })
    }

    fn check_author<'a>(
        &'a self,
        _state: &'a una_kernel::AppState,
        _item: &'a una_content::ContentMeta,
    ) -> futures::future::BoxFuture<'a, una_core::Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// An item behind a gate is listed by the module that keeps it and by no
/// other: whatever a list is of, it shows none, even one everybody may read
/// and even to its author. Asked of every list route, with items that are
/// featured, tagged, searchable, saved, reacted to and put in the feeds.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn no_list_shows_an_item_behind_a_gate(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let world = seed(&app, &pool).await;
    let state = app.state();
    state
        .ext::<una_content::Gates>()
        .install(std::sync::Arc::new(OpenGate));
    let mut hidden = Vec::new();
    for kind in [
        "post",
        "discussion",
        "event",
        "album",
        "file",
        "feed_post",
        "note",
    ] {
        let item = state.new_id().unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let new = una_content::NewGated {
            kind,
            author_id: world.ana.profile_id,
            gate: "open",
            moderation: una_content::Moderation::Approved,
        };
        una_content::insert_gated(&mut conn, item, &new)
            .await
            .unwrap();
        let text = "question meetup trip doc post #rust";
        una_social::index_text(&mut conn, state, item, world.ana.profile_id, text)
            .await
            .unwrap();
        for sql in [
            "UPDATE content SET featured_at = now() WHERE id = $1",
            "INSERT INTO activities (id, verb, actor_id, object_id, owner_id)
             SELECT id + 1, 'posted', author_id, id, author_id FROM content WHERE id = $1",
            "INSERT INTO feed_inbox (profile_id, activity_id, actor_id, reason)
             SELECT p.id, a.id, a.actor_id, 'followed' FROM activities a, profiles p
             WHERE a.object_id = $1",
        ] {
            sqlx::query(sql)
                .bind(item.get())
                .execute(&pool)
                .await
                .unwrap();
        }
        for who in [&world.ana, &world.bob] {
            for (what, body) in [
                ("favorite", json!({})),
                ("reaction", json!({ "kind": "like" })),
            ] {
                let path = format!("/api/v1/content/{item}/{what}");
                let done = app.put(&path, &who.auth, body).await;
                assert!(done.status.is_success(), "{what}: {}", done.body);
            }
        }
        hidden.push(item.to_string());
    }
    app.sync().await;

    let showing = lists_showing(&app, &world, BUDGETS, &hidden).await;
    assert_eq!(showing, BTreeSet::new());

    // The same items without the gate, which these lists do show: they were
    // kept out by it and not by something else about them.
    sqlx::query("UPDATE content SET gate = NULL, audience = 'public' WHERE gate = 'open'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let every_kind = BTreeSet::from([
        "forYouFeed",
        "homeFeed",
        "listFavorites",
        "listTagged",
        "profileTimeline",
        "publicFeed",
        "searchContent",
    ]);
    let budgets = BUDGETS.iter().filter(|b| every_kind.contains(b.operation));
    let showing = lists_showing(&app, &world, budgets, &hidden).await;
    assert_eq!(showing, every_kind);
}

/// The list routes that name one of `items` to someone.
async fn lists_showing<'a>(
    app: &TestApp,
    world: &World,
    budgets: impl IntoIterator<Item = &'a Budget>,
    items: &[String],
) -> BTreeSet<&'static str> {
    let mut showing = BTreeSet::new();
    for budget in budgets {
        for viewer in [As::Guest, As::Ana, As::Bob, As::Boss] {
            let reply = app.get(&(budget.path)(world), &world.auth(viewer)).await;
            let shown = reply.body.to_string();
            if items.iter().any(|id| shown.contains(id)) {
                showing.insert(budget.operation);
            }
        }
    }
    showing
}

/// A test app's node id is fixed in code. One that claimed it would run a
/// keeper that writes to the database every two seconds, and a statement
/// of its could land inside a count below.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn test_apps_write_no_node_claim(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    assert!(app.state().new_id().is_ok());
    let touched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node_claims WHERE holder IS NOT NULL OR round <> 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(touched, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_with_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), keep_caches_warm).await;
    check_budgets(&app, &pool, true).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_without_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config.cache.sessions_seconds = 0;
        config.cache.items_seconds = 0;
    })
    .await;
    check_budgets(&app, &pool, false).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_closed_profile_costs_its_viewer_one_query_more_with_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), keep_caches_warm).await;
    check_closed_budgets(&app, &pool, true).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_closed_profile_costs_its_viewer_one_query_more_without_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config.cache.sessions_seconds = 0;
        config.cache.items_seconds = 0;
    })
    .await;
    check_closed_budgets(&app, &pool, false).await;
}

/// A route answering one item's details, with its query budget per viewer
/// as [`Budget`]'s: what it costs with the caches on and off.
struct ItemBudget {
    operation: &'static str,
    viewer: As,
    path: fn(&World) -> String,
    warm: i64,
    cold: i64,
}

const ITEM_BUDGETS: &[ItemBudget] = &[
    // A guest's needs no relation; the profile and its values are kept.
    ItemBudget {
        operation: "getProfileInfo",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/info", w.ana_profile),
        warm: 0,
        cold: 2,
    },
    // A member's relation to the owner is one query; cold, their session too.
    ItemBudget {
        operation: "getProfileInfo",
        viewer: As::Bob,
        path: |w| format!("/api/v1/profiles/{}/info", w.ana_profile),
        warm: 1,
        cold: 4,
    },
];

/// A closed profile's information costs its friend what an open one's
/// does: his ties to the owner were read for the values already, and
/// answer for the profile too.
const CLOSED_ITEM_BUDGETS: &[ItemBudget] = &[ItemBudget {
    operation: "getProfileInfo",
    viewer: As::Bob,
    path: |w| format!("/api/v1/profiles/{}/info", w.ana_profile),
    warm: 1,
    cold: 4,
}];

/// Fields ana's information shows, for [`ITEM_BUDGETS`].
async fn seed_profile_fields(app: &TestApp, world: &World) {
    ok(
        app,
        app.patch(
            &format!("/api/v1/profiles/{}", world.ana_profile),
            &world.ana.auth,
            json!({ "fields": [
                { "field": "gender", "value": { "type": "select", "value": "2" } },
                { "field": "birthday", "value": { "type": "date", "value": "1990-04-05" } },
            ] }),
        )
        .await,
        "profile fields",
    )
    .await;
}

async fn check_item_budgets(app: &TestApp, pool: &PgPool, warm: bool) {
    let world = seed(app, pool).await;
    seed_profile_fields(app, &world).await;
    item_budgets_hold(app, &world, ITEM_BUDGETS, warm).await;
}

async fn item_budgets_hold(app: &TestApp, world: &World, budgets: &[ItemBudget], warm: bool) {
    let mut failures = Vec::new();
    for budget in budgets {
        let path = (budget.path)(world);
        let auth = world.auth(budget.viewer);
        let first = app.get(&path, &auth).await;
        assert_eq!(first.status, StatusCode::OK, "{path}: {}", first.body);
        assert!(
            !first.body["fields"].as_array().unwrap().is_empty(),
            "{}: seed values it shows",
            budget.operation
        );
        let (_, statements) = app.statements(|| app.get(&path, &auth)).await;
        let queries: i64 = statements.iter().map(|(_, calls)| calls).sum();
        let allowed = if warm { budget.warm } else { budget.cold };
        if queries > allowed {
            failures.push(format!(
                "{} as {:?}: {queries} queries, budget {allowed}: {statements:#?}",
                budget.operation, budget.viewer
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn item_routes_cost_their_budget_with_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), keep_caches_warm).await;
    check_item_budgets(&app, &pool, true).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn item_routes_cost_their_budget_without_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config.cache.sessions_seconds = 0;
        config.cache.items_seconds = 0;
    })
    .await;
    check_item_budgets(&app, &pool, false).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn kept_cards_have_the_triggers_that_keep_them_current(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    guardrails::kept_cards_have_triggers(&app).await;
}

/// Foreign keys that may go without an index are listed, with why, in
/// `guardrails::PLATFORM_UNINDEXED_FOREIGN_KEYS`, which a site's run of
/// the same check allows too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn foreign_keys_to_deleted_rows_are_indexed(pool: PgPool) {
    guardrails::foreign_keys_are_indexed(&pool, &[]).await;
}

/// Accounts and profiles are never removed when they are deleted: every
/// column that refers to one says how erasure treats it
/// (`guardrails::PLATFORM_ERASURE`, which a site's run of the same check
/// has too).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_refers_to_a_person_says_how_it_is_erased(pool: PgPool) {
    guardrails::erasure_is_declared(&pool, &[]).await;

    // A table nobody spoke for fails, by its key or by its name alone.
    for column in [
        "profile_id bigint REFERENCES profiles (id) ON DELETE CASCADE",
        "account_id bigint",
    ] {
        let sql = format!("DROP TABLE IF EXISTS planted; CREATE TABLE planted ({column})");
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .unwrap();
        let checked = tokio::spawn({
            let pool = pool.clone();
            async move { guardrails::erasure_is_declared(&pool, &[]).await }
        });
        assert!(checked.await.is_err(), "{column}");
    }
}

/// A restored site behaves as the one it came from: pg_dump writes
/// `IS DISTINCT FROM` without naming the operator, so on a citext column a
/// restore compares text, case and all. Such a condition folds the case in
/// text itself: `lower(NEW.handle::text)`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn trigger_conditions_survive_a_restore(pool: PgPool) {
    let changed_by_a_restore = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT t.tgname::text FROM pg_trigger t
             JOIN pg_attribute a ON a.attrelid = t.tgrelid AND a.atttypid = 'citext'::regtype
             WHERE NOT t.tgisinternal
               AND pg_get_triggerdef(t.oid)
                   ~* ('(old|new)\\.' || a.attname || ' IS (NOT )?DISTINCT FROM|DISTINCT FROM (old|new)\\.' || a.attname || '\\M')
             ORDER BY 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(changed_by_a_restore().await, Vec::<String>::new());
    sqlx::raw_sql(
        "CREATE TRIGGER planted AFTER UPDATE ON profiles FOR EACH ROW
             WHEN (NEW.handle IS DISTINCT FROM OLD.handle)
             EXECUTE FUNCTION identity_refuse_retired_handle()",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(changed_by_a_restore().await, ["planted"]);
}

/// A member's export is a copy of what the site holds about them: every
/// column that refers to a person, and every content kind's table, says
/// which part of it has the rows, or why none does
/// (`guardrails::PLATFORM_EXPORT`, which a site's run of the same check has
/// too).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_the_site_holds_of_a_person_is_in_their_export(pool: PgPool) {
    use guardrails::Exported;

    let app = std::sync::Arc::new(TestApp::with_modules(&pool, modules::all(), |_| {}).await);
    guardrails::export_is_declared(&app, &[]).await;

    // A table nobody spoke for fails, and so does a new kind's, which
    // names no one: its author is on `content`.
    let refused = |column: &'static str, declared: Vec<(&'static str, Exported)>| {
        let (app, pool) = (app.clone(), pool.clone());
        async move {
            let sql = format!("DROP TABLE IF EXISTS planted; CREATE TABLE planted ({column})");
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .unwrap();
            tokio::spawn(async move { guardrails::export_is_declared(&app, &declared).await })
                .await
                .is_err()
        }
    };
    let person = "profile_id bigint REFERENCES profiles (id) ON DELETE CASCADE";
    let kind = "id bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE, body text";
    assert!(refused(person, vec![]).await);
    assert!(refused(kind, vec![]).await);
    assert!(!refused(person, vec![("planted.profile_id", Exported::In("posts"))]).await);
    assert!(!refused(kind, vec![("planted.id", Exported::Out("a test's"))]).await);
    // A part that no module makes holds nothing.
    assert!(refused(kind, vec![("planted.id", Exported::In("planted"))]).await);
}

/// A site that leaves a module out isn't asked for the module's part.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_left_out_modules_part_of_the_export_is_not_missed(pool: PgPool) {
    let mut fewer = modules::all();
    fewer.retain(|m| m.manifest().name != "agents");
    let app = TestApp::with_modules(&pool, fewer, |_| {}).await;
    guardrails::export_is_declared(&app, &[]).await;
}

/// Discovery states the limits the socket enforces, from the same constants,
/// and the ping interval the server is configured with.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_states_the_realtime_limits(pool: PgPool) {
    // Not the default, so the answer can't be the constant by accident.
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config
            .sections
            .insert("realtime".into(), json!({ "check_seconds": 7 }));
    })
    .await;
    let reply = app
        .call(
            axum::http::Method::GET,
            "/api/v1/system/discovery",
            &Auth::None,
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let realtime = &reply.body["realtime"];
    assert_eq!(realtime["path"], "/api/v1/realtime");
    assert_eq!(realtime["protocols"], json!([una_realtime::PROTOCOL]));
    assert_eq!(
        realtime["limits"],
        json!({
            "max_frame_bytes": una_realtime::MAX_MESSAGE,
            "max_holds": una_realtime::MAX_HOLDS,
            "max_topics": una_realtime::MAX_TOPICS,
            "list_limit": una_realtime::LIST_LIMIT,
            "max_cursor_bytes": una_realtime::MAX_CURSOR,
            "ping_seconds": 7,
            "max_connections_per_profile": 8,
        })
    );
    // The socket is documented at the path discovery names.
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let servers = doc["servers"][0]["url"].as_str().unwrap();
    let path = realtime["path"].as_str().unwrap();
    assert!(doc["paths"][path.strip_prefix(servers).unwrap()].is_object());
    let names: Vec<&str> = reply.body["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"realtime"), "{names:?}");
}

/// Every operation's documented security is what it does: a guest gets
/// `401` from exactly the operations whose security doesn't allow anonymous
/// access.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn documented_security_matches_what_routes_require(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    Guardrails::new(&modules::all())
        .documented_security_holds(&app)
        .await;
}

/// Every admin route names, in its document, the permission that opens it
/// (`x-una-permission`): a Studio permission, `studio` for any, or a
/// module's own (docs/access-model.md has the list).
#[test]
fn admin_routes_name_their_permission() {
    let registry = Registry::build(&modules::all()).unwrap();
    let declared: BTreeSet<&str> = registry.permissions().iter().map(|p| p.key).collect();
    Guardrails::new(&modules::all()).admin_routes_name_permissions(&declared);
}

/// A settings group names a declared part of Studio, if any
/// (`SettingsGroup::STUDIO`): `updateSettings` lets that part change it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn settings_groups_name_declared_parts_of_studio(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let declared: BTreeSet<&str> = app
        .state()
        .permissions()
        .iter()
        .map(|p| p.key)
        .filter(|p| una_kernel::is_studio(p))
        .collect();
    let settings = app.state().settings();
    let mut named = Vec::new();
    for group in settings.groups() {
        if let Some(part) = settings.studio_part(group.key).flatten() {
            assert!(declared.contains(part), "{} names {part}", group.key);
            named.push((group.key, part));
        }
    }
    assert!(
        named.contains(&("splash", "studio.appearance")),
        "{named:?}"
    );
    assert!(named.contains(&("posts", "studio.content")), "{named:?}");
}

/// Paths for admin routes whose segments the document can't fill: a
/// branding slot is documented as a string and parsed as one of six.
const ADMIN_ROUTE_PATHS: &[(&str, &str)] = &[
    ("setBrandingImage", "/admin/branding/logo"),
    ("clearBrandingImage", "/admin/branding/logo"),
];

/// Admin routes that reject the check's request before they check its
/// permission, with why.
const UNREADABLE_ADMIN_ROUTES: &[(&str, &str)] = &[];

/// Every admin route needs what it names: refused to an account with every
/// other part of Studio, opened to one with any one of what it names.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admin_routes_need_what_they_name(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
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
    Guardrails::new(&modules::all())
        .admin_routes_need_what_they_name(&app, ADMIN_ROUTE_PATHS, UNREADABLE_ADMIN_ROUTES)
        .await;
}

/// Request fields that carry a secret, answer fields that are one, and
/// answers that are one whole (a key shown once).
const SECRET_REQUEST_FIELDS: &[&str] = &[
    "password",
    "current_password",
    "new_password",
    "api_key",
    "code",
    "token",
];
const SECRET_ANSWER_FIELDS: &[&str] = &["secret", "codes", "token"];
const SECRET_ANSWERS: &[&str] = &["WebhookKey"];

/// Writes that carry one of those fields and aren't secrets, with why.
const NOT_SECRET: &[(&str, &str)] = &[
    (
        "checkInvite",
        "an invitation's code is checked and nothing about it is stored",
    ),
    (
        "joinGroup",
        "the invite link's token is 24 random bytes, so a hash of the body can't be undone, \
         and the answer doesn't carry it",
    ),
    (
        "unsubscribeEmail",
        "the token is a signed, high-entropy one from an email; the answer doesn't carry it",
    ),
    (
        "registerPushDevice",
        "a push service's device token, high-entropy and kept in push_devices anyway",
    ),
];

/// A write whose body or answer carries a secret is marked `x-una-secret`,
/// so `Idempotency-Key` records nothing of it (`una_kernel::idempotency`):
/// it would otherwise keep a fast hash of a password, or a new two-factor
/// secret, for a day. `/auth/…` records nothing anyway.
#[test]
fn writes_carrying_secrets_are_marked() {
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let schemas = &doc["components"]["schemas"];
    fn fields(schema: &Value, schemas: &Value, depth: u8) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if depth > 4 {
            return out;
        }
        if let Some(name) = schema["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
            return fields(&schemas[name], schemas, depth + 1);
        }
        if let Some(props) = schema["properties"].as_object() {
            out.extend(props.keys().cloned());
        }
        for key in ["oneOf", "anyOf", "allOf"] {
            for part in schema[key].as_array().into_iter().flatten() {
                out.extend(fields(part, schemas, depth + 1));
            }
        }
        out
    }
    let mut unmarked = Vec::new();
    let mut marked = 0;
    for (path, item) in doc["paths"].as_object().unwrap() {
        for method in ["post", "put", "patch", "delete"] {
            let Some(op) = item.get(method) else { continue };
            let id = op["operationId"].as_str().unwrap_or("");
            if op[una_kernel::http::SECRET_EXTENSION] == json!(true) {
                marked += 1;
                continue;
            }
            if path.starts_with("/auth/") || NOT_SECRET.iter().any(|(o, _)| *o == id) {
                continue;
            }
            let body = fields(
                &op["requestBody"]["content"]["application/json"]["schema"],
                schemas,
                0,
            );
            let answers: BTreeSet<String> = op["responses"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(status, _)| status.starts_with('2'))
                .flat_map(|(_, r)| fields(&r["content"]["application/json"]["schema"], schemas, 0))
                .collect();
            let whole: Vec<&str> = op["responses"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(status, _)| status.starts_with('2'))
                .filter_map(|(_, r)| r["content"]["application/json"]["schema"]["$ref"].as_str())
                .filter_map(|r| r.rsplit('/').next())
                .filter(|name| SECRET_ANSWERS.contains(name))
                .collect();
            let secret: Vec<&str> = SECRET_REQUEST_FIELDS
                .iter()
                .filter(|f| body.contains(**f))
                .chain(
                    SECRET_ANSWER_FIELDS
                        .iter()
                        .filter(|f| answers.contains(**f)),
                )
                .copied()
                .chain(whole)
                .collect();
            if !secret.is_empty() {
                unmarked.push(format!("{id} ({}): {secret:?}", method.to_uppercase()));
            }
        }
    }
    assert!(
        unmarked.is_empty(),
        "writes whose body or answer carries a secret, without \
         `extensions((\"x-una-secret\" = json!(true)))`: {unmarked:#?}"
    );
    assert!(marked >= 11, "{marked} marked");
}

/// Operations given less than six months' notice, as `METHOD /path`, each
/// with why: a security problem can shorten it, and the changelog says so
/// too.
const SHORT_NOTICE: &[(&str, &str)] = &[];

/// Deprecation is declared in the route's `#[utoipa::path]` with
/// `extensions(("x-una-deprecation" = json!({...})))`, and clients get six
/// months to move.
#[test]
fn deprecated_operations_have_dates_and_six_months_notice() {
    Guardrails::new(&modules::all()).deprecations_give_notice(SHORT_NOTICE);
}

/// Files that may name roles, each with how many times and why: what
/// decides who holds a role and what a role holds by default, not what a
/// role may do, and names that spell a role without being one (the admin
/// module, a reserved handle). Every place counts, so a new use in one of
/// them fails until its count changes, and is read.
const NAMES_ROLES: &[(&str, usize, &str)] = &[
    (
        "crates/una-acl/src/lib.rs",
        25,
        "makes admin a default holder of every member permission, grants and revokes roles of accounts and profiles (one, or an account and all its profiles), locks the admins (by their accounts' and active profiles' grants) with the owners and keeps the last admin, and finds the first admin, whom the site is reached through",
    ),
    (
        "crates/una-admin/src/accounts.rs",
        7,
        "only admins give and take moderator and admin, nobody takes their own admin role, accounts listed by the role asked for, held by the account or a profile",
    ),
    (
        "crates/una-admin/src/role_admin.rs",
        7,
        "admin can't be switched off; counts each role's holders, accounts and profiles, and reminds them of its end, by role in SQL",
    ),
    (
        "crates/una-admin/src/lib.rs",
        1,
        "the module's name, not a role",
    ),
    (
        "crates/una-identity/src/service.rs",
        2,
        "`admin` and `moderator` are reserved handles, not roles",
    ),
    (
        "crates/una-importer/src/people.rs",
        21,
        "gives UNA's operators admin, changes and removes the roles it inserted on accounts and profiles by role, keeps the last admin through an import; group members' `admin` and `moderator` are group roles",
    ),
    (
        "crates/una-importer/src/map.rs",
        8,
        "maps UNA's levels to roles",
    ),
    (
        "crates/una-importer/src/fields.rs",
        2,
        "maps UNA's visible-to masks to roles; keeps labels whose source is `admin` (written in Studio here), not a role",
    ),
    (
        "crates/una-importer/src/layout.rs",
        1,
        "keeps labels whose source is `admin` (written in Studio here), not a role",
    ),
    (
        "crates/una-importer/src/picks.rs",
        1,
        "maps UNA's visible-to masks to roles, dropping the admins-only fallback",
    ),
    (
        "crates/una-kernel/src/i18n.rs",
        2,
        "the catalog scope `admin`, written and read, not a role",
    ),
    (
        "crates/una-kernel/src/permission.rs",
        17,
        "defines the roles and the lists of them that declarations grant to",
    ),
    (
        "crates/una-layout/src/lib.rs",
        1,
        "depends on the admin module, not a role",
    ),
    (
        "crates/una-layout/src/model.rs",
        1,
        "`/admin` is a reserved path, not a role",
    ),
    (
        "crates/una-server/src/upgrade.rs",
        1,
        "flags the renamed `[admin]` configuration section, not a role",
    ),
    (
        "crates/una-testkit/src/guardrails.rs",
        6,
        "this guardrail spells the names it looks for",
    ),
    (
        "crates/una-types/src/lib.rs",
        1,
        "depends on the admin module, not a role",
    ),
    (
        "modules/agents/src/lib.rs",
        1,
        "depends on the admin module, not a role",
    ),
    (
        "modules/workspaces/src/name.rs",
        1,
        "`admin` is a reserved address, not a role",
    ),
    (
        "modules/invites/src/lib.rs",
        1,
        "depends on the admin module, not a role",
    ),
    (
        "crates/una-acl/src/terms.rs",
        3,
        "keeps staff roles off sale, adds a paid term to a profile's hold on the role it bought, \
         and holds it until a subscription's paid period ends",
    ),
    (
        "modules/payments/src/roles.rs",
        4,
        "refuses to sell a role a buyer already holds for good, on the profile or the account; \
         gives a trial only to a profile not holding the role; and ends what a cancelled trial gave",
    ),
    (
        "modules/payments/src/mails.rs",
        2,
        "a mail says until when the buyer holds the role an order gave a term of; no right is checked",
    ),
    (
        "modules/payments/src/lib.rs",
        1,
        "depends on the admin module, not a role",
    ),
    (
        "modules/payments/src/terms.rs",
        8,
        "a profile's paid terms: whether the role a term gave is still held, whether it was held \
         for good before a term was added, and taking back from that role's hold what a refunded \
         or replaced term gave",
    ),
    (
        "modules/payments/src/standing.rs",
        2,
        "tells a buyer which of the roles on sale they hold and until when, their own and nobody \
         else's; nothing is allowed by it",
    ),
    (
        "modules/contact/src/lib.rs",
        2,
        "declares who may write to the site by default, written out since `roles::EVERYONE` leaves suspended people out; not a check",
    ),
];

/// Every power is a declared permission (docs/access-model.md): a check
/// that names a role can't be narrowed by a site and skips the audit of
/// what the permission reaches.
#[test]
fn role_names_are_not_checked() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    guardrails::role_names_are_not_checked(&root, &["crates", "modules", "bin"], NAMES_ROLES);
}

/// The files that read the roles a declaration grants a permission to by
/// default, with how many reads each has and why.
const READS_DEFAULTS: &[(&str, usize, &str)] = &[
    (
        "crates/una-acl/src/lib.rs",
        1,
        "builds each permission's holders from its declaration, beside the overrides",
    ),
    (
        "crates/una-admin/src/lib.rs",
        1,
        "shows admins which roles hold a permission by default, beside its overrides",
    ),
    (
        "crates/una-kernel/src/module.rs",
        2,
        "refuses a Studio or sensitive permission declared with default holders",
    ),
];

/// The files that still allow `clippy::too_many_arguments`, with how many.
const MANY_ARGUMENTS: &[(&str, usize, &str)] = &[(
    "crates/una-sync-ffi/src/lib.rs",
    1,
    "Swift and Kotlin call `enqueue` with a write's fields as named arguments, rather than \
     build a record for one call",
)];

/// The files that still have functions over
/// [`guardrails::LONG_FUNCTION_LINES`] lines, with how many.
const LONG_FUNCTIONS: &[(&str, usize, &str)] = &[(
    "crates/una-identity/src/api/profiles.rs",
    1,
    "`filtered_people` is one checked query of 114 lines and its binds; a split would cut the \
     query",
)];

/// Handlers stay short, `?` converts errors and many arguments become a
/// type (docs/code-style.md); the lists above only shrink.
#[test]
fn code_shape_holds() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    guardrails::code_shape_holds(
        &root,
        &["crates", "modules", "bin"],
        MANY_ARGUMENTS,
        LONG_FUNCTIONS,
    );
}

/// A check built on a permission's defaults ignores what a site changed:
/// who holds a permission is the ACL's answer.
#[test]
fn permission_defaults_are_not_read() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    guardrails::permission_defaults_are_not_read(
        &root,
        &["crates", "modules", "bin"],
        READS_DEFAULTS,
    );
}

/// A request to another server that isn't sent with `outbound::send` is
/// missing from its trace.
#[test]
fn calls_out_have_spans() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    guardrails::calls_out_have_spans(
        &root,
        &["crates", "modules", "bin"],
        &[(
            "crates/una-kernel/src/outbound.rs",
            1,
            "`outbound::send` itself",
        )],
    );
}

/// Deep pages cost what first ones do under a generic plan too.
#[test]
fn cursors_stay_index_conditions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    guardrails::cursors_stay_index_conditions(
        &root,
        &["crates", "modules", "bin"],
        &[
            (
                "crates/una-admin/src/audit_log.rs",
                2,
                "`until` is a filter; the page's bound is on the id",
            ),
            (
                "crates/una-search/src/lib.rs",
                1,
                "people found are ordered by how well they match, which no index holds",
            ),
        ],
    );
}

/// Hot-path queries across feeds, search, sync, jobs, auth, social graph and
/// agents must have supporting indexes and never fall back to an unexpected
/// `Seq Scan` on seeded data after `ANALYZE`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hot_queries_use_indexes(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let world = seed(&app, &pool).await;
    let p = world.ana_profile.get();
    let g: i64 = world.group.parse().unwrap();
    let post: i64 = world.post.parse().unwrap();
    let agent: i64 = world.agent.parse().unwrap();
    let channel: i64 = world.channel.parse().unwrap();
    let thread: i64 = world.thread.parse().unwrap();

    // Negative self-check: prove the EXPLAIN gate catches an unindexed predicate.
    let unindexed = guardrails::explain_seq_scans(
        &pool,
        "SELECT id FROM jobs WHERE last_error = 'unindexed_probe'",
    )
    .await;
    assert!(
        unindexed.iter().any(|(rel, _)| rel == "jobs"),
        "EXPLAIN gate must detect an unindexed Seq Scan, got: {unindexed:?}"
    );

    let checks = [
        guardrails::ExplainCheck {
            name: "feed_inbox_home",
            sql: format!("SELECT activity_id FROM feed_inbox WHERE profile_id = {p} ORDER BY activity_id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "activities_by_actor",
            sql: format!("SELECT id FROM activities WHERE actor_id = {p} ORDER BY id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "content_docs_batch",
            sql: format!("SELECT content_id, version, doc FROM content_docs WHERE content_id = ANY(ARRAY[{post}]::bigint[])"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "hot_scores_ranked",
            sql: "SELECT activity_id FROM hot_scores ORDER BY score DESC, activity_id DESC LIMIT 20".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "content_search_fts",
            sql: "SELECT content_id FROM content_search WHERE document @@ websearch_to_tsquery('simple', 'post') LIMIT 20".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "message_search_fts",
            sql: "SELECT message_id FROM message_search WHERE document @@ websearch_to_tsquery('simple', 'hello') LIMIT 20".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "threads_newest",
            sql: format!("SELECT id FROM thread_messages WHERE channel_id = {channel} AND parent_id IS NULL ORDER BY id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "threads_active",
            sql: format!("SELECT id FROM thread_messages WHERE channel_id = {channel} AND parent_id IS NULL ORDER BY active_at DESC, id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "threads_unread",
            sql: format!("SELECT thread_id FROM thread_marks WHERE profile_id = {p} AND unread ORDER BY last_at DESC, thread_id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "threads_following",
            sql: format!("SELECT thread_id FROM thread_marks WHERE profile_id = {p} AND following ORDER BY last_at DESC, thread_id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "threads_last_reply",
            sql: format!("SELECT id FROM thread_messages WHERE root_id = {thread} AND shown AND parent_id IS NOT NULL ORDER BY posted_at DESC, id DESC LIMIT 1"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "thread_replies",
            sql: format!("SELECT id FROM thread_messages WHERE parent_id = {thread} ORDER BY id LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "profile_by_handle",
            sql: "SELECT id FROM profiles WHERE handle = 'ana'".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "notifications_by_recipient",
            sql: format!("SELECT id FROM notifications WHERE recipient_id = {p} ORDER BY id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "notifications_unread",
            sql: format!("SELECT count(*) FROM notifications WHERE recipient_id = {p} AND read_at IS NULL"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "realtime_outbox_drain",
            sql: "SELECT id FROM realtime_outbox ORDER BY id LIMIT 500".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "jobs_claim_ready",
            sql: "SELECT id FROM jobs WHERE status = 'queued' AND run_at <= now() AND NOT COALESCE(kind = ANY (ARRAY(SELECT p.kind FROM paused_job_kinds p UNION ALL SELECT unnest('{media.video}'::text[]))), false) ORDER BY run_at, id LIMIT 10".into(),
            allowed_seq_scans: &["paused_job_kinds"],
        },
        guardrails::ExplainCheck {
            name: "jobs_claim_heavy",
            sql: "SELECT due.id FROM unnest('{media.video}'::text[]) AS heavy (kind) CROSS JOIN LATERAL (SELECT j.id, j.run_at FROM jobs j WHERE j.status = 'queued' AND (j.kind, j.run_at) >= (heavy.kind, '-infinity'::timestamptz) AND (j.kind, j.run_at) <= (heavy.kind, now()) ORDER BY j.kind, j.run_at, j.id LIMIT 2) due WHERE NOT EXISTS (SELECT 1 FROM paused_job_kinds p WHERE p.kind = heavy.kind) ORDER BY due.run_at, due.id LIMIT 2".into(),
            allowed_seq_scans: &["paused_job_kinds"],
        },
        guardrails::ExplainCheck {
            name: "jobs_dead_list",
            sql: "SELECT id FROM jobs WHERE status = 'dead' ORDER BY updated_at DESC LIMIT 50".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "outbox_pending",
            sql: "SELECT id FROM outbox WHERE dispatched_at IS NULL ORDER BY id LIMIT 100".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "session_by_token",
            sql: "SELECT id, account_id FROM sessions WHERE token_hash = '\\xdeadbeef'::bytea".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "account_by_email",
            sql: "SELECT id FROM accounts WHERE email = 'ana@example.test'".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "idempotency_lookup",
            sql: "SELECT status FROM idempotency_keys WHERE scope = '\\x01'::bytea AND key = 'k'".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "settings_by_key",
            sql: "SELECT value FROM settings WHERE key = 'site'".into(),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "comments_by_target",
            sql: format!("SELECT id FROM comments WHERE target_id = {post} AND parent_id IS NULL ORDER BY id LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "follows_by_follower",
            sql: format!("SELECT followee_id FROM follows WHERE follower_id = {p} ORDER BY created_at DESC, followee_id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "group_members_by_group",
            sql: format!("SELECT profile_id FROM group_members WHERE group_id = {g} LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "agent_runs_by_agent",
            sql: format!("SELECT id FROM agent_runs WHERE agent_id = {agent} ORDER BY id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
        guardrails::ExplainCheck {
            name: "agent_threads_by_agent",
            sql: format!("SELECT id FROM agent_threads WHERE agent_id = {agent} ORDER BY id DESC LIMIT 20"),
            allowed_seq_scans: &[],
        },
    ];
    guardrails::explain_queries_use_indexes(&pool, &checks).await;
}

/// Every table says which workspace its rows are in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_table_holds_says_its_workspace(pool: PgPool) {
    guardrails::workspaces_are_declared(&pool, &[]).await;
}

/// Pages of the seeded world, as the web app asks for them.
fn pages_of(world: &World) -> Vec<String> {
    [
        format!("/people/{}", world.ana_profile),
        format!("/profiles/{}", world.ana_profile),
        format!("/groups/{}", world.group),
        format!("/posts/{}", world.post),
        format!("/events/{}", world.event),
        format!("/albums/{}", world.album),
        format!("/messages/{}", world.conversation),
    ]
    .to_vec()
}

/// Lets people sign up without an invitation.
async fn open_to_all(app: &TestApp, world: &World) {
    let open = json!({ "invite_only": false });
    let path = "/api/v1/admin/settings/invites";
    ok(
        app,
        app.put(path, &world.boss.auth, open).await,
        "open to all",
    )
    .await;
}

/// The seeded world in the site's own workspace, and two people in another:
/// one who holds nothing, and one with every power a role gives here, an
/// admin's and a moderator's.
async fn two_workspaces(pool: &PgPool) -> (TestApp, World, isolation::Holdings, [Member; 2]) {
    let app = TestApp::with_modules(pool, modules::all(), |_| {}).await;
    let world = seed(&app, pool).await;
    app.sync().await;
    let theirs =
        isolation::Holdings::of_everything(pool, &[], &["ana", "@bob", "rust"], &pages_of(&world))
            .await;
    open_to_all(&app, &world).await;
    // Sign-ups from one address are limited.
    sqlx::query("DELETE FROM rate_limits")
        .execute(pool)
        .await
        .unwrap();
    let zoe = app.member_elsewhere("zoe").await;
    let max = app.member_elsewhere("max").await;
    app.grant(&max, "admin").await;
    app.grant_profile(max.profile_id, "moderator").await;
    app.confirm(&max).await;
    app.sync().await;
    (app, world, theirs, [zoe, max])
}

/// Asks every route for what is in the first workspace as somebody of the
/// second.
async fn ask_across(pool: &PgPool, admin: bool, changing: bool) {
    let (app, _world, theirs, [zoe, max]) = two_workspaces(pool).await;
    let viewer = if admin { &max } else { &zoe };
    Guardrails::new(&modules::all())
        .workspaces_are_apart(&app, pool, &theirs, &viewer.auth, changing)
        .await;
}

/// Nobody reads, in any route's answer, anything of another workspace,
/// whatever they ask for and whatever role they have.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn workspaces_are_apart_for_a_members_reads(pool: PgPool) {
    ask_across(&pool, false, false).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn workspaces_are_apart_for_an_admins_reads(pool: PgPool) {
    ask_across(&pool, true, false).await;
}

/// Nor does anything they send change what is in another, or tie anything to
/// it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn workspaces_are_apart_for_a_members_changes(pool: PgPool) {
    ask_across(&pool, false, true).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn workspaces_are_apart_for_an_admins_changes(pool: PgPool) {
    ask_across(&pool, true, true).await;
}

/// How many operations answer people of the first workspace something of it
/// when they ask what is asked above: the questions reach what they ask for,
/// and it is the workspace that leaves somebody of the second with nothing.
async fn answered_within(pool: &PgPool, changing: bool) -> usize {
    let (app, world, theirs, _) = two_workspaces(pool).await;
    let rails = Guardrails::new(&modules::all());
    let mut reached = BTreeSet::new();
    for who in [&world.ana, &world.boss] {
        let told = rails
            .telling(&app, pool, &theirs, &who.auth, changing)
            .await;
        let told = told.into_iter().filter(|(_, told)| !told.is_empty());
        reached.extend(told.map(|(operation, _)| operation));
    }
    reached.len()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_workspaces_are_asked_to_read_is_there(pool: PgPool) {
    let reached = answered_within(&pool, false).await;
    assert!(reached >= 70, "only {reached} operations");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_workspaces_are_asked_to_change_is_there(pool: PgPool) {
    let reached = answered_within(&pool, true).await;
    assert!(reached >= 80, "only {reached} operations");
}

/// Somebody with a profile in both sees, acting in the second, nothing of
/// what they or anyone have in the first but what is their account's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_account_acts_in_one_workspace_at_a_time(pool: PgPool) {
    let (app, world, theirs, _) = two_workspaces(&pool).await;
    app.act_elsewhere(&world.ana, "anna").await;
    let told = Guardrails::new(&modules::all())
        .telling(&app, &pool, &theirs, &world.ana.auth, false)
        .await;
    let told: Vec<&str> = told
        .iter()
        .filter(|(_, told)| !told.is_empty())
        .map(|(operation, _)| operation.as_str())
        .collect();
    let accounts = [
        "getMe",
        "getOrder",
        "getOrderTerm",
        "listMyOrders",
        "listMySubscriptions",
        "listSessions",
    ];
    assert_eq!(told, accounts);
}

/// Nor does what they send reach what they have in the first.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_account_changes_one_workspace_at_a_time(pool: PgPool) {
    let (app, world, theirs, _) = two_workspaces(&pool).await;
    app.act_elsewhere(&world.ana, "anna").await;
    let before = theirs.rows(&pool).await;
    let told = Guardrails::new(&modules::all())
        .telling(&app, &pool, &theirs, &world.ana.auth, true)
        .await;
    let told: Vec<&str> = told
        .iter()
        .filter(|(_, told)| !told.is_empty())
        .map(|(operation, _)| operation.as_str())
        .collect();
    assert_eq!(told, ["confirmOrder"]);
    let after = theirs.rows(&pool).await;
    let table = |row: &String| row.split(':').next().unwrap().to_owned();
    // What they may still do this hour is counted by account.
    let changed: BTreeSet<String> = before.difference(&after).map(table).collect();
    assert_eq!(changed, BTreeSet::from(["permission_usage".to_owned()]));
    // The profiles they made while at it are in the second, where they act.
    let added = after.difference(&before);
    let (profiles, others): (Vec<&String>, Vec<&String>) =
        added.partition(|row| row.starts_with("profiles: "));
    assert!(
        profiles.iter().all(|row| row.ends_with(",2,member,)")),
        "{profiles:#?}"
    );
    for row in others {
        let counted = row.starts_with("permission_usage: ") || row.starts_with("rate_limits: ");
        let made = row.starts_with("outbox: ") && row.contains(",identity.profile_created,");
        assert!(counted || made, "{row}");
    }
}

/// Everything of the site's own workspace is in the second, and the other way
/// round. An app that runs already has the old places in its caches.
async fn swap_workspaces(pool: &PgPool) {
    // Nothing else moves a profile: its trigger refuses, and is off here.
    let mut tx = pool.begin().await.unwrap();
    for sql in [
        "SET LOCAL session_replication_role = replica",
        "DROP INDEX profiles_one_in_a_workspace",
        "UPDATE profiles SET workspace_id = 3 - workspace_id",
        "UPDATE content SET workspace_id = 3 - workspace_id",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
}

/// A guest of the workspace everything seeded is in, whose one group there is
/// somebody's who has nothing else.
async fn guest_of_everything(pool: &PgPool) -> (TestApp, World, isolation::Holdings, Member) {
    let (app, world, theirs, _) = two_workspaces(pool).await;
    let [wanda, xenia] = [app.member("wanda").await, app.member("xenia").await];
    let named = json!({ "display_name": "Lobby" });
    let made = app.post("/api/v1/groups", &xenia.auth, named).await;
    let lobby = ok(&app, made, "group").await["id"].clone();
    let path = format!("/api/v1/groups/{}/membership", lobby.as_str().unwrap());
    let joined = app.post(&path, &wanda.auth, json!({})).await;
    ok(&app, joined, "membership").await;
    let last = app.state().new_id().unwrap();
    drop(app);
    swap_workspaces(pool).await;
    sqlx::query("UPDATE profiles SET workspace_role = 'guest' WHERE id = $1")
        .bind(wanda.profile_id.get())
        .execute(pool)
        .await
        .unwrap();
    let app = TestApp::with_modules(pool, modules::all(), |_| {}).await;
    // A test app's ids start over, and these are to be new ones.
    while app.state().new_id().unwrap() <= last {}
    (app, world, theirs, wanda)
}

/// A workspace's guest is told nothing of it but the group they are in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_workspaces_guest_reads_nothing_uninvited(pool: PgPool) {
    let (app, _, theirs, wanda) = guest_of_everything(&pool).await;
    Guardrails::new(&modules::all())
        .workspaces_are_apart(&app, &pool, &theirs, &wanda.auth, false)
        .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_workspaces_guest_changes_nothing_uninvited(pool: PgPool) {
    let (app, _, theirs, wanda) = guest_of_everything(&pool).await;
    Guardrails::new(&modules::all())
        .workspaces_are_apart(&app, &pool, &theirs, &wanda.auth, true)
        .await;
}

/// How many operations answer somebody who isn't a guest there what the guest
/// is asked about.
async fn answered_beside_a_guest(pool: &PgPool, changing: bool) -> usize {
    let (app, world, theirs, _) = guest_of_everything(pool).await;
    let told = Guardrails::new(&modules::all())
        .telling(&app, pool, &theirs, &world.ana.auth, changing)
        .await;
    told.iter().filter(|(_, told)| !told.is_empty()).count()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_workspaces_guest_is_asked_to_read_is_there(pool: PgPool) {
    let reached = answered_beside_a_guest(&pool, false).await;
    assert!(reached >= 70, "only {reached} operations");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_workspaces_guest_is_asked_to_change_is_there(pool: PgPool) {
    let reached = answered_beside_a_guest(&pool, true).await;
    assert!(reached >= 80, "only {reached} operations");
}

/// A guest is in the site's own workspace and is told of no other, which a
/// second test app over the same database, with nothing in its caches, is
/// asked once everything seeded is in the second.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_are_in_the_sites_own_workspace(pool: PgPool) {
    let (app, _, theirs, _) = two_workspaces(&pool).await;
    let rails = Guardrails::new(&modules::all());
    let reached = async |app: &TestApp| {
        let told = rails.telling(app, &pool, &theirs, &Auth::None, false).await;
        told.into_values().flatten().collect::<Vec<String>>()
    };
    assert!(reached(&app).await.len() > 20);
    drop(app);
    swap_workspaces(&pool).await;
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let told = reached(&app).await;
    assert!(told.is_empty(), "{told:#?}");
}
