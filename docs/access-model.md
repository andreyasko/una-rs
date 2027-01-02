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

- **Roles belong to profiles (A4)** (`profile_roles`), and to the account
  itself for what holds whichever profile it acts as (`account_roles`),
  with expiry and reminders. Status roles (guest, account, unconfirmed,
  pending, suspended, member) are derived from the account and the acting
  profile, and a restricted status replaces every other role.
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
  role tested by name outside the files that decide who holds roles. Since
  A3 an override for `admin`, and its storage limits, are taken like any
  role's.
- **Studio roles, and an owner (A3).** Studio is opened by Studio roles of
  accounts (`account_studio_roles`), never by a member role: `admin` holds
  every member permission and no part of Studio. `owner` holds every
  Studio permission by declaration; `operator` and the site's roles hold
  what the site gives them. Every admin route names the permission it
  needs, and a site keeps an owner (see "Studio roles (per account)").
  `admin.manage` is gone. Since A1 the last permanent admin (active,
  `admin` with no end date) can't be revoked, given an end date or
  deleted, through the API or the CLI (`una_acl::keep_a_permanent_admin_of`);
  A3 keeps the last owner the same way.
- **The audit (A6)** covers Studio changes, CLI role changes (`"by":
  "cli"`), imports' owner changes, moderation decisions, staff edits and
  deletes of others' items, elevations and every read of private data,
  each row in its change's transaction; the database refuses to change a
  row or remove one before its retention, and a daily job prunes in
  batches. `listAudit` filters on the server, and by subject answers a data
  access request.
- **Private data behind a reason (A5).** Sensitive permissions have no
  holders by default and open only through an elevation with a reason,
  each read audited; the visibility predicate has no staff clause.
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
- **A workspace** is where a profile is. What is in another isn't there for
  whoever acts, whatever role they hold ([workspaces.md](workspaces.md)). A
  member role given to a profile holds in that profile's workspace; one given
  to an account holds in the site's own and in no other. A workspace has
  owners, admins, members and guests of its own, which the site's roles
  have no part in.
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
  `suspended`, `member`, and in a workspace other than the site's own
  `workspace_guest` in place of `member` and `workspace_admin` beside it
  ([workspaces.md](workspaces.md)). Account status (suspended, unverified email)
  applies to every profile of the account; profile status (pending,
  suspended) applies to that profile only. `suspended` holds only what a
  module declares for it, which is the contact form (`contact.send`): a
  site can take that away and add nothing. Whoever is limited this way
  changes what they wrote only where they could write it now, whichever of
  their profiles they act as (`Acl::check_change_own`,
  `una_social::kind::check_author`); acting as one that holds the kind's
  edit-any permission, they change it as staff. They may always delete it, or
  take a poll or a link's preview out of it. A role in a group lets them moderate
  no content there while it lasts (`Contexts::moderates`), and neither it
  nor being a conversation's owner lets them run it: its settings, members,
  pictures and tabs, and others' messages (`check_runs` in `groups` and in
  `messages`). They may still leave, and an owner may give the group away
  or delete it, as deleting their profile needs. Someone suspended also
  shows nothing new of themselves: not in their profile's name, texts,
  pictures or tabs (`una_identity::check_shows`, asked of the profile
  changed too, so acting as another doesn't get around it), nor by joining a
  group, answering an event, typing, or going back into a group's or an
  event's talk they left (`RoleSet::check_not_suspended`). They may clear
  what is there, choose who sees it, and leave what they are in. An account
  sees its own profile, its fields and whom it is tied to whatever its
  standing, and someone waiting for approval completes theirs.
- Granted, with optional expiry and a queue for paid renewals: `premium`,
  `moderator`, `administrator`, and roles a site adds. Payments (Phase 4)
  grant and renew them on a profile, which is what UNA's paid levels do and
  what an organization buying a level needs.
- Permissions are evaluated for the acting profile's roles. Quotas stay
  counted per account, so a second profile doesn't double a rate limit;
  storage limits likewise.
- Moving from `account_roles` to profile roles is a migration: an account's
  member roles go to each of its person and organization profiles.

How A4 built it (21 November):

- **Where a role is held.** `profile_roles` (`profile_id`, `role`,
  `granted_by`, `granted_at`, `expires_at`, `reminded_at`, and the
  profile's `account_id`, which a trigger sets from the profile, for the
  guard and Studio's lists) holds the roles of person and organization
  profiles; a group holds none (`404 profile`), having roles of its own.
  `account_roles` stays for the account itself: what stands for UNA's
  account profile, which una-rs keeps no row for. A role there holds
  whichever profile the account acts as, and while it acts as none.
- **The role set.** A request's roles are its active profile's and its
  account's, with `member`; an account acting as no profile holds
  `account` (UNA's level 2) in place of `member`, with its own roles.
  `account` is a built-in role given by standing: it can't be granted or
  picked for an item, and holds what everyone holds (it is in
  `roles::EVERYONE` and `SIGNED_IN`) and `identity.profiles.create`
  (`roles::ACCOUNTS`), so an account can make its first profile, and
  nothing that needs one. It isn't added while a profile acts, so a site's
  override on `member` counts there as before. Switching profile changes
  the roles: sessions carry them, and a change of the session's profile
  or of `profile_roles` (by the API, the CLI, the importer or SQL) drops
  the account's sessions from every server's cache through triggers.
  `una_identity::profile_roles`, which decides for a profile outside a
  request (notifications, `graph.block_exempt`), reads the same two.
- **The migration's rule.** Every role an account held, but `admin`, went
  to each of its person and organization profiles, whatever their status,
  with its grant and end, and left the account; an account with no such
  profile kept it. That is where UNA keeps levels, and each profile acts
  as the account did; a profile made later starts with none, as in UNA. A
  row the importer gave (its record names the role with the row's
  `granted_at`) went only to the account's imported profiles, with the
  record, so that `una import --full` takes it from those UNA gives no
  level; a profile made in una-rs got none of it, since no record would
  ever take it away. A term with an end is reminded about once: the first
  copy keeps the reminder, the others count as reminded. `admin` stayed
  the account's: it came from `una admin grant-role` (the person's
  recovery) or from UNA's Master (the account's Studio role)
  (`docs/upgrade.md`; `crates/una-db/tests/profile_roles_move.rs` runs it
  on a filled database).
- **Quotas stay per account.** `Acl::consume` and `Acl::usage` count uses
  in `permission_usage` by account, and every caller passes the viewer's
  account, whichever profile acts: a person can't multiply a quota by
  making profiles. The quota's size is the most generous of the acting
  profile's roles and the account's, so a premium profile uses its larger
  quota against the same count. Storage is counted per account too
  (`account_storage`), against the acting roles' limits. Making a group, a
  profile, a runtime type's item, photos, videos, files or a report counts
  its use in the transaction that makes it (`Acl::consume_in`), so one that
  is refused or fails gives the use back. Elsewhere `Acl::consume` counts
  the attempt.
- **The admin API and the CLI.** `grantRole` takes `profile` in its body
  and `revokeRole` as a query parameter: one of the account's person or
  organization profiles. Without it `grantRole` gives the role to the
  account itself, which holds it on every profile, and `revokeRole` takes
  it from the account and every profile of it: what both meant before A4,
  so a client written for accounts, or an operator demoting a moderator
  the upgrade left on each profile, keeps getting what it asked for;
  nothing in `openapi.json` broke. `revokeRole`'s `account_only` takes
  the account's own grant alone (Studio's "Whole account" row uses it);
  with `profile` too it is refused. `listAccounts` answers each account's
  own `roles` and its `profiles`, each with its kind, status and `roles`,
  in the same two queries as before; `role` lists the accounts holding it
  either way, each source read newest first up to a page. `listRoles`
  counts an account once. `una admin grant-role` and `revoke-role` take
  `--profile <handle or id>`; without it `grant-role` gives the account's
  own role and `revoke-role` takes it everywhere, or only the account's
  with `--account-only`, and says when nothing was held. No path grants a
  derived role (`roles::DERIVED`, `role_not_assignable`), the command line
  included. Nobody takes their own `admin`, from their account or any of
  its profiles (`own_admin_role`), and the staff roles still need
  `studio.users`. A trigger refuses a `profile_roles` row on a group,
  whoever writes it.
