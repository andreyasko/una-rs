//! A module outside the tree, with migrations of its own, tested the way
//! its own crate would test it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, LazyLock};

use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_kernel::{Manifest, Module, Registrar};
use una_testkit::TestApp;

/// What the module's crate embeds, from a directory of its own.
static NOTES_MIGRATIONS: Migrator = sqlx::migrate!("tests/fixtures/notes-migrations");

struct NotesModule;

impl Module for NotesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "notes",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, _: &mut Registrar<'_>) {}

    fn migrations(&self) -> Option<&'static Migrator> {
        Some(&NOTES_MIGRATIONS)
    }
}

static MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| una_testkit::migrator(&[Arc::new(NotesModule)]));

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_module_tests_on_its_own_tables(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(NotesModule)]).await;
    let db = app.kernel.state().db();
    let id = app.kernel.state().new_id().unwrap();
    sqlx::query("INSERT INTO notes (id, body) VALUES ($1, 'kept')")
        .bind(id)
        .execute(db.rw())
        .await
        .expect("the module's table is there");
    let body: String = sqlx::query_scalar("SELECT body FROM notes WHERE id = $1")
        .bind(id)
        .fetch_one(db.rw())
        .await
        .unwrap();
    assert_eq!(body, "kept");
    // And the platform's, which the module's tables sit beside.
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
        .fetch_one(db.rw())
        .await
        .unwrap();
    assert_eq!(accounts, 0);
}

#[test]
fn the_test_migrator_is_the_platform_and_the_module() {
    let platform = una_db::MIGRATOR.iter().count();
    assert_eq!(MIGRATOR.iter().count(), platform + 1);
    assert!(MIGRATOR.version_exists(20_261_113_123_000));
}
