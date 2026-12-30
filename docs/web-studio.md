# Studio in the web app (stage 2b)

Built 21 November 2026 for stage 2 of the web client track, on the frame of
[web-frame.md](web-frame.md). The first batch is Studio's home, Configuration,
Permissions, Roles (member and Studio), Accounts and the Audit log; the
second (22 November, "Second batch" at the end) Languages, Pages and
menus, Modules and Agents. Profile fields came on 5 December, and the
areas since are in "What's where".

The user's rule is that parity means the jobs people can do, not UNA's
screens ([neo-ui-gap-audit.md](neo-ui-gap-audit.md) for the components).
So each group below says which jobs it does, the pattern chosen, what it
does better than UNA's Studio and the Next Studio (`neo/apps/studio`), and,
where the choice matters, alternatives for the user to pick.

## What's where

| Path | What |
|---|---|
| `web/src/studio/studio.tsx` | Studio's standalone OS shell (detached from the user site's top bar and rail): renders `StudioBar` above the full-width app workspace, lazy-loading each app chunk only when the viewer's permissions open it. |
| `web/src/studio/bar.tsx`, `popovers.tsx`, `account-menu.tsx` | Dedicated Studio Top Bar: Studio launcher link + inline app filter (on `/studio`) or Breadcrumb + categorized App Switcher (inside an app), horizontal Dock (`featured + bookmarks | recent`, with sliding active indicator), Studio-scoped `⌘K` search, Studio operational notices, Back to site, Display settings, and Operator account menu. |
| `web/src/studio/areas.ts`, `icons.tsx`, `launcher.ts`, `category-dialog.tsx` | The Studio apps, 7 canonical single-word built-in categories (`Appearance`, `Structure`, `Content`, `Actors`, `System`, `Agents`, `Extensions`), custom Launcher categories and per-Studio-role visibility dialogs, vector app badges, and shared reactive launcher/notices/recent state. |
| `web/src/studio/access.ts` | `holds`, `may(me, route)`, `opens(area)`, `isOwner`: the one place that reads permissions in Studio. |
| `web/src/studio/permissions.gen.ts` | Generated from `openapi.json`: each admin operation and its `x-una-permission`. |
| `web/scripts/studio-permissions.mjs` | Writes that file (`--write`) and, in `npm test`, fails when it and `openapi.json` disagree; it also checks the API client's `UNKEYED` against the routes marked `x-una-secret`. |
| `web/src/studio/home.tsx` | Launcher Home (`/studio`): operational notices ("Waiting for you"), pinned/featured apps, categorized App Library with single-word built-in + custom categories, live search, Customize mode (`setLauncherOrder`, `featureApp`, custom category CRUD + role visibility, drag-and-drop & dropdown app category placement), and dashboard widgets. |
| `web/src/studio/settings.tsx`, `revisions.tsx`, `schema-form.tsx` | Settings (`/studio/settings`): groups, search, schema-driven forms with "Stage as revision", plus the Revisions tab (draft creation, live rehearsal & typed before/after diff, SHA-256 digest-bound atomic publish emitting `config.changed`, discard, and one-click rollback). |
| `web/src/studio/permissions.tsx` | The member permissions grid and its quotas. |
| `web/src/studio/roles.tsx` | Member roles and Studio roles. |
| `web/src/studio/accounts.tsx` | Accounts. |
| `web/src/studio/audit.tsx` | The audit log. |
| `web/src/studio/jobs.tsx`, `workflows.tsx` | Background queue, dead-letter jobs, payload inspection, retry/forget (the question says when a queued job's workflow is cancelled with it), paused kinds, and durable multi-step Workflows tab (step timeline, digest-bound approval review, cancellation). |
| `web/src/studio/fields.tsx`, `field-lists.tsx`, `types.tsx` | Profile fields (People, Organizations), choice lists with drag/keyboard/touch reordering, and zero-DDL Runtime Custom Content Types (`TypeManifest` drafts, digest-bound publishing, slot inspection, enable/disable). |
| `web/src/studio/modules.tsx`, `packs.tsx`, `signals.tsx` | Modules toggle & dependency inspector, declarative App Packs (starter recipes, digest-bound atomic install, enable/disable), and budgeted Declared Signals (`types.item_created` / `config.changed`, per-day execution ceilings). |
| `web/src/studio/agents.tsx`, `oversight.tsx` | Governed Agents (`/studio/agents`): Oversight-first landing view (Global Emergency Stop, daily token & high-severity budgets, digest-bound tool approvals queue with dry-run rehearsal, compiled `enforced` vs `advisory` rules), Agents list (with fixed tool severity badges), and Providers (Anthropic, OpenAI, Scripted). |
| `web/src/studio/moderation.tsx`, `reports.ts` | Moderation: open reports of every type and what a moderator does with them ("Moderation", below). |
| `web/src/studio/categories.tsx`, `content-categories.ts` | Categories: what discussions and posts are sorted into ("Categories", below). |
| `web/src/studio/load.tsx`, `dialogs.tsx` | What the screens share: loading into a signal, a problem in place, the form and delete dialogs, a dialog's text field with its help and its error. |
| `web/src/studio/numbers.ts` | Numbers as people type them (a decimal comma, spaces between thousands); what isn't one is a field error, never NaN, a whole-number field refuses any point or comma (`1.000`, `1,0000`), and in a decimal field a point or a comma before three digits (`1,000`, `10.000`) is refused as ambiguous rather than read as 1 or 10. |
| `web/src/app/studio-openers.gen.ts` | Generated beside `permissions.gen.ts`: what opens Studio at all, for the first load. |
| `web/scripts/test-studio.mjs` | In `npm test`: the number parser, `canOpenStudio`, Moderation's opening, buttons and words, and Categories' tree, moves and merges. |
| `web/src/ui/grid.tsx` | The one new wrapper: a keyboard grid (UI SDK has none). |

`canOpenStudio(me)` (`web/src/app/studio-access.ts`, first load) is "holds
one of what the routes opening Studio's areas name", from a short list the
generator writes from `openapi.json` and `areas.ts`
(`studio-openers.gen.ts`): any `studio.*` permission, A3's Studio roles'
(`studio`, which each of them has, stands for them all there), and the
member permissions those routes accept too: `admin.assign_roles` (Accounts,
the member roles' list, the launcher), `social.moderate` (the launcher),
and `discussions.manage_categories` and `posts.manage_categories`
(Categories). So staff a site gave `admin.assign_roles` through a member role
see Overview, Roles and Accounts, as una-rs answers them and as the Next
Studio shows them; the fallbacks to `admin.manage` and the `admin` role
went with A3. A member permission that opens only routes no area uses yet
(`invites.manage`) opens no Studio until an area uses them: an empty
Studio would be no use to them.

## What shows: the server's own lists

Every admin operation names what opens it in the API document
(`x-una-permission`, [access-model.md](access-model.md), A3), and una-rs
checks exactly that list. The app doesn't keep a list of its own: the
generator writes the document's lists into `permissions.gen.ts`, Studio
asks `may(me, 'listAccounts')`, and `npm test` fails when a route's list
changes in `openapi.json` and the file wasn't regenerated. An area shows
when the viewer holds one of what any of its routes names; a button (New
role, a Studio role's column, the pins) when its own route is open. What
shows is what would be allowed; una-rs still checks every request.

## Home

**Jobs:** see what needs an admin; get to an area; see how the site is
doing.

**Pattern:** one page, three parts, each shown only when its route is
open. *Waiting for you* has the counts of `getStudioNotices` (reports and
items to review, requests for an invitation, jobs that gave up), and says
"Nothing is waiting" rather than showing zeros. *Areas* is the viewer's
areas as tiles with a line about each, in the site's launcher order
(`order`, which the Next Studio's admins arrange); the apps the site
features for every admin come first, marked so, then the viewer's own
pins: a pin on a tile is the launcher's bookmark (`bookmarkApp`,
`unbookmarkApp`). Whom the launcher's route refuses (someone who holds only a
kind's `manage_categories`) gets the tiles they may open in Studio's own
order, with no pins. The
dashboard (`getDashboard`) is people, queues, content, storage and the
server, as figures.

**Better than UNA's and the Next Studio's:** UNA's launcher is a grid of
app icons with no words but the name, arranged by drag and drop, with
counts on two icons; the Next Studio copies it, with a long press to
arrange. Here the tile says what the area is for, the counts are words
("3 reports and items to review") rather than a red badge, and the
dashboard is on the same page, so the first page answers "is anything
wrong?" without a second click. Pins are the same bookmarks the Next
Studio's dock reads, so an admin's pins follow them between the two.

**Alternatives for you to pick:**

- **A. As built:** notices, tiles, dashboard on one page.
- **B. No home of its own:** the rail and a ⌘K palette (web-frame.md,
  navigation option C) replace the tiles; the first page is the dashboard
  with the notices on top. Fewer places to look, but the tiles' one-line
  descriptions are what teaches a new admin what each area is.
- **C. A "today" inbox:** the notices become a list of the actual items
  (the three oldest reports, the failed jobs by kind) with an action on
  each, and the dashboard moves to its own area. Needs list routes the
  notices don't have yet.

Recommended: A now; C once moderation is in the app.

## Configuration

**Jobs:** find a setting; change it; understand what it does; fix what
una-rs refused.

**Pattern:** a list of every group the viewer may change (`listSettings`
lists only those), sorted by name, beside the selected group's form, and
above the list a search over every field's label and help. Typing
"password" lists *Shortest password · Accounts* and the other fields that
say it; choosing one opens its group with focus in the field. Forms are
made from each group's JSON Schema, which is now self-contained (its
`$defs`), so every shape is drawn: booleans as switches, numbers with their
bounds (kept as typed, so a half-written number is said to be one rather
than lost), choices as a select with the catalog's words for each value,
text, lists of text one per line, lists of objects and maps as rows to add
and remove (each row keyed by an id of its own, a map's by its keys, so
typing into a row never draws it again and the focus stays), nested
objects as fieldsets, and anything else as JSON. Every
word is the catalog's: the group `settings.<group>` and its line
`settings.<group>.about`, a field `form.<group>.<field>` and its help
`….help`, a choice `….<value>`, written for all 30 groups an owner is
listed in English and Russian in the crate that declares each group. Save is enabled once
something changed, *Undo changes* puts the stored value back, and the
sticky bar says when there is something unsaved. A save is
`updateSettings`; when una-rs answers `confirmation_required` the frame's
dialog asks for the password and code and the save goes again, the edit
kept. una-rs's field errors show at their fields, in the catalog's words
(`problem.out_of_range`, `problem.invalid_redirect_uri`…), and focus goes
to the first; an error about an item of a list (`clients[0].redirect_uris[1]`)
shows at the list, and one about a list or a map as a whole under its
legend. `settings_field_codes_are_worded` (bin/una's russian tests) fails
for a code a group's `validate` sends without `problem.<code>` words. On a
phone the groups are a select above the form, so the form starts on the
first screen instead of below thirty links. A viewer holding
`studio.appearance` and not `studio.configuration` sees `site` with only
its default language to change and the rest shown but disabled, as una-rs
refuses anything else from them.

**Better than UNA's and the Next Studio's:** UNA files settings under a
tree of categories and types (`Settings > Accounts > …`) with English
labels from its language keys; you have to know where a setting lives. The
Next Studio makes forms from the same schema but labels fields by their
key (`Min password length`), shows the schema's developer description as
help, has no search, and can't draw the groups whose types the API
document lacks. Here the search finds a setting by what it's called and
what it does, in the admin's language.

**Alternatives for you to pick:**

- **A. As built:** groups by name, a search, one group's form at a time.
- **B. Settings grouped by job, not module:** a few pages ("Joining the
  site", "Content rules", "Email", "Security") made of fields from several
  groups, each field still saved with its own group. Closer to how admins
  think, but a page then saves several groups, and a site's own module
  needs to say where its fields go.
- **C. The search as the front door:** the page opens on the search and a
  list of recently changed settings (from the audit log), groups behind a
  "browse" link. Best for a site that's set up; worse for one being set up.

Recommended: A, with B's grouping as the order of the list (a section per
job) when the next modules' groups land.

## Permissions

**Jobs:** see what each role may do; let or stop a role doing something;
set how often; see where the site differs from the defaults.

**Pattern:** one grid (`listPermissions` by `listRoles`): roles as
columns in their order (a suspended account's cells can be pressed only
where a module declares the permission for it, as the contact form's does),
permissions as rows grouped by module, each row's header the permission's
key and its description. A cell is ✓ or –; a cell the site set itself is
filled and outlined, and its name says "set on this site" (`allowed, by
default` otherwise), so overrides stand out and are heard. Pressing a cell
flips the role's hold: as an override (`setGrant`) where the flip differs
from the module's default, by dropping the override (`resetGrant`) where it
doesn't, so overrides exist only where the site really differs; Delete on a
cell puts it back to the default. The grid is the APG grid: one Tab stop,
arrows between cells (mirrored in rtl), Home and End to a row's ends,
Ctrl+Home and Ctrl+End to the grid's; focus stays on the cell after a
change. A cell's name is the permission's words, the role and its state;
the row header has the key too. A permission's name opens its quotas in a
panel after the grid and moves focus (and so the view) to its heading,
with *Back to the grid* to return; for each role holding it: uses and a
period in hours (0 for "in all"), saved as that role's grant with a
quota, and *Back to default*. The numbers are checked first (a whole
number of uses, at least one, as una-rs's `invalid_quota` wants; hours as
typed, a decimal comma too), and una-rs's field errors show at the field.
A filter narrows the rows by key or words.

**Better than UNA's and the Next Studio's:** UNA's permissions builder is
a level at a time (pick a level, see its actions with checkboxes), so
"who may post?" means opening every level. The Next Studio has the grid,
but each cell is a select of Default (yes) / Allow / Deny, three steps per
change, no keyboard grid, and overrides that equal the default pile up.
Here one press does it, a change that makes a cell match its default
leaves no override behind, and the differences from the defaults are what
the eye sees first.

**Alternatives for you to pick:**

- **A. As built:** the whole grid, filterable, quotas below.
- **B. A role at a time, with a "compare" column:** pick a role and see
  its permissions as a list with switches, and another role beside it to
  compare. Easier on a phone (the grid scrolls sideways there), but loses
  "who may do this?" at a glance.
- **C. Only the differences:** the grid opens filtered to overrides, with
  "show all" to see the rest. Good once a site has set things up.

Recommended: A, with C's filter as a toggle ("only what this site
changed").

## Roles

**Jobs:** add a kind of member (a paid level, a team); change its name,
storage and whether it can still be given; remove one nobody holds; make a
Studio role for a part of the team and choose what of Studio it opens.

**Pattern:** two tabs, each shown only when its route is open.

- *Member roles:* a table of the roles in order: title and key, chips for
  built in, given by the account's standing (guest, member…), and can't be
  given; how many hold it; its storage limits. *New role* and *Edit* open a
  dialog (key, title, description, icon, order, start with another role's
  permissions, storage for each holder, can be given). Storage is in
  megabytes as people type them, a decimal comma too (but `1,000`,
  `10.000` or `1.000,5` is refused as ambiguous, since languages write
  thousands with either and fractions with the other, and the field asks
  for `1000` or `1.5`; the order and the files, whole numbers, refuse any
  point or comma); what isn't a number
  is said at its field and nothing is sent (NaN would go out as `null`,
  "no limit"), and una-rs's field errors show at their fields (`storage`
  at all three). *Delete* asks first and says when
  accounts still hold it. una-rs's refusals (`role_in_use`, `role_taken`,
  `role_built_in`) show in the dialog. What a role may do is the
  Permissions grid, which the tab's line says.
- *Studio roles:* the same grid as member permissions, with Studio's nine
  parts as rows (worded `permission.studio.*` in `una-admin`) and the
  Studio roles as columns; a press gives or takes a part
  (`updateStudioRole`) to the role's list as una-rs has it just then (read
  before the change), so two admins' presses don't undo each other's.
  `owner` holds every part and its column can't be changed. *New Studio
  role* chooses its parts in the dialog; *Edit* changes a role's title,
  description and order (owners only for `owner`, as una-rs has it);
  *Delete* asks first.

**Better than UNA's and the Next Studio's:** UNA has member levels and
Studio roles on two pages of two builders with different looks. The Next
Studio has no Studio roles screen at all. Here the two kinds sit side by
side, and Studio roles use the grid people already learned on
Permissions.

**Alternatives for you to pick:**

- **A. As built:** a table and a grid in two tabs.
- **B. A role as a page:** each role opens a page with its words, storage,
  holders (from Accounts) and its permissions. One place for everything
  about a role, but a third way to change permissions besides the grid.

## Accounts

**Jobs:** find someone's account; see what they hold; give or take a
member role or a Studio role, for good or until a date; find who holds a
role.

**Pattern:** a search for a person by name (the people search, two
characters at least) whose choice searches their account by handle; or an
exact email or @handle; or everyone holding a member role or a Studio role
(`listAccounts`), newest first, twenty at a time with *Older accounts*.
Each account is a card: name, handle, email, unconfirmed email, suspended,
"You"; its member roles and Studio roles as chips with × to take one away,
and a select with an optional end (a date and time in the viewer's zone)
to give one. Changes are made in place and the card is read again from
una-rs; the toast names the role by its title. Taking a role from one's
own account asks first, since it may close the screen it is on (an
operator's `operator`); any other account's goes at once. A page of
*Older accounts* that answers after a new search is dropped. The rules about owners are
una-rs's: only another owner gives or takes `owner` (`owners_only`), the
site keeps an owner with no end date (`last_owner`), and a change needs a
recent confirmation, which the dialog asks for; the card shows una-rs's
words beside the account when it refuses, and a viewer who isn't an owner
is told the rule before trying.

**Better than UNA's and the Next Studio's:** UNA's accounts grid finds
people by a text filter and changes levels through a popup per account,
with operators in another app. The Next Studio searches by exact email or
handle only and has no Studio roles. Here a name finds the person, both
kinds of role are on the same card, and the owner rules are shown where
they bite, in una-rs's words.

**Alternatives for you to pick:**

- **A. As built:** cards with chips.
- **B. A table with bulk actions:** select several accounts and give or
  take a role at once (UNA's way). Faster for a cohort (a class, a paid
  tier imported by hand), but una-rs has no bulk route yet, so it would be
  one request per account.
- **C. A person page:** the card becomes a page with the account's
  sessions, profiles, reports and audit entries about them (A6's subject
  query). The natural home for suspension and GDPR requests.

Recommended: A now, C when suspension and the audit subject query land.

## Audit log

**Jobs:** see who changed what, when; check one kind of change; read a
change's details.

**Pattern:** a table, newest first, fifty at a time with *Older entries*
(`listAudit`'s keyset). The route takes no filters yet, so the screen
narrows the rows it has loaded, by the kind of change (the action's first
part: `role`, `studio_role`, `settings`…) and by text in the target or the
details, and says "12 of 50 loaded entries" so nobody takes it for a
search of everything. A row's action opens its details (each field, and
the address); who made it is the account, "You", or the command line or the
importer.

**Better than UNA's and the Next Studio's:** UNA's audit grid searches by
text over its columns, with offset pages; the Next Studio shows raw JSON.
Here details are fields, the viewer's own changes are "You", the command
line and the importer are named, and the filter says what it covers.
Another admin is still their account's id, as in the Next Studio:
`listAudit` doesn't answer names, and reading them would be a route
of its own (below, "Not done").

**Alternatives for you to pick:**

- **A. As built:** a table with a filter over what is loaded.
- **B. Filters on the server:** `listAudit` taking `action`, `account` and
  a date range (and A6's `subject`), so the filter covers everything. A
  server change with its own budget entry; recommended next.

## The server, for this batch

- **Idempotency.** `una_kernel::idempotency` no longer keeps `403
  confirmation_required` and `403 two_factor_required` under their key
  (the answer carries its code as a response extension, `ProblemCode`), so
  the web client now sends a confirmed write again with the **same** key.
  A route whose body or answer carries a secret is marked
  `x-una-secret: true` in its `#[utoipa::path]`; the kernel reads the marks
  from the routes' document when it mounts them, and records nothing of
  such a request: no fingerprint of its body, no answer. Marked:
  `/me/confirm`, the password, email, deletion and two-factor routes, the
  agent providers' create and update (an API key), the webhook key, and a
  group's new invite link (`createInviteLink`, whose answer is the token
  `group_invite_links` keeps only a hash of): eleven in all.
  `writes_carrying_secrets_are_marked` (guardrails) fails for a write whose
  body has a password, a code, an API key or a token, or whose answer has a
  secret, codes or a token, without the mark; the request tokens that are
  high-entropy and stored anyway (joining with an invite link,
  unsubscribing, a push device) are listed with why.
- **The document's order.** utoipa keeps an operation's extensions in a
  hash map, so the operations carrying both `x-una-permission` and
  `x-una-secret` came out in another order on each run of `una openapi`,
  and CI's check that `openapi.json` is current failed most of the time.
  `una_api::openapi` now puts every object's `x-*` keys last in name order;
  `openapi_is_the_same_every_time` makes it eight times and compares. The web client keeps these unkeyed: a key buys nothing
  when nothing is recorded, and an unkeyed write is never sent again by
  itself.
- **Words.** `problem.confirmation_required`, `two_factor_required` and
  `last_admin` are `una-admin`'s; `origin_not_allowed`, `overloaded`,
  `timeout`, `idempotency_in_progress` and the stack's other codes, and the
  field codes, `una-api`'s (with `invalid_length`, `invalid_id`,
  `invalid_name`, `invalid_locale`, `invalid_family` and `invalid_version`,
  which settings groups send), `invalid_redirect_uri` `una-identity`'s,
  `invalid_color` `una-media`'s and `invalid_quota` `una-admin`'s; the
  app's own copies (`web.problem.*`) are gone
  but `network`, `field` and `unknown`. Settings groups and their fields
  are worded in the crates that declare them; `una-media` got a catalog for
  its two groups.
- **Schemas.** Settings groups' schemas are self-contained (`$defs`), as
  block parameters' and forms' already were.

## Sizes

First load JS: **49.9 KB** of the 50 KB gate (49.8 before: the API
client's longer `UNKEYED`; still 49.9 with the openers list after review
round 1); Studio is lazy and not counted. Studio's
chunks, as `budget.mjs` measures (the larger of gzip 6 and brotli 4), each
on its own, without what it shares with others:

| Chunk | KB | Besides Solid and the API client, it loads |
|---|---|---|
| `studio` (the rail, the access map, the areas) | 2.8 | the not-found page |
| `home` | 2.6 | `load` 0.8 |
| `settings` (with the schema form) | 6.1 | `load`, `numbers` 0.3 |
| `permissions` | 3.9 | `grid` 0.8, `load`, `numbers` |
| `roles` | 9.8 | `grid`, Studio's dialogs 1.5, the dialog wrapper 4.1 and UI SDK's tabs and dialog (shared with the confirm dialog), `numbers` |
| `accounts` | 22.1 | Studio's dialogs, the combobox wrapper and UI SDK's combobox, popup and async options (shared with the account menu's chunks) |
| `audit` | 1.9 | `load` |
| Studio's CSS | 2.3 | |

Accounts is the heaviest because of the people search's combobox; an
admin who never opens Accounts never loads it.

## The browser check

`web/scripts/e2e.mjs` signs in an owner (the Studio role, given by `una
admin grant-studio-role`, with two-factor), an editor whose Studio role
holds `studio.content` alone, and staff with no Studio role whose member
role holds `admin.assign_roles`; all through the API on localhost,
passwords random and never printed. Last run, 21 November after review
round 1, Chrome headless, macOS: **114 of 114 passed**
(`web/e2e-results.json`; 103 before the round), the frame's checks adapted
to the new screens (the tabs are Roles', the confirmed write is the site's
name in Configuration, the people search lists the chosen person's
account) and these added:

| Scenario | Check |
|---|---|
| studio-areas | home: notices, a tile for each area, the dashboard; pinning puts an area first and is the launcher bookmark; unpinning puts it back |
| | configuration: every group listed; "password" finds fields across groups; a match opens its group with focus in the field, labelled `form.identity.*`; saving asks to confirm; una-rs's field error shows at its field in `problem.out_of_range`'s words, with focus there; confirmed, the change saves |
| | permissions: a named grid, roles as columns, grouped by module, one Tab stop; arrows, End and Home; Space flips a cell to an override that looks and reads different, focus kept; Delete puts it back; a permission's name opens quotas and a quota saves |
| | member roles: New role in a dialog, shown in the table; Delete asks, then deletes |
| | Studio roles: owner's column holds all nine parts and can't change; a new Studio role with a part chosen, a cell gives another; Delete asks, then deletes |
| | accounts: an email finds that account; Give and × for a member role and for a Studio role; taking the owner's own owner role is refused in `problem.owners_only`'s words beside the account |
| | audit: role, Studio role, permission and settings changes are rows; narrowed to one kind, with the count |
| studio-content | an editor whose Studio role holds `studio.content` sees Overview, Configuration and Modules only; Configuration lists only the content modules' groups; `/studio/permissions` says it isn't open and loads no permissions code |
| reflow | `/studio/permissions` joins the twelve pages: none scrolls sideways at 320 px (a visually hidden table header did, until the tables' scrollers became their containing blocks) |
| *round 1* | configuration: typing two characters into an OAuth client's id and into its addresses keeps the focus and both; una-rs's error about `clients[0].redirect_uris[0]` shows at the addresses and `clients[0].name`'s at the name, in `problem.*` words; on a phone (390 px) the groups are a select and the form starts on the first screen |
| | permissions: a permission's name moves focus and the view to its quotas; a count that is no number is said at its field, focus there, nothing sent |
| | member roles: storage that is no number is said at its field, focus there, nothing sent, and what was typed in the other fields stays; `1,5` in Total MB is 1.5 MB |
| | Studio roles: Edit renames one and keeps its parts (the dialog, now taller than an 800 px window, scrolls inside itself) |
| | accounts: taking a role from one's own account asks first |
| studio-staff | staff holding `admin.assign_roles` and no Studio role see Studio with Overview, Roles and Accounts, and Accounts lists accounts |

Screenshots of each area at 1280 and 390, light, were in
[`web/docs-shots/`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/web/docs-shots), which the
last commit that had them still shows (`studio-<area>-<width>-light.png`,
and `studio-roles-studio-1280-light.png` for the Studio roles grid).

## Not done in this batch

- The other areas: languages, pages and menus, profile fields, modules
  and agents. (Built since, all but profile fields in the second batch.)
- Permissions are worded by their `description`, English from the
  server, except Studio's parts: member permissions have no catalog words
  yet (`permission.<key>` is read when a module adds them).
- The audit log's filter covers only the loaded rows (above), and another
  admin shows as an account id: `listAudit` would answer the actor's
  display name, or a route would read a page's names at once.
- Unsaved settings aren't guarded when leaving the page. (Done in the
  second batch.)
- ~~Arranging the launcher and featuring apps (`setLauncherOrder`, `featureApp`, `unfeatureApp`, for `studio.apps`)~~ — wired into Launcher's **Customize** mode (`home.tsx`, `launcher.ts`).
- Notification defaults (`listNotificationDefaults`,
  `updateNotificationDefaults`, for `studio.extensions`), which the Next
  Studio has under Settings: not a settings group, so not in
  Configuration yet.
- Grants and Studio roles carry no version: two admins changing the same
  member permission cell at once still see the later win (a Studio role's
  parts are read just before each press, above).

## Second batch (22 November 2026)

Languages, Pages and menus, Modules and Agents, built for stage 2b's
second batch, with three follow-ups to the first: Permissions' "only what
this site changed", unsaved changes guarded when leaving, and `una seed`
making the site's first owner.

### What's where, second batch

| Path | What |
|---|---|
| `web/src/studio/languages.tsx`, `languages.css` | Languages: the site's languages and one language's words. |
| `web/src/studio/pages.tsx`, `pages.css` | Pages and menus: the pages, a page's builder, its preview; the menus tab. |
| `web/src/studio/menus.tsx` | The menus and a menu's editor. |
| `web/src/studio/pickers.tsx` | What the layout editors share: a field over a value the screen keeps, who sees something, screens, platforms. |
| `web/src/studio/reorder.tsx` | Moving things: the handle that drags, picks up by keyboard or finger, and says each move. |
| `web/src/studio/modules.tsx` | Modules. |
| `web/src/studio/agents.tsx` | Agents and providers. |
| `web/src/studio/unsaved.ts`, `leave.tsx` | Unsaved changes: editors say they have some, Studio asks before leaving them. |

### Moving things: one handle, three equal ways

A page's blocks, a menu's items and the order of languages are moved by a
handle on each (`reorder.tsx`). With a mouse it drags its item (HTML drag
and drop) onto another, before or after it by which half the pointer is
on, or into a cell's empty end. With the keyboard, Enter or Space picks
the item up (the handle reads as pressed), the arrow keys move it, up and
down among its neighbours and left and right to the cell beside or out of
and into the item above (mirrored in right-to-left text), and Enter, Space
or Escape puts it down. With a finger, a press picks it up and shows the
same moves as buttons (Up, Down, To *Side*, Done). Every move is said in an
assertive live region ("2 of 3 in Main"), focus stays on the handle when
the list draws again, and a move that can't go further says so. The
handle's how-to is its description, read once. The handle is a `span`
with the button role and its keys, not a `button`: Firefox starts no drag
from a `button`.

**Better than UNA's and the Next Studio's:** UNA's builders drag only, with
a mouse; the Next Studio drags blocks and gives Up and Down buttons per
block and per item, two Tab stops each, with no word of where the thing
went. Here one Tab stop per item does all of it, and a screen reader hears
the new place.

**Alternatives for you to pick:** A. as built; B. a "Move to…" menu per
item (pick a cell and a position from a list), the WCAG 2.5.7 minimum,
fewer keys but less direct; C. a pointer-events drag that works on touch
too (long press then drag), which HTML drag and drop doesn't on iOS: more
code, and the buttons already cover phones.

### Languages

**Jobs:** see which languages the site speaks and how much of each is
worded; switch one on when it's ready, off when it isn't; choose the
default; change what a key says, in any language; translate what's left;
give the site's own pages and menus words in each language; hand a whole
language to a translator and take it back; clean up what nothing uses.

**Pattern:** one page, two cards. *The site's languages* lists every
language una-rs knows (`listAdminLanguages`): its own name and tag, chips
for the default, off or offered-but-not-taken, built in and right to left,
a meter of how much is worded (`translated` of `total`) and the plural
forms it has; *Add a language* (tag, name, direction, served now or
not), Switch on or off, Make default, Edit (name, direction),
Delete (not a built-in language, nor the default), and a handle to put the
taken ones in order, saved as soon as one is put down (`orderLanguages`).
The default language is `site.default_locale`, saved with the rest of the
`site` group as Configuration saves it, so a viewer holding
`studio.appearance` alone can choose it here too, as una-rs lets them. A
language's name opens its words below (`/studio/languages/<locale>`).
*Words in …* is every key of that language (`listMessageKeys`, fifty at a
time with *More keys*), found by any part of the key or of what it says
(three hundred milliseconds after typing stops), narrowed by module (with
how many keys each has) or to what's left to translate, what this site
changed, or what is left over. Each key is a card with what the server
ships (the language's own built-in words, else English, and English
beside a translation) and, beside it, what this site says, in a field that
saves on Save and goes back to the built-in words on *Back to built in*
(`setMessageOverride`, `deleteMessageOverride`; an empty field is the
same). A plural (a key whose words have `{…, plural, …}`) says the forms
the language has ("Русский writes a plural in these forms: one, few, many,
other"), which are missing from what was typed, and *Write the plural
forms* writes the language's forms into the plural the key's words have
(what was typed, else the language's built-in words, else English), on
the argument that plural counts: the text around it and its `=N`
branches stay, a form it has keeps its words, one it lacks starts as `…`
(`plurals.ts`). The field shows what is stored whenever nothing is typed
over it, so words an import changed reach a key on screen. Typed words
stay when the search moves on; the card then says how many keys have some
the list doesn't show, with *Show them* to list only those.
*Add a key of the site's own* makes `custom.<name>` with its words. A
left-over message shows Delete. *Export as a file* downloads the
language's messages as one JSON object (`exportMessages`); *Export what's
left to translate* downloads the keys it lacks with the English to
translate (`?missing=true`); *Import a file* sends one back
(`importMessages`): all of it or none, and when una-rs refuses entries the
card lists each key with una-rs's words for why (`problem.invalid_plural`,
`unknown_argument`…); a file over 2 MB (`http.body_limit_bytes` as
shipped) or 5000 entries is refused before it is read, in una-rs's words
(`problem.payload_too_large`, `problem.too_many_entries`). Typed words not
yet saved are guarded when leaving; after Stay, the language select shows
the language on screen again.

**Better than UNA's and the Next Studio's:** UNA's Polyglot is a grid of
keys with a popup per key in one language at a time, and its import takes
a whole module's language file. The Next Studio's languages page is close
to this one (it was the reference for the server's routes) but shows the
key and the site's words without the built-in ones beside them, and its
plural help is its own runtime's forms. Here the default and the override
are side by side, a plural shows the language's own forms as the server
words emails with them, and one page has the list, the words and the
file.

**Alternatives for you to pick:**

- **A. As built:** a list of languages above one language's words.
- **B. A translator's view:** two languages side by side (English and the
  one being translated), each key a row, Tab moving to the next key's
  field, and a "next untranslated" key. Faster for a whole language,
  heavier on a phone.
- **C. Words where they are used:** from any page of the site, Studio's
  owner points at a word and changes it (an "edit words" mode). Best for
  a site's own wording; needs the member app to know each word's key.

Recommended: A, with B as a mode of the words card when translators use
it.

### Pages and menus

**Jobs:** see the site's pages and what each shows; make a page; choose its
layout; add, remove and arrange its blocks; set what each block says,
whom it shows to and where it hides; see the page before saving; open it;
make and arrange the site's menus, one level deep, with where each item
leads and whom it shows to.

**Pattern:** two tabs. *Pages* is a table by path (filterable) with each
page's title, layout and who may open it, and *New page* (path, title,
layout) opens the new page's builder. The builder (`/studio/pages/<id>`)
has the page's path (fixed for the pages every site has), title, the
title's catalog key, who may open it (the site's roles as checkboxes;
none is everyone), its layout as four pictures of their cells (radio
buttons), and the screens its padding and gaps are hidden on. Then the
layout's cells side by side as on the page (stacked on a phone), each with
its blocks in order: a block shows its title (the catalog's words for its
key, else as typed, else its kind's description), its kind and chips for
what is unusual (hidden, for some roles, one platform, hidden on some
screens); its name opens its settings in place: shown or not, title and
key, the line under the title, both icons, whether the page's address
can change it (a block that reads data: its settings become defaults that
`?sort=recent` and the like replace for that visit, never what the path
gives; the discussions tabs' lists have it on), who sees it, the platforms
(one at least: the last can't be unchecked, as una-rs reads none as
both, and Shown switches a block off),
the screens it is hidden on, its frame (as its kind draws it, or title,
card and padding chosen, each also per screen), a list's view and the
page its header links to, and its parameters as a form made from the
kind's JSON Schema, the same as Configuration's. *Add a block* chooses a
kind (grouped by module) and a cell. *Preview* sends the page as it is
being edited to `previewPage`, as yourself or a guest, on the web or the
app, at a path that fills its `{name}` segments, and lists each cell's
blocks as una-rs resolves them (how many items, or why one failed).
*Open the page* opens the saved page in a new tab (a page whose path has
`{name}` segments has no one address, so none). Save sends the whole
page (`updatePage`); una-rs's errors open the block they name and show at
the field (`blocks[2].params.limit`). A parameter its form refuses
(`abc` for a number) holds the save while its block is open; closing or
removing the block, or opening another (by its toggle, by Add, or by a
refusal naming it), lets go of it with what was typed, and a held one no
field on screen shows (its block moved to another cell, which draws the
form again) is let go by Save, which sends the parameters shown. *Menus* lists each menu with how
many items it has and *New menu* (a name; made by its first save). A
menu's editor (`/studio/pages/menu/<name>`) has its items in order with one
level under each, moved by the same handle (right goes under the item
above, left comes back out); an item has its label and key, icon, where
it leads (a page of this site, another site, an action of the app, words,
the copyright line, the UNA logo), who sees it, platforms, screens it is
hidden on, and whether it shows. Unsaved changes are guarded when
leaving, and *Undo changes* puts back what is saved.

**A list of rows in its frame.** Discussions, and a feed in its list view,
hold together in every frame a block may have (`blocks/blocks.css`,
`--rows-*`). The title always starts where the rows' pictures do.

| Card | Padding | The rows |
| --- | --- | --- |
| on | off, or no frame chosen | edge to edge, a line between them |
| on | on | inset, a rounded fill for the one hovered, no lines |
| off | on | inset as a card would, a rounded fill, no lines |
| off | off | flush with the column, the fill reaching 8 px past it, no lines; beside another column the fill stops at its own column's edge and the rows sit 8 px inside it |

A row with a rounded fill is spaced as a menu's rows are, so it reads as the
categories beside it do: 6 px over and under what is in it and 4 px to the
next row (4 and 2 compact), from the menu's own tokens (`--menu-row-py`,
`--menu-gap`). Rows with lines between them keep 12 px (6 compact).

On a page whose own padding is hidden, a fill stops at the screen's edge.
Between two columns there is always the page's whole gap (16 px), whatever
frames their blocks have (`scripts/e2e-columns.mjs`).
Categories beside the discussions come as a padded card with no title. Where
the page is one column (960 px and narrower) every categories block is a row
of capsules and nothing else: no card and no title, whatever its frame says.
Cards (a list's view) on a card are always inset from its edges. A side
column's block is a card unless its frame has none. Other blocks draw
Card and Title, and not yet Padding. `scripts/e2e-frames.mjs` holds it,
on every pull request that touches the app (`E2E_ONLY=frames` alone).

The navigation slice adds a `navigation` settings group; it shows up in
Configuration by itself, so nothing here is built for it.

**Better than UNA's and the Next Studio's:** UNA's page builder drags
blocks between cells with a mouse and edits each in a popup of tabs;
menus are a separate builder of the same kind. The Next Studio has a list
of blocks per cell with Up and Down buttons and an iframe preview of the
saved page (`studio-preview`), and its menus page edits items as rows of
fields. Here the cells sit as they will on the page, a block opens in
place, one handle moves blocks within and across cells by mouse, keyboard
or finger, the preview is of the unsaved draft as una-rs itself resolves
it, and a page's and an item's audience are the site's roles to tick
rather than keys to type.

**Alternatives for you to pick:**

- **A. As built:** cells as boxes, blocks open in place, a resolved
  outline as the preview.
- **B. A live canvas:** the page drawn as the member app draws it (stage 3
  and 4's blocks), with blocks selected on the page and their settings in
  a side panel. Truest to what members see; waits for the blocks to be
  drawn by the web app.
- **C. Menus beside the page:** a menu edited from the menu block that
  shows it, in the page's builder, rather than in a tab of its own. Fewer
  places, but a menu used on several pages (the bar's) has no one page.

Recommended: A now, B once the web app draws blocks (stage 3 and 4).

### Modules

**Jobs:** see what the site is built with and what is on; switch an
optional module on or off; find a module's settings, blocks, permissions
and words.

**Pattern:** a card per module (`listModules`), core first: its name in
the catalog's words (`web.studio.module.<name>`) and key, version, chips
for core and on or off, what it needs and what needs it, and, from the
routes the viewer may call, its settings groups as links into
Configuration (`listSettings` says which module declares each), how many
kinds of block it brings (`listBlockTypes`), how many permissions
(`listPermissions`, a link to the grid) and how many message keys
(`listMessageKeyModules`, a link to Languages). A filter by name and
"only what's off". With `studio.apps`, *Switch … off* or *on* (`setModule`);
a module others need, or one whose own needs are off, says so and holds
its switch rather than letting una-rs refuse (`required_by`,
`missing_dependency`, worded in `una-admin` when it does).

**Better than UNA's and the Next Studio's:** UNA's module manager installs
and uninstalls packages, which una-rs doesn't (modules are built in). The
Next Studio lists modules with a switch and a link to an app per module.
Here each module says what it brings to the site and where to change it,
and why its switch is held before anyone presses it.

**Alternatives for you to pick:** A. as built; B. each module as a page
of its own with its settings, blocks, permissions and words in tabs (the
Next Studio's "app" per module): one place per module, a second way to
the same settings.

### Agents

**Jobs:** connect a model provider; make an agent and say what it does,
what sets it off and what it may use; switch it on; run it now; see what
it did; give a webhook caller its key.

**Pattern:** two tabs. *Agents* is a card per agent: on or off, what sets
it off (people chatting, an event, a schedule, its webhook), its provider,
when it last ran, and *Edit*, *Run now* (with what it should hear),
*Runs* (ten at a time, newest first: status, when, tokens, what it said or
why it failed), and for a webhook agent *Issue a webhook key*: asked
first when one exists (the old one stops working), then shown once in a
dialog with the address to call and *Copy*; nothing keeps it after the
dialog closes. The dialog for an agent has its words, provider,
instructions, trigger with its event or schedule (cron, seconds first),
tools (`listAgentTools`, with their descriptions), who may chat with it
(the site's roles), its limits, and on or off (new agents start off).
*Providers* is a table: name, service, model and effort, whether a key is
stored, how many agents use it; a provider's dialog has a password field
for the key that is emptied as soon as it is sent, "leave empty to keep
it" and *Remove the stored key* when one is stored. Deleting a provider in
use says how many agents use it, and una-rs refuses it
(`provider_in_use`). The provider writes and the webhook key are marked
`x-una-secret`, so the client sends them without an Idempotency-Key and
never again by itself (`UNKEYED`), and the browser check sees that.

Approving a call in *Oversight* runs it once, before the answer: a second
decision is refused (`approval_not_pending`) while it shows *Running*. A
tool that uses the admin API runs with the permissions of whoever approved
it, who must hold the one it needs (`studio.structure` for content types,
`studio.apps` for packs), and what it changes is recorded as theirs; the
decision's own audit row names the agent that asked. A post, a comment or a
reaction stays the agent's. When the tool fails, the notice and the row say
why (`run_error`).

**Better than UNA's and the Next Studio's:** UNA's AI app keeps keys in
plain settings fields and shows them again. The Next Studio has the same
routes on one long page. Here the key is never shown again after it is
typed, the webhook key is shown once with how to use it, and an agent's
runs are beside it.

**Alternatives for you to pick:** A. as built; B. an agent as a page with
a test chat beside its instructions (try it as you write it), which needs
the chat routes in Studio.

### Follow-ups to the first batch

- **Permissions:** a switch "Only what this site changed" narrows the
  grid to the permissions the site set for some role (the first batch's
  recommended C as a toggle).
- **Unsaved changes:** Configuration's groups, a page's builder, a menu's
  editor and a language's words say when they have unsaved changes
  (`useUnsaved`), and Studio asks before a navigation in the app takes
  them away (a link, another group, Back): *Stay*, the default, or *Leave
  without saving*. Closing or reloading the tab asks too, in the
  browser's own words (`beforeunload`). The in-app guard is the router's
  own slot for one, installed by Studio's chunk, so the first load pays
  nothing for it (the router's `useBeforeLeave` would have put its
  machinery in the first load's chunk, which has 0.1 KB to spare).
  What counts as saved is what was sent, taken before the request: an
  edit made while a save is on its way stays unsaved and guarded (a
  page's builder takes una-rs's answer as its draft only when nothing
  changed since; its blocks keep the keys they were sent under, so the
  open block's card isn't drawn again and keeps the focus). The keys go
  to the answer's blocks by cell and the place in it (`block-keys.ts`),
  as una-rs answers the blocks by cell and not in the order sent: matched
  by the place in the whole list, a block added to `main` on a page with
  a side cell swapped keys with the side block, and the next edit went to
  that one (round 4). Configuration's form does the same since round 4:
  it is drawn once for a group and takes its own save's answer, where it
  was drawn again for every stored value and so dropped what was typed
  while the save was on its way; its fields are drawn again only when
  nothing was typed since and una-rs stored something other than what was
  sent. Making the editor read-only while it saves was the other way; it
  would stop the typing rather than keep it.
- **Overview** keeps pattern A; the four areas' tiles lose their
  "placeholder" chip.

### The server, for the second batch

- **`una seed` makes the site's first owner.** After a run finishes, the
  first seeded person (`seed1@example.test`) is given the Studio role
  `owner` when the site has no active owner, recorded in the audit log as
  the command line's (`studio_role.grant`, `"seed": true`) and told to the
  owners as `grant-studio-role` does; a site that has an owner keeps its
  owners. So a freshly seeded site opens Studio. A database seeded before
  this gets its owner when `una seed` runs again. Seeding is for
  development sites only: seed1's password is every seeded account's,
  and `studio.require_two_factor` (on by default) asks for a second
  factor that whoever signs in can turn on themselves, so the command
  says on stderr, naming the account, that it made an owner. Tested in
  `bin/una/tests/seed.rs`, with the owners' mail.
- **Words for problems the new screens meet:** `una-layout`'s field codes
  (`reserved_uri`, `unknown_cell`, `invalid_roles`, `invalid_icon`,
  `invalid_path`, `unknown_kind`, `invalid_params`, `invalid_target`,
  `invalid_key`) and conflicts (`uri_taken`, `system_page`,
  `system_page_path`); `una-admin`'s message codes (`unknown_key`,
  `invalid_characters`, `invalid_placeholder`, `invalid_plural`,
  `unknown_argument`, `too_many_entries`) and module conflicts
  (`core_module`, `required_by`, `missing_dependency`); the agents
  module's (`invalid_event`, `invalid_schedule`, `unknown_tool`,
  `unknown_provider`, `unknown_role`, `invalid_url`, `invalid_model`,
  `invalid_effort`); English and Russian.
- **No new routes.** Every job above uses routes una-rs had. One gap is a
  question rather than a route (below).

### Sizes, second batch

First load JS still **49.9 KB** (51 077 bytes of 51 200; the guard's
router context export is 15 bytes). Each new chunk on its own, as
`budget.mjs` measures:

| Chunk | KB | Besides Solid and the API client, it loads |
|---|---|---|
| `languages` | 7.5 | `reorder` 1.3, Studio's dialogs 1.1 with the dialog wrapper 4.1, `load`; CSS 0.8 |
| `pages` (with the menus and the pickers) | 13.0 | `reorder`, the schema form 4.0, the tabs 5.7, Studio's dialogs, `load`; CSS 0.9 |
| `modules` | 2.4 | `load` |
| `agents` | 6.3 | the tabs, Studio's dialogs and the dialog wrapper, `numbers`, `load` |
| `leave` | 0.4 | the dialog wrapper, only when it asks |
| `studio` (the rail, now with the guard) | 3.4 | |

### The browser check, second batch

`web/scripts/e2e.mjs` adds a page editor whose Studio role holds
`studio.structure` alone, and these scenarios (`studio-batch2`,
`studio-structure`), all through the browser against `una serve` on a
fresh database:

| Scenario | Check |
|---|---|
| studio-batch2 | languages: every language listed with one's words below; a search finds `menu.sign_in` with its built-in words beside the site's; typed words are guarded (a rail link asks, Stay keeps them; `beforeunload` is cancelled); Save stores them, *Back to built in* removes them; a Russian plural says one, few, many, other; a file imported stores its words and says how many; a language picked up by keyboard and moved up is saved in its new place, focus on its handle |
| | pages: *New page* opens its builder; two blocks added; the second picked up by keyboard moves above the first, focus kept and the move said; dragged back below with HTML drag and drop; *Preview* resolves the unsaved page; Save stores the blocks in the order shown; the page links to itself; Delete asks, then deletes it |
| | menus: a new menu, two items; the second moved right by keyboard goes under the first, and Save stores it so; Delete asks, then deletes it |
| | modules: every module listed, `identity` with its settings groups linking into Configuration; an optional module switched off and on; one others need says why and holds its switch |
| | agents: a provider made with a key, listed as stored, its POST sent without an Idempotency-Key; a webhook agent made, its key issued, shown once (64 characters) with the address, gone from the page once closed; the agent and the provider deleted after the question |
| | permissions: "only what this site changed" lists exactly the permissions with an override |
| | configuration: an unsaved change asks before another group, and *Leave without saving* goes there |
| | review, round 1: *Write the plural forms* gives Russian's four forms and `=0` on `count`; typed words the search no longer lists are said and *Show them* lists them; a key on screen shows the words an import gave it; Stay after picking another language puts the select back; a dropped draft leaves nothing unsaved; a block whose number holds `abc`, removed, doesn't hold the save; Back with an unsaved builder asks and Stay keeps it; once a page and a menu are saved, leaving (in the app, the tab, a new page load) asks nothing; at 390 px an open, picked-up block and a menu item's fields fit |
| | review, round 3: with its PUT held (CDP's Fetch domain), words typed in a word's box, a page's title and the open block's title, and a menu item's label stay on screen, unsaved and guarded by `beforeunload`, the block's title keeping the focus; una-rs has what was sent, and the next Save stores the rest |
| | review, round 4: on a page with a side cell, a block added to `main` and saved keeps its panel open (its key, its cell), and what is typed in it next is stored as its title, the side block as it was; with Configuration's PUT held, what is typed in the site's name stays in the field, focused and unsaved, `beforeunload` is cancelled, una-rs has what was sent, and the next Save stores the rest |
| studio-structure | a page editor sees Overview, Pages and menus, Profile fields and Modules; in a page's builder "who may open it" is typed role keys (`listRoles` isn't theirs); Languages and Agents say they aren't open and load none of their code, and una-rs answers their token 403 `permission_denied` on Languages and Agents and 200 on pages and menus; a plain member at `/studio/pages` is told Studio isn't open to them and loads no Studio code |

The run also answers the browser's "leave this page?" when a navigation
the script makes leaves an unsaved form (the confirm dialog's screenshots
do), where it used to wait for an answer nobody gave. Its setup confirms
the test accounts' emails by giving and taking `premium` with
`--verify-email`: since A4, `member` follows from an account's state and
`una admin grant-role … member` is refused, which had stopped the check
before its first scenario.

Screenshots at 1280 and 390, light, were in
[`web/docs-shots/`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/web/docs-shots):
`studio-languages-*`, `studio-pages-*`, `studio-page-builder-*`,
`studio-page-block-390-light` (a block open and picked up),
`studio-menu-*` (a menu's editor), `studio-menus-390-light`,
`studio-modules-*`, `studio-agents-*`.

### Not done in the second batch

- Profile fields. (Built on 5 December.)
- Block kinds are named by their `description`, English from the server,
  and their parameters by their names: block types have no catalog words
  yet (`form.block.<kind>.<param>` is read when a module adds them).
- A block's `rounded_on` and `description_key` are kept as stored but not
  edited.
- Export is checked by hand, not by the browser check (a download).
- At 390 px the words card's heading and its search each take a line of
  their own, with the module and show selects sharing the next; a phone
  layout of its own (filters behind one button) is an alternative.
- Not built from the Next Studio's jobs here: a preview of an item page
  (`/posts/{id}`) filling `{id}` with the newest item (the path is typed
  in the preview's field), and a page of each module's own with its
  settings forms (alternative B under Modules; Configuration has them
  today).
- Dragging is checked in Chrome only, with synthetic drag events. The
  handle is a `span` with the button role rather than a `button`, since
  Firefox starts no drag from a `button`; not yet tried in Firefox or
  Safari by hand.
- Last run, 22 November, Chrome headless, macOS: **145 of 145 passed**
  (`web/e2e-results.json`; 114 in the first batch). Two earlier runs on
  the loaded machine each missed one wait (a quota's save, a sign-in's
  code field); the first is now waited for by what the row says, the
  second given ten seconds, and neither failed alone.
- Questions for you: a page editor holding `studio.structure` alone can't
  list the site's roles (`listRoles` asks for `studio.configuration`,
  `studio.users` or `admin.assign_roles`), so their "who sees it" is role
  keys typed rather than ticked; `listRoles` could accept
  `studio.structure` too.

## Moderation (23 November 2026)

The reports' queue, built with reports of everything people write
(docs/api-shared.md, "Reports"). `web/src/studio/moderation.tsx`, a lazy
chunk of its own; its rules in `reports.ts`, run by `test-studio.mjs`.

- **Who sees it.** Moderators: the area opens by `social.moderate`, a member
  permission no Studio role holds (`Area.holds`, which `access.ts` reads and
  `studio-permissions.mjs` adds to what opens Studio), not by a route's
  `x-una-permission`, since the guardrails want every route naming one to be
  a part of Studio's. An owner sees it as an admin holds `social.moderate`.
- **What it shows.** `listOpenReports`, 25 a page by its cursor, oldest
  first, of every type or of one (a select: items and comments, people and
  organizations, groups, messages). Each card: the subject's kind, the
  reason, how many open reports it has and when; its title or name, its
  words, its author and a link to its page, as una-rs sends them; "Deleted
  since it was reported" for one gone; for a message whose words una-rs
  withholds (`sealed_by`), that they are its conversation's and need an
  elevation of `messages.moderate`, which the web app has no screen to open
  yet; who reported it and their note.
- **What it does.** The report's `actions`, as buttons: Dismiss, Hide
  (`reject`) and Delete, which asks first with focus on Cancel. una-rs
  closes every open report of the subject and records it; the list is asked
  for again after, and a toast says what was done.
- **Not done.** Opening an elevation from the screen (a message's words),
  the subject's pictures, and the live `queue.moderation` topic: the web
  app has no socket yet, so the list is as it was opened, asked again after
  each press.

## Categories (29 December 2026)

What discussions and posts are sorted into.
`web/src/studio/categories.tsx`, a lazy chunk of its own; its rules in
`content-categories.ts`, run by `test-studio.mjs`.

**Jobs:** add a category; put them in the order people should meet them;
keep one for some roles; take one away without losing what is in it.

**Pattern:** an app under Content with a tab for each kind, a table in the
order members see, and a dialog to add or edit.

- **Who sees it.** Each tab opens by its own list's route
  (`listAdminDiscussionCategories`, `listAdminPostCategories`):
  `studio.content`, or the kind's own permission, which a site may give to a
  member role. A kind whose module is off says so in its tab.
- **What it lists.** Every category, those limited to roles the viewer
  doesn't have too, with its place and its roles. The members' lists leave
  the first out and don't say the second, so an edit made from them moved a
  post's category to the front and couldn't reach a limited one. The admin
  lists have names and settings, never the discussions inside. "Seen by"
  counts the categories above it: una-rs asks for every one of them.
- **Moving** is the one handle ("Moving things", above), among the
  categories with the same parent; Inside, in the dialog, takes it to
  another. A move writes the positions it must and no more. una-rs has no
  route that writes them together, so each is a request: the list is asked
  for again after, and says where they stand if one failed.
- **An edit** asks for the list again and changes only what was changed in
  the dialog, so a limit another admin put on it meanwhile stays.
- **Limiting** a discussions' category ticks the site's roles. None ticked
  is refused here: una-rs reads an empty list as nobody, staff included. One
  stored so already is shown as seen by no one, and may stay so.
- **Deleting** one with categories inside says to see to those first. One
  with discussions in it asks which category they go to; a post's category
  leaves its posts without one.
- **No transition of its own.** A row that moved is drawn in its place at
  once, as in the other lists the handle moves (web-transitions.md, "Lists").

**Better than UNA's and the Next Studio's:** in UNA the discussions'
categories are a values list in Studio's forms (their names and order),
while each one's icon and who sees it are on the module's own page; the Next
Studio asks for a position number and role keys to type. Here one screen has
all of it, the order is the order on the page, and roles and icons are
picked.

**Alternatives:** a tab in each module's settings (the job is content work,
and those pages need `studio.configuration`), or a panel in Pages and menus
(they are not navigation). The owner chose an app of its own.

**Not done.** Limits and nesting for posts' categories, which una-rs doesn't
have, and moving a category by dragging it into another.

## Payments (24 December 2026)

Two parts, by who may do them (docs/payments.md, "The pages"):

- **Roles > Prices** (`studio/prices.tsx`, `studio.configuration`): what
  members pay for a role. The dialog says back the price as members will see
  it while it is typed. On a site without a payment provider the prices are
  kept, and a note says that nothing is on sale.
- **Payments** (`studio/payments.tsx`, `studio.users`): every order, by
  status and buyer, and one order with its refunds. Refund asks for all that
  is left or a part, and who you are. While the provider hasn't answered, the
  order offers only to finish that refund. An order that failed says why:
  its checkout never opened, or the payment was refused.

Neither moves with a transition of its own: the area's links do, as every
Studio route.
