# Access model: member roles, Studio roles, owners and audited access

Written 20 November 2026 from a read of UNA's ACL, Studio roles, privacy
and audit code and of una-rs's roles, permissions and staff checks. It is
the target for una-rs and the reference for the importer. A companion
brief for UNA PHP, written in UNA's own terms, is
[una-php-access-alignment.md](una-php-access-alignment.md).

## The rules this design keeps

1. **Nobody bypasses the checks.** Every power is a declared permission held
   through a role. No role name, flag or account type skips a check, the
   owner's included.
2. **Reaching private data is recorded.** A permission that reaches someone
   else's private content is *sensitive*: holding it is not enough, using it
   takes a stated reason and leaves an audit row per item. This is what a
   GDPR site needs to show who read what and why.
3. **Two kinds of role, as in UNA.** Member roles say what a profile may do
   in the app. Studio roles say which parts of Studio an account may use.
   They don't imply each other.
4. **The server decides.** The client hides what a viewer can't use; every
   route checks for itself.

## How UNA does it today

Read in `inc/classes/BxDolAcl.php` and `BxDolAclQuery.php`,
`inc/classes/BxDolPrivacy.php`, `inc/profiles.inc.php`, `inc/utils.inc.php`
(`bx_audit`), `studio/classes/BxDolStudioRoles*.php`,
`modules/boonex/accounts/classes/BxAccntModule.php` and `install/sql/system.sql`.
The points that shape the design:

**Membership levels belong to profiles.** `sys_acl_levels_members.IDMember`
is a profile id. A profile has one level in effect at a time, with later
ones queued behind it (paid renewals), and an expiry. The effective level is
computed in this order: a `system` profile is level 2 *Account*; an
unconfirmed account is level 4; a pending or suspended profile is 5 or 6;
otherwise the assigned level, or 3 *Standard*. Levels 1, 2, 4, 5 and 6 are
statuses, never assigned. Each level carries storage quotas, and the
permissions builder edits a level-by-action matrix with counts per period
and fixed time windows.

**Every account has a `system` profile.** Sign-up creates it with
`content_id = account_id`. It is a real profile id and can be the acting
profile when an account has no person or organization; it can't be deleted
alone. It always has level 2, whatever is assigned, which is how "Account"
works.

**Operators are an account flag.** `sys_accounts.role` bit 2 opens Studio.
Studio roles (`sys_std_roles`: Master, Operator and roles a site adds) are a
bitmask per account, and each role holds actions: `use <category>` for the
seven app categories (appearance, structure, content, users, configuration,
extensions, integrations), `manage roles` and `manage apps`. The install
account is Master; Master can't be granted and its actions can't be edited.

**What falls short of the rules above:**
- *The ACL engine has no bypass, but its callers do.* `isAdmin()` (the
  operator flag) skips dozens of member-side checks, among them privacy
  (`BxDolPrivacy::_check` lets any operator see private items except
  `hidden` ones), edit and delete of any comment, revealing anonymous
  authors, and upload ownership. Separately, holders of a module's
  `edit any entry` (levels 7 and 8 by default) skip its view and privacy
  checks.
- *Master isn't protected as an account.* A role given `manage roles` can
  unmake the Master operator; nothing stops deleting the account but the
  ordinary checks.
- *Studio scoping fails open and is checked at rendering.* An action name
  missing from the table is allowed, and the role check sits in page and
  launcher rendering; AJAX handlers check only the operator flag.
- *The audit misses operators and all reads.* `bx_audit` writes only for
  actors whose level is in `sys_audit_acl_levels` (7 and 8), never by the
  operator flag, and is off by default. No view of private content is
  logged anywhere.
- *Two matrix columns are inert.* `checkAction` reads neither
  `DisabledForLevels` nor `Countable`.

## How una-rs does it today

- **Roles belong to accounts** (`account_roles`), with expiry and reminders.
  Status roles (guest, unconfirmed, pending, suspended, member) are derived
  from the account and the acting profile, and a restricted status replaces
  every other role.
- **Permissions are declared** by modules with default holders and quotas,
  overridden per role in `role_permissions`, counted per account. An
  undeclared permission is refused.
