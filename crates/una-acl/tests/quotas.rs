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
    sensitive: false,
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

/// A use counted in the transaction of what it's for goes with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_use_rolled_back_isnt_counted(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    let acl = Acl::new(SPECS);
    acl.reload(&db).await.unwrap();
    let used = async || {
        acl.usage(&db, account, &member(), "posts.create")
            .await
            .unwrap()
            .used
    };

    let mut tx = pool.begin().await.unwrap();
    for _ in 0..2 {
        acl.consume_in(&mut tx, account, &member(), "posts.create")
            .await
            .unwrap();
    }
    let third = acl
        .consume_in(&mut tx, account, &member(), "posts.create")
        .await;
    assert!(matches!(third, Err(Error::RateLimited { .. })));
    tx.rollback().await.unwrap();
    assert_eq!(used().await, 0);

    let mut tx = pool.begin().await.unwrap();
    acl.consume_in(&mut tx, account, &member(), "posts.create")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(used().await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_can_be_assigned_with_expiry(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    una_acl::assign_role(
        &db,
        account,
        "premium",
        Some(std::time::Duration::from_hours(1)),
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lifetime_caps_usage_and_new_roles(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    let acl = Acl::new(SPECS);
    acl.reload(&db).await.unwrap();

    // A new role starts from member's grants, with its own storage limits.
    acl.create_role(
        &db,
        "trial",
        &una_acl::RoleProps {
            title: "Trial".into(),
            active: true,
            limits: una_acl::StorageLimits {
                bytes: Some(1_000),
                files: Some(2),
                max_file_bytes: None,
            },
            ..Default::default()
        },
        Some("member"),
    )
    .await
    .unwrap();
    let trial = RoleSet::from_names(["trial".to_owned()]);
    assert_eq!(
        acl.grant(&trial, "posts.create"),
        Some(Some(Quota {
            count: 2,
            period_secs: 3600
        }))
    );
    assert_eq!(acl.storage_limits(&trial).files, Some(2));
    // With member too (no limits), the most generous wins.
    let both = RoleSet::from_names(["trial".to_owned(), "member".to_owned()]);
    assert_eq!(acl.storage_limits(&both).files, None);

    // A lifetime cap: one use, ever.
    acl.set_grant(
        &db,
        "trial",
        "posts.create",
        Some(Grant {
            allowed: true,
            quota: Some(Quota {
                count: 1,
                period_secs: 0,
            }),
        }),
    )
    .await
    .unwrap();
    let before = acl
        .usage(&db, account, &trial, "posts.create")
        .await
        .unwrap();
    assert_eq!(
        (before.used, before.remaining, before.resets_at),
        (0, Some(1), None)
    );
    acl.consume(&db, account, &trial, "posts.create")
        .await
        .unwrap();
    let after = acl
        .usage(&db, account, &trial, "posts.create")
        .await
        .unwrap();
    assert_eq!(after.remaining, Some(0));
    assert!(matches!(
        acl.consume(&db, account, &trial, "posts.create").await,
        Err(Error::Forbidden {
            reason: "quota_used_up"
        })
    ));
    // A recurring quota from another role beats the cap.
    assert_eq!(
        acl.grant(&both, "posts.create"),
        Some(Some(Quota {
            count: 2,
            period_secs: 3600
        }))
    );

    // Held roles and built-in roles can't be deleted.
    una_acl::assign_role(&db, account, "trial", None, None)
        .await
        .unwrap();
    assert!(matches!(
        acl.delete_role(&db, "trial").await,
        Err(Error::Conflict {
            reason: "role_in_use"
        })
    ));
    assert!(matches!(
        acl.delete_role(&db, "member").await,
        Err(Error::Forbidden {
            reason: "role_built_in"
        })
    ));
    una_acl::revoke_role(&db, account, "trial").await.unwrap();
    acl.delete_role(&db, "trial").await.unwrap();
    assert!(acl.grant(&trial, "posts.create").is_none());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_permissions_are_studio_roles_only(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let specs = [
        SPECS[0],
        PermissionSpec {
            key: "studio.content",
            description: "",
            granted_to: &[],
            quota: None,
            sensitive: false,
        },
        PermissionSpec {
            key: "studio.roles",
            description: "",
            granted_to: &[],
            quota: None,
            sensitive: false,
        },
    ];
    let acl = Acl::new(&specs);
    acl.reload(&db).await.unwrap();
    let admin = RoleSet::from_names(["admin".to_owned()]);
    let take = |allowed, quota| Grant { allowed, quota };

    // No member role holds a Studio permission, `admin` included, and
    // none can be given one.
    assert!(!acl.allows(&admin, "studio.content"));
    assert!(acl.default_holders("studio.content").is_empty());
    assert!(!acl.allowed(&admin).contains("studio.content"));
    let refused = acl
        .set_grant(&db, "admin", "studio.content", Some(take(true, None)))
        .await;
    assert!(
        matches!(
            refused,
            Err(Error::Forbidden {
                reason: "studio_permission"
            })
        ),
        "{refused:?}"
    );
    // Not even an override written past the API, by SQL or an old import.
    sqlx::query(
        "INSERT INTO role_permissions (role, permission, allowed) VALUES ('admin', 'studio.content', true)",
    )
    .execute(&pool)
    .await
    .unwrap();
    acl.reload(&db).await.unwrap();
    assert!(!acl.allows(&admin, "studio.content"));
    assert!(!acl.allowed(&admin).contains("studio.content"));
    sqlx::query("DELETE FROM role_permissions WHERE permission = 'studio.content'")
        .execute(&pool)
        .await
        .unwrap();
    acl.reload(&db).await.unwrap();

    // Studio roles hold them: `owner` every one by declaration, `operator`
    // what the site gives it (UNA's seven categories to begin with).
    assert_eq!(
        acl.studio_permissions(&["owner"]),
        ["studio.content", "studio.roles"].into()
    );
    assert_eq!(
        acl.studio_permissions(&["operator"]),
        ["studio.content"].into()
    );
    assert!(acl.studio_permissions(&["nobody"]).is_empty());
    let mut tx = db.rw().begin().await.unwrap();
    let refused = acl
        .set_studio_role_permissions_in(&mut tx, "owner", &Default::default())
        .await;
    assert!(
        matches!(
            refused,
            Err(Error::Forbidden {
                reason: "owner_holds_everything"
            })
        ),
        "{refused:?}"
    );
    tx.rollback().await.unwrap();

    // Admin's member permissions it can lose like any role's.
    acl.set_grant(&db, "admin", "posts.create", Some(take(false, None)))
        .await
        .unwrap();
    assert!(!acl.allows(&admin, "posts.create"));
}

/// Quotas are counted per account: a person acting as another profile
/// shares the uses, so making profiles doesn't multiply a quota. The size
/// of the quota is the acting profile's roles'.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn quotas_are_shared_by_an_accounts_profiles(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let account = account(&pool).await;
    let acl = Acl::new(SPECS);
    acl.reload(&db).await.unwrap();
    // Two profiles of one account, as which it acts in turn: both members.
    acl.consume(&db, account, &member(), "posts.create")
        .await
        .unwrap();
    acl.consume(&db, account, &member(), "posts.create")
        .await
        .unwrap();
    assert!(matches!(
        acl.consume(&db, account, &member(), "posts.create").await,
        Err(Error::RateLimited { .. })
    ));
    // A premium profile with a larger quota uses the same count.
    acl.set_grant(
        &db,
        "premium",
        "posts.create",
        Some(Grant {
            allowed: true,
            quota: Some(Quota {
                count: 3,
                period_secs: 3600,
            }),
        }),
    )
    .await
    .unwrap();
    let premium = Standing {
        signed_in: true,
        email_verified: true,
        assigned: vec!["premium".into()],
        ..Default::default()
    }
    .roles();
    let usage = acl
        .usage(&db, account, &premium, "posts.create")
        .await
        .unwrap();
    assert_eq!((usage.used, usage.remaining), (2, Some(1)));
    acl.consume(&db, account, &premium, "posts.create")
        .await
        .unwrap();
    assert!(matches!(
        acl.consume(&db, account, &premium, "posts.create").await,
        Err(Error::RateLimited { .. })
    ));
}
