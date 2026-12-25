//! Who a fan-out tells, on which channels and with what queued, is what
//! telling each of them alone comes to: a cast of recipients, one for each
//! way to stand to an item's author, to whose doing it is and to a group,
//! is told of items of every audience both ways.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use una_core::Id;
use una_notify::Note;
use una_testkit::{Member, TestApp};

const KIND: &str = "social.mentioned";
const IN_APP: i16 = 1;
const EMAIL: i16 = 2;
const PUSH: i16 = 4;

/// Told on every channel; each is one way to stand.
const CAST: &[&str] = &[
    "stranger",
    "follower",
    "followed",
    "friend",
    "picked_friend",
    "picked_stranger",
    "group_member",
    "group_moderator",
    "group_member_picked",
    "left_group",
    "banned",
    "invited",
    "blocks_actor",
    "blocked_by_actor",
    "blocks_author",
    "blocked_by_author",
    "mutes_actor",
    "mutes_author",
    "actor",
    "author",
    "author_too",
    "vip",
    "expired_vip",
    "profile_vip",
    "unconfirmed",
    "suspended",
    "profile_suspended",
    "pending",
    "deleted",
];

/// Those who take every combination of channels.
const CHOOSERS: &[&str] = &["stranger", "blocks_actor", "group_member"];

/// An item each of the cast is told of.
struct Item {
    name: &'static str,
    set: &'static str,
    /// Who hears of it, of those with every channel on.
    told: &'static [&'static str],
}

/// Those a public item reaches: all but whoever a block parts from its
/// author or from the actor, and the actor.
const PUBLIC: &[&str] = &[
    "stranger",
    "follower",
    "followed",
    "friend",
    "picked_friend",
    "picked_stranger",
    "group_member",
    "group_moderator",
    "group_member_picked",
    "left_group",
    "banned",
    "invited",
    "mutes_actor",
    "mutes_author",
    "author",
    "author_too",
    "vip",
    "expired_vip",
    "profile_vip",
    "unconfirmed",
    "suspended",
    "profile_suspended",
    "pending",
];

const ITEMS: &[Item] = &[
    Item {
        name: "public",
        set: "audience = 'public'",
        told: PUBLIC,
    },
    Item {
        name: "members",
        set: "audience = 'members'",
        told: PUBLIC,
    },
    Item {
        name: "followers",
        set: "audience = 'followers'",
        told: &[
            "follower",
            "friend",
            "picked_friend",
            "group_member_picked",
            "author",
            "author_too",
        ],
    },
    Item {
        name: "friends",
        set: "audience = 'friends'",
        told: &[
            "friend",
            "picked_friend",
            "group_member_picked",
            "author",
            "author_too",
        ],
    },
    Item {
        name: "private",
        set: "audience = 'private'",
        told: &["author", "author_too"],
    },
    Item {
        name: "group",
        set: "audience = 'context', context_id = $2",
        told: &[
            "group_member",
            "group_moderator",
            "group_member_picked",
            "author",
            "author_too",
        ],
    },
    Item {
        name: "selected",
        set: "audience = 'selected', selected_roles = '{vip}'",
        told: &[
            "picked_friend",
            "group_member_picked",
            "vip",
            "profile_vip",
            "author",
            "author_too",
        ],
    },
    Item {
        name: "selected in the group",
        set: "audience = 'selected', context_id = $2",
        told: &["group_member_picked", "author", "author_too"],
    },
    Item {
        name: "public to a role",
        set: "audience = 'public', allowed_roles = '{vip}'",
        told: &["vip", "profile_vip", "author", "author_too"],
    },
    Item {
        name: "anonymous",
        set: "audience = 'public', anonymous = TRUE",
        told: &[
            "stranger",
            "follower",
            "followed",
            "friend",
            "picked_friend",
            "picked_stranger",
            "group_member",
            "group_moderator",
            "group_member_picked",
            "left_group",
            "banned",
            "invited",
            "blocks_author",
            "blocked_by_author",
            "mutes_actor",
            "mutes_author",
            "author",
            "author_too",
            "vip",
            "expired_vip",
            "profile_vip",
            "unconfirmed",
            "suspended",
            "profile_suspended",
            "pending",
        ],
    },
    Item {
        name: "waiting for review",
        set: "audience = 'public', moderation = 'pending'",
        told: &["author", "author_too"],
    },
    Item {
        name: "scheduled",
        set: "audience = 'public', state = 'scheduled'",
        told: &["author", "author_too"],
    },
    Item {
        name: "deleted",
        set: "audience = 'public', state = 'deleted'",
        told: &[],
    },
];

