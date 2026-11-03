#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::PgPool;
use una_acl::{Acl, Grant, RoleSet, Standing};
use una_core::{Error, Id};
use una_db::Db;
use una_kernel::{PermissionSpec, Quota, roles};

const SPECS: &[PermissionSpec] = &[PermissionSpec {
    key: "posts.create",
    description: "",
    granted_to: roles::MEMBERS,
    quota: Some(Quota {
        count: 2,
        period_secs: 3600,
    }),
}];

fn member() -> RoleSet {
    Standing {
        signed_in: true,
        email_verified: true,
        ..Default::default()
    }
    .roles()
}

async fn account(pool: &PgPool) -> Id {
    sqlx::query("INSERT INTO accounts (id, email) VALUES (1, 'a@example.com')")
        .execute(pool)
        .await
        .unwrap();
    Id::from_raw(1)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn quotas_are_counted_and_overrides_apply(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    let acl = Acl::new(SPECS);
    acl.reload(&db).await.unwrap();

    acl.consume(&db, account, &member(), "posts.create")
        .await
        .unwrap();
    acl.consume(&db, account, &member(), "posts.create")
        .await
        .unwrap();
    let third = acl.consume(&db, account, &member(), "posts.create").await;
    assert!(
        matches!(third, Err(Error::RateLimited { retry_after_secs }) if (1..=3600).contains(&retry_after_secs))
    );

    acl.set_grant(
        &db,
        "member",
        "posts.create",
        Some(Grant {
            allowed: true,
            quota: None,
        }),
    )
    .await
    .unwrap();
    acl.consume(&db, account, &member(), "posts.create")
        .await
        .unwrap();

    acl.set_grant(
        &db,
        "member",
        "posts.create",
        Some(Grant {
            allowed: false,
            quota: None,
        }),
    )
    .await
    .unwrap();
    let denied = acl.consume(&db, account, &member(), "posts.create").await;
    assert!(matches!(
        denied,
        Err(Error::Forbidden {
            reason: "permission_denied"
        })
    ));

    // Another node sees the override after reloading.
    let other = Acl::new(SPECS);
    other.reload(&db).await.unwrap();
    assert!(!other.allows(&member(), "posts.create"));

    acl.set_grant(&db, "member", "posts.create", None)
        .await
        .unwrap();
    assert!(acl.allows(&member(), "posts.create"));
    assert!(matches!(
        acl.set_grant(
            &db,
            "nobody",
            "posts.create",
            Some(Grant {
                allowed: true,
                quota: None
            })
        )
        .await,
        Err(Error::NotFound { .. })
    ));
    assert!(matches!(
        acl.set_grant(&db, "member", "nope", None).await,
        Err(Error::NotFound { .. })
    ));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_can_be_assigned_with_expiry(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    una_acl::assign_role(
        &db,
        account,
        "premium",
        Some(std::time::Duration::from_secs(3600)),
        None,
    )
    .await
    .unwrap();
    assert!(matches!(
        una_acl::assign_role(&db, account, "emperor", None, None).await,
        Err(Error::NotFound { .. })
    ));
    let held: Vec<String> =
        sqlx::query_scalar("SELECT role FROM account_roles WHERE expires_at > now()")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(held, ["premium"]);
    una_acl::revoke_role(&db, account, "premium").await.unwrap();
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(held, 0);
}
