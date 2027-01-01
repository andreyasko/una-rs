#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The SQL predicate and `can_view` must agree on every item for every
//! viewer, over many random graphs and content mixes.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use futures::future::BoxFuture;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use sqlx::{PgConnection, PgPool, Postgres, QueryBuilder};
use una_content::{
    Audience, ContentMeta, ContentState, Gate, Gates, Moderation, NewContent, NewGated, Ties,
    ViewerCtx, ViewerValues, can_view, push_visible,
};
use una_core::{Id, Result};
use una_identity::HOME_WORKSPACE;
use una_kernel::AppState;
use una_testkit::TestApp;

const SCENARIOS: u64 = 60;
const PEOPLE: i64 = 6;
const ITEMS: usize = 40;
/// The person whose workspace is the second; everyone else is in the first.
const ELSEWHERE: i64 = PEOPLE;

fn workspace(profile: i64) -> i64 {
    if profile == ELSEWHERE { 2 } else { 1 }
}

struct Graph {
    follows: HashSet<(i64, i64)>,
    friends: HashSet<(i64, i64)>,
    blocks: HashSet<(i64, i64)>,
    /// (item, profile) an item's author picked.
    picks: HashSet<(i64, i64)>,
    /// Items behind a gate, with who their room is open to.
    rooms: HashMap<i64, Room>,
}

/// Who may read the items of a room.
#[derive(Debug, Clone, Copy)]
enum Room {
    Everyone,
    Members(i64),
    /// The gate has no row for it, and its condition is null.
    Unknown,
}

/// A gate as a module writes one: its own table says who reads.
struct Rooms;

impl Gate for Rooms {
    fn name(&self) -> &'static str {
        "rooms"
    }

    fn push_opens(&self, query: &mut QueryBuilder<Postgres>, item: &str, viewer: ViewerValues<'_>) {
        query.push("SELECT r.context_id IS NULL OR r.context_id = ANY(");
        viewer.push_contexts(query);
        query.push(format!(") FROM test_rooms r WHERE r.id = {item}.id"));
    }

    fn context_of<'a>(
        &'a self,
        _conn: &'a mut PgConnection,
        _item: Id,
    ) -> BoxFuture<'a, Result<Option<Id>>> {
        Box::pin(async { Ok(None) })
    }

    fn check_author<'a>(
        &'a self,
        _state: &'a AppState,
        _item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl Graph {
    fn ties(&self, viewer: &ViewerCtx, item: i64, author: i64) -> Ties {
        let gate = match self.rooms.get(&item) {
            Some(Room::Everyone) => true,
            Some(Room::Members(context)) => viewer.contexts.contains(&Id::from_raw(*context)),
            Some(Room::Unknown) | None => false,
        };
        let Some(me) = viewer.acting.map(Id::get) else {
            return Ties {
                gate,
                ..Ties::default()
            };
        };
        Ties {
            gate,
            follows_author: self.follows.contains(&(me, author)),
            friends_with_author: self.friends.contains(&(me.min(author), me.max(author))),
            blocked: self.blocks.contains(&(me, author)) || self.blocks.contains(&(author, me)),
            picked: self.picks.contains(&(item, me)),
        }
    }
}

fn pick<T: Copy>(rng: &mut StdRng, items: &[T]) -> T {
    items[rng.random_range(0..items.len())]
}

/// The ids a list over every kind shows the viewer.
async fn list(pool: &PgPool, viewer: &ViewerCtx) -> BTreeSet<i64> {
    let mut query = QueryBuilder::new("SELECT c.id FROM content c WHERE ");
    push_visible(&mut query, "c", viewer);
    let ids: Vec<i64> = query.build_query_scalar().fetch_all(pool).await.unwrap();
    ids.into_iter().collect()
}