struct Cast {
    app: TestApp,
    pool: PgPool,
    /// Each recipient with the channels it chose.
    people: Vec<(String, Id, i16)>,
    labels: BTreeMap<String, String>,
    group: Id,
}

impl Cast {
    async fn new(pool: PgPool) -> Self {
        // Realtime messages are kept where they can be read.
        let options = pool.connect_options().as_ref().clone();
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(options.options([("una.realtime", "outbox")]))
            .await
            .unwrap();
        let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
        let mut cast = Self {
            app,
            pool,
            people: Vec::new(),
            labels: BTreeMap::new(),
            group: Id::from_raw(0),
        };
        let mut members = BTreeMap::new();
        for name in CAST {
            let member = cast.member(name).await;
            cast.add(name, &member, IN_APP | EMAIL | PUSH).await;
            members.insert(*name, member);
        }
        cast.run("INSERT INTO roles (key) VALUES ('vip')", &[])
            .await;
        cast.group = cast.app.state().new_id().unwrap();
        let (owner, group) = (members["actor"].account_id, cast.group);
        cast.run(
            "INSERT INTO profiles (id, account_id, kind, handle, display_name)
             VALUES ($1, $2, 'group', 'sailors', 'Sailors')",
            &[group, owner],
        )
        .await;
        cast.run("INSERT INTO groups (id) VALUES ($1)", &[group])
            .await;
        cast.run(
            "UPDATE profiles SET account_id = $2 WHERE id = $1",
            &[
                members["author_too"].profile_id,
                members["author"].account_id,
            ],
        )
        .await;
        for name in CAST {
            cast.stand(name, &members[name], members["author"].profile_id)
                .await;
        }
        for name in CHOOSERS {
            for channels in 0..7 {
                let who = format!("{name}_{channels}");
                let member = cast.member(&who).await;
                cast.add(&who, &member, channels).await;
                cast.stand(name, &member, members["author"].profile_id)
                    .await;
            }
        }
        cast.app.kernel.run_pending().await.unwrap();
        cast.clear().await;
        cast
    }

    async fn member(&self, name: &str) -> Member {
        // More sign up here than from one address in an hour.
        self.run("DELETE FROM rate_limits", &[]).await;
        self.app.member(name).await
    }

    async fn run(&self, sql: &str, ids: &[Id]) {
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
        for id in ids {
            query = query.bind(id.get());
        }
        query.execute(&self.pool).await.expect("a statement");
    }

    fn label(&mut self, id: Id, label: &str) {
        self.labels.insert(id.to_string(), label.to_owned());
    }

    fn id(&self, name: &str) -> Id {
        self.people.iter().find(|p| p.0 == name).unwrap().1
    }

