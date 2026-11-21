#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_core::{Error, FieldError};
use una_kernel::{KernelSettings, Manifest, Module, Registrar, Roles, SettingsGroup};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
struct Site {
    title: String,
    max_upload_mb: u32,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            title: "UNA".into(),
            max_upload_mb: 10,
        }
    }
}

impl SettingsGroup for Site {
    const KEY: &'static str = "test.site";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        if (1..=1024).contains(&self.max_upload_mb) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_upload_mb",
                "out_of_range",
                "Must be 1 to 1024.",
            )])
        }
    }
}

/// A group whose field is a type of its own, which the API document
/// doesn't describe: its schema must carry it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
enum Shade {
    #[default]
    Light,
    Dark,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
struct Look {
    shade: Shade,
}

impl SettingsGroup for Look {
    const KEY: &'static str = "test.look";
}

struct SiteModule;

impl Module for SiteModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "test",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<Site>();
        r.settings::<Look>();
    }
}

fn modules() -> Vec<Arc<dyn Module>> {
    vec![Arc::new(SiteModule)]
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn defaults_until_updated_then_persisted(pool: PgPool) {
    let kernel = common::kernel(&pool, modules()).await;
    let settings = kernel.state().settings();
    assert_eq!(*settings.get::<Site>(), Site::default());
    assert_eq!(*settings.get::<KernelSettings>(), KernelSettings::default());

    let club = Site {
        title: "Club".into(),
        max_upload_mb: 20,
    };
    settings
        .update(kernel.state().db(), club.clone())
        .await
        .unwrap();
    assert_eq!(*settings.get::<Site>(), club);

    let restarted = common::kernel(&pool, modules()).await;
    assert_eq!(*restarted.state().settings().get::<Site>(), club);
}

/// A group's schema is self-contained, so a form can be made from it
/// alone: what it refers to is in its `$defs`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn schemas_carry_the_types_they_refer_to(pool: PgPool) {
    let kernel = common::kernel(&pool, modules()).await;
    let groups = kernel.state().settings().groups();
    let look = groups.iter().find(|g| g.key == "test.look").unwrap();
    assert_eq!(
        look.schema["properties"]["shade"]["$ref"], "#/$defs/Shade",
        "{}",
        look.schema
    );
    assert_eq!(
        look.schema["$defs"]["Shade"]["enum"],
        serde_json::json!(["light", "dark"]),
        "{}",
        look.schema
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn invalid_values_are_rejected(pool: PgPool) {
    let kernel = common::kernel(&pool, modules()).await;
    let settings = kernel.state().settings();
    let result = settings
        .update(
            kernel.state().db(),
            Site {
                max_upload_mb: 0,
                ..Site::default()
            },
        )
        .await;

    let Err(Error::Invalid(errors)) = result else {
        panic!("expected a validation error")
    };
    assert_eq!(errors[0].field, "max_upload_mb");
    assert_eq!(*settings.get::<Site>(), Site::default());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn partial_documents_fill_in_defaults_and_bad_ones_are_ignored(pool: PgPool) {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES
             ('test.site', '{\"title\": \"Partial\"}'),
             ('kernel', '{\"outbox_retention_days\": \"lots\"}')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let kernel = common::kernel(&pool, modules()).await;
    let settings = kernel.state().settings();
    assert_eq!(
        *settings.get::<Site>(),
        Site {
            title: "Partial".into(),
            max_upload_mb: 10
        }
    );
    assert_eq!(*settings.get::<KernelSettings>(), KernelSettings::default());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn other_nodes_pick_up_changes(pool: PgPool) {
    let writer = common::kernel(&pool, modules()).await;
    let reader = common::kernel(&pool, modules()).await;
    let shutdown = CancellationToken::new();
    let mut tasks = reader.spawn(Roles::default(), shutdown.clone());
    // Let the listener subscribe before the change is made.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let renamed = Site {
        title: "Renamed".into(),
        max_upload_mb: 10,
    };
    writer
        .state()
        .settings()
        .update(writer.state().db(), renamed.clone())
        .await
        .unwrap();

    let seen = common::eventually(Duration::from_secs(5), || async {
        *reader.state().settings().get::<Site>() == renamed
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    assert!(seen, "the other node never saw the change");
}