- **No role skips a check (A2).** Before A2 `admin` bypassed everything
  (`Acl::grant`) and a dozen kinds of check went by role name, which
  overrides couldn't narrow. Now `admin` holds every declared permission
  with no quota by declaration (`Acl::new` adds it to each permission's
  default holders), so an override counts for it as for any role; its
  storage limits are its row's in `roles`, which has none. Each check by
  name became a permission held by default by the roles that passed it
  (see "No role names in checks" below), and
  `role_names_are_not_checked` in the guardrails fails the build for a
  role tested by name outside the files that decide who holds roles. The
  admin API still refuses an override for `admin`, and storage limits for
  it (`admin_holds_everything`), until A3; `Acl::set_grant` itself
  refuses to take `admin.manage` from `admin` or cap it, which would lock
  every admin out of Studio at once.
- **One kind of admin.** `admin.manage` is Studio; there are no Studio
  roles, no owner, and two admins can revoke each other. Since A1 the last
  permanent admin (active, `admin` with no end date) can't be revoked, given
  an end date or deleted, through the API or the CLI
  (`una_acl::keep_a_permanent_admin`).
- **The audit** covers Studio changes and, since A1, CLI role changes
  (`"by": "cli"`), but not moderation decisions, staff edits or deletes or
  any read; most rows are written after the change commits; nothing prunes
  it.
- **The importer no longer widens access (A1).** Before A1, UNA level 8 and
  every operator (scoped ones too) became `admin`, a suspended UNA profile
  suspended the whole account, re-imports never took a role away, and a
  failed level query imported no roles silently. Now only Master operators
  are `admin` (every operator on a UNA without Studio roles), level 8 is
  `moderator`, level 6 suspends the profile, `--full` takes away what the
  importer granted and UNA no longer gives, and a failed query fails the
  run (`parity/EXPECTED_DIFFS.md`, "Roles").

## The design

### Who acts

- **An account** signs in and holds credentials, two-factor and passkeys. It
  holds **Studio roles**.
- **A profile** (person or organization) is who acts in the app. It holds
  **member roles**. A request acts as the session's active profile.