    /// A recipient with a device, whose choices leave it `channels`.
    async fn add(&mut self, name: &str, member: &Member, channels: i16) {
        let id = member.profile_id;
        self.label(id, name);
        self.people.push((name.to_owned(), id, channels));
        self.run(
            "INSERT INTO push_devices (id, account_id, session_id, provider, token)
             SELECT id, account_id, id, 'apns', id::text FROM sessions WHERE account_id = $1",
            &[member.account_id],
        )
        .await;
        for (channel, bit) in [("in_app", IN_APP), ("email", EMAIL), ("push", PUSH)] {
            sqlx::query(
                "INSERT INTO notification_prefs (profile_id, kind, channel, enabled)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(id.get())
            .bind(KIND)
            .bind(channel)
            .bind(channels & bit != 0)
            .execute(&self.pool)
            .await
            .unwrap();
        }
    }

    /// Makes `member` stand as `name` says.
    async fn stand(&self, name: &str, member: &Member, author: Id) {
        let (me, account) = (member.profile_id, member.account_id);
        let actor = self.id("actor");
        let befriend =
            "INSERT INTO friendships (a_id, b_id) VALUES (LEAST($1::bigint, $2), GREATEST($1, $2))";
        let block = "INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)";
        let mute = "INSERT INTO mutes (muter_id, muted_id) VALUES ($1, $2)";
        let join = |role: &str, status: &str| {
            format!(
                "INSERT INTO group_members (group_id, profile_id, role, status)
                 VALUES ($1, $2, '{role}', '{status}')"
            )
        };
        let in_group = [self.group, me];
        match name {
            "follower" => {
                self.run(
                    "INSERT INTO follows (follower_id, followee_id) VALUES ($1, $2)",
                    &[me, author],
                )
                .await;
            }
            "followed" => {
                self.run(
                    "INSERT INTO follows (follower_id, followee_id) VALUES ($1, $2)",
                    &[author, me],
                )
                .await;
            }
            "friend" | "picked_friend" => self.run(befriend, &[me, author]).await,
            "group_member" => self.run(&join("member", "active"), &in_group).await,
            "group_member_picked" => {
                self.run(&join("member", "active"), &in_group).await;
                self.run(befriend, &[me, author]).await;
            }
            "group_moderator" => self.run(&join("moderator", "active"), &in_group).await,
            "banned" => self.run(&join("member", "banned"), &in_group).await,
            "invited" => self.run(&join("member", "invited"), &in_group).await,
            "blocks_actor" => self.run(block, &[me, actor]).await,
            "blocked_by_actor" => self.run(block, &[actor, me]).await,
            "blocks_author" => self.run(block, &[me, author]).await,
            "blocked_by_author" => self.run(block, &[author, me]).await,
            "mutes_actor" => self.run(mute, &[me, actor]).await,
            "mutes_author" => self.run(mute, &[me, author]).await,
            "vip" => {
                self.run(
                    "INSERT INTO account_roles (account_id, role) VALUES ($1, 'vip')",
                    &[account],
                )
                .await;
            }
            "expired_vip" => {
                self.run(
                    "INSERT INTO account_roles (account_id, role, expires_at)
                     VALUES ($1, 'vip', now() - interval '1 day')",
                    &[account],
                )
                .await;
            }
            "profile_vip" => {
                self.run(
                    "INSERT INTO profile_roles (profile_id, account_id, role) VALUES ($1, $2, 'vip')",
                    &[me, account],
                )
                .await;
            }
            "unconfirmed" => {
                self.run(
                    "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
                    &[account],
                )
                .await;
            }
            "suspended" => {
                self.run(
                    "UPDATE accounts SET status = 'suspended' WHERE id = $1",
                    &[account],
                )
                .await;
            }
            "profile_suspended" | "pending" | "deleted" => {
                let status = name.trim_start_matches("profile_");
                self.run(
                    &format!("UPDATE profiles SET status = '{status}' WHERE id = $1"),
                    &[me],
                )
                .await;
            }
            _ => {}
        }
    }

    async fn item(&mut self, item: &Item) -> Id {
        let id = self.app.state().new_id().unwrap();
        self.label(id, "item");
        let author = self.id("author");
        self.run(
            "INSERT INTO content (id, kind, author_id, audience, state)
             VALUES ($1, 'note', $2, 'public', 'published')",
            &[id, author],
        )
        .await;
        let set = format!(
            "UPDATE content SET {} WHERE id = $1 AND $2::bigint > 0",
            item.set
        );
        self.run(&set, &[id, self.group]).await;
        for name in ["picked_friend", "picked_stranger", "group_member_picked"] {
            if item.set.contains("'selected'") {
                self.run(
                    "INSERT INTO content_picks (content_id, profile_id) VALUES ($1, $2)",
                    &[id, self.id(name)],
                )
                .await;
            }
        }
        id
    }

    /// Everything a fan-out left, with names for ids, and what it left
    /// taken away.
    async fn left(&self) -> Vec<String> {
        const QUERIES: &[&str] = &[
            "SELECT jsonb_build_object('note', to_jsonb(n) - '{id,xact,created_at,updated_at}'::text[]) FROM notifications n",
            "SELECT jsonb_build_object('reached', to_jsonb(d) - 'created_at') FROM notification_deliveries d",
            "SELECT jsonb_build_object('job', kind, 'payload', payload, 'key', unique_key,
                    'waits', run_at > now() + interval '1 minute', 'attempts', max_attempts) FROM jobs",
            "SELECT jsonb_build_object('sent', payload::jsonb, 'on', channel) FROM realtime_outbox
             WHERE channel = 'una_realtime'",
        ];
        let notes: Vec<(i64, i64)> = sqlx::query_as("SELECT id, recipient_id FROM notifications")
            .fetch_all(&self.pool)
            .await
            .unwrap();
        let mut labels = self.labels.clone();
        for (id, recipient) in notes {
            let to = &self.labels[&recipient.to_string()];
            labels.insert(id.to_string(), format!("note to {to}"));
        }
        let mut left = Vec::new();
        for sql in QUERIES {
            let rows: Vec<Value> = sqlx::query_scalar(*sql)
                .fetch_all(&self.pool)
                .await
                .unwrap();
            left.extend(rows.iter().map(|r| named(&r.to_string(), &labels)));
        }
        left.sort();
        self.clear().await;
        left
    }