/// An item behind the gate, in some state, and its room.
async fn insert_in_room(
    conn: &mut PgConnection,
    id: Id,
    rng: &mut StdRng,
    authors: &[i64],
) -> Room {
    let new = NewGated {
        kind: "test",
        author_id: Id::from_raw(pick(rng, authors)),
        gate: "rooms",
        moderation: if rng.random_bool(0.8) {
            Moderation::Approved
        } else {
            pick(rng, &Moderation::ALL)
        },
    };
    una_content::insert_gated(conn, id, &new).await.unwrap();
    if rng.random_bool(0.2) {
        let state = pick(rng, &ContentState::ALL);
        una_content::set_state(conn, id, state).await.unwrap();
    }
    if rng.random_bool(0.2) {
        una_content::set_allowed_roles(conn, &[id], Some(&["premium".to_owned()]))
            .await
            .unwrap();
    }
    let room = match rng.random_range(0..4) {
        0 => return Room::Unknown,
        1 => Room::Everyone,
        _ => Room::Members(pick(rng, &[100, 101])),
    };
    let context = match room {
        Room::Members(context) => Some(context),
        _ => None,
    };
    sqlx::query("INSERT INTO test_rooms (id, context_id) VALUES ($1, $2)")
        .bind(id.get())
        .bind(context)
        .execute(conn)
        .await
        .unwrap();
    room
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sql_predicate_matches_policy(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
        ],
    )
    .await;
    let state = app.state();
    state.ext::<Gates>().install(Arc::new(Rooms));
    sqlx::query("CREATE TABLE test_rooms (id bigint PRIMARY KEY, context_id bigint)")
        .execute(&pool)
        .await
        .unwrap();
    // Accounts 1..=6 own person profiles 1..=6; account 1 also owns profile 7.
    // Profiles 100 and 101 are contexts.
    for account in 1..=PEOPLE {
        sqlx::query("INSERT INTO accounts (id, email) VALUES ($1, $2)")
            .bind(account)
            .bind(format!("p{account}@example.com"))
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO workspaces (id, name, slug) VALUES (2, 'Second', 'second')")
        .execute(&pool)
        .await
        .unwrap();
    for (profile, account, kind) in (1..=PEOPLE).map(|p| (p, p, "person")).chain([
        (7, 1, "organization"),
        (100, 2, "group"),
        (101, 3, "group"),
    ]) {
        sqlx::query("INSERT INTO profiles (id, account_id, kind, display_name, workspace_id) VALUES ($1, $2, $3::profile_kind, 'x', $4)")
            .bind(profile)
            .bind(account)
            .bind(kind)
            .bind(workspace(profile))
            .execute(&pool)
            .await
            .unwrap();
    }
    let authors: Vec<i64> = (1..PEOPLE).chain([7]).collect();
    let everyone: Vec<i64> = authors.iter().copied().chain([ELSEWHERE]).collect();

    let mut checked = 0;
    let (mut shown, mut hidden, mut through) = (0, 0, 0);
    for seed in 0..SCENARIOS {
        let mut rng = StdRng::seed_from_u64(seed);
        // Not `TRUNCATE ... CASCADE`: through media, it would empty `profiles` too.
        sqlx::query("TRUNCATE follows, friendships, blocks, content_picks, test_rooms")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM content")
            .execute(&pool)
            .await
            .unwrap();

        let mut graph = Graph {
            follows: HashSet::new(),
            friends: HashSet::new(),
            blocks: HashSet::new(),
            picks: HashSet::new(),
            rooms: HashMap::new(),
        };
        for a in &authors {
            for b in &authors {
                // Nobody is tied to somebody of another workspace.
                if a == b || workspace(*a) != workspace(*b) {
                    continue;
                }
                if rng.random_bool(0.3) {
                    graph.follows.insert((*a, *b));
                }
                if a < b && rng.random_bool(0.2) {
                    graph.friends.insert((*a, *b));
                }
                if rng.random_bool(0.08) {
                    graph.blocks.insert((*a, *b));
                }
            }
        }
        for (a, b) in &graph.follows {
            sqlx::query("INSERT INTO follows (follower_id, followee_id) VALUES ($1, $2)")
                .bind(a)
                .bind(b)
                .execute(&pool)
                .await
                .unwrap();
        }
        for (a, b) in &graph.friends {
            sqlx::query("INSERT INTO friendships (a_id, b_id) VALUES ($1, $2)")
                .bind(a)
                .bind(b)
                .execute(&pool)
                .await
                .unwrap();
        }
        for (a, b) in &graph.blocks {
            sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
                .bind(a)
                .bind(b)
                .execute(&pool)
                .await
                .unwrap();
        }

        let mut items = Vec::new();
        let mut conn = pool.acquire().await.unwrap();
        for i in 0..ITEMS {
            let id = Id::from_raw(1_000 + i as i64);
            if rng.random_bool(0.2) {
                let room = insert_in_room(&mut conn, id, &mut rng, &authors).await;
                graph.rooms.insert(id.get(), room);
                items.push(una_content::load(&mut conn, id).await.unwrap().unwrap());
                continue;
            }
            let audience = pick(&mut rng, &Audience::ALL);
            let context = (audience == Audience::Context || rng.random_bool(0.2))
                .then(|| pick(&mut rng, &[100, 101]));
            // What is in a group is by somebody of its workspace.
            let from = if context.is_some() || audience == Audience::Selected {
                &authors[..]
            } else {
                &everyone[..]
            };
            let new = NewContent {
                kind: "test",
                author_id: Id::from_raw(pick(&mut rng, from)),
                anonymous: rng.random_bool(0.1),
                context_id: context.map(Id::from_raw),
                audience,
                state: if rng.random_bool(0.6) {
                    ContentState::Published
                } else {
                    pick(&mut rng, &ContentState::ALL)
                },
                moderation: if rng.random_bool(0.7) {
                    Moderation::Approved
                } else {
                    pick(&mut rng, &Moderation::ALL)
                },
                publish_at: None,
                comments_enabled: true,
            };
            una_content::insert(&mut conn, id, &new).await.unwrap();
            if rng.random_bool(0.2) {
                let roles = pick(&mut rng, &[&["premium"][..], &["guest", "premium"], &[]]);
                let roles: Vec<String> = roles.iter().map(|r| (*r).to_owned()).collect();
                una_content::set_allowed_roles(&mut conn, &[id], Some(&roles))
                    .await
                    .unwrap();
            }
            // Picks of any people (friends of the author or not, so the
            // friendship check matters) and of some roles; a few with
            // roles alone or people alone.
            if audience == Audience::Selected {
                let people: Vec<Id> = authors
                    .iter()
                    .filter(|_| rng.random_bool(0.5))
                    .map(|p| Id::from_raw(*p))
                    .collect();
                let roles = pick(
                    &mut rng,
                    &[&["premium"][..], &["moderator"], &["admin", "premium"], &[]],
                );
                let picks = una_content::Picks::new(
                    people,
                    roles.iter().map(|r| (*r).to_owned()).collect(),
                );
                for p in &picks.profiles {
                    graph.picks.insert((id.get(), p.get()));
                }
                una_content::insert_picks(&mut conn, id, &picks)
                    .await
                    .unwrap();
            }
            items.push(una_content::load(&mut conn, id).await.unwrap().unwrap());
        }
        drop(conn);

        let mut viewers = vec![
            ViewerCtx::guest(),
            ViewerCtx {
                signed_in: true,
                roles: vec!["member".into()],
                ..ViewerCtx::guest()
            },
            ViewerCtx {
                workspace: Some(HOME_WORKSPACE),
                signed_in: true,
                acting: Some(Id::from_raw(4)),
                owned: vec![Id::from_raw(4)],
                // Staff see in lists what their audience shows them, like
                // anyone: the predicate has no clause for them.
                view_unpublished: true,
                reveal_anonymous: true,
                view_picks: true,
                reports: true,
                roles: vec!["admin".into(), "member".into()],
                ..ViewerCtx::default()
            },
        ];
        for me in 1..=PEOPLE {
            let owned = if me == 1 {
                vec![Id::from_raw(1), Id::from_raw(7)]
            } else {
                vec![Id::from_raw(me)]
            };
            let contexts = [100, 101]
                .into_iter()
                .filter(|_| rng.random_bool(0.5))
                .map(Id::from_raw)
                .collect();
            viewers.push(ViewerCtx {
                workspace: Some(Id::from_raw(workspace(me))),
                // One of them is there for their contexts alone.
                guest: me == 5,
                signed_in: true,
                acting: Some(Id::from_raw(me)),
                owned,
                contexts,
                roles: if rng.random_bool(0.3) {
                    vec!["member".into(), "premium".into()]
                } else {
                    vec!["member".into()]
                },
                ..ViewerCtx::default()
            });
        }
        // Account 1 acting as its organization.
        viewers.push(ViewerCtx {
            acting: Some(Id::from_raw(7)),
            ..viewers[3].clone()
        });

        let ids: Vec<Id> = items.iter().map(|m: &ContentMeta| m.id).collect();
        for viewer in &viewers {
            let expected: BTreeSet<i64> = items
                .iter()
                .filter(|m| {
                    can_view(
                        viewer,
                        m,
                        &graph.ties(viewer, m.id.get(), m.author_id.get()),
                    )
                })
                .map(|m| {
                    assert_eq!(
                        viewer.workspace,
                        Some(Id::from_raw(workspace(m.author_id.get()))),
                        "seed {seed}, item {}, viewer {viewer:?}",
                        m.id
                    );
                    m.id.get()
                })
                .collect();
            let actual: BTreeSet<i64> = una_content::visible_ids(state, viewer, &ids)
                .await
                .unwrap()
                .into_iter()
                .map(Id::get)
                .collect();
            assert_eq!(actual, expected, "seed {seed}, viewer {viewer:?}");
            // A list shows the same but for what is behind a gate.
            let listed: BTreeSet<i64> = expected
                .iter()
                .copied()
                .filter(|id| !graph.rooms.contains_key(id))
                .collect();
            assert_eq!(
                list(&pool, viewer).await,
                listed,
                "seed {seed}, viewer {viewer:?}"
            );
            through += expected.len() - listed.len();
            shown += expected.len();
            hidden += ITEMS - expected.len();
            // The single-item query uses the same predicate; spot-check it.
            for id in ids.iter().filter(|_| seed < 4) {
                let single = una_content::check(state, viewer, *id)
                    .await
                    .unwrap()
                    .is_some_and(|c| c.seen);
                assert_eq!(
                    single,
                    expected.contains(&id.get()),
                    "seed {seed}, item {id}, viewer {viewer:?}"
                );
            }
            checked += 1;
        }
        // Many viewers of one item, asked at once.
        let acting: Vec<&ViewerCtx> = viewers.iter().filter(|v| v.acting.is_some()).collect();
        for item in items.iter().filter(|_| seed < 4) {
            let expected: HashSet<Id> = acting
                .iter()
                .filter(|v| {
                    let ties = graph.ties(v, item.id.get(), item.author_id.get());
                    can_view(v, item, &ties)
                })
                .filter_map(|v| v.acting)
                .collect();
            let seen = una_content::seen_by(state, item.id, &acting).await.unwrap();
            assert_eq!(seen, expected, "seed {seed}, item {item:?}");
        }
    }
    assert_eq!(checked, SCENARIOS as usize * 10);
    // Both outcomes are well represented, so agreement means something.
    assert!(
        shown > 3_000 && hidden > 3_000 && through > 1_000,
        "shown {shown}, hidden {hidden}, through a gate {through}"
    );
}

