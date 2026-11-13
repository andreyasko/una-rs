# API versioning and deprecation

What a client of una-rs can rely on, and how the API changes. Parts marked
**Today** describe what the server does at 0.5b. Parts marked **Proposed**
are the policy to adopt; the server doesn't implement them yet, and the last
section lists the code they need.

Until 1.0 the API may break in any release; breaks are recorded in
[api-changelog.md](api-changelog.md). The promises below hold from 1.0.

## What is versioned

**Today.** Three things carry a version, and they aren't tied together:

- **The path prefix**, `/api/v1`. Every route and the WebSocket are under
  it. `openapi.json` names it once, in `servers`.
- **The server's version**, `0.n.m`: the workspace version, git tags
  `v0.2.0` to `v0.4.0`, `info.version` in `openapi.json`, and `version` in
  `GET /system/info`.
- **Each module's version**, in `GET /system/info`. They all follow the
  workspace today.

**Proposed.** The path prefix is the contract's version: it changes only for
a breaking change. The server's version is semver and says which additions
a server has. A client checks the prefix to know it can talk to a server,
and the discovery endpoint to know what that server offers.

## What `/api/v1` promises

**Proposed.** Within `/api/v1`, changes are additive. A client written
against one release keeps working against every later one.

These are not breaking, and may arrive in any release:

- A new route, or a new method on a path.
- A new optional field or parameter in a request. A client may send it
  only to a server that has it: see "Strict request bodies" below.
- A new field in an answer.
- A new value of an enum that appears in answers.
- A new problem `code`.
- A new realtime frame `type`, a new topic, a new entity `type` in sync
  changes, a new list or badge name.
- A new header on answers.
- Loosening a limit or a validation rule.
- A change to anything the document calls opaque: cursors, ids' internal
  order, `version` strings, `ETag` values, tokens.

These are breaking, and need `/api/v2` or the deprecation path below:

- Removing or renaming a route, field, parameter, enum value, problem code,
  frame type or topic.
- Changing a field's type, or making a field of an answer nullable or
  absent that wasn't.
- A new required field or parameter in a request, or a required header.
- Tightening validation so that a request that was accepted is refused,
  or lowering a limit. A security fix is the exception: it ships at once
  and is recorded in the changelog as breaking.
- Changing the status or `code` an existing failure answers with.
- Changing what a route does to data, or who may call it.
- Changing the default of a parameter, a page size's maximum downwards, or
  a list's order.

## What clients must do

The promise only holds for clients that are written to tolerate additions.

- **Unknown fields:** ignore them. Don't decode answers with a strict
  schema that refuses extra properties.
- **Unknown enum values:** keep them and fall back. Show an unknown
  `kind` of notification as a generic one, an unknown status as its raw
  value or as "other". Generated clients should map enums with an "unknown"
  case rather than fail to decode; [api-clients.md](api-clients.md) says
  what each one does today. Never send back a value the server didn't give
  you.
- **Unknown problem codes:** act on the HTTP status. `4xx` means don't
  retry unchanged, `409`, `429` and `503` mean retry later (honour
  `Retry-After`), other `5xx` mean retry with backoff. Show a generic message for the status;
  localize by `code` only when the code is known. `ProblemCode` in the
  document lists the codes of the release it was generated from, not every
  code a later server can send.
- **Unknown realtime frames:** ignore a frame whose `type` you don't know,
  and unknown fields inside `data`. Ignore sync changes whose entity `type`
  you don't hold, and list or badge names you don't show.
- **Opaque values:** send cursors, versions and tags back as they came.
  Don't parse or compare them, and don't keep a cursor across a profile
  switch (the server answers `reset` if you do).
- **`null` and absent:** in answers, an optional field is always present
  and is `null` when empty (since 0.5b). In requests, leaving a field out
  means "no change"; `null` clears a field where the document says it can
  be cleared.

### Strict request bodies

**Today, and the rule.** Most request bodies ignore a field they don't
know. Some refuse it with `422 invalid_body`, and the document marks each
of those with `additionalProperties: false` and says so in its description:

