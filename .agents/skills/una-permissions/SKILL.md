---
name: una-permissions
description: Decide who may do what in una-rs - viewers, member and Studio permissions, quotas, sensitive data behind a reason, and the audit log. Use when adding a route, an admin action, or anything that reads another member's data.
---

# Permissions and Audited Access

The design is in `una docs access-model` (`una` is `cargo run -p site --` in a site and `cargo run -p una --` in una-rs).

## 1. Who Is Asking

- Take `una_identity::Viewer` (signed in) or `MaybeViewer` (guests too) as a handler argument, and pass it on. No globals, no thread-locals.
- `viewer.require_profile()?` answers the acting profile, for what a profile does rather than an account.
- A route guests may call says `security((), ("session" = []), ("bearer" = []))`. Every other route requires a session.

## 2. A Permission

```rust
r.permission(PermissionSpec {
    key: "notes.create",
    description: "Write notes.",
    granted_to: roles::MEMBERS,
    quota: None,
    sensitive: false,
});
```

- Keys start with `<module>.`. A part of Studio is `studio.<what>`; Studio roles hold those and member roles never do, so it names no default holders and no quota.
- Declare that the module reads the ACL with `r.requires::<una_acl::Acl>()`, and take it in a handler as an argument:

```rust
async fn create_note(
    State(state): State<AppState>,
    Ext(acl): Ext<una_acl::Acl>,
    viewer: Viewer,
    Json(input): Json<NewNote>,
) -> ApiResult<(StatusCode, Json<Note>)> {
    acl.check(&viewer.roles, permissions::CREATE)?;
    // ...
}
```

- `Ext` is `una_kernel::http::Ext`. A service or a job, which has the state, uses `state.ext::<una_acl::Acl>()`.
- When the permission has a quota, call `consume` as the action happens: `check` doesn't count a use.
- A permission to write comments, reactions, uploads or reports goes under the site's switch for them: `state.ext::<una_acl::Acl>().switched(PERMISSION, una_acl::Switch::Comments)` in `Registrar::install`. The same checks then answer `feature_off` while it's off, for staff too; don't check the switch in a route.
- Ask for a permission, never for a role by name. Sites change which roles hold what.
- An unconfirmed, pending or suspended account holds only that standing's role, and the refusal's `code` says which.

## 3. Someone's Own Things

- Load what the viewer may see in one step, and answer 404, not 403, for an item they may not know exists. A content kind uses `una_social::kind`'s `visible`, `require_edit` and `require_delete`; don't write another check beside them.
- For a plain table, put the owner in the `WHERE` of the write, so the check and the change can't come apart.
- Every write is authorized in the handler or its service, and has tests for a guest, a member without the permission and the wrong owner.

## 4. Admins and Staff

- An admin's change calls `una_admin::require_admin_change`, which needs a recent `POST /me/confirm` (`TestApp::confirm` in tests). A change a site may hand to another role (a module's categories) calls `una_admin::require_admin_change_any` with `&[una_admin::permissions::CONTENT, PERMISSION]`, so that Studio's content staff and holders of the permission may both make it, and its route names both in `x-una-permission`.
- Audit it in the same transaction with `una_admin::audit_in`, or `audit_about_in` naming whom the change is about, so the change and its record commit together. A moderator's change to someone else's item uses `una_social::kind::audit_staff_change_in`, and anything else `una_acl::Record::write_in`. The log is append-only at the database.

## 5. Data Its Owner Didn't Share

Private messages, hidden profile fields and items whose audience leaves the viewer out are read under a permission declared `sensitive: true`. It has no default holders, `admin` included. A holder opens it for a while with a stated reason (an elevation, `una_acl::elevation`), reads by id and never in lists, and each item served is audited. There is no way around it: don't add an "admins see everything" clause to a query.

Never log private data, and never put it in an error: details are logged once at the boundary and clients get a `code`.
