# The API shared with UNA's API v2

UNA is building an OpenAPI API of its own, v2 (`/api/v2`, on its
`desktop-api-v2` branch, for its Tauri desktop app). Its stated aim is
shapes that follow una-rs's `/api/v1`, so one client can talk to either.
This page is what the two sides agreed, and what una-rs keeps to so the
shared part stays shared. Agreed on 2026-11-06 with the session building
v2.

## The shared core

Feeds, activities, feed posts, comments, reactions, profiles and the
social graph, notifications, uploads, search, `me` and groups: same paths
(minus the `/api/v1` or `/api/v2` prefix), methods, operationIds and
shapes. 43 of v2's 61 operations matched una-rs's before the agreement.
What only one side has (una-rs: discussions, posts, albums, media, polls,
invites, moderation, admin, agents, layout, sign-in; v2: conversations,
`/links/resolve`) stays its own.

## Conventions

- **Errors**: RFC 9457 problem documents with a stable `code` and
  `errors[]` by field; `type` is `urn:una:problem:<code>`.
- **Lists**: `{items, next_cursor}`, an opaque keyset cursor, `limit` 1 to
  50. The last page sends `next_cursor: null`; clients accept it absent
  too.
- **Ids**: decimal strings.
- **Images**: a URL reference resolved against the API's origin (`new
  URL(x, origin)`). una-rs sends `ImagePath` (`/api/v1/images/{id}`, sizes
  by `?size=`); v2 sends absolute URLs, which resolve to themselves.
- **Embedded profiles**: una-rs's `Profile`; v2 adds `module` and `url`
  as optional fields. A profile that isn't public comes `restricted`,
  without `about` and `cover` ("Profile privacy" below).
- **Media**: `variants {thumb, medium, large, mp4, poster}`,
  `download_url`, `original_name`, `duration_ms`.
- **Activities and items** carry `version` (a digest of the activity as
  the viewer sees it, which the change stream compares) and `viewer`
  (`ItemViewer`: reaction, favorited, can_react, can_comment, can_edit,
  can_delete); activities keep `reposted` and `can_repost`.
- **Writes** honour `Idempotency-Key`: the first answer is replayed to a
  retry for a week, from any session of the account (a new sign-in
  included), acting as the profile the first acted as
  (`422 idempotency_key_other_profile` as another).
- **Change stream**: `POST /sync` with holds and heads, and the WebSocket
  (`docs/sync-design.md`). `GET /sync` answers the same `SyncResponse` as a
  poll: badges and notifications, no holds.
- **Caching**: GETs carry an `ETag` and answer `304` to `If-None-Match`.
- **Sign-in**: v2 uses OAuth 2 with PKCE for public clients (the desktop
  app); una-rs adds the same, beside `POST /auth/login`.
- **Spec layout**: una-rs keeps `/api/v1` in every path for now; moving it
  to `servers`, as v2 does, would let one generated client serve both.

Done on una-rs: `Idempotency-Key`, the change stream, errors, lists
(`next_cursor` always present, `null` on the last page), ids, images,
media, `version` and `viewer`, and:

- **`ETag`**: JSON answers to GETs up to 1 MiB carry a weak `ETag` (a
  digest of the body) with `Cache-Control: private, no-cache` and `Vary:
  authorization, cookie`; a matching `If-None-Match` (weak comparison,
  lists and `*`) gets `304` without a body.
- **`GET /sync?cursor=`** (`pollSync`): the same `SyncResponse` as `POST
  /sync` with no holds or heads, so badges and notifications. Cursors work
  for either.
- **OAuth 2 with PKCE** for public clients: admins list clients in the
  `oauth` settings (`id`, `name`, `redirect_uris`: `https://…`, a loopback
  `http://127.0.0.1/…` or `http://[::1]/…` registered without a port and
  matched with any, or a reverse-domain scheme such as
  `com.unacms.desktop:/oauth`). The client opens the site's
  `/oauth/authorize?response_type=code&client_id=&redirect_uri=&code_challenge=&code_challenge_method=S256&state=`
  page; the signed-in viewer allows or denies (`POST /oauth/authorize`,
  which answers `redirect_to`). `POST /oauth/token`
  (`application/x-www-form-urlencoded` or JSON: `grant_type=authorization_code`,
  `code`, `redirect_uri`, `client_id`, `code_verifier`) answers
  `{access_token, token_type: "Bearer", expires_in, session_id}`: a native
  session acting as the profile the viewer acted as. Codes last ten
  minutes and are spent by any attempt. Errors are problem documents with
  RFC 6749's `error` beside `code`. No refresh tokens: sessions last
  `session_days` from their last use. A client whose requests carry an
  `Origin` (a webview's `fetch`) needs that origin among the trusted ones,
  like any browser client.

To do: nothing from the agreement.

## Languages and message catalogs

The server sends no translated prose: clients word everything from keys
and a catalog. A site *knows* the languages built into the server
(English and Russian) and those its admins added; a language is worded
while it is off, and shown to no one until it is on. Which of them it
*serves*:

- English, unless an admin switched it off;
- a language an admin added, unless it is switched off;
- a built-in language other than English (Russian) once the site has
  taken it and it is on. Such a language is *offered until the site
  takes it*: an admin switches it on (`PATCH /admin/i18n/languages/ru`
  with `enabled: true`), changes its name or direction, switches it
  off, or makes it the default language (`PUT /admin/settings/site`
  with `default_locale: "ru"`, which switches it on with the setting).
  Each of these gives the language its row; the server ships its
  catalog, and a release that adds one adds no language to a site that
  didn't ask for it.

*Switched off* means a row that says so: someone decided, and neither
the default language nor an import switches it back on. A language the
site is only offered has no row. The admin list tells the two apart
with `taken`. An offered language is listed after the site's own,
`PUT /admin/i18n/languages/order` gives it no place and no row, and
the site's profile fields and lists aren't labelled in it
(`AdminFields.locales` leaves it out). To prepare a built-in
language's field labels before anyone is served it, take it switched
off (`PATCH` with `enabled: false`), label the fields, then switch it
on. Its catalog itself can be reworded at any time (`PUT
/admin/i18n/ru/{key}`), taken or not.

A site always serves at least one, and its default language is always
one it serves. Three things tell a client what to show and in which
language:

- **`GET /i18n`** (`listLanguages`, guests too): `{ default, languages:
  [{ locale, title, direction }] }`, the languages the site serves, the
  default first, never empty. `title` is the language's own name
  (`Русский`), shown as it is whatever the reader's language;
  `direction` is `ltr` or `rtl`, as the site says of that language. The
  `switch_language` menu item's `locales` are the same list.
- **`GET /i18n/{locale}`** (`getMessageCatalog`): `{ locale, direction,
  messages, plurals }`, every key with fallbacks applied (the language,
  its base language, English) and the site's own wording in place of the
  built-in messages; `plurals` names the language of each borrowed
  message that has a plural ("The message format" below). The tag is answered as itself when the site serves it, else
  as its base language, and `locale` says which: `ru-RU` answers `locale:
  "ru"` where only `ru` is served. A malformed tag, or one the site
  serves neither way (a language switched off, or a built-in one the
  site hasn't switched on), is `404`. The `ETag`
  changes when the wording does. The catalog also carries the site's own
  keys (`custom.…`, which pages, blocks and menu items name in
  `title_key` and `label_key`) and the labels of its profile fields.
- **The account's `locale`** (`Account.locale` in `GET /me`): the language
  the member is worded in, by email and push as in the client, always
  one `GET /i18n` lists. It is the member's stored choice as the site
  serves it now: the tag itself, else its base language, else the site's
  default. `PATCH /me` with `locale` sets the choice: the tag is stored
  as the served language it reads in (`de-AT` as `de` where only `de` is
  served), and `422 locale_not_served` refuses one the site serves
  neither way. `POST /auth/register` takes `locale` too, normally the
  device's: one the site doesn't serve becomes the site's default rather
  than an error. When the site switches a member's language off or
  removes it, the stored choice is kept, `locale` answers the default,
  and the choice answers again if the language comes back. A push
  device's own `locale` is read the same way.

A guest's choice is the client's to keep (a cookie, local storage): the
server has nowhere to put it.

Messages and titles are plain text. Nothing in them is markup to the
server, an admin can write `<` and `&` in either, and a client escapes
them for where it draws them (HTML, a native label). Messages keep line
breaks (`\n`) and tabs and have no other control characters; a
language's title has none, and no format characters either (direction
overrides, zero-width marks).

### The message format

A message is text with arguments and plurals. The server, NEO and Studio
read it the same way (`crates/una-kernel/src/i18n/message.rs`, and
`message.ts` of `una-rs-client`, which a client in TypeScript can use as
it is: `formatMessage(message, args, language)`).

- **Arguments.** `{name}` is the argument `name`: a lower-case letter or
  `_`, then lower-case letters, digits and `_`, 64 at most. An argument
  the client has no value for is left as written, `{name}`, never
  dropped.
- **Braces.** `{{` is a literal `{`, and the only escape outside a
  plural: a lone `}` or `}}` is as written, and so is `#`.
- **Plurals.** Words that follow a number are chosen with

  ```text
  {name, plural, <selector> {text} <selector> {text} ...}
  ```

  `name` is an argument and the keyword is exactly `plural`. Whitespace
  (spaces, tabs, line breaks) is free around the name, the commas, the
  keyword, the selectors and between branches.

  A selector is `=N` (`N`: 1 to 9 digits without a sign, compared as a
  number) or one of `zero`, `one`, `two`, `few`, `many`, `other`.
  `other` is required, no selector comes twice, and a plural has at most
  12 branches.

  A branch's text is plain text with arguments (`{name}`) and `{{` as
  elsewhere. In it `#` is the number, shown as the argument's value was
  given, and `##` is a literal `#`. A branch can't hold a literal `}`
  and can't hold another plural. A message may have several plurals
  side by side.

**Choosing a branch.** The argument's value is a number when it is 1 to
18 ASCII digits (`0`, `21`, `007`). For a number `n` the branch is, in
this order: the branch `=n`; the branch named by the CLDR *cardinal*
plural category of `n` in the language the message is written in;
`other`. A value that isn't such a number (`1.5`, `-1`, `many`, 19
digits) takes `other`, and `#` shows it as given. When the argument has
no value at all, the whole `{name, plural, ...}` is left as written.