/// A gate nobody installed opens to nobody, and the database refuses an item
/// behind one that some other rule would show.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_behind_an_unknown_gate_is_its_authors_alone(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
        ],
    )
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let state = app.state();
    let id = state.new_id().unwrap();
    let new = NewGated {
        kind: "test",
        author_id: ana.profile_id,
        gate: "rooms",
        moderation: Moderation::Approved,
    };
    let mut conn = pool.acquire().await.unwrap();
    una_content::insert_gated(&mut conn, id, &new)
        .await
        .unwrap();
    let as_member = |profile: Id| ViewerCtx {
        workspace: Some(HOME_WORKSPACE),
        signed_in: true,
        acting: Some(profile),
        owned: vec![profile],
        ..ViewerCtx::default()
    };
    for (viewer, sees) in [
        (as_member(ana.profile_id), true),
        (as_member(bob.profile_id), false),
        (ViewerCtx::guest(), false),
    ] {
        let seen = una_content::visible(state, &viewer, id).await.is_ok();
        assert_eq!(seen, sees, "{viewer:?}");
    }
    let item = una_content::load(&mut conn, id).await.unwrap().unwrap();
    let refused = state.ext::<Gates>().check_author(state, &item).await;
    assert!(refused.is_err(), "nobody changes it");

    for change in [
        "UPDATE content SET audience = 'public' WHERE id = $1",
        "UPDATE content SET audience = 'context', context_id = author_id WHERE id = $1",
        "UPDATE content SET context_id = author_id WHERE id = $1",
        "UPDATE content SET comments_enabled = TRUE WHERE id = $1",
    ] {
        let refused = sqlx::query(change).bind(id.get()).execute(&pool).await;
        let error = refused.unwrap_err().to_string();
        assert!(error.contains("content_gate_check"), "{change}: {error}");
    }
}
