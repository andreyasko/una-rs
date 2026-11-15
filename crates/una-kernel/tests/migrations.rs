//! Migrations a module outside the tree brings with it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, LazyLock};

use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{PgPool, SqlSafeStr};
use una_db::Db;
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};

/// A version the platform's numbering never takes: its files are a date,
/// hour `00` and a running number.
const NOTES_VERSION: i64 = 20_261_113_123_000;

fn migrations(files: &[(i64, &'static str)]) -> Migrator {
    Migrator::with_migrations(
        files
            .iter()
            .map(|(version, sql)| {
                Migration::new(
                    *version,
                    "notes".into(),
                    MigrationType::Simple,
                    sql.into_sql_str(),
                    false,
                )
            })
            .collect(),
    )
}

static NOTES: LazyLock<Migrator> =
    LazyLock::new(|| migrations(&[(NOTES_VERSION, "CREATE TABLE notes (body text NOT NULL)")]));

/// The same version as `notes`, from another vendor.
static POLLS: LazyLock<Migrator> =
    LazyLock::new(|| migrations(&[(NOTES_VERSION, "CREATE TABLE polls (title text)")]));

/// Written at 00:05:10 UTC, an hour the platform's files may take later.
static EARLY: LazyLock<Migrator> =
    LazyLock::new(|| migrations(&[(20_261_201_000_510, "SELECT 1")]));

/// The platform's first version, taken again.
static TAKEN: LazyLock<Migrator> = LazyLock::new(|| {
    let first = una_db::MIGRATOR.iter().next().unwrap().version;
    migrations(&[(first, "SELECT 1")])
});

struct Owner {
    name: &'static str,
    migrations: &'static LazyLock<Migrator>,
}

impl Module for Owner {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: self.name,
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, _: &mut Registrar<'_>) {}

    fn migrations(&self) -> Option<&'static Migrator> {
        Some(LazyLock::force(self.migrations))
    }
}

fn notes() -> Arc<dyn Module> {
    Arc::new(Owner {
        name: "notes",
        migrations: &NOTES,
    })
}

#[test]
fn a_version_two_sources_share_is_refused_with_both_owners() {
    let polls: Arc<dyn Module> = Arc::new(Owner {
        name: "polls",
        migrations: &POLLS,
    });
    let error = Registry::build(&[notes(), polls])
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains(&format!(
            "migration {NOTES_VERSION} is in both `notes` and `polls`"
        )),
        "{error}"
    );
}

/// A module's version in the platform's hour would clash with a platform
/// file written later, after both are applied; it is refused at once, as
/// is one the platform already has.
#[test]
fn a_module_version_in_the_platforms_hour_is_refused() {
    let early: Arc<dyn Module> = Arc::new(Owner {
        name: "early",
        migrations: &EARLY,
    });
    let error = Registry::build(&[early]).err().unwrap().to_string();
    assert!(
        error.contains("`early`'s migration 20261201000510 is in hour 00"),
        "{error}"
    );

    let taken: Arc<dyn Module> = Arc::new(Owner {
        name: "late",
        migrations: &TAKEN,
    });
    let first = una_db::MIGRATOR.iter().next().unwrap().version;
    let error = Registry::build(&[taken]).err().unwrap().to_string();
    assert!(
        error.contains(&format!("`late`'s migration {first} is in hour 00")),
        "{error}"
    );
}

#[test]
fn the_registry_carries_the_platform_and_each_module() {
    let registry = Registry::build(&[notes()]).unwrap();
    let platform = una_db::MIGRATOR.iter().count();
    assert_eq!(registry.migrator().iter().count(), platform + 1);
    assert!(registry.migrator().version_exists(NOTES_VERSION));

    let without = Registry::build(&[]).unwrap();
    assert_eq!(without.migrator().iter().count(), platform);
}

async fn start(pool: &PgPool) -> anyhow::Result<Kernel> {
    Kernel::new(
        Config::for_tests(),
        Registry::build(&[notes()]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_waits_for_a_module_migration(pool: PgPool) {
    let error = start(&pool)
        .await
        .err()
        .expect("the platform's are applied, the module's are not");
    assert!(
        error
            .to_string()
            .contains("1 database migration(s) pending; run `una migrate` first"),
        "{error}"
    );

    let db = Db::from_pool(pool.clone());
    db.migrate(Registry::build(&[notes()]).unwrap().migrator())
        .await
        .unwrap();
    let kernel = start(&pool).await.expect("everything is applied");
    sqlx::query("INSERT INTO notes (body) VALUES ('kept')")
        .execute(kernel.state().db().rw())
        .await
        .expect("the module's table is there");
    kernel.release_node().await;
}