The number is read from the digits, all of them. A client in JavaScript
can't hand 16 to 18 digits to `Number()` and then to
`Intl.PluralRules.select`: a double keeps about 15, and the last digits
are the ones that decide (`100000000000000001` is `one` in Russian, and
as a double it is `100000000000000000`, `many`). `message.ts` strips
leading zeros and, past 15 digits, asks for the category of a million
plus the last six digits, which is the same: no language's rules for
whole numbers look further than `n mod 1000000`, except to ask whether
`n` is one of a few small numbers. `=N` is compared as digits, never as
a double.

**Whose rules.** The category is by the rules of the language the
message is *written in*, not the language asked for. A catalog fills
the keys a language doesn't word with its base language's messages
(`pt` for `pt-br`) and then English's (the server's own language, `en`,
is the last fallback of every catalog whatever the site's default
language is; the site's default decides which catalog a visitor is
given, not what fills its gaps), and an English sentence shown to
a Russian reader must still read as English: `{count, plural, one {#
item} other {# items}}` with 21 is "21 items", though 21 is `one` in
Russian. So `GET /i18n/{locale}` answers `plurals` beside `messages`:
for each message that has a plural and is borrowed from another
language, that language's tag. For a key, the language is
`plurals[key] ?? locale`. `plurals` is always there, and empty when
nothing with a plural is borrowed. A language the plural rules don't
know uses its base language's rules (`pt-br` uses `pt`'s; a script
changes nothing, so `sr-latn` counts as `sr`; a region with rules of
its own keeps them, as `pt-pt` does), and with neither known every
number is `other`; a client must not let its runtime fall back to the
device's language instead (`Intl.PluralRules.supportedLocalesOf`).

The server's rules are ICU4X's compiled CLDR data and a browser's are
its own ICU's, of whatever CLDR release each was built with. They agree
for most languages and differ for some (today Vietnamese, Galician and
Malagasy among them: a form one has and the other lacks), so the forms
a language's plurals are written with are the server's to say: each row of
`GET /admin/i18n/languages` has `plural_forms`, the categories the
server gives the whole numbers 0 to 200 and a million in that language
and `other`, in the order `zero`, `one`, `two`, `few`, `many`, `other`.
Emails and pushes are worded by the server; what a client shows is
worded by the client's runtime.