- `SyncRequest` (`POST /sync`);
- `NewConversation`, `ConversationChanges`, `ConversationMembersAdd`,
  `ConversationRead`, `NewMessage` and `MessageEdit` (the messages routes);
- `BlockDesign` and its `Frame`, inside the admin's page layout writes, and
  a block's `params`, which are checked against the block type's own
  schema.

They stay strict. Dropping the check now would not help the case that
matters: a server released before the change still refuses, so a newer
client meets `422` from it either way. A misspelt field that is refused is
also worth more than one that is silently dropped.

So the rule for a client: before sending a field that was added to a
strict body after the release the client was written against, read
`server` in `GET /system/discovery` and send it only to a version that has
it. The changelog names the version of every such field. A field added to
a lenient body needs no check; an older server ignores it.

And for the server: adding an optional field to a strict body is still
additive, and `api/breaking.mjs` treats it so. Making a lenient body strict
is tightening validation, which is breaking.

The WebSocket is lenient where it reads: client frames ignore unknown
fields, `hello` included, although it carries the same fields as
`SyncRequest`.

## Deprecating a route or a field

**Proposed.** Nothing is removed from `/api/v1` without these steps, in
this order:

1. **The document.** The operation, parameter or property gets
   `deprecated: true`, and its description says what to use instead and
   the date it stops working.
2. **The changelog.** An entry under the release that deprecates it, marked
   **Deprecated**, with the replacement and the sunset date. A second
   entry, marked **Breaking**, in the release that removes it.
3. **Response headers**, on every answer of a deprecated operation, the
   server's own `500`, `503` and refused-origin `403` included:
   - `Deprecation: @<unix-seconds>` (RFC 9745): when it was deprecated. A
     date in the past means deprecated now.
   - `Sunset: <HTTP-date>` (RFC 8594): the date after which it may stop
     working.
   - `Link: <https://.../docs/api-changelog#...>; rel="deprecation"`, and
     `rel="sunset"` when a separate page explains the removal.

   A deprecated field or parameter can't be flagged per field by a header.
   It is flagged in the document and the changelog only, unless every use
   of the operation is affected.
4. **Notice.** At least **six months** between the release that deprecates
   and the date in `Sunset`, and never less than two minor releases. A
   security problem can shorten this; the changelog says why.
5. **Removal.** The first release after the sunset date makes the route
   answer `410 Gone` with the problem code `gone`, for at least one more
   release, then removes it. The date does nothing by itself: a server
   that hasn't been upgraded keeps answering as before, with a `Sunset`
   in the past. A removed field is simply no longer sent.

During the notice period the deprecated thing keeps working exactly as it
did. Deprecation is not a licence to let it rot.

A value of an enum, a problem code, a frame type or a topic is deprecated
the same way, without headers: marked in the document it lives in
(`openapi.json` or `realtime.asyncapi.yaml`) and in the changelog.