- **An account with no profile** acts as itself, with the derived member
  role `account` (UNA's level 2): it can manage the account, create a
  profile and delete itself, and nothing that needs an identity. una-rs
  keeps no `system` profile row: the importer maps UNA's system profiles to
  "no profile", and a UNA account whose only profile was the system one
  arrives with none.
- **Groups** keep their own roles (owner, admin, moderator, member) inside
  the group, apart from both.

### Member roles (per profile)

- Derived, never granted: `guest`, `account`, `unconfirmed`, `pending`,
  `suspended`, `member`. Account status (suspended, unverified email)
  applies to every profile of the account; profile status (pending,
  suspended) applies to that profile only.
- Granted, with optional expiry and a queue for paid renewals: `premium`,
  `moderator`, `administrator`, and roles a site adds. Payments (Phase 4)
  grant and renew them on a profile, which is what UNA's paid levels do and
  what an organization buying a level needs.
- Permissions are evaluated for the acting profile's roles. Quotas stay
  counted per account, so a second profile doesn't double a rate limit;
  storage limits likewise.
- Moving from `account_roles` to profile roles is a migration: an account's
  member roles go to each of its person and organization profiles.

### Studio roles (per account)

- `owner`: at least one account always holds it. It can't be scoped. It is
  given and taken only by another owner, with a passkey confirmation, and
  every owner is emailed when the set of owners changes. The last owner
  can't lose it, let it expire, or delete the account. This replaces UNA's
  Master, which a site can't hand over.
- `operator` and site roles: each holds Studio permissions.
- Holding any Studio permission opens Studio. Two-factor is required for
  every Studio role; changes need the recent confirmation they need today.

### Permissions

One registry, declared by modules as today, in three families:

| Family | Example | Held by |
|---|---|---|
| Member | `posts.create`, `social.react` | member roles |
| Member staff | `posts.edit_any`, `social.moderate`, `graph.block_exempt` | member roles (`moderator`, `administrator`) |
| Studio | `studio.content`, `studio.users`, `studio.roles` | Studio roles |

- **Studio permissions** start as UNA's seven categories plus
  `studio.roles` (UNA's `manage roles`) and `studio.apps` (`manage apps`).
  Each Studio app and each admin route names the permission it needs, so a
  category grants its apps' routes and nothing else. Read and change can
  split later, per app, when a site asks.
- **`admin.manage` is retired** into the Studio permissions; the `admin`
  role becomes the member role `administrator` plus, for an account that
  had it, the Studio role `operator` with every category.
- **No bypass.** `Acl::grant` has lost its `is_admin()` branch (A2):
  `admin` holds every permission by declaration. `owner` will hold every
  Studio permission the same way, not by a skip, and hold no member
  permission it isn't given.
- **No role names in checks** (A2). `is_staff()`, `is_admin()`,
  `ViewerCtx.staff` and the graph's check of `account_roles` became
  permissions, each held by default by `moderator` and `admin` unless
  noted:
  - `content.view_any`: every item that isn't deleted, whatever its
    audience, state or moderation, and past blocks (the predicate's staff
    clause, discussions' restricted categories, an event's attendees). A5
    splits it into `content.view_unpublished` and the sensitive
    `content.view_private`.
  - `content.reveal_anonymous`: anonymous authors, in items, feeds and
    search.
  - `content.view_picks`: whom a `selected` item is shown to (A5 makes it
    sensitive).
  - `social.view_hidden_results`: counts of polls that hide them.
  - `social.skip_spam_check`: publishing without the spam check.
  - `identity.profiles.view_inactive`: pending and suspended profiles and
    their fields.
  - `graph.block_exempt`: profiles of accounts holding it can't be blocked,
    read from the roles the account's standing gives it (`member` and the
    like) and from those granted to it whatever its standing, so that a
    suspended moderator stays exempt.
  - `agents.chat_any` (`admin` only): every chat agent, whatever its
    `chat_roles`.
  - Deleting another's poll asks `social.moderate`, and a feed post's
    delete answer asks `timeline.moderate`, as their writes do.

  The content view permissions are asked for guests too, so a site may
  grant them to `guest`; a notification goes by an item's audience and
  asks none of them, whoever its recipient is. A role created with "start
  with the permissions of `moderator`" copies these powers with the rest.

  The guardrail `role_names_are_not_checked` (`una_testkit::guardrails`)
  fails for `.is_admin()`, `.is_staff()`, a constant of `una_kernel::roles`
  that is or holds `admin` or `moderator` (`roles::ADMIN`, `roles::STAFF`
  and the like, by path, through an alias or imported, each one a `use`
  imports) outside a registered permission's declaration, every literal
  `"admin"` and `"moderator"` in any case outside attributes, each use of
  a name bound to one of those (through a path too), and, in SQL on
  `account_roles`, `'admin'`, `'moderator'` and every comparison of a
  `role` column, on either side of the operator. A role is tested in
  more ways than a reader of tokens can tell from naming it (a match
  guard, a helper, a function returning the name), so every place
  counts. Comments and `#[cfg(test)]` modules aren't read. Files allowed
  to name roles are listed with how many uses each has and why: `una-acl`,
  the admin API's role assignment rules and its refusals for `admin`, the
  importer's mapping and last-admin guard, and names that spell a role
  without being one (the admin module a module depends on, reserved
  handles and paths, the catalog scope `admin`), and the guardrail itself.
  A new use in a listed file fails as one elsewhere does.

  `permission_defaults_are_not_read` fails for a read of the roles a
  declaration grants a permission to (`Acl::default_holders`,
  `PermissionSpec::granted_to`) outside the files it lists: a check built
  on the defaults ignores a site's overrides. `una-acl` builds holders
  from them and the admin API shows them beside the overrides.

### Sensitive permissions and audited access

A permission declared `sensitive` reaches data its owner didn't share with
the holder:

- `content.view_private`: an item whose audience excludes the viewer
  (private, friends, `selected`, a group the viewer isn't in, an author who
  blocks the viewer).
- `messages.read_any`: a conversation the viewer isn't in.
- `fields.view_hidden`: profile field values hidden from the viewer.
- `content.view_picks`: who an item's author picked.

How they work:

1. **Holding isn't using.** A holder opens access with
   `POST /me/elevate {permission, reason, target?}`, which needs the recent
   confirmation and, for owners and operators, a passkey. It lasts 30
   minutes by default (`acl.elevation_minutes`) and is tied to the session.
2. **Every item served under it is recorded**: the account, the acting
   profile, the permission, the item and its owner, the reason, the time
   and the address, in the same transaction as the read's bookkeeping, or
   the item isn't served.
3. **Only by id, never in lists.** Feeds, search and counts stay under the
   viewer's own audience. The visibility predicate loses its staff clause;
   the per-item check accepts an elevation and records it. This also keeps
   list query plans free of a viewer-dependent `OR TRUE`.
4. **Reported items are a narrow exception.** A moderator holding
   `social.moderate` sees what was reported, and only that, without
   elevation, while the report is open: the report is the reason, and each
   view is recorded against it.
5. **Defaults.** `administrator` and `moderator` don't hold sensitive
   permissions; a site grants them to a role on purpose, and that grant is
   itself audited and emailed to the owners.

Whether to tell the data subject that their item was opened is a site
choice (`acl.notify_subject`, off by default); GDPR requires that access be
lawful and recorded, not announced.

### The audit log

- **One log** (`admin_audit`, renamed `audit` when convenient) for Studio
  changes, role and permission changes, owner changes, elevations and every
  sensitive read, moderation decisions (resolve, approve, reject, hide),
  staff edits and deletes of others' items, and CLI changes (actor `cli`).
- **Written in the change's transaction** (`audit_in`), so a change without
  a record can't commit. The after-commit `audit()` goes.
- **Append-only**: the application's database role gets `INSERT` and
  `SELECT` on it, no `UPDATE` or `DELETE`; pruning runs as the migration
  role.
- **Retention**: `audit.retention_days` (default 400) with a pruning job in
  batches. The log holds personal data, so it has a retention like any
  other.
- **Reading it**: `studio.audit`. A person's own entries (who opened what of
  theirs) can be answered for a data access request with
  `GET /admin/audit?subject=<profile>`.