**A runtime without `Intl.PluralRules`** (Hermes, React Native's engine,
has none today) can't tell a number's category: `message.ts` then
chooses `=N` or `other` for every number, in every language, so "1 new
notifications". Such a client needs a polyfill of `Intl.PluralRules`
before it shows a message with a plural. NEO's native app has none yet;
the messages that have a plural so far are worded by the server, in
emails.

**Russian, worked.** Russian has `one` (1, 21, 31, 101), `few` (2 to 4,
22 to 24) and `many` (0, 5 to 20, 25 to 30, 100); `other` is required
all the same, and takes values that aren't whole numbers:

```text
{count, plural, =0 {Нет файлов} one {# файл} few {# файла} many {# файлов} other {# файла}}
```

| `count` | Reads | Chosen by |
|---|---|---|
| `0` | Нет файлов | `=0`, before the category (`many`) |
| `1` | 1 файл | `one` |
| `2` | 2 файла | `few` |
| `5` | 5 файлов | `many` |
| `11` | 11 файлов | `many` |
| `21` | 21 файл | `one` |
| `22` | 22 файла | `few` |
| `25` | 25 файлов | `many` |
| `101` | 101 файл | `one` |
| `1.5` | 1.5 файла | `other`: not a whole number |
| none | the plural as written | no value |

**What is stored.** A message is checked before it is stored (`PUT
/admin/i18n/{locale}/{key}` and each entry of an import): a `{` that is
neither doubled nor opens `{name}` or a plural is `invalid_placeholder`,
and something that starts as a plural (`{name,`) and isn't one is
`invalid_plural`, with a `message` saying what is wrong (no `other`, a
selector twice, an unknown selector, a `}` or another plural in a
branch, more than 12 branches, `=01` for `=1`). A `}` in a branch's
text ends the branch, so one meant as text usually leaves something
that is no selector and is refused for that. Where the rest still reads
as a plural (`{n, plural, other {a {{b}} c}}` is the branch `a {{b` and
then ` c}}`), the message is refused for the `}` left over: after a
plural, a `}` with no `{{` before it to pair with isn't stored. Before
any plural, and in a message without one, a lone `}` is text as it
always was. A plural may choose by
any argument its key takes; a key under `custom.` and a module's label
take no arguments, so they have no plurals. A plural needn't have every
form its language uses (the numbers left over take `other`), but the
built-in catalogs must: the server doesn't start with a built-in plural
that lacks a category its language gives a whole number.

**Reading leniently.** Rendering never fails. What a stricter check
would have refused (a stored message from an older release) is rendered
as it was before plurals existed: text that starts as a plural and
isn't a well-formed one is read as `{`, whatever is up to the next `}`
as an argument's name, and so is left as written.

v2 answers display text in the viewer's language instead (below), so
languages, catalogs and the message format are una-rs's own.

## Profile information

`GET /profiles/{id}/info` has v2's path and operationId
(`getProfileInfo`), but not its shape. v2 answers `{fields: [{name, label,
value, datetime}]}` with the label and the value as display text in the
viewer's language, as UNA's view form draws them. una-rs answers
`ProfileInfo`, `{profile_id, fields: [InfoField]}`, with what a client
needs to word and format them itself:

- `label_key` (`form.fields.<name>`) instead of `label`: the server sends
  no translated prose, so clients word labels from the catalog
  (`GET /i18n/{locale}`), which carries a site's own labels too.