**Today.** The server can do steps 1, 3 and 5 since 0.5e (see "What the
policy needs in code", items 1 to 3). The six months of step 4 are held by
two checks: a guardrail measures them between the marker's own two dates,
and `api/release.mjs` refuses a `deprecated` date earlier than the release
that first carries the marker. No operation is marked deprecated yet, and the one route removed
so far (`POST /posts/{id}/moderation`, in 0.3) went without notice.

## When `/api/v2` is cut

**Proposed.** A new prefix is a last resort. It is cut when a change can't
be made additively and can't wait out a deprecation: a different model for
identity or ids, a different error or page shape, a different sync
protocol. A handful of renamed fields is not a reason; add the new field,
deprecate the old.

When it is cut:

- `/api/v1` and `/api/v2` are served side by side by the same server, for
  at least **twelve months** after `/api/v2` is declared stable.
- Every `/api/v1` answer carries `Deprecation` and `Sunset` from that
  declaration on.
- Each prefix has its own document: `openapi.json` gains a second entry in
  `servers` only if the two are the same contract, otherwise there are two
  files.
- The discovery endpoint lists the prefixes a server speaks.

One naming caution: UNA's PHP server calls its newer API `/api/v2`, and the
plan is to hold it to the same shared document as una-rs's `/api/v1`. A
second version of this contract must not be confused with that route.
Until the shared document settles which prefix names what, don't cut a
una-rs `/api/v2`.

## Realtime frames

**Today.**

- The WebSocket lives under the REST prefix, at `/api/v1/realtime`. That
  prefix is the only version it has.
- There is no version in the handshake and no subprotocol
  (`Sec-WebSocket-Protocol` is not read). `hello` takes an optional
  `protocol`, an integer, `1` today and `1` when left out; the first `sync`
  frame after each `hello` carries `protocol` in its envelope, next to
  `type` and `data`, with the version the connection uses (the lower of
  the client's and the server's). That frame is always sent, even when
  nothing changed. A version the server no longer speaks is answered with
  `error` (`unsupported_protocol`) and the close code `4400` (0.5e).
- Client frames are read leniently: unknown fields are ignored, so a client
  can already send `hello` with an extra field and nothing happens. An
  unknown frame `type` is answered with `error` (`invalid_message`) and the
  connection stays open. The `error` frame's own codes (`invalid_message`,
  `unavailable`, `unsupported_protocol`) are `una_realtime::ERROR_CODES`,
  published as `RealtimeErrorCode` in the AsyncAPI document; they are not
  problem codes.
