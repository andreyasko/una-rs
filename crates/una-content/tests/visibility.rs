#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The SQL predicate and `can_view` must agree on every item for every
//! viewer, over many random graphs and content mixes.

use std::collections::{BTreeSet, HashSet};

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use sqlx::PgPool;
use una_content::{
    Audience, ContentMeta, ContentState, Moderation, NewContent, Ties, ViewerCtx, can_view,
};
use una_core::Id;
use una_db::Db;

const SCENARIOS: u64 = 60;
const PEOPLE: i64 = 6;
const ITEMS: usize = 40;

struct Graph {
    follows: HashSet<(i64, i64)>,
    friends: HashSet<(i64, i64)>,
    blocks: HashSet<(i64, i64)>,
    /// (item, profile) an item's author picked.
    picks: HashSet<(i64, i64)>,
}

impl Graph {
    fn ties(&self, acting: Option<i64>, item: i64, author: i64) -> Ties {
        let Some(me) = acting else {
            return Ties::default();
        };
        Ties {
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sql_predicate_matches_policy(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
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
    for (profile, account, kind) in (1..=PEOPLE).map(|p| (p, p, "person")).chain([
        (7, 1, "organization"),
        (100, 2, "group"),
        (101, 3, "group"),
    ]) {
        sqlx::query("INSERT INTO profiles (id, account_id, kind, display_name) VALUES ($1, $2, $3::profile_kind, 'x')")
            .bind(profile)
            .bind(account)
            .bind(kind)
            .execute(&pool)
            .await
            .unwrap();
    }
    let authors: Vec<i64> = (1..=PEOPLE).chain([7]).collect();

    let mut checked = 0;
    let (mut shown, mut hidden) = (0, 0);
    for seed in 0..SCENARIOS {
        let mut rng = StdRng::seed_from_u64(seed);
        // Not `TRUNCATE ... CASCADE`: through media, it would empty `profiles` too.
        sqlx::query("TRUNCATE follows, friendships, blocks, content_picks")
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
        };
        for a in &authors {
            for b in &authors {
                if a == b {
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
            let audience = pick(&mut rng, &Audience::ALL);
            let context = (audience == Audience::Context || rng.random_bool(0.2))
                .then(|| pick(&mut rng, &[100, 101]));
            let new = NewContent {
                kind: "test",
                author_id: Id::from_raw(pick(&mut rng, &authors)),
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
            let id = Id::from_raw(1_000 + i as i64);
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
                        &graph.ties(viewer.acting.map(Id::get), m.id.get(), m.author_id.get()),
                    )
                })
                .map(|m| m.id.get())
                .collect();
            let actual: BTreeSet<i64> = una_content::visible_ids(&db, viewer, &ids)
                .await
                .unwrap()
                .into_iter()
                .map(Id::get)
                .collect();
            assert_eq!(actual, expected, "seed {seed}, viewer {viewer:?}");
            shown += expected.len();
            hidden += ITEMS - expected.len();
            // The single-item query uses the same predicate; spot-check it.
            for id in ids.iter().filter(|_| seed < 4) {
                let single = una_content::check(&db, viewer, *id)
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
    }
    assert_eq!(checked, SCENARIOS as usize * 10);
    // Both outcomes are well represented, so agreement means something.
    assert!(
        shown > 3_000 && hidden > 3_000,
        "shown {shown}, hidden {hidden}"
    );
}
