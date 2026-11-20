# UNA: tightening operators, Studio roles and private-data access

A brief for work in the UNA repository. It is self-contained and written in
UNA's terms; hand it to a UNA session as it is. Every change keeps existing
networks working after an upgrade: new behaviour is either a fix nobody
relies on or behind a setting whose upgrade default is today's behaviour.

## Why

Sites under GDPR need two things UNA doesn't give today: no account that
passes every guard without a record, and a log of who opened someone
else's private data and why. Along the way, Studio roles have gaps that let
a scoped operator do more than their role says.

Read before starting (verify each point; this was read, not run):

- `inc/classes/BxDolPrivacy.php` around `_check` (about line 1006): any
  operator (`isAdmin()`) passes privacy, except `BX_DOL_PG_HIDDEN`.
- `modules/base/general/classes/BxBaseModGeneralModule.php`,
  `_serviceCheckAllowedViewForProfile` (about 3916-3950): holders of a
  module's `edit any entry` skip its view and privacy checks.
- `inc/utils.inc.php`, `bx_audit` (about 2442-2484): writes only when the
  actor profile's level is in `sys_audit_acl_levels`; operators acting with
  any other level, or as their system profile, aren't recorded.
- `studio/classes/BxDolStudioRolesUtils.php`, `isActionAllowed`: an action
  name not in `sys_std_roles_actions` is allowed.
- `modules/boonex/accounts/classes/BxAccntModule.php`,
  `checkAllowedUnmakeOperator` and `checkAllowedSetOperatorRole`: any
  operator whose role has `manage roles` can unmake another operator,
  Master included; a site role can be given `manage roles`.
- `studio/ajax.php` and the Studio grid and form handlers: check
  `isAdmin()`; the per-category role check is in page rendering
  (`BxBaseStudioWidget::getPageCode`, the launcher and menus).

## Changes, safest first

### 1. Protect the Master

- Refuse to unmake, re-role, lock, suspend or delete an account that is the
  last holder of Master. Return the same access-denied message the grid
  uses.
- Let a Master grant Master to another account after re-entering their
  password, so a site can be handed over, and let a Master give it up only
  while another Master exists. Today `setOperatorRole` refuses Master
  outright; keep refusing it to everyone who isn't a Master.
- Audit both (`_sys_audit_action_account_master_granted`, `..._revoked`).

No schema change; installs keep exactly one Master until someone grants a
second.

### 2. Studio role checks that fail closed and hold on the server

- `isActionAllowed`: an unknown action name is allowed for Master only.
- An upgrade step creates the `use <type>` action for every widget type in
  `sys_std_widgets` that lacks one and grants it to every existing role, so
  every operator keeps seeing what they see today.
- Add one helper, for example `bx_studio_check_action('use content')`, and
  call it at the entry of each Studio widget's grid, form and AJAX handler,
  not only where the page is rendered. A module's own Studio pages call it
  with their widget's type. Write a test or a script that lists Studio
  handlers without it.

### 3. Audit operators and level changes

- `bx_audit` also records an action when the acting account is an operator,
  whatever the profile's level. New setting `sys_audit_operators`, default
  on; it only matters where auditing is enabled.
- Record what returns early today: assigning Standard and
  `unsetMembership`.
- Record Studio role changes with the role names, not only "changed to
  operator".

### 4. Record privileged reads of private data

When an item is shown only because of a bypass, write an audit row
`_sys_audit_action_view_private` with the viewer, the item, its owner and
the bypass that let it through:

- the operator branch of `BxDolPrivacy::_check`;
- the `edit any entry` branch of `_serviceCheckAllowedViewForProfile`;
- a moderator or administrator opening a conversation they aren't in, where
  a messenger allows it.

Write one row per viewer, item and session, so a page that checks an item
several times leaves one record. New setting `sys_audit_private_access`,
default on, effective where auditing is enabled. The rows are personal
data: they follow `sys_audit_days_before_expire` like every audit row.

### 5. Let a site turn the bypasses off

Two settings, both defaulting to today's behaviour on upgrade:

- `sys_privacy_operator_bypass` (default `on`). When off, operators pass
  privacy only if their acting profile's level holds a new system ACL
  action `view private content`, and each pass is recorded as in 4.
- `sys_privacy_edit_any_bypass` (default `on`). When off, `edit any entry`
  no longer implies seeing a private entry; viewing it needs
  `view private content` too. Editing and deleting keep working on items
  the viewer can see, and from administration grids.

Seed `view private content` to no level, and say so in its description: a
site that turns the bypasses off decides who gets it.

### 6. Treat the Studio categories as a contract

The seven categories (appearance, structure, content, users,
configuration, extensions, integrations) with `manage roles` and
`manage apps` are what roles are built from. Document them as stable names;
a module that adds a widget type adds its `use <type>` action in the same
install script.

## Not to change

- **The system profile and level 2.** They work and many paths depend on
  them.
- **`DisabledForLevels` and `Countable`.** `checkAction` ignores them, but
  they act as hints to the permissions editor; enforcing them now could deny
  actions sites rely on.
- **Levels per profile.** That is right and stays.

## Done when

- Each change has a test or a reproducible manual check, including the
  denied paths: a scoped operator calling another category's handler, an
  operator unmaking the last Master, an operator opening a private post
  with the bypass off.
- An upgrade from the current release leaves an existing network behaving
  as before, with the new settings at their compatible defaults.
- The settings are worded in the Studio language keys like their
  neighbours.