### Importing UNA

| UNA | una-rs |
|---|---|
| Level of a person or organization profile | Member role on that profile; 7 → `moderator`, 8 → `administrator`, 9 → `premium`, a site's level → a role of the same name and storage limits |
| Level queue (`DateStarts` in the future) | Queued grants |
| System profile | No profile |
| Suspended profile (6) | That profile suspended, not the account |
| Operator with Master | `owner` |
| Operator with other roles | `operator`-like Studio roles with the categories their `use` actions name; a role a site made becomes one of the same name |
| Operator flag with no Studio role | No Studio role; named in the import report |
| Level matrix | `role_permissions` for actions with an equivalent; the rest listed in the report |

A re-import takes away what UNA took away (`--full`), and a failed level
query fails the import instead of importing no roles.

## Order of work

Each is a slice with the usual review and verify:

| Slice | What | Size |
|---|---|---|
| A1 | Importer: stop widening (level 8, scoped operators), suspend the profile not the account, fail on query errors, re-import removes; last-admin guard on expiry and the CLI; CLI writes audit rows | 3–4 days |
| A2 | Permissions instead of role names, `is_admin()` bypass removed, the guardrail; behaviour unchanged by defaults (done 21 November) | 1 week |
| A3 | Studio roles, owner, `studio.*` permissions on every admin route, launcher filtered by them, passkey for owner changes | 1–1.5 weeks |
| A4 | Member roles on profiles, the `account` role, quotas still per account; importer per profile | 1 week |
| A5 | Sensitive permissions, elevation, the predicate without its staff clause, reported-item access | 1–1.5 weeks |
| A6 | Audit in the transaction, moderation and staff actions recorded, append-only role, retention, subject query | 4–5 days |

A1 is a fix and goes first. A2 and A3 come before the web track's stage 2,
since Studio's sections are gated by `studio.*`. A4 comes before payments,
which grant roles to profiles. A5 and A6 are what GDPR sites need before a
pilot holds real members' data.

## Open questions

- Whether `moderator` keeps seeing pending and rejected items in every
  module by default (`content.view_unpublished`), as today.
- Whether an organization profile's member roles can be managed by the
  people who run it, or only by staff.
- The elevation window and whether its reason is free text or chosen from a
  list a site defines.
