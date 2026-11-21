# Studio in the web app (stage 2b, first batch)

Built 21 November 2026 for stage 2 of the web client track
([review.md](review.md), "Web client track"), on the frame of
[web-frame.md](web-frame.md). This batch is Studio's home, Configuration,
Permissions, Roles (member and Studio), Accounts and the Audit log; the
other areas (languages, pages and menus, profile fields, modules, agents)
are still placeholders that list their routes.

The user's rule is that parity means the jobs people can do, not UNA's
screens ([neo-ui-gap-audit.md](neo-ui-gap-audit.md) for the components).
So each group below says which jobs it does, the pattern chosen, what it
does better than UNA's Studio and the Next Studio (`neo/apps/studio`), and,
where the choice matters, alternatives for the user to pick.

## What's where

| Path | What |
|---|---|
| `web/src/studio/studio.tsx` | The rail and the area: only the areas the viewer's Studio permissions open; an area they can't open says so and loads nothing. Each area is a lazy chunk. |
| `web/src/studio/areas.ts` | The areas, each with the route whose permissions open it (`opens`) and its launcher id (`app`, shared with the Next Studio's apps). |
| `web/src/studio/access.ts` | `holds`, `may(me, route)`, `opens(area)`, `isOwner`: the one place that reads permissions in Studio. |
| `web/src/studio/permissions.gen.ts` | Generated from `openapi.json`: each admin operation and its `x-una-permission`. |
| `web/scripts/studio-permissions.mjs` | Writes that file (`--write`) and, in `npm test`, fails when it and `openapi.json` disagree; it also checks the API client's `UNKEYED` against the routes marked `x-una-secret`. |
| `web/src/studio/home.tsx` | Home: notices, the areas with pins, the dashboard. |
| `web/src/studio/settings.tsx`, `schema-form.tsx` | Configuration: groups, search, forms made from schemas. |
| `web/src/studio/permissions.tsx` | The member permissions grid and its quotas. |
| `web/src/studio/roles.tsx` | Member roles and Studio roles. |
| `web/src/studio/accounts.tsx` | Accounts. |
| `web/src/studio/audit.tsx` | The audit log. |
| `web/src/studio/load.tsx`, `dialogs.tsx` | What the screens share: loading into a signal, a problem in place, the form and delete dialogs, a dialog's text field with its help and its error. |
| `web/src/studio/numbers.ts` | Numbers as people type them (a decimal comma, spaces between thousands); what isn't one is a field error, never NaN, a whole-number field refuses any point or comma (`1.000`, `1,0000`), and in a decimal field a point or a comma before three digits (`1,000`, `10.000`) is refused as ambiguous rather than read as 1 or 10. |
| `web/src/app/studio-openers.gen.ts` | Generated beside `permissions.gen.ts`: what opens Studio at all, for the first load. |
| `web/scripts/test-studio.mjs` | In `npm test`: the number parser and `canOpenStudio`. |
| `web/src/ui/grid.tsx` | The one new wrapper: a keyboard grid (UI SDK has none). |

`canOpenStudio(me)` (`web/src/app/studio-access.ts`, first load) is "holds
one of what the routes opening Studio's areas name", from a ten-entry list
the generator writes from `openapi.json` and `areas.ts`
(`studio-openers.gen.ts`): any `studio.*` permission, A3's Studio roles',
and the member permissions those routes accept too, `admin.assign_roles`
(Accounts, the member roles' list, the launcher) and `social.moderate` (the
launcher). So staff a site gave `admin.assign_roles` through a member role
see Overview, Roles and Accounts, as una-rs answers them and as the Next
Studio shows them; the fallbacks to `admin.manage` and the `admin` role
went with A3. A member permission that opens only routes no area uses yet
(`posts.manage_categories`, `invites.manage`) opens no Studio until an
area uses them: an empty Studio would be no use to them.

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
`unbookmarkApp`). The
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
columns in their order (suspended accounts hold nothing, so no column),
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
| | permissions: a named grid, roles as columns but suspended, grouped by module, one Tab stop; arrows, End and Home; Space flips a cell to an override that looks and reads different, focus kept; Delete puts it back; a permission's name opens quotas and a quota saves |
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

Screenshots of each area at 1280 and 390, light, are in
[`web/docs-shots/`](../web/docs-shots/) (`studio-<area>-<width>-light.png`,
and `studio-roles-studio-1280-light.png` for the Studio roles grid).

## Not done in this batch

- The other areas (languages, pages and menus, profile fields, modules,
  agents) are placeholders.
- Permissions are worded by their `description`, English from the
  server, except Studio's parts: member permissions have no catalog words
  yet (`permission.<key>` is read when a module adds them).
- The audit log's filter covers only the loaded rows (above), and another
  admin shows as an account id: `listAudit` would answer the actor's
  display name, or a route would read a page's names at once.
- Unsaved settings aren't guarded when leaving the page.
- Arranging the launcher and featuring apps (`setLauncherOrder`,
  `featureApp`, `unfeatureApp`, for `studio.apps`): Overview shows the
  site's order and the featured apps, but they are arranged in the Next
  Studio still.
- Notification defaults (`listNotificationDefaults`,
  `updateNotificationDefaults`, for `studio.extensions`), which the Next
  Studio has under Settings: not a settings group, so not in
  Configuration yet.
- Grants and Studio roles carry no version: two admins changing the same
  member permission cell at once still see the later win (a Studio role's
  parts are read just before each press, above).