    async fn clear(&self) {
        for table in [
            "notifications",
            "notification_deliveries",
            "jobs",
            "realtime_outbox",
        ] {
            self.run(&format!("DELETE FROM {table}"), &[]).await;
        }
    }

    /// Everyone but the first `left_out` is told of `item` as of `event`.
    fn notes(&self, item: Option<Id>, actor: Option<&str>, event: usize) -> Vec<Note> {
        self.people
            .iter()
            .map(|(_, id, _)| Note {
                recipient: *id,
                kind: KIND,
                actor: actor.map(|a| self.id(a)),
                object_id: item,
                data: json!({}),
                group_key: format!("{KIND}:{}", item.map_or(event as i64, Id::get)),
            })
            .collect()
    }
}

/// `text` with each long number the name it has in `labels`.
fn named(text: &str, labels: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut number = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        if number.len() > 9 {
            let name = labels.get(&number);
            out.push_str(name.unwrap_or_else(|| panic!("{number} has no name: {text}")));
        } else {
            out.push_str(&number);
        }
        number.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fan_out_comes_to_what_telling_each_alone_does(pool: PgPool) {
    let mut cast = Cast::new(pool).await;
    for item in ITEMS {
        let id = cast.item(item).await;
        cast.clear().await;
        // In the order they come: the newest twice, and an older one last.
        let mut events = Vec::new();
        for n in 0..3 {
            let event = cast.app.state().new_id().unwrap();
            cast.label(event, &format!("event {n}"));
            events.push(event);
        }
        let told = [
            (events[1], Some("actor")),
            (events[2], Some("mutes_actor")),
            (events[2], Some("mutes_actor")),
            (events[0], Some("author")),
        ];
        let state = cast.app.state().clone();
        una_notify::deliver_all(&state, told[0].0, cast.notes(Some(id), told[0].1, 0))
            .await
            .unwrap();
        let heard: BTreeSet<String> = sqlx::query_scalar::<_, i64>(
            "SELECT recipient_id FROM notifications WHERE channels = 7",
        )
        .fetch_all(&cast.pool)
        .await
        .unwrap()
        .iter()
        .map(|id| cast.labels[&id.to_string()].clone())
        .collect();
        // No email goes to one of these, nor a push to the account that is
        // suspended.
        let quiet = ["unconfirmed", "suspended"];
        let expected: BTreeSet<String> = item
            .told
            .iter()
            .filter(|n| !quiet.contains(n))
            .map(|n| (*n).to_owned())
            .collect();
        assert_eq!(heard, expected, "{}", item.name);
        for (event, actor) in &told[1..] {
            una_notify::deliver_all(&state, *event, cast.notes(Some(id), *actor, 0))
                .await
                .unwrap();
        }
        let together = cast.left().await;

        for (event, actor) in told {
            for note in cast.notes(Some(id), actor, 0) {
                una_notify::deliver(&state, event, note).await.unwrap();
            }
        }
        let alone = cast.left().await;
        assert_same(item.name, &together, &alone);
    }

    // Of nothing in particular, by nobody.
    let event = cast.app.state().new_id().unwrap();
    cast.label(event, "event");
    let state = cast.app.state().clone();
    una_notify::deliver_all(&state, event, cast.notes(None, None, 0))
        .await
        .unwrap();
    let together = cast.left().await;
    for note in cast.notes(None, None, 0) {
        una_notify::deliver(&state, event, note).await.unwrap();
    }
    assert!(!together.is_empty());
    assert_same("the site's own", &together, &cast.left().await);
}

fn assert_same(item: &str, together: &[String], alone: &[String]) {
    // Each line is there as many times as it was left.
    let only = |a: &[String], b: &[String]| -> Vec<String> {
        let mut b = b.to_vec();
        a.iter()
            .filter(|line| match b.iter().position(|other| other == *line) {
                Some(at) => {
                    b.swap_remove(at);
                    false
                }
                None => true,
            })
            .cloned()
            .collect()
    };
    assert_eq!(
        (only(together, alone), only(alone, together)),
        (Vec::new(), Vec::new()),
        "{item}: (only together, only alone)"
    );
}
