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
async fn admin_keeps_studio(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let specs = [
        SPECS[0],
        PermissionSpec {
            key: una_acl::MANAGE,
            description: "",
            granted_to: roles::ADMIN_ONLY,
            quota: None,
        },
    ];
    let acl = Acl::new(&specs);
    acl.reload(&db).await.unwrap();
    let admin = RoleSet::from_names(["admin".to_owned()]);
    let take = |allowed, quota| Grant { allowed, quota };
    let capped = Some(Quota {
        count: 5,
        period_secs: 60,
    });

    // Taking Studio from admin, or capping it, would lock every admin out.
    for grant in [take(false, None), take(true, capped)] {
        let refused = acl
            .set_grant(&db, "admin", una_acl::MANAGE, Some(grant))
            .await;
        assert!(
            matches!(
                refused,
                Err(Error::Forbidden {
                    reason: "admin_holds_everything"
                })
            ),
            "{refused:?}"
        );
    }
    assert!(acl.allows(&admin, una_acl::MANAGE));

    // Other permissions it can lose like any role, and Studio can be
    // given to another role or restored to its default.
    acl.set_grant(&db, "admin", "posts.create", Some(take(false, None)))
        .await
        .unwrap();
    assert!(!acl.allows(&admin, "posts.create"));
    acl.set_grant(&db, "member", una_acl::MANAGE, Some(take(true, None)))
        .await
        .unwrap();
    acl.set_grant(&db, "admin", una_acl::MANAGE, Some(take(true, None)))
        .await
        .unwrap();
    acl.set_grant(&db, "admin", una_acl::MANAGE, None)
        .await
        .unwrap();
    assert!(acl.allows(&admin, una_acl::MANAGE));
}