- **The last admin.** An account is an admin through a grant to itself or
  to any of its person and organization profiles, counted once;
  `una_acl::lock_guarded` locks the accounts, their own admin grants, their
  profiles' and the owners' in that order. Taking a grant away or giving
  it an end date is refused (`409 last_admin`) only when no other grant of
  that account (its own or another profile's) has no end date and it is
  the site's last permanent admin; deleting the account counts all of
  them. Deleting one profile (`DELETE /profiles/{id}`) takes each of its
  grants as taking it away would, so its `admin` goes only on those
  terms (`409 last_admin`); a deleted profile is no longer its account's
  to act as, see as its owner or edit, and the deletion is recorded
  (`profile.delete`, about the profile). Only an active profile's grant counts: a pending or suspended
  profile acts with `pending` or `suspended` alone, so its `admin` can't
  be used anywhere while that lasts. Suspending a profile, or the
  importer's `--full` doing so for UNA's level 6, isn't refused for the
  last admin, as suspending an account is; see the open questions.
- **Reminders.** `admin.remind_role_expiry` reminds a profile's holder by
  its account's email, naming the profile (`admin.email.profile_role_*`),
  once per term, as it does the account's own roles; a profile's grant
  emails name the profile too.
- **The importer.** UNA's levels go to the profiles they are on
  (`sys_acl_levels_members.IDMember`, a person or organization), never to
  the account's other profiles, with A1's rules per profile (records under
  `profile_role`, by UNA's profile id): its own rows follow UNA's end, a
  `--full` run removes what UNA removed, a role taken away here isn't
  given back. Master's `admin` is the account's (`account_role`). UNA's
  account profile (`system`) is always level 2, which una-rs gives every
  account acting as no profile, so a level assigned to it, which UNA
  doesn't count, isn't imported (`level_on_account_profile`).
- **Decided.** The member role keeps the key `admin` (no rename to
  `administrator`): renaming touches every client, the importer's records
  and sites' overrides for nothing a check sees. `studio.require_two_factor`
  stays on by default.

### Studio roles (per account)

- `owner`: at least one account always holds it. It can't be scoped. It is
  given and taken only by another owner, with a passkey confirmation, and
  every owner is emailed when the set of owners changes. The last owner
  can't lose it, let it expire, or delete the account. This replaces UNA's
  Master, which a site can't hand over.
- `operator` and site roles: each holds Studio permissions.
- Holding any Studio permission opens Studio. Two-factor is required for
  every Studio role; changes need the recent confirmation they need today.

How A3 built it (21 November):

- **Tables.** `studio_roles` (`owner` and `operator` built in, the site's
  besides), `studio_role_permissions` (Studio permissions only, never for
  `owner`) and `account_studio_roles` (`granted_by`, `granted_at`, an
  optional `expires_at`), in `20261121000271_acl_studio_roles.sql`. Every
  account that held the member role `admin` became an `owner` for as long
  as its admin role lasted, so nobody lost Studio; where every owner would
  have had an end date, the active one whose admin role lasted longest
  became an owner with none, so the owners can't all run out. A member
  role a site had given `admin.manage` (A2 allowed it for every role but
  narrowing `admin`) became a Studio role of its key holding every part of
  Studio, held by the accounts granted the member role until their member
  role ends; an override on a role given by standing (`member`) has nobody
  to carry it to. `operator` starts with UNA's operator's seven
  categories. Sessions carry the account's Studio
  roles as they carry its member roles (dropped from the cache by triggers
  on `account_studio_roles`), so a Studio check costs no query.
- **Whose they are.** Studio roles are the account's: they don't change
  with the acting profile, and a suspended account (or one whose email
  isn't verified, where the site asks for that) holds none. A suspended
  profile doesn't take them away.
- **The owner.** `owner` is given and taken through
  `PUT`/`DELETE /admin/accounts/{id}/studio-roles/owner`, which need
  `studio.roles`, a recent `POST /me/confirm` and the viewer being an
  owner (`403 owners_only`); an owner can't take their own, give it an
  end date or give it again, so a change of an owner is always another
  owner's doing. Only owners change `owner`'s wording or place
  (`updateStudioRole`), and Studio roles go to active accounts only (`409
  account_not_active`), checked in `una_acl::grant_studio_role_in` for the
  API and `una admin grant-studio-role` alike: a suspended account given
  `owner` would neither sign in nor count as one, so the command refuses
  it and says so rather than report a recovered owner. una-rs has no passkeys yet, so the
  passkey is a setting, `studio.owner_changes_need_passkey` (off): while
  it is on, owners change from the command line only
  (`403 passkey_required`), until passkeys exist and the confirmation
  can say it used one. One guard in `una_acl` (`keep_an_owner`, under
  `lock_guarded`, which takes the admins and the owners in one order)
  keeps an owner with no end date through the API, `una admin
  revoke-studio-role`, account deletion and the importer (`409
  last_owner`): an owner may lose the role, be given an end date, be
  suspended or delete their account only while another active owner holds
  it with none, and a first owner can't come with an end date. So the
  last owner can't expire: only owners with an end date run out, and one
  without always stays. Changes of `owner` take the owners' locks first,
  so two at once for one account are one change. Every owner, and the
  account itself, is emailed when an owner is added or goes
  (`acl.email.owner_added`, `owner_removed`) and when an owner is given an
  end date or an earlier one (`owner_ending`, naming the date; the date
  passing sends nothing more), from the change's transaction as keyed
  mail jobs, so a job delivered twice sends once. An import emails nobody.
  Every change is audited in its transaction (`studio_role.*`): an owner
  deleting their account as their own (`reason: account_deleted`), an
  import's with `by: import`.
- **Two-factor.** una-rs had `admin.require_two_factor` (on by default)
  for the admin API. It is `studio.require_two_factor` now, its stored
  value moved: on, an account without two-factor is refused every Studio
  permission (`403 two_factor_required`), and every admin route. Its
  default stays on rather than off: off would have turned two-factor off
  for every site that relied on the default, and on locks out nobody it
  didn't before. `GET /me` lists the Studio permissions held whether or
  not two-factor is on, so Studio can send the account to set it up.
  Studio's frame (launcher, bookmarks, notices) asks for no two-factor,
  as before. The `studio` settings group, how Studio is guarded, is
  listed to and changed by owners only (`403 owners_only`), so an operator
  with the settings app can't switch two-factor or the passkey off. The
  brief asked for the default off in A3; the review left it on for the
  reason above, for the coordinator to confirm.
- **Recovery.** When no owner can be reached, `una admin
  grant-studio-role <EMAIL> owner` makes one, audited as the command
  line's; `revoke-studio-role` takes one away, the last owner excepted.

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
- **`admin.manage` is retired** into the Studio permissions (A3). The
  design said the `admin` role would become `administrator` plus the Studio
  role `operator` with every category; A3 kept the key `admin` (renaming
  it touches every client and the importer, and can come with A4's
  profile roles) and gave its holders `owner`, which is what `admin.manage`
  was: every part of Studio and the roles.
- **No bypass.** `Acl::grant` has lost its `is_admin()` branch (A2):
  `admin` holds every member permission by declaration. `owner` holds
  every Studio permission the same way (A3), not by a skip, and holds no
  member permission it isn't given. Member roles hold no Studio
  permission: `Acl::grant` answers none for one, and `setGrant` refuses one
  (`403 studio_permission`).
- **Declared as a family** (A3). A Studio permission's key starts with
  `studio.`, which `Registrar::permission` accepts from any module and
  refuses to give default holders or a quota; the admin module declares
  the nine. An admin route names what opens it in its `#[utoipa::path]`
  as `extensions(("x-una-permission" = json!([...])))`: a Studio
  permission, `studio` for any of them, or a member permission (a
  module's categories, `admin.assign_roles`), any one of the list. The
  checks are `una_admin::require_admin(_change)(_any)`; a module's
  categories take `require_admin_change_any` with `studio.content` and the
  module's own permission. Two guardrails hold it:
  `admin_routes_name_their_permission` (every `/admin/` operation names
  declared permissions, and so may a staff route elsewhere that a Studio
  app calls, by the same rules; `the_permission_guardrail_sees_each_fault`
  proves the checker) and `admin_routes_need_what_they_name` (each such route
  refuses an account with every other part of Studio, `403
  permission_denied`, and opens to one holding any one of what it names).

  | Studio permission | UNA | Admin routes |
  |---|---|---|
  | `studio` (any) | the launcher, the dashboard | `getDashboard`, `listModules`; with `social.moderate` and `admin.assign_roles`: `getLauncher`, `getStudioNotices`, `bookmarkApp`, `unbookmarkApp` |
  | `studio.appearance` | `use appearance`: designer, polyglot | `/admin/i18n/*` (13), `setBrandingImage`, `clearBrandingImage`; the designer's settings groups (`splash`, `branding`, `forms`) and `site`'s `default_locale` through `listSettings` and `updateSettings` |
  | `studio.structure` | `use structure`: pages, menus, forms | `/admin/fields/*` (15), `/admin/layout/*` (10, `previewPage` too) |
  | `studio.content` | `use content`: content modules | the content modules' settings groups (`posts`, `discussions`, `groups`, `events`, `messages`, `photos`, `videos`, `files`, `albums`) through `listSettings` and `updateSettings`; with `posts.manage_categories` or `discussions.manage_categories`: the modules' category routes |
  | `studio.users` | `use users`: accounts | with `admin.assign_roles`: `listAccounts`, `grantRole`, `revokeRole` (the staff roles need `studio.users`); with `studio.configuration` and `admin.assign_roles`: `listRoles`; members' orders: `listPaymentOrders`, `getPaymentOrder`, and `refundPaymentOrder` (a change: a recent confirmation, audited about the buyer) |
  | `studio.configuration` | `use configuration`: settings, permissions and roles builders, agents | `listSettings`, `updateSettings` (every group), `listPermissions`, `setGrant`, `resetGrant`, `createRole`, `updateRole`, `deleteRole`, `/admin/agents/*` (12) |
  | `studio.extensions` | `use extensions`: audit, notifications, timeline, invitations, contact | `listAudit`, `listNotificationDefaults`, `updateNotificationDefaults`; the `timeline`, `invites` and `contact` settings groups through `listSettings` and `updateSettings`; with `invites.manage`: `listInviteRequests`, `decideInviteRequest` (outside `/admin/`, named and checked as admin routes are) |
  | `studio.integrations` | `use integrations` | with `studio.configuration`: `listSignInProviders`; the `sign_in` settings group through `listSettings` and `updateSettings` |
  | `studio.roles` | `manage roles` | `/admin/studio/roles*`, `listStudioPermissions`, `grantStudioRole`, `revokeStudioRole` |
  | `studio.apps` | `manage apps`: launcher, enable and uninstall | `setModule`, `setLauncherOrder`, `featureApp`, `unfeatureApp` |

  A settings group names its part of Studio as `SettingsGroup::STUDIO`
  (UNA's category of its Studio app: Designer and Polyglot are
  appearance, content modules content, timeline and invitations
  extensions); `studio.configuration`, the settings app, opens every
  group, and `listSettings` lists only the groups the viewer's parts open.
  Every admin route names a part of Studio: a member permission may open
  it besides (the categories, `admin.assign_roles`), never alone
  (`the_permission_guardrail_sees_each_fault` shows the checker failing
  one).

  The dashboard's live topic needs any Studio permission, the agents'
  runs queue `studio.configuration`. UNA's `use mcp` has no part here
  (una-rs has no MCP server); the importer counts it.
- **No role names in checks** (A2). `is_staff()`, `is_admin()`,
  `ViewerCtx.staff` and the graph's check of `account_roles` became
  permissions, each held by default by `moderator` and `admin` unless
  noted:
  - `content.view_any`: every item that isn't deleted, whatever its
    audience, state or moderation, and past blocks (the predicate's staff
    clause, discussions' restricted categories, an event's attendees). A5
    splits it into `content.view_unpublished` and the sensitive
    `content.view_private` (done: see "How A5 built it").
  - `content.reveal_anonymous`: anonymous authors, in items, feeds and
    search.
  - `content.view_picks`: whom a `selected` item is shown to (A5 makes it
    sensitive).
  - `social.view_hidden_results`: counts of polls that hide them.
  - `social.skip_spam_check`: publishing without the spam check.
  - `identity.profiles.view_inactive`: pending and suspended profiles and
    their fields.
  - `graph.block_exempt`: profiles holding it can't be blocked, read from
    the roles the profile's standing gives it (`member` and the like) and
    from those granted to the profile and its account whatever its
    standing (A4), so that a suspended moderator stays exempt.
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
- `identity.profiles.view_restricted` (review round 1): a profile its
  `visible_to` or a block keeps from the viewer.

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
   view is recorded against it. That holds for every type of subject a
   report may have (an item or a comment, a profile, a group) but a
   message: a report opens no conversation, and a reported message's words
   are read only under an elevation of `messages.moderate`, as any other
   message of a conversation the moderator isn't in (23 November,
   docs/api-shared.md, "Reports").
5. **Defaults.** `administrator` and `moderator` don't hold sensitive
   permissions; a site grants them to a role on purpose, and that grant is
   itself audited and emailed to the owners.

Whether to tell the data subject that their item was opened is a site
choice (`acl.notify_subject`, off by default); GDPR requires that access be
lawful and recorded, not announced.

How A5 built it (22 November):

- **Declared sensitive.** `PermissionSpec::sensitive`; `Registrar::permission`
  refuses a sensitive permission with default holders or a quota, or of
  Studio, and `Acl::new` doesn't add `admin` to its holders: nobody holds
  one until a site grants it (`setGrant`), and that grant is audited
  (`permission.set` with `"sensitive": true`) and emails every active owner
  (`acl.email.sensitive_granted`, keyed mail jobs in the change's
  transaction). `listPermissions` marks them `sensitive`. The four:
  `content.view_private` (new), `content.view_picks`, `messages.moderate`
  (the key stays; it was always "read anyone's conversations") and
  `fields.view_hidden`.
- **Elevations.** `POST /me/elevations {permission, reason, reason_choice?}`
  opens one on the session (`elevations`, `una_acl::elevation`): the viewer
  holds the permission (`403 permission_denied`), it is sensitive (`422
  not_sensitive`), the session confirmed recently (`403
  confirmation_required`), the written reason has 10 to 500 characters,
  and `reason_choice` is one of the site's `elevation.reasons` when it
  lists any (required then, refused otherwise). It lasts
  `elevation.minutes` (15, 1 to 240), and opening the same permission
  again replaces the open one. `GET /me/elevations` lists the open ones,
  what may be opened and the site's reasons; `DELETE /me/elevations/{id}`
  ends one early. Opening and ending are audited (`elevation.open`,
  `elevation.close`, with the address); each item read under one is
  audited (`elevation.read`) with the permission, the reason and the
  elevation's id, so a row says why by itself. A role's grant taken away
  closes nothing in the table but opens nothing either: every use asks the
  ACL first. Elevations are read from the primary, only for viewers who
  hold a sensitive permission, so nobody else pays a query.
- **The predicate has no staff clause.** `push_visible` is the audience
  rule and the author's own items, for everyone; `content.view_any` is gone.
  An item behind a gate has the gate's rule in the audience's place
  ([architecture.md](architecture.md#who-sees-what)), with no clause for
  staff either: they open one by id in the ways below, audited the same.
  Lists, feeds, search and counts show staff what their audience shows
  them. By id (`una_content::visible`, one query as before) an item is also
  served: waiting, rejected, scheduled or processing to holders of
  `content.view_unpublished` (moderators and admins by default; a site's
  overrides of `content.view_any` moved to it), as its audience would see
  it published, not audited (not private data); with an open report on it
  or on a comment on it, to holders of `social.moderate`, audited
  (`report.read`) without an elevation; and under an open elevation of
  `content.view_private`, whatever its audience, a draft or a block,
  audited. Discussions' restricted categories and an event's attendees
  lost their staff exceptions with it: they follow the viewer's roles and
  blocks.
- **Picks.** Whom a `selected` item is shown to is told to its author, and
  to a holder of `content.view_picks` with it open, every item told audited
  in one statement for the page; feeds (built for many viewers at once)
  tell the author only.
- **Messages.** `listMessages` and `getMessage` of a conversation the viewer
  isn't in answer `404` unless they hold `messages.moderate` and have it
  open; then the read is audited before it is served, one row for each
  profile that has been a member (subject profile and account, the
  conversation as item, the messages read in `details`), so each member's
  subject query finds it. Search, reactions, saves, sending and the
  conversation itself stay members' (`404`): an elevation reads, it never
  takes part (the MS2 question, and reactions' `404` for staff, answered so).
  A reported message is no exception (23 November): the moderation queue
  shows who wrote it and withholds its words (`sealed_by`) unless the
  moderator has `messages.moderate` open, and then records the read the
  same way, one row for each member, `via: reports`, before the page is
  served.
- **Profile fields.** `getProfileInfo` passes field privacy for a holder of
  `fields.view_hidden` only with it open, audited (`elevation.read`, the
  field names read). The edit form and writes of another's profile still
  ask only for the permission held (see "Not done").
- **When a read fails halfway.** The row is written on the primary before
  what was read is served, in a statement of its own: if it can't be
  written the item isn't served; once written it stays even if serving
  fails after (`a_read_stays_recorded_when_serving_it_fails_after`), as
  the access was granted. Reads that are a page (messages, picks) are one
  row per subject, written in one statement.
- **Read, never joined (review, round 1).** What report access or an
  elevation opens is read only: `una_content::visible` stays the read
  gate, and every write that takes part in an item asks
  `una_content::visible_to_take_part` (`una_social::item_to_take_part`,
  `kind::visible_to_take_part`), which is the audience rule alone, the
  author's own items included. Commenting and replying, reacting, voting,
  favoriting, answering a poll, counting a view, reporting, reposting,
  answering an event and subscribing to a discussion answer `404` for an
  item the viewer's own audience doesn't show them
  (`an_elevation_or_report_access_reads_but_never_takes_part`). Reporting
  is taking part, so a moderator can't report an item they read only
  through an elevation and so open it, by report access, to every
  moderator for as long as the report stays open. Edits and deletes by
  staff still read through the gate (they are moderation, audited).
- **The review queue.** `listPendingContent` shows moderators every
  waiting item, whatever its audience, since judging it means reading it;
  each one whose audience leaves the moderator out is recorded
  (`moderation.read`, `via: pending`) in one statement for the page,
  before the cards are served. Moderators' answers about open reports
  come from the primary, so a report resolved a moment ago opens nothing
  on a lagging standby. The reports' queue (`listOpenReports`) shows each
  reported subject the same way, recorded as `report.read` (`via:
  reports`), except a message's words (point 4).
- **Profiles (review, round 1).** Editing any profile
  (`identity.profiles.edit_any`) no longer passes a profile's `visible_to`
  or a block: the sensitive `identity.profiles.view_restricted` does,
  under an elevation, each read past the audience recorded
  (`elevation.read`, `read`: `profile`, `connections` or `profile_info`).
  Who may start a conversation is unchanged (`Looker::signed_in`: `edit_any`
  holders pass `contactable_by`). The edit form of another's profile fills
  in values its fields' audiences keep from the viewer only under an
  elevation of `fields.view_hidden`, recorded with the field names.
- **Groups (review, round 1).** `groups.manage_any` (staff) still acts as
  any group's owner, and what it does there is recorded with the group as
  subject item (`group.invite`, `approve`, `remove`, `ban`, `unban`,
  `set_role`, `transfer`, `invite_link`, `edit`, `delete`); listing who is
  in a secret group they aren't in, or requests, invitations and bans
  where they don't moderate, is `group.members_read`. Staff can't make
  themselves members that way (`403 staff_self_membership`: inviting or
  approving a profile of their own account, or joining by a link they
  made as staff), so a group's members-only content stays behind
  membership. Since review round 2 neither does a way around it: a link
  made by any profile of the joiner's account lets none of them in, and
  staff who changed a group's visibility or join policy as staff (a
  `group.edit` of theirs naming either) can't then join it while it is
  open (`staff_self_membership`). Any other join of a holder of
  `groups.manage_any`, by an open door, a link or an invitation, is
  recorded in the join's transaction (`group.join`, `via`), so a
  moderator reading a group's content as a member is in the log.
- **How a page looks to everyone (24 December).** The pictures of a
  profile's or a group's page and the tabs added to it
  (docs/list-navigation.md, "Tabs on a profile's page") are changed by one
  rule, `una_content::page_to_change`: a person's or an organization's by
  its account, a group's by its owner and admins (not its moderators, and
  not whoever made it once they no longer run it), and any of them by staff,
  with `identity.profiles.edit_any` or `groups.manage_any`. Staff's changes
  are recorded in the change's transaction, about the profile, a group being
  the subject item too: `profile.picture` (which one, and whether it was
  removed), `profile.tab_add`, `profile.tab_edit`, `profile.tab_remove` and
  `profile.tab_order`. The page's own people record nothing.
- **Pictures of who is gone (24 December).** Deleting a profile, alone or
  with its account, deletes its avatar and cover: `media.forget_profile`
  hears `identity.profile_deleted`, takes both off the profile's row and
  lets the uploads go (`una_media::release_pictures`), in one transaction.
  They expire in an hour and `media.prune_uploads` deletes them with their
  stored files within the quarter after. The address `/images/{id}` is `404`
  as soon as the profile is gone; a browser that fetched the picture may
  keep its copy for the day the answer allows. An upload something else
  still shows stays until that lets it go: another of the account's
  profiles, a group (a group outlives the account that made it), the site's
  branding, a page's or section's cover, a message. Nothing else is told:
  the change to the row drops the profile from memory on every node and
  queues its pages' purge at the CDN (triggers on `profiles`), and an
  item's stored document (`content_docs`) names its author by id, so what
  the profile wrote shows no picture from the next read. A deleted profile
  takes no new picture either: staff get `404`, and the importer skips one
  that is deleted, or whose account is (`deleted_in_una_rs`). Profiles
  deleted before this had theirs let go by a migration (docs/upgrade.md,
  "pictures of deleted profiles").
- **Deleted items (28 December).** An item or comment someone deletes is
  out of sight at once, its author's own lists included, and is erased with
  its files 30 days later, or as many days as the site sets (1 to 365,
  `social.erase_deleted`). The database dates the deletion, whichever
  statement makes it. Until then only a report on it shows it, to
  moderators, and those reads are recorded. An open report on it, or on a
  comment on it, keeps it until the report is closed, so deleting something
  doesn't take it from under a moderator; an album stays while a photo in it
  does. A deleted comment with answers stays without its words, as before.
  Nothing restores a deleted item, and an import doesn't bring back an
  erased one. The author's storage limit stops counting its files when it is
  deleted, not when it is erased: they can no longer reach them to make
  room.
- **One upload, several uses (24 December).** An upload may be a message's
  file and then its author's avatar, or an avatar and then a post's
  attachment. It goes when the last thing showing it lets it go, whichever
  that is: a message deleted or erased, an attachment taken off an item, an
  item deleted for good, a picture replaced. The database's `media_held`
  lists what else may show an upload, and is asked everywhere one is let go
  (`una_media::release_pictures`, and the triggers `message_media_released`
  and `media_orphaned`), with the upload's row locked. `deleteMedia` asks it
  too, and refuses its uploader (`404`) while anything uses the upload or a
  module has claimed it. A new column that
  names an upload not attached to an item is added there. Sharing isn't
  refused instead: that would not keep the uploads sites already share, and
  each place that takes an upload would have to know all the others. Two
  orders are refused, as before: a message doesn't take an upload something
  keeps already, and a profile doesn't take one attached to an item.
- **Imports keep deletions (24 December).** A profile deleted here on its
  own stays deleted on every later import, and its fields, ties,
  memberships, levels, marks and pictures aren't brought again
  (`people::gone` in the importer is the one test of it), nor is anything
  UNA has of its writing that no run had brought. What was erased with
  `delete_content`, here or by `POST /me/delete`, stays erased while UNA
  still has it: an item the importer remembers bringing and that has no
  row was deleted here (`content::gone`), and nothing UNA has on it is
  brought. The same goes for a group and what was posted in it. An account
  a full import deletes, as UNA no longer has it, loses what one deleted
  by its member does: both go through
  `una_identity::deletion::erase_accounts_in`, which takes the email, the
  password, the second factor and the sessions, hides the profiles, erases
  their fields and publishes `identity.profile_deleted` for each, in the
  caller's transaction. Who may go is the caller's to check: `POST
  /me/delete` refuses the last admin and last owner, and the importer keeps
  them. The importer deletes no content of the account's
  (`parity/EXPECTED_DIFFS.md`, "Deleted in una-rs").
- **Sensitive grants are owners'.** `setGrant` of a sensitive permission
  and `createRole` copying one are owners' alone (`403 owners_only`), and
  never to `guest`, `account`, `unconfirmed`, `pending`, `suspended` or
  `member` (`422 sensitive_role`); a copy is recorded
  (`sensitive_copied`) and mailed to the owners as a grant is. Since
  review round 2 handing out a role that holds one is too: `grantRole` of
  such a role is owners' (`403 owners_only`), whoever it is for, so a
  holder of `admin.assign_roles` or `studio.users` gives it neither to
  another account nor to their own; the grant records what it reaches
  (`role.grant`, `sensitive`) and every owner is mailed the new holder by
  name, never by address (`acl.email.sensitive_holder`). An owner may give
  it to themselves, recorded and mailed to every owner: they could give
  the permission to a role they hold anyway.
- **Email addresses (review, round 2).** `listAccounts` masks other
  accounts' addresses (`b***@e***.com`, `email_shown: false`): the whole
  address is read under an elevation of the sensitive
  `identity.accounts.view_email`, and each account on the page is recorded
  as read (`elevation.read`, `read: email`, about it) in one statement
  before the page is served. The viewer's own address and the one searched
  for by address (`q=<address>`, which the row only confirms) are shown
  whole. Nobody holds the permission until an owner gives it.
  The field stays a string, so clients built before it keep working and
  show the masked form.
- **Looking someone up by address (review, round 3).** A search by
  address tells whose the address is, the same mapping read the other way
  round, so it is recorded: `account.lookup`, about the account found,
  `by: email`, in the request before the page is served, and the member's
  data access query (`listAudit?subject_account=`) shows it. It needs no
  elevation: support finding the account of a member who wrote in is
  Accounts' everyday job, and the record is what keeps a list of leaked
  addresses from being unmasked unseen. Nothing is recorded when the
  address matches no one (about nobody) or is the viewer's own; a search
  by handle reads nothing private. `listAccounts?id=` reloads one account
  by its id, its address masked as the list shows it, so a client that
  changed a card doesn't search for an address again (Studio's cards
  reload this way; a reload by a masked address found nothing).
- **Not done.**
  `content.reveal_anonymous` (staff told who wrote an anonymous item) is
  a plain permission with no record, since three renderers (posts, feeds,
  search) tell it and a site may give it to guests, who have no session to
  elevate on (an open question below); staff starting a conversation with
  a profile whose `contactable_by` leaves them out isn't recorded; there
  is no passkey yet, so the recent confirmation is what an elevation asks;
  `acl.notify_subject` isn't built; no client opens elevations yet (the API
  is there).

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
  `GET /admin/audit?subject=<profile>`, and since S3 the person reads them
  in their own export (`audit.json`, below).

How A6 built it (22 November):

- **One writer, in the transaction.** `una_acl::Record::write_in` is the
  only way a row is written (`una_admin::audit_in` and `audit_cli_in` wrap
  it); the after-commit `audit()` is gone, and every caller of it (settings,
  modules, permissions, member roles, i18n, layout, fields, branding,
  agents, categories) does its change and its row in one transaction,
  caches reloaded after the commit. A row names the acting account and
  profile, the address, whom it is about (`subject_account_id`,
  `subject_profile_id`, `subject_item_id`; an item's or a profile's account
  is filled in from the profile) and the elevation a read was made under.
  Role changes name their account as subject, and the migration gave the
  rows already there the same.
- **What is recorded besides Studio.** `moderation.approve` and
  `moderation.reject` (`decidePendingContent`),
  `moderation.report_dismiss`, `_reject` and `_delete` (`resolveReport`),
  `moderation.edit` and `moderation.delete` for an item someone else wrote,
  by a holder of the kind's edit-any or delete-any permission or a group's
  moderator (`by` says which; posts, events, albums, photos, videos, files,
  feed posts, comments, and since review round 1 discussions, with their
  `moderation.lock`, `unlock`, `pin`, `unpin`, `resolve` and `unresolve`),
  staff in groups (`group.*`, above), staff's changes to a page's pictures
  and tabs (`profile.*`, above), elevations and reads (A5). The
  author's own changes record nothing, except how their account signs in
  (settings slice S1, 24 November 2026): two-factor turned on and off
  (`account.two_factor_on`, `account.two_factor_off`), new recovery codes
  (`account.recovery_codes`), a new or first password
  (`account.password_change`), a change of address asked, made or
  cancelled (`account.email_change_request`, `account.email_change`,
  `account.email_change_cancel`) and the other sessions signed out
  (`account.sessions_revoke`), each about the account and by it, with the
  address it came from: what staff read when someone says their account
  was taken, and what the person's own data access request lists. Turning
  two-factor on, its new recovery codes and turning it off (without the
  password) need the session's recent confirmation, as Studio's changes
  do (docs/web-member-settings.md, gap 2). Since settings slice S3 (25
  November 2026) a member's export of their data is recorded too, asked
  for (`account.export`) and each download of it
  (`account.export_download`, written before a byte is sent), about the
  account and by it: an archive of everything is what a session someone
  took would want. Deleting one's copies early (`DELETE /me/export`,
  `account.export_delete`, naming the exports) is recorded the same way,
  in the deletion's transaction; it asks for no recent confirmation, since
  it removes only the account's own copy, which can be asked for again.
- **The member's own copy (S3).** "Download your data" (`POST /me/export`,
  docs/web-member-settings.md, "S3 as built") answers the data access
  request without staff: its `audit.json` is this log's rows about the
  account (`subject_account_id`), what `listAudit?subject_account=`
  answers staff. A row the member wrote keeps its address; a row by staff
  names them (their acting profile's id, name and handle) and says the
  action, when, the permission, the reason they gave (and the site's
  reason chosen), `via`, what was read and the item, and nothing else of
  it: never the staff's address, and none of the row's other details,
  which may be about other people (a report's reporter, a change's
  before and after). The export is the member's alone: only the
  account's own sessions download it, through a link that works for ten
  minutes, and no staff route reads it; reading a person's data stays
  behind an elevation, as above. una-rs has no suspension route
  yet; the importer's suspensions are UNA's and its owner changes are
  audited `by: import`.
- **Append-only at the database.** The table keeps no key to `accounts`
  (a record outlives its actor), and a trigger refuses `UPDATE`,
  `TRUNCATE` and the `DELETE` of a row younger than the retention, for
  every role but the tables' owner, who can drop the trigger. Retention
  removes rows only through `audit_prune(batch)`, `SECURITY DEFINER` with
  a fixed `search_path`, so a site may run the application as a role that
  owns nothing, with `INSERT` and `SELECT` on the table, `SELECT` on the
  retention's history and `EXECUTE` on that function alone
  (docs/upgrade.md, with `EXECUTE` taken from `PUBLIC`). The brief's
  "append-only role" is that option; the trigger is what holds by
  default, since una-rs runs migrations and the server as one role.
- **Retention.** `audit.retention_days` (the `audit` settings group, 400 by
  default, 30 to 3650). Since review round 1 the database keeps its
  history (`audit_retention_log`, written by a `SECURITY DEFINER` trigger
  on `settings`), and the retention in force is the longest one set
  within its own number of days (`audit_retention_days()`): a shorter one
  waits until the longer one has passed, so shortening the retention, by
  an owner or by SQL with the application's credential, erases nothing
  recorded before the change; a longer one holds at once. `acl.prune_audit`
  runs daily under `una_kernel::jobs::in_batches` (1,000 a statement, 20
  seconds a run) and reads the primary key's range up to the cutoff, ids
  being time-ordered, so a day with nothing to prune reads nothing; a
  second delivery removes nothing more. The `audit` and `elevation`
  groups are owners' settings, as `studio` is: an operator with the
  settings app can't shorten what records them.
- **What is left of someone who deletes their account.** Accounts and
  profiles are marked deleted and their rows stay, because what others
  read names its author by them, so no foreign key's `ON DELETE` to them
  ever runs: every table says instead what becomes of its rows, in
  `una_testkit::guardrails::PLATFORM_ERASURE`, and `erasure_is_declared`
  fails for a column that refers to one and isn't there. Modules hear
  `identity.profile_deleted`, once a profile, and
  `identity.account_deleted`, once an account, and erase in the
  background, a batch at a time.
  - A deleted profile keeps no words of the person: no about text, no
    handle, and a name that says it was deleted
    (`identity.deleted_profile`, in the site's language when it went),
    which clients show as any author's. Nobody may take its handle, since
    what others wrote still says `@handle`; `retired_handles` keeps a hash
    of it to refuse it by, and not whose it was.
  - The account's agent chats go, with their messages, the logs of their
    runs and the tool calls nobody has decided (`agents.erase_account`). An
    approval someone decided stays, as staff's record: who, when, their
    note, the tool and its input. The run it belongs to stays too, without
    what was asked or answered.
  - Invitations and requests for one that name its confirmed address lose
    it as the account goes, by a trigger, since the address is overwritten
    then; so do the invitation it joined by, the request behind that, and
    the addresses its profiles sent invitations to. One that wasn't
    confirmed may be someone else's, and what names it stays.
  - What it wrote to the site through the contact form while signed in
    goes (`contact.forget_account`), and an email of it still waiting isn't
    sent. What a guest wrote names no account: it goes after 30 days, as
    all of it does (`contact.prune_messages`).
  - Its roles, quotas, preferences, saved views, the tabs added to its
    profiles' pages, bookmarks and the notifications it received go.
  - The audit log keeps its rows about the account until their retention
    ends, and staff's elevations theirs; reports and the messages others
    hold stay, by id.
  - What it paid stays as the site's record, by id: its orders and their
    refunds (with who of the staff made them), its subscriptions with the
    charge last reminded of (`reminded_for`), and the terms its orders gave
    (`role_terms`). None holds a name or an address, and Studio shows the
    buyer's name and handle as `null` from the moment they go. Its
    subscriptions are cancelled at Stripe, and nothing it bought is given to
    it any more. What Stripe keeps of its customers isn't una-rs's to
    erase: a site does that in Stripe's dashboard.
  - A notification's or a payment's email still waiting for it isn't sent,
    and its job goes, with the address the job holds. Other emails that wait
    (a link confirming an address, a role given, an export that is ready) go
    where they were addressed. A job that had failed for good keeps the
    address until dead jobs are pruned (`dead_job_retention_days`, 30 by
    default). A notification being
    written as the profile goes is erased with the others, and none is
    written later, notices of charges included.
  - Accounts and profiles deleted before this are found by
    `erased_at` being unset, and told of again by
    `identity.erase_earlier`, hourly, so each module erases what it keeps
    of them by the same code (docs/upgrade.md).
- **Migrations that lock little.** The foreign key's drop, which locks
  `accounts`, is a file of its own; adding the columns, the role rows'
  backfill (row locks only), the trigger and functions, the `elevations`
  table and the `content.view_any` split are one file each
  (`20261121000370` to `..375`), and the four indexes are built
  concurrently (`..376` to `..379`).
- **Reading it.** `listAudit` takes `action` (one, or a family before the
  first dot), `actor`, `subject_account` or `subject_item` (not both) and
  `since`/`until` (the row's `created_at`), on the same keyset by id: the
  time range is an id range too (`Id::min_at`, ten minutes' margin each way,
  `created_at` deciding), so the primary key's index reads only the range.
  Action, actor and subject each have an index, built concurrently. A
  subject query is itself a lookup of a person or an item and is recorded
  first (`audit.read`, about them, with the filters), so their own data
  access request shows who asked. The guardrails budget it plain, by
  subject and by a time range over seeded rows. Studio's
  Audit log in the web app filters on the server, keeps the filters in the
  address, and narrows to an account or an item from any row about it;
  the Next Studio's audit screen keeps working unchanged, and both pick up
  the new fields' types when the coordinator regenerates the NEO client
  with the merge (this slice may not change `neo/packages/una-rs-client`;
  until then the web app widens `AuditEntry` and `AdminAccount` locally).

### Importing UNA

| UNA | una-rs |
|---|---|
| Level of a person or organization profile | Member role on that profile (A4); 7 and 8 → `moderator` (A1), 9 → `premium`; a site's level → a role of the same name and storage limits (not yet) |
| Level queue (`DateStarts` in the future) | Queued grants |
| System profile | No profile; its level is UNA's 2, the derived `account`, and an assigned one isn't imported (`level_on_account_profile`) |
| Suspended profile (6) | That profile suspended, not the account |
| Operator with Master | `owner` (and the member role `admin`, A1) |
| Operator with other roles | UNA's `operator` is the built-in `operator`; a role a site made is a Studio role of the same name; each holds the Studio permissions its actions name (`use <category>`, `manage roles`, `manage apps`; `use mcp` is counted, `studio_action_unmapped`) |
| Operator flag with no Studio role | No Studio role; counted (`operator_without_studio_role`) |
| A UNA without Studio roles | Every operator `owner`, as it had all of Studio |
| Level matrix | `role_permissions` for actions with an equivalent; the rest listed in the report |

A re-import takes away what UNA took away (`--full`), and a failed level
query fails the import instead of importing no roles. Since A3 the same
holds for Studio roles: the importer writes only the grants it inserted
and remembers them, a role taken away here isn't given back, `--full`
removes what UNA no longer gives except the site's last owner
(`last_owner_kept`), and a role's permissions follow UNA's actions only
while they are what the importer last wrote (or, for `operator`, its
built-in default); a role changed here stays (`studio_role_changed_in_una_rs`).
A role of UNA's role's name that the importer never wrote is the site's:
UNA's holders get it only while it holds no more than UNA's role
(`studio_role_not_ours_not_granted` otherwise). Only an active account
counts as an owner the import may rely on, so UNA moving Master to an
account it locked doesn't take `owner` from the site's last active one.
Without UNA's actions tables nothing a role holds is written. An import
emails nobody; its report counts the owners it gave and took, and the
audit log records each (`by: import`).

## Order of work

Each is a slice with the usual review and verify:

| Slice | What | Size |
|---|---|---|
| A1 | Importer: stop widening (level 8, scoped operators), suspend the profile not the account, fail on query errors, re-import removes; last-admin guard on expiry and the CLI; CLI writes audit rows | 3–4 days |
| A2 | Permissions instead of role names, `is_admin()` bypass removed, the guardrail; behaviour unchanged by defaults (done 21 November) | 1 week |
| A3 | Studio roles, owner, `studio.*` permissions on every admin route, launcher filtered by them, passkey for owner changes (done 21 November; the passkey is a setting until una-rs has passkeys) | 1–1.5 weeks |
| A4 | Member roles on profiles, the `account` role, quotas still per account; importer per profile (done 21 November) | 1 week |
| A5 | Sensitive permissions, elevation, the predicate without its staff clause, reported-item access (done 22 November; profile edit forms and email addresses not yet) | 1–1.5 weeks |
| A6 | Audit in the transaction, moderation and staff actions recorded, append-only role, retention, subject query (done 22 November; the append-only role is an operator's option beside the trigger) | 4–5 days |

A1 is a fix and goes first. A2 and A3 come before the web track's stage 2,
since Studio's sections are gated by `studio.*`. A4 comes before payments,
which grant roles to profiles. A5 and A6 are what GDPR sites need before a
pilot holds real members' data.

## Open questions

- Whether a role a site gives the account itself (`account_roles`), which
  holds on every profile, should stay possible from Studio once profiles'
  roles are shown there, or only from the command line (A4 keeps both).
- Whether suspending a profile (moderation, or the importer's `--full`
  for UNA's level 6) should be refused when its `admin` grant is the
  site's last permanent one, as suspending the account is. A4 only stops
  counting the grant, so the guard never trusts an admin nobody can use;
  `una admin grant-role` recovers a site left without one.

- Decided in A5: `moderator` keeps opening pending and rejected items of
  every module by id by default (`content.view_unpublished`), never in
  lists; the moderation queue lists them.
- Whether an organization profile's member roles can be managed by the
  people who run it, or only by staff.
- Decided in A5: the elevation lasts 15 minutes by default
  (`elevation.minutes`), and its reason is always written, with a choice
  from the site's list as well when the site lists reasons.
- Whether staff seeing accounts' email addresses in Studio's accounts
  screen should be a sensitive read too (A5 left it to `studio.users`, as
  UNA's accounts app shows them).
- Whether staff reading members' orders (`listPaymentOrders`,
  `getPaymentOrder`) should be a sensitive read too, or audited per page:
  PAY3 leaves it to `studio.users`, as UNA's payment apps show them.
- Whether a holder without an open elevation should be told so (`403
  elevation_required`) rather than `404`, which A5 answers so as not to
  confirm that a private thing exists.
- Whether `content.view_unpublished` should be audited too: A5 doesn't,
  since a waiting item is shown to its audience once approved.
- Whether `content.reveal_anonymous` should be sensitive (an elevation,
  each author told recorded, as picks are) or recorded per page: either
  takes it from moderators by default or adds a write to every staff
  page of feeds, posts and search, and a site that gives it to guests
  would lose it (review round 1 left it as it was).
- Whether reading the audit log should be `studio.audit`, owners' by
  default, rather than `studio.extensions`: subject queries are recorded
  since review round 1, plain pages aren't.