- A server closing a connection on purpose sends a close code a client can
  act on (0.5e): `4401` session ended (signed out or expired, so the
  handshake would answer `401`: ask `/me`), `4403` profile changed (reconnect at once), `4400` after
  `unsupported_protocol` (don't reconnect), `1011` when the session couldn't
  be read twice in a row (reconnect with backoff). Since 0.6: `1012` when
  the server is stopping (reconnect with backoff) and `1013` when the
  profile has as many connections on that server as one profile may
  (reconnect slowly). A server holding as many connections as it takes
  refuses the handshake with `503 overloaded` and `Retry-After`.
- Server frames are an open set, `{"type": ..., "data": ...}`. NEO and
  Studio already ignore types they don't know.
- The `sync` frame's `data` is `SyncResponse` from `openapi.json`, so it
  follows the REST rules.
- Cursors name the profile they belong to and each source's part. A cursor
  the server can't use is answered with `reset`, not an error, when it is
  for another profile; a malformed one is an `error` frame with
  `invalid_input`.

**Proposed.**

- The frames follow the same additive rule as REST, and the lists above
  already include them. `docs/realtime.asyncapi.yaml` is the contract.
- The protocol's version is the path prefix. A breaking change to the
  frames ships under a new prefix (`/api/v2/realtime`), like any other.
- `protocol` in `hello` (done, see above) lets the frames change inside
  one prefix when both sides know how, without a second socket route.
- The discovery endpoint states the realtime protocol versions a server
  speaks and the topics and hint types its enabled modules send.
- Hint names are namespaced by module (`messages.created`), as job kinds
  and permissions are. Three names predate the rule: `notification`,
  `notifications_read` and `feed.new` (sent by `timeline`). Under this
  policy they stay as they are in `/api/v1`; renaming them means sending
  both names for a deprecation period.
- A server that shuts down closes its sockets with `1012` (reconnect with
  backoff). Done in 0.6.

## Discovery

**Today.** `GET /system/info` answers the server's version and the
modules with their versions and whether each is enabled. Guests may call
it. `GET /system/discovery` (0.5e) is the document a client reads before
anything else. It is open to guests and answers an `ETag` like every
`GET`, so asking again with `If-None-Match` costs a `304`; it is not given
a `max-age`, because `min_client` and the enabled modules change while the
server runs. It sits under the prefix, so a client has to know `/api/v1`
to ask. It answers:

- `api`: the prefixes this server speaks, each with its status (`stable`,
  `deprecated`) and sunset date.
- `server`: the semver version.
- `modules`: the enabled ones.
- `realtime`: the path, the protocol versions and the limits (frame size,
  holds, topics, connections per profile).
- `min_client`: per client family, the oldest version the server still
  works with, so an old app can tell its user to update instead of
  failing oddly.

## What the policy needs in code

Items 1 to 10 were done in 0.5e, each except for what it lists under "Not
done". Item 11 is written down but not fixed, and item 12 is open.

1. **`gone` problem code.** *Done in 0.5e*: `gone` is in
   `una_api::PROBLEM_CODES`, and `una_kernel::http::gone(MethodFilter)` is
   what a removed route is mounted as, with `OpenApiRouter::route` next to
   the module's documented routes, so it answers `410` and is out of the
   document.
2. **Deprecation headers.** *Done in 0.5e*: the marker is the operation
   extension `x-una-deprecation` in the route's `#[utoipa::path]`
   (`extensions(("x-una-deprecation" = json!({ "deprecated": "2026-11-13",
   "sunset": "2027-06-01", "link": "https://..." })))`), read as
   `una_kernel::http::Deprecation`. `una_api::spec` sets `deprecated: true`,
   a line in the description and the three headers on every response from
   it; `una_api::layers::with_deprecations` sends `Deprecation`, `Sunset`
   and `Link` from the same document, so the two can't disagree. It is
   the outermost layer, so answers the middleware makes (a timeout, a
   panic, a refused origin) carry them too.
   `Registrar::routes` refuses a malformed marker at startup. Rust's
   `#[deprecated]` on a handler is not the way: it carries no dates. Not
   done: `rel="sunset"`, and a way to announce a deprecated field.
3. **A guardrail.** *Done in 0.5e*:
   `deprecated_operations_have_dates_and_six_months_notice` in
   `bin/una/tests/guardrails.rs` fails for an operation that is
   `deprecated` without the marker or the reverse, and for a sunset less
   than six months after the marker's `deprecated` date unless
   `SHORT_NOTICE` says why. Both dates are the marker's own, so this test
   alone would pass a marker dated in the past; `api/release.mjs` (item 5)
   ties `deprecated` to the release.
   Not done: "never less than two minor releases", which can't be read
   from the document and which the release check (item 5) doesn't read
   either.
4. **A breaking-change check in CI.** *Done in 0.5e*: `api/breaking.mjs`
   (`npm run breaking` in `api/`, the `breaking` job of
   `.github/workflows/api.yml`) compares `openapi.json` with the one at the
   last `v*` tag and fails on a removed operation, parameter, field, enum
   value, union member or success status, a retyped field, a field of an
   answer made nullable or optional, a new required request field or
   parameter, a request enum that was open and is closed, a lenient
   request body made strict, and a route guests may no longer call, unless
   a `- **Breaking` bullet above the last release's heading in
   `docs/api-changelog.md` names it in backticks after `Allows:`
   (`` `METHOD /path` ``, `` `operationId` ``, `` `Schema.field` `` or
   `` `Schema` ``). A route under another version prefix is another route.
   It reads the
   document only: a change of behaviour, of a failure's status or `code`,
   of a default or of a limit is not seen and is still the author's to
   record. [api-clients.md](api-clients.md) says how it reads the
   document's older styles.
5. **The changelog as part of a release.** *Done in 0.5e*:
   `api/release.mjs` fails when `info.version` in `openapi.json` isn't the
   workspace version, when `docs/api-changelog.md` has no
   `## X.Y.Z (D Month YYYY)` heading for the workspace version, when
   entries are left under `## Unreleased` once the version is ahead of the
   last tag, or when a pushed tag isn't `v` plus that version. It also
   fails when an `x-una-deprecation` that the last release didn't carry
   has a `deprecated` date before the date in that heading, and when one
   it did carry has a changed `deprecated` date or an earlier `sunset`, so
   the notice counts from a release and can't be shortened afterwards. It
   runs on
   pull requests (`api.yml`) and on a tag push
   (`.github/workflows/release.yml`). Not done: "never less than two minor
   releases" between a deprecation and its sunset, which nothing checks.
   *`info.version`: done in 0.5e.* It is
   the workspace version already (utoipa takes it from the crate), which
   was not raised after the `v0.4.0` tag. `documents_carry_the_workspace_version`
   in `bin/una/src/main.rs` fails when `openapi.json` or
   `docs/realtime.asyncapi.yaml` says another version, so raising
   `version` in the root `Cargo.toml` is the one step, followed by
   regenerating `openapi.json` and editing the AsyncAPI file's `version`.
6. **Discovery.** *Done in 0.5e*: `GET /system/discovery` in `una-api`
   next to `/system/info`, with `api`, `server`, `modules`, `realtime` and
   `min_client`. The limits are `una-realtime`'s constants, now public
   (`MAX_MESSAGE`, `MAX_HOLDS`, `MAX_TOPICS`, `LIST_LIMIT`, `MAX_CURSOR`,
   `PING_EVERY`, `PROTOCOL`); the module hands them to the kernel as
   `una_kernel::RealtimeInfo`, so `una-api` doesn't depend on it.
   `ping_seconds` is `[realtime] check_seconds` when the server sets it,
   the interval its sockets really use.
   `min_client` is the `clients` settings group. Not done: the topics and
   hint types the enabled modules send, which no registry lists yet.
7. **Lenient request bodies, or a rule.** *Done in 0.5e, as a rule*:
   "Strict request bodies" above. The seven strict bodies keep
   `deny_unknown_fields` and say so in their descriptions in the document;
   `bodies_refuse_fields_they_do_not_know` in
   `modules/messages/tests/messages.rs` holds the `422`. Not done: the
   descriptions of `BlockDesign` and `Frame`, which are strict and don't
   say so, and a guardrail that makes a new strict body a listed decision.
8. **Realtime `protocol`.** *Done in 0.5e*: `hello` reads the optional
   `protocol`; the first `sync` frame after it, now always sent, says the
   version the connection uses; a version below `una_realtime::PROTOCOL_MIN`
   is answered `unsupported_protocol` and closed with `4400`. Only `0` is
   that low today.
9. **Realtime error codes.** *Done in 0.5e*, as realtime's own list:
   `una_realtime::ERROR_CODES` (`invalid_message`, `unavailable`,
   `unsupported_protocol`), published as `RealtimeErrorCode` in
   `docs/realtime.asyncapi.yaml`. No problem document carries them, so
   they stay out of `PROBLEM_CODES`. `realtime_codes_are_published` in
   `bin/una/src/main.rs` fails when the document and the list differ.
10. **Close codes.** *Done in 0.5e*: `4401` when the session ended, `4403`
    when its profile changed, `1011` after two failed session checks
    (`una_realtime::CLOSE_CODES`, published as `RealtimeCloseCode`).
    *Done in 0.6*: `1012` on shutdown, sent to every open socket when the
    server is told to stop, and `1013` for a profile's connection past
    `[realtime] max_connections_per_profile`.
11. **Generated clients.** *Recorded in 0.5e, not fixed*: what each
    generated client does with an extra field, an unknown enum value, an
    unknown union member and an unknown problem code is in
    [api-clients.md](api-clients.md), "Values a client wasn't built with".
    TypeScript decodes all of them and has `Open<T>` for the types; Swift
    and Kotlin as generated fail to decode an unknown enum value, a new
    problem code included. Not done: for Swift, opening the enums and
    dropping `additionalProperties: false` from schemas only answers use
    (translations in `api/prepare.mjs`); for Kotlin, `enumUnknownDefaultCase`
    in `api/kotlin.sh` and the app's `Json` settings; and the test that
    feeds each client such an answer. The test needs each client's
    toolchain to run and fails until the Swift and Kotlin changes land, so
    the three belong in one change. A union member a client doesn't know
    stays the app's to skip: neither generator can open a union.
12. **Tag v0.1.0.** *Not done*: the tags are `v0.2.0` to `v0.4.0`. What is
    left is one command, `git tag v0.1.0 b632dab30`, if the record should
    be complete; the changelog names that commit as the baseline.