- `value` typed and tagged with the field's type, as writes send it
  (`FieldValue`: `{ "type": "date", "value": "1990-04-01" }`, a choice's
  value with its words' keys in `choice_keys`, rich text as `value_html`),
  instead of display text. A date in `value` stands for v2's `datetime`.
- `audience`: who may see each value, for the owner and staff only.

What a viewer sees is decided the same way on both: the field's role
limit (UNA's `visible_for_levels`) and the value's own privacy (UNA's
per-field privacy, here the audiences `public`, `members`, `followers`,
`friends` and `private`). A client written for one shape needs an adapter
for the other.

## Profile privacy

A person or an organization chooses who may see its profile and who may
contact it, as UNA's "Visible to" and "Who can contact me"
(`allow_view_to`, `allow_contact_to`). una-rs has five audiences for each:
`public`, `members` (anyone signed in), `followers`, `friends` and
`private` (the owner alone; for contact, no one). The owner, the account's
other profiles and staff who may edit any profile pass both. Groups have
their own `visibility` and are always `public` here.

- **`Profile.visible_to`** is on every copy of a profile, and
  **`Profile.restricted`** says that `about` and `cover` are withheld in
  this one. An embedded profile (an author, a member, a row of a list) is
  the same for every viewer: `restricted` whenever it isn't `public`,
  also for its friends and for itself. `GET /profiles/{id}` and `GET
  /profiles/by-handle/{handle}` answer `200` either way: in full, with
  `restricted: false`, to a viewer the audience reaches, and otherwise
  the same withheld copy, which a client shows as a private profile, by
  name and picture, with its follow and friend buttons. Following and
  asking to be a friend stay open: that is how a viewer joins the
  audience. `GET /me` and `GET /profiles/{id}/editable` are the owner's
  and always in full.
- **Reads behind it** answer `403 profile_restricted` to a viewer the
  audience doesn't reach, a guest included (never `401`): `GET
  /profiles/{id}/info`, `/timeline`, `/followers`, `/following` and
  `/friends`. `GET /profiles/{id}/connections` answers its three counts
  as 0, and the viewer's own ties as they are. Across a block a profile
  is answered otherwise, whatever its audience (see "Blocks").
- **Pages** (`/layout/resolve`): a block whose endpoint answers
  `profile_restricted` is left out of the page, on any page, instead of
  carrying the error; an `identity.profile` block stays, as the private
  profile it answers; no other block changes. On the profile's own page
  (the profile is the one the page's path names, as on
  `/profiles/{id}`) only its `identity.profile` block is answered, so
  the profile's photos and videos, which answer anyone by their own
  audiences, aren't on it. Guests' pages are kept for
  `layout.guest_cache_seconds`, but a change of any profile's
  `visible_to` drops them all, so a guest's next page is the current
  one.
- **Lists of profiles**: `GET /people` and `GET /search/profiles` show a
  guest only public profiles, anyone signed in all but the private ones
  (and their own), and staff who may edit any profile all of them, each
  as the embedded copy. A `where` condition matches only profiles open
  to the public, or to members once signed in, so a search can't tell
  what a closed profile's fields hold. Other lists that embed profiles
  (members, attendees, reactions, participants) aren't filtered by
  audience; they leave out profiles across a block (see "Blocks").
- **Contact**: `contactable_by` isn't on `Profile`; only `GET
  /profiles/{id}/editable` (`EditableProfile`) tells it, for the edit
  form. `GET /profiles/{id}/connections` answers `can_contact` for the
  viewer: whether this profile's setting and blocks let them start a new
  conversation with it, so false for guests, for the profile itself and
  across a block. It says that and no more: a conversation the two
  already have stays usable where it is false, and where it is true
  `POST /conversations` may still refuse for what `can_contact` doesn't
  ask (the viewer's permission and quota, a suspended account).
  `POST /conversations` and `POST /conversations/{id}/members` refuse
  with `403 contact_restricted` when someone named doesn't take messages
  from the viewer; seeing the profile isn't needed. A direct conversation
  that exists is answered as before, and sending in any conversation is
  untouched.
- **Content** keeps its own audience: a private profile's public post is
  still in feeds, lists and search, under an author shown by name and
  picture. The cover's image (`/api/v1/images/{id}`) answers whoever has
  its URL.
- **Not there**: UNA's lists of selected friends, relations and
  membership levels for a profile (imported as `private`; items have
  them, see "Selected audiences"), an organization's "closed"
  and "secret" (imported as `friends` and `private`), and "Who can post
  to my profile" (`allow_post_to`), una-rs having no posting on someone
  else's timeline.

## Selected audiences

An item may be for people its author picks: the audience `selected`,
UNA's privacy groups 6 ("Specific friends") and 9 ("Specific membership
levels") in one. Posts, discussions, events, photos, videos, files,
albums and feed posts take it.

- **Picks.** A write sends `audience: "selected"` with
  `selected_profiles` (ids of the author's friends) and `selected_roles`
  (role keys from `GET /content/audience-roles`), together at least one
  and at most `social.max_selected` (200 unless the site changes it). A
  profile newly picked must be the author's friend (`403
  selected_not_friend`); the author is left out of their own picks.
  Picks are the item's own, as UNA's are; there are no named lists yet.
- **What a picked role means.** Everyone who holds the role now sees the
  item, friend of the author or not: UNA's "Specific membership levels",
  a level being a role here. Only roles a member is given (`premium`,
  `moderator`, `admin` and a site's own) can be picked; those the
  platform gives by standing can't (`422 role_not_selectable`): `guest`
  (anyone), `member` (everyone in good standing: the audience `members`
  says that) and `unconfirmed`, `pending` and `suspended` (accounts the
  platform restricts). A role the site lacks is `422 unknown_role`. A
  role an admin deletes is taken out of every item that picks it in the
  same statement; an item left with no pick is seen by its author and
  staff alone. A check on the table refuses the roles given by standing
  to SQL run outside the API too.
- **Who sees it.** The author and staff; a picked profile while it is
  the author's friend (UNA checks the friendship again too, so one who
  unfriends sees nothing, and sees it again as a friend again); the
  holder of a picked role, friend or not. Everything else the rule asks
  holds as for any item: published and approved, no block either way,
  `allowed_roles`. In a group, only its members among them, whatever the
  group's visibility; a closed or secret group doesn't widen it to all
  its members. Comments, reactions and reports go with the item.
- **Who is told whom.** `selected` (`SelectedAudience`: the picked
  `profiles` and `roles`) is in the item's answers, lists and feed items
  for the author and staff, `null` for everyone else. Cards, which every
  viewer shares, never hold it.
- **Edits.** `selected_profiles` and `selected_roles` replace the picks;
  left out, the picks stay. Another audience takes them away, and picks
  sent with it are refused (`422 not_selected`). An album's photos and
  videos have the album's audience and picks.
- **Taking a pick away** reaches held copies at once: a connection that
  holds the item re-renders it, and one that may no longer see it gets it
  `gone`, as `POST /sync` does.
- **Home feeds and notifications.** A new item reaches the home feeds of
  the picked friends, not of the author's followers; with roles picked,
  the followers' too, where those without a picked role don't see it. A
  friend picked by a later edit gets it in their home feed then, without
  being told.
  Notifications (mentions, comments, reactions) reach only those who may
  see the item.
- **Not there**: UNA's relations and "Specific relationships" (7 and 8:
  una-rs has no relations; imported as `private`), and picks for a
  profile's own `visible_to` and `contactable_by`.

## Reports

Anything people write that isn't a mark may be reported: what can hold
their words or their pictures. Reactions, votes, favorites and follows
can't. UNA attaches a report object to each module's content and to
profiles (`sys_objects_report`); una-rs names a report's subject by a type
and an id (`reports.subject_type`, `target_id`).

- **Types.** `content` (items and comments, which are content rows),
  `profile` (people and organizations), `group` and `message`. They are a
  registry (`una_social::reports::Reports`): a module installs a
  `Reportable` for what it keeps in `Registrar::install`, which says who
  may report one, what moderators are shown of it and what they may do to
  it. A type with something they may do also says what to lock before it
  (`Reportable::hold`): the subject comes before its reports, as deleting
  it for good takes them. `una-social` installs `content` and `profile`,
  `una-groups` `group`, `una-messages` `message`. A module outside the
  repository adds its own type the same way, named in lowercase letters,
  digits and `_`, and adds the `reports_forget('<type>')` trigger to its
  table (`migrations/20261123000414_social_reports_subjects.sql`):
  reports don't reference their subjects' tables, and each table takes
  its rows' reports with the rows it deletes.
- **Who reports.** Someone signed in, acting as a profile, whom the
  subject's audience shows it, as themselves: an item or a comment as
  taking part in it is checked (what only report access or an elevation
  opens isn't reported); an active person or organization (its name and
  picture reach everyone signed in, across a block too); a group as the
  reporter's own membership shows it (a secret group by its members and
  invitees, not by staff who aren't); a message by a current member of its
  conversation who hasn't cleared it. A block doesn't stop its maker: what
  only their own block hides may be reported. Not their own (`own_content`):
  an item or a comment they wrote, a profile of their account, a group
  they own, a message they sent. Once per profile per subject
  (`already_reported`), within `social.report`'s quota (30 a day).
- **The queue** (`listOpenReports`, `social.moderate`). Open reports of
  every type, or of one, oldest first. Each shows what the moderator needs
  to judge it: the subject's kind, author or owner, title or name, the
  start of its words and its page. A page costs its own query, a fixed
  number for each type on it and the profiles of reporters and authors,
  whatever its size (the guardrails measure each type).
- **What moderators read.** What a subject's audience keeps from the
  moderator is shown, since judging it means reading it, and recorded
  first (`report.read`, `via: reports`): an item, or the item a comment is
  on, its audience leaves them out of; a profile's `about` it shows only to
  some; a secret group they aren't in. A message is different: its words
  are its conversation's, and a report opens nothing. The moderator is
  told it was reported and who wrote it, and reads its words only under an
  open elevation of the sensitive `messages.moderate` (with a reason),
  recorded (`elevation.read`) for every profile that has been a member of
  its conversation before they are served, as reading the conversation
  is; without one, `text` is null and `sealed_by` names the permission.
- **What moderators do.** `resolveReport` closes the report and every
  other open report of the same subject, recorded with the subject
  (`moderation.report_dismiss`, `_reject`, `_delete`). `dismiss` for every
  type; for an item or a comment `reject` (only its author and staff see
  it) and `delete`; for a group `delete` (as its owner's delete: gone at
  once, what was posted in it removed in the background); for a message
  `delete` (a tombstone stays, as its author's delete leaves). A person or
  an organization is only dismissed: una-rs has no suspension a moderator
  could reach (UNA's moderators suspend a profile from its module's
  management). A subject deleted since it was reported is shown `gone`
  and only dismissed.
- **Events.** `social.reported` (`Reported`: the report, its subject's
  type and id) is published in the report's transaction, and Studio's
  queue hears of every change to the table (`queue.moderation`).
- **Not there**: reports of a message's pictures in the queue (the words
  alone are shown under an elevation), UNA's reports of profiles imported
  (`una import` brings content's), and suspending a reported person.

## Blocks

A profile blocks another with `POST /profiles/{id}/block` and lifts it
with `DELETE`; `GET /me/blocks` lists the acting profile's blocks, newest
first, with when (`Page<Connected>`), inactive profiles included so they
can be unblocked. `GET /profiles/{id}/connections` says
`viewer.blocking` to the one who blocks. Nothing says to the other that
it is blocked: it isn't in any answer, and the problems it gets are ones
it could get without a block (below). UNA has no blocks between members
(`parity/EXPECTED_DIFFS.md`).

- **One profile's.** A block is the acting profile's alone; the
  account's other profiles neither block nor are blocked by it, and each
  may block on its own. A profile can't block itself or another profile
  of its account (`422`, `self` or `own_profile`), nor one whose account
  holds `graph.block_exempt` through its roles, as moderators and admins
  do by default (`403 staff_profile`). The profiles of one account block
  `graph.max_blocks` profiles together at most (setting, 1,000; `409
  block_limit` past it). A profile that blocks the viewer may be blocked
  back; each block stands alone.
- **Staff see past blocks.** Moderators and admins see what they saw
  before, whoever blocks whom: content (the visibility predicate passes
  staff), profiles (staff who may edit any profile), group members (a
  group's moderators too), attendees and messages (`messages.moderate`).
  A block made before someone became staff stays and binds nothing they
  moderate.
- **Data.** A block survives a rename and a deactivation of either
  profile, and goes with either profile's deletion (`ON DELETE CASCADE`
  on both columns, each indexed: the primary key, `blocks_blocked` and
  `blocks_blocker_time`).

What it changes, either way unless the row says which. *Blocker* is the
profile that blocks, *blocked* the one it blocks. "Before" is this
release's predecessor.

| Case | Before | Now | Enforced in |
|---|---|---|---|
| Profile page, `GET /profiles/{id}` and `/by-handle/{handle}` | a public profile in full to both | both: the restricted copy (name and picture), whatever `visible_to`; a layout page shows the card alone | `una_identity::load_profile_facing`, `api::profiles::answered`; `una_layout::resolve` (`restricted_card`) |
| Its information, `/profiles/{id}/info` | no fields | the same | `una_fields::read` (`Relation::Blocked`) |
| Its counts, `/connections` | shown when public | both: 0, `can_contact: false`; `viewer.blocking` only to the blocker | `una_graph::api::connections` |
| Its followers, following and friends | listed when public | both: `403 profile_restricted` | `una_graph::api::listable` |
| The other in anyone's followers, following or friends | listed | left out | the three list queries in `una_graph::api` |
| People lists and profile search | left out | the same | `una_identity::api::profiles` (people), `una_search` |
| Items: feeds, lists, search, tags, favorites, one item, held items | hidden (anonymous items stay) | the same | `una_content::push_visible_as`, `can_view`; prebuilt cards (`content_docs`) are shared, each page's query applies the predicate |
| Reposts by the other, activities it is the actor of | hidden | the same | `una_timeline::feeds::push_filter_as`, `api::seen` |
| The other's timeline | empty page | the same (with the profile `404` or restricted) | the above |
| Comments under any item, replies | hidden | the same | comments are content: `una_social::comments::page` |
| Who reacted | left out | the same | `una_social::interactions::reacted_people` |
| Group members | listed | left out, but for the group's moderators and staff | `una_groups::members::list_members` |
| Messages in a group's channels | the other's are places without words, and what is under them stays | the same | `una_threads::view` |
| Event attendees | listed | left out, but for staff | `una_events::attendance::list_attendees` |
| Mentions | written; no notification | the same; no list of mentions exists | `una_notify::write` |
| Follow, befriend | `403 blocked` to both | blocker: `403 blocked`; blocked: `404` | `una_graph::refusal`, `block_between`, in the write's transaction |
| A block made while a write checks it | read committed: a check could miss a block in flight | every check that guards a write, and every block and unblock, takes the pair's advisory lock in its transaction, so a check sees a block committed or not begun | `una_graph::lock_pair` (the one key, `lock_key`), `block_between`, `lock_pairs` for conversations |
| Pending invitations and friend requests between the two | stayed | withdrawn, quietly, either way: friend requests in the block's transaction, group invitations by a subscriber (events have no invitations) | `una_graph::api::block` (`delete_friendship`), `una_groups::withdraw_invitations` |
| Mute | allowed | blocked: `404`; blocker: allowed | `una_graph::api::parties` |
| Block back | allowed | the same | `una_graph::api::block` |
| Comment on, react to, vote on, favorite, vote in the poll of, repost, reply to, RSVP to the other's items | `404` (not visible) | the same | `una_social::visible_item`, `interactions::interacting`, `comments::place`, `polls::poll_item`, `una_timeline::api::seen`, `una_events::attendance::answerable` |
| Report the other's items | `404` | blocked: `404`; blocker: may report what it would see but for the block | `una_social::reportables::hidden_by_own_block` |
| Report the other's profile, or their messages to one | allowed: a profile's name and picture reach everyone signed in | the same, both ways; messages are reported by the conversation's members, the block aside | `una_social::reportables::ProfileReports`, `una_messages::reports` |
| Invite to a group | allowed | blocker: `403 blocked`; blocked: `404` | `una_groups::members::invite` |
| Befriending an inviter on sign-up | skipped | the same | `una_invites::befriend` |
| Start a conversation, add to a group conversation | `403 blocked` to both | blocker: `403 blocked`; blocked: `403 contact_restricted`, as a profile that doesn't take its messages | `una_messages::conversations::block_refusal` |
| Write in their direct conversation | `403 blocked` to both | as starting one | `una_messages::messages::check_blocks` |
| Their direct conversation | listed for both | hidden from the blocker, history kept (it comes back when started again after an unblock); the blocked sees no change | `una_messages::conversations::blocked` |
| Write in a group conversation with both | allowed, both see it | allowed; the blocker doesn't see the blocked's messages, nor them in its last message (looked for among the newest 200), unread count or in quoted replies, isn't hinted of them being sent, edited or deleted, and its row isn't touched (the conversation doesn't move up its list, nor come back if hidden); the blocked sees everything | `una_messages::messages::list_messages`, `insert`, `not_blocking`, `view::rows_for`, `view::load_message` |
| Typing | told to every member | not told across a block | `una_messages::conversations::typing` |
| Tagging people | no such thing | the same | `#tags` aren't people |
| Notifications in the app (follows, requests, comments, replies, mentions, reactions, reposts, invitations) | not written across a block | the same; the blocker's notifications of the blocked's doing alone are deleted and the blocker gets `notifications_read`; the blocked keeps what it was told of the blocker; a notification gathering several actors stays as it is (the table keeps only the latest actor and a count) | `una_notify::write` (under the pair's lock), `forget_between` |
| Emails and pushes | checked when they go out | the same | `una_notify::email::still_wanted` (pushes too) |
| Message emails and pushes | blocked authors' messages neither counted nor quoted | the same | `una_messages::notify` |
| Clients' held items and lists | rechecked on the next `hello` or `POST /sync` | rechecked at once on every connection of both: held activities of the other come back `gone` | `una_realtime::recheck`, called in the block's and the unblock's transaction |
| Held conversations | unchanged | the blocker's direct one comes back `gone`, its group ones with both changed | the change stream, from `una_messages::conversations::blocked` and `unblocked` |
| Home feed | the other's activities pruned | the same | `una_timeline::fanout::forget_actor` |

**Why group conversations are one-sided.** A group conversation belongs
to everyone in it, and a block doesn't take anyone out of it (its owner
does). The blocker stops seeing what the blocked writes, as it stops
seeing the blocked's comments under others' items. The blocked still
sees what the blocker writes: hiding it would show the blocked a
conversation others answer and it can't read, which tells it of the
block, and the blocker chose to stay in a room the blocked is in. Both
may still write there, and neither is notified of the other's messages.
A direct conversation has no one else, so writing in it stops instead.

**What the blocked side learns.** The blocker's profile is to it a
private profile: the restricted copy, counts 0, its lists `403
profile_restricted`, what `visible_to` gives anyone it doesn't reach. So
a profile it sees writing in a group conversation they share opens, as
a private one. Where an action is about the blocker's profile (follow,
befriend, mute, invite), it gets `404`, as for a profile that isn't
there. Where it is about messages, `403 contact_restricted`, what a
profile that doesn't take its messages answers. Where it is about the
blocker's content, `404`, the item not being visible. Only the blocker
is told `403 blocked`, so a client can offer to unblock. Its own
notifications of the blocker stay. What can still be told apart:

- Counts against lists: the blocker's content counts and comment counts
  on others' items include what it can't list, and a public profile
  restricted to it alone shows its counts as 0 where others see more.
- Silence: the blocker's group messages still reach it, but its own
  messages there draw no reply from the blocker and no read, and pushes
  it would get of the blocker's doing elsewhere don't come.
- The signed-out view: a public profile, its content and its lists are
  there for a guest, and for any other profile of its own account.

**Not done.** The change stream has no tombstone for a notification: a
client keeping a list of them reloads on `notifications_read`. A
notification that gathered several actors keeps naming or counting the
blocked one. An
unblock doesn't bring back the notifications a block deleted, the
activities it pruned from the home feed, nor follows and friendships.

## Badges on profiles

The embedded and full `Profile` have an optional `badges` array of
`ProfileBadge`, left out when a profile has none, in the order to show
them in. v2 has them; una-rs has none yet and will use the same shape.

```json
"badges": [{ "id": "12", "name": "Moderator", "icon": "shield", "color": "#2563eb" }]
```

- `name`: the badge's text in the viewer's language.
- `icon`: a Lucide icon name, or `null`.
- `color`: a CSS hex colour, or `null`. v2 converts UNA's Tailwind
  colour names and sends `#9333ea` for a badge without one.
- `image` (optional): an uploaded picture used as the badge's icon, an
  image reference like the others (resolved against the API's origin).
  When present, clients draw it instead of `icon`.
- `icon_only` (optional, default `false`): draw the icon or image alone,
  without `name`, which then labels it for screen readers.

UNA's `get_badges` hook, which replaces a profile's badges on the site, is
server-side and changes nothing here.

## Notification kinds

`Notification.kind` names what happened, with `actors` (who, newest first)
and `data`. v2 keeps UNA's own action name in an extra `source` field and
sends `other` for actions with no kind here.

| Kind | What happened | Object | Group |
|---|---|---|---|
| `graph.followed` | Someone followed the recipient | none: the follower is the actor | personal |
| `graph.friend_requested` | Someone asked to be friends | none: the requester is the actor | personal |
| `graph.befriended` | A friend request was accepted | none: the new friend is the actor | personal |
| `social.reacted` | Someone reacted to the recipient's item or comment (`data.kind`: the reaction) | the item, or the comment | personal |
| `social.mentioned` | The recipient was mentioned | the item or the comment mentioning them | personal |
| `social.comment` | Someone commented on the recipient's item | the item; `data.comment_id` | personal |
| `social.reply` | Someone replied to the recipient's comment | the item; `data.comment_id` | personal |
| `discussions.reply` | A reply in a discussion the recipient follows | the discussion; `data.comment_id` | following |
| `threads.reply` | A reply in a thread the recipient follows, at any depth (in the app only) | the message they follow, or the reply where that was deleted; `data.channel_id`, `data.thread_id`, `data.message_id` (the reply) | following |
| `threads.started` | A thread started in a channel the recipient follows (in the app only) | the message; `data.channel_id`, `data.channel`, `data.message_id` | context |
| `groups.join_requested` | Someone asked to join a group the recipient manages | none; `data.group_id` | personal |
| `groups.approved` | The recipient's request to join was approved | none; `data.group_id` | personal |
| `groups.invited` | The recipient was invited to a group | none; `data.group_id` | personal |
| `invites.joined` | Someone the recipient invited joined the site | none: the new member is the actor | personal |
| `timeline.reposted` | Someone reposted the recipient's item | the item | personal |
| `messages.message` | New private messages in a conversation of the recipient's (email and push only) | none; `data.conversation_id` | personal |

Every kind but `messages.message` and those of threads offers all three
channels, in the app, email and push, on by default as in UNA. Threads'
are in the app alone, since a message has no page yet for the others to
lead to; `messages.message` goes out by
email and push only (see "Message notifications"), so it's in the
settings and never in `Notification.kind`. The group is UNA's settings type (`personal`,
`follow_member` and `follow_context` as `following` and `context`,
`other`), which the settings page groups kinds by.

The kinds are declared with `Registrar::notification` and delivered with
`una_notify::deliver`, or `una_notify::deliver_all` for many recipients
of one event, which reads their channels in one query per kind, then
checks what they may see and writes to them fifty at a time, in a fixed
number of statements each time but for the emails it holds
(`crates/una-notify/src/{lib,recipients,write}.rs`,
`modules/{discussions,groups,invites,messages,timeline}/src/lib.rs`); add
new ones here.

## What a notification is about

`object_id` is content of any kind, a comment among them (a reaction to a
comment, a mention in one), and says nothing of what it is. `item`
(`NotificationItem`) says it, for a client to link the row: the item's
`id`, content `kind`, `path` (its page under the app's address, as
`Paths::item` builds it for emails; null for a kind with no page),
`title` (its title, else the first 60 characters of its text, as the
email's `{title}`; null when it has neither), `comment_id` (the object
when it is a comment, else the comment `data.comment_id` names) and
`comment_parent_id` (the comment `comment_id` replies to, so a client can
open the replies it is among). For a comment the item is the one it is
on.

It is worked out when the list is read (and for each `notification`
change in the stream), never stored, by the reader's visibility rule:
null when the notification is about no item, or about one the reader may
no longer see (deleted, its audience narrowed, its author blocked either
way), and then nothing of it is sent, its title least of all. A deleted
comment leaves `comment_id` null and the item as it is. Data a kind stored
when it was sent is sent as it was: `discussions.reply`'s `data.title`
stays, and a client should prefer `item.title` (open question 9 in
[web-member-notifications.md](web-member-notifications.md)).

A page costs one query more for this (`crates/una-notify/src/about.rs`):
the objects and the comments its data names, with each comment's item,
the visibility rule applied to the object and, for a comment, to its item
(a comment's own row is public). Then the items' cards, kept in memory by
item (one query a kind when they aren't). Cold, the reader's memberships
and profiles too, kept by acting profile. The guardrails' budget for
`listNotifications` is 2 queries warm and 7 cold, from 1 and 3; a page
with no object asks for nothing more.

## Notification settings

What a profile gets where, as UNA's `bx_notifications_settings`:

- The kind declares each channel it offers and whether it's on by
  default. An admin overrides the default (`PUT
  /admin/notifications/defaults`, UNA's `value`) and can switch a channel
  off for a kind for everyone (`allowed`, UNA's `active`).
- A profile overrides the default for itself (`PUT
  /me/notification-settings`, UNA's `bx_notifications_settings2users`);
  most have no choices saved.
- What goes out is: allowed, and the profile's choice or else the site's
  default, and what the channel needs: for email the account's
  `email_notifications` (UNA's `receive_updates`), a confirmed address and
  an active account; for push an active account with a device registered
  by a live session (`POST /me/push-devices`).
- The account's `email_news` is UNA's `receive_news`.
- A notification's row keeps the channels it went out on. Unread rows
  about the same thing coalesce only with rows the app shows the same
  way, so one sent only by email never joins (or bumps) one in the list,
  and marking notifications read leaves the ones the app doesn't show.

## Notification emails

As UNA's notifications cron with its `delivery_timeout`:

- A notification that goes out by email waits `notify.email_hold_seconds`
  (120, UNA's 120 s), and whatever else comes for the recipient meanwhile
  joins it: one email, with the kind's own wording for one notification
  and "N new" with the newest ten for several. UNA sent one email per
  event; there is no digest in either.
- Reading it in the app during the hold cancels it, as reading emptied
  UNA's queue. The settings, the account's switch, its confirmed address
  and its status are read again when it goes out.
- It goes out in the recipient's language (UNA's went in the site's), in
  the one layout every email has; wording is the catalogs', changed with
  message overrides (Polyglot), not per-kind templates.
- The unsubscribe link and the one-click header (RFC 8058) switch the
  account's notification emails off (`receive_updates`), and the link's
  page offers the settings per kind. UNA's links were `md5(email.salt.secret)`;
  these are a signature over the account and the kind of email.
- Links go to the item's page in the web app (`KindSpec::path` after
  `http.app_url`), a group's page for group kinds, else the actor's. An
  email of several notifications leads to `/notifications` when the app's
  list has them all, and to the site when it doesn't (a message among
  them), each line having its own link.
- The mail job holds which notifications the email is of, and words it
  when it sends it, on every try: what was deleted meanwhile isn't
  quoted, and nothing of the wording is kept in the queue.

## Push notifications

UNA pushed through OneSignal or WonderPush, matched to people by a tag the
client set, in English. una-rs talks to APNs, FCM, OneSignal (by
subscription id, for apps built with its SDK) and browsers' push services
(Web Push) itself:

- A signed-in session registers the device it runs on (`POST
  /me/push-devices`) with a service discovery lists (`push.providers`)
  and the service's token. The device belongs to the session: signing out
  or revoking the session removes it, and the sessions list shows each
  session's devices. A token registered again moves to the newest session
  and account; a session keeps one device per service, and an account
  `push.max_devices` (10), dropping those used longest ago.
- A notification that goes out by push is sent at once, with no hold, to
  every device of the recipient's account, whichever of its profiles it
  went to: `profile_id` in the push's data says which, so the app can
  switch to it.
- Its title and body are the kind's `push.title` and `push.body`, worded
  on the server in the device's language (or the account's). The data has
  `notification_id`, `kind`, `profile_id`, `object_id` (content only) and
  `path`, the web app's page for it, as email links have. The collapse id
  is the notification's id, so one that gathers more actors replaces
  itself on the device; the badge is the unread count of all the
  account's profiles, plus their conversations with unread messages.
- When it goes out the session, the account, the settings, blocks and
  visibility are read again, and one read in the app since isn't sent.
  A device gets `push.per_minute` pushes a minute at most.
- A device whose token the service no longer takes is removed at once,
  and one whose token it refused three times in a row too. A refusal about
  our configuration or credentials, or the service failing, is retried by
  the job and never counts against the device. A service that asks to
  slow down (`429`) is tried again after what it asked, up to five times.
- Delivery writes one job per notification event in the notification's
  transaction; that job queues one per device.
- The services' credentials are configuration (`[push]` in `una.toml` and
  the environment), never settings.
- An app registers again each time its token or subscription changes
  (a new APNs or FCM token, a OneSignal subscription id that changed, a
  browser that subscribed again): the old one is replaced, and the server
  learns of a dead one only when a push to it is refused.
- A browser registers its `PushSubscription` as JSON with provider
  `webpush`, after subscribing with the VAPID public key discovery states
  (`push.vapid_public_key`). Its key must be a point on P-256. Its endpoint
  must be `https` on a push service the site allows (`push.webpush_hosts`:
  Google's, Mozilla's, Apple's and Microsoft's by default) and on a public
  address, checked when it's registered and on every connection the
  server makes to it. A name that doesn't resolve at registration is `503
  push_service_unreachable`, worth trying again. The endpoint is kept as
  its URL writes itself (host in small letters, no `:443`), so a
  subscription is one device however it was written.
- The push is encrypted for the browser (RFC 8291) and its JSON has
  `title`, `body`, `badge`, `tag` (the notification's id) and `data`,
  within the 3993 bytes every push service takes: a long body is
  shortened, then the title, with an ellipsis. Its `Topic` replaces an
  earlier one about the same notification that hasn't arrived yet.
- A subscription that can't be used any more is removed: `404` or `410`,
  or an endpoint the site no longer allows. A refusal of the push (`400`,
  `401`, `403`, `413`, as when the browser subscribed with another VAPID
  key) counts against it, three in a row removing it.
- OneSignal is sent the text in the device's language and English, the
  data, the badge (`ios_badgeCount`) and the notification's id as
  `collapse_id`. A subscription id OneSignal calls invalid is removed; one
  it says isn't subscribed counts against the device.

## Message notifications

As UNA's messenger sent `got_jot_ntfs` through its notifications module,
new private messages go out by email and push as `messages.message`
(`modules/messages/src/notify.rs`), never in the app, where a
conversation's unread count (`GET /me/messages/unread-count`) stands for
them. The kind is in notification settings with its `email` and `push`
channels, and is no member of the document's `Notification`, which is
what the app's list holds.

- A message notifies the conversation's other members who, when it's
  delivered, are still in it, haven't muted or hidden it, haven't read
  past it, and don't block the author or aren't blocked by them. Its
  author is told of nothing.
- A recipient has one standing notification per conversation for as long
  as something in it is unseen, which every new message there joins. It
  isn't closed when it's emailed. Reading the conversation to its end
  (`POST /conversations/{id}/read`) or writing in it deletes it, so the
  email and push waiting for it aren't sent, and a conversation read as
  it comes keeps nothing: per message and recipient the server updates
  that one row and queues no job (the email job is per recipient and
  hold, the push job per recipient, conversation and burst).
- UNA skipped members who were in the talk; una-rs has no presence, so a
  push waits `messages.push_delay_seconds` (10) from the first message of
  a burst instead: read meanwhile, it isn't sent, and the messages that
  came in that time are one push, of the newest. Messages that keep
  coming don't put it off.
- After a push about a conversation no other goes out about it for
  `messages.push_quiet_seconds` (300), and after an email none for
  `messages.email_quiet_seconds` (3600), unless the recipient has seen
  what was announced (then the next message is announced as the first
  was). An email held back goes out when its quiet time ends, with what
  came since. UNA's cap was `max_ntfs_number` per talk and interval. 0
  for either setting announces every burst, or every hold.
- The same newest message is never pushed twice nor emailed twice. A
  message that is sent and deleted announces nothing, not the one before
  it again.
- The wording is read when the push is sent and when the mail job sends
  the email (on each try, so the job never holds a message's text, and a
  message edited, deleted or read while a mail server was down goes out
  as it is then or not at all). `{title}` is the group's name, or the
  other members' names (the other person's in a direct conversation);
  `{actor}` wrote the newest message the recipient hasn't seen, and
  `{excerpt}` is that message as plain text, cut to 190 characters as
  UNA's push was (`Sent a file` when it has only uploads); `{count}` is
  how many they haven't seen (`99+` past that). Messages by someone the
  recipient blocks, or who blocks them, are neither quoted nor counted.
- It links to `/messenger/inbox/{conversation_id}`, NEO's messenger with
  the conversation open; the push's `path` is the same. An email of
  several conversations and nothing else says so and leads to
  `/messenger`.
- The badge of every push, about a message or anything else, is the
  unread notifications plus the conversations with unread messages, of
  all the account's profiles.
- una-rs's messages have no mentions, so UNA's `got_mention_ntfs`, which
  went past mute and the cap, has no counterpart.
