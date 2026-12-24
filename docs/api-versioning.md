# API versioning and deprecation

What a client of una-rs can rely on, and how the API changes. This describes
the server at 0.6, and most of it is held by checks ("What the policy needs in
code"). Parts marked **Proposed** aren't decided or aren't built.

Until 1.0 the API may break in any release; breaks are recorded in
[api-changelog.md](api-changelog.md), and CI refuses one that isn't. The
promises below hold from 1.0.

## What is versioned

Three things carry a version, and they aren't tied together:

- **The path prefix**, `/api/v1`. Every route and the WebSocket are under
  it. `openapi.json` names it once, in `servers`.
- **The server's version**, `0.n.m`: the workspace version, git tags
  `v0.2.0` to `v0.6.0`, `info.version` in `openapi.json`, and `version` in
  `GET /system/info`.
- **Each module's version**, in `GET /system/info`. They all follow the
  workspace today.

The path prefix is the contract's version: it changes only for a breaking
change. The server's version is semver and says which additions a server
has. A client checks the prefix to know it can talk to a server, and the
discovery endpoint to know what that server offers.

## What `/api/v1` promises

Within `/api/v1`, changes are additive. A client written against one release
keeps working against every later one. `api/breaking.mjs` compares the document
with the last release's in CI, and a break it finds needs a **Breaking** entry
in the changelog that names it.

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

These are breaking, and from 1.0 need `/api/v2` or the deprecation path below:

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

Most request bodies ignore a field they don't know. Some refuse it with
`422 invalid_body`, and the document marks each of those with
`additionalProperties: false`:

- `SyncRequest` (`POST /sync`);
- `NewConversation`, `ConversationChanges`, `ConversationMembersAdd`,
  `ConversationRead`, `NewMessage` and `MessageEdit` (the messages routes);
- `BlockDesign` and its `Frame`, inside the admin's page layout writes, and
  a block's `params`, which are checked against the block type's own
  schema;
- `NewField`, `FieldUpdate` and their `FieldRules`, `NewList`,
  `LabelsUpdate`, `NewListValue` and `ListOrder` (the admin's profile fields
  and lists);
- `ElevationRequest` (`POST /me/elevations`).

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

From 1.0, nothing is removed from `/api/v1` without these steps, in this
order:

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
   - `Link: <https://.../docs/api-changelog#...>; rel="deprecation"`.
     **Proposed:** `rel="sunset"` too, when a separate page explains the
     removal.

   A deprecated field or parameter can't be flagged per field by a header.
   It is flagged in the document and the changelog only, unless every use
   of the operation is affected.
4. **Notice.** At least **six months** between the release that deprecates
   and the date in `Sunset`. A security problem can shorten this; the
   changelog says why. **Proposed:** never less than two minor releases
   either.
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

The server does steps 1, 3 and 5 from one marker on the route (see "What the
policy needs in code"). The six months of step 4 are held by two checks: a
guardrail measures them between the marker's own two dates, and
`api/release.mjs` refuses a `deprecated` date earlier than the release that
first carries the marker. No operation is marked deprecated yet. One route,
`POST /posts/{id}/moderation`, was removed in 0.3 without notice.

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

- The WebSocket lives under the REST prefix, at `/api/v1/realtime`. That
  prefix is the only version it has.
- There is no version in the handshake and no subprotocol
  (`Sec-WebSocket-Protocol` is not read). `hello` takes an optional
  `protocol`, an integer, `1` today and `1` when left out; the first `sync`
  frame after each `hello` carries `protocol` in its envelope, next to
  `type` and `data`, with the version the connection uses (the lower of
  the client's and the server's). That frame is always sent, even when
  nothing changed. A version the server no longer speaks is answered with
  `error` (`unsupported_protocol`) and the close code `4400`. Only `0` is
  that low.
- Client frames are read leniently: unknown fields are ignored, so a client
  can already send `hello` with an extra field and nothing happens. An
  unknown frame `type` is answered with `error` (`invalid_message`) and the
  connection stays open. The `error` frame's own codes (`invalid_message`,
  `unavailable`, `unsupported_protocol`) are `una_realtime::ERROR_CODES`,
  published as `RealtimeErrorCode` in the AsyncAPI document; they are not
  problem codes.
- A server closing a connection on purpose sends a close code a client can
  act on: `4401` session ended (signed out or expired, so the
  handshake would answer `401`: ask `/me`), `4403` profile changed (reconnect at once), `4400` after
  `unsupported_protocol` (don't reconnect), `1011` when the session couldn't
  be read twice in a row (reconnect with backoff), `1012` when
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
- The frames follow the same additive rule as REST, and the lists above
  include them. `docs/realtime.asyncapi.yaml` is the contract.
- `protocol` in `hello` lets the frames change inside one prefix when both
  sides know how, without a second socket route. A breaking change that can't
  be made so ships under a new prefix, like any other.
- The discovery endpoint states the protocol versions a server speaks.
  **Proposed:** the topics and hint types its enabled modules send too.
- Hint names are namespaced by module (`messages.created`), as job kinds
  and permissions are. Three names predate the rule: `notification`,
  `notifications_read` and `feed.new` (sent by `timeline`). They stay as they
  are in `/api/v1`; renaming them means sending both names for a deprecation
  period.

## Discovery

`GET /system/info` answers the server's version and the
modules with their versions and whether each is enabled. Guests may call
it. `GET /system/discovery` is the document a client reads before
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

What holds each part:

1. **The deprecation marker** is the operation extension `x-una-deprecation`
   in the route's `#[utoipa::path]`
   (`extensions(("x-una-deprecation" = json!({ "deprecated": "2026-11-13",
   "sunset": "2027-06-01", "link": "https://..." })))`), read as
   `una_kernel::http::Deprecation`. `una_api::spec` sets `deprecated: true`, a
   line in the description and the three headers on every response from it;
   `una_api::layers::with_deprecations` sends `Deprecation`, `Sunset` and
   `Link` from the same document, so the two can't disagree. It is the
   outermost layer, so answers the middleware makes (a timeout, a panic, a
   refused origin) carry them too. `Registrar::routes` refuses a malformed
   marker at startup. Rust's `#[deprecated]` on a handler is not the way: it
   carries no dates.
2. **The notice.** `deprecated_operations_have_dates_and_six_months_notice` in
   `bin/una/tests/guardrails.rs` fails for an operation that is `deprecated`
   without the marker or the reverse, and for a sunset less than six months
   after the marker's `deprecated` date unless `SHORT_NOTICE` says why.
3. **A removed route** is mounted as `una_kernel::http::gone(MethodFilter)`,
   with `OpenApiRouter::route` next to the module's documented routes, so it
   answers `410` with the code `gone` and is out of the document.
4. **Breaking changes.** `api/breaking.mjs` (`npm run breaking` in `api/`, the
   `breaking` job of `.github/workflows/api.yml`) compares `openapi.json` with
   the one at the last `v*` tag, and fails for a break the changelog doesn't
   name in backticks after `Allows:`. [api-clients.md](api-clients.md), "The
   comparison with the last release", lists what it finds. It reads the
   document only: a change of behaviour, of a failure's status or `code`, of a
   default or of a limit is not seen and is the author's to record.
5. **Releases.** `api/release.mjs` holds the versions, the changelog's heading
   and the dates of deprecations together
   ([api-clients.md](api-clients.md), "The release check"). It runs on pull
   requests and on a tag push (`.github/workflows/release.yml`).
   `documents_carry_the_workspace_version` in `bin/una/src/main.rs` fails when
   `openapi.json` or `docs/realtime.asyncapi.yaml` says another version than
   the workspace.
6. **Discovery** is `GET /system/discovery` in `una-api`. The realtime limits
   are `una-realtime`'s constants, which the module hands to the kernel as
   `una_kernel::RealtimeInfo`. `min_client` is the `clients` settings group.
7. **Strict bodies** keep `deny_unknown_fields`.
   `bodies_refuse_fields_they_do_not_know` in
   `modules/messages/tests/messages.rs` holds the `422` for the messages
   bodies and `POST /sync`.
8. **Realtime codes.** `una_realtime::ERROR_CODES` and `CLOSE_CODES` are
   published in `docs/realtime.asyncapi.yaml` as `RealtimeErrorCode` and
   `RealtimeCloseCode`. `realtime_codes_are_published` in
   `bin/una/src/main.rs` fails when the document and the lists differ.

Not done:

- A check for "never less than two minor releases" between a deprecation and
  its sunset, `rel="sunset"`, and a way to announce a deprecated field.
- The topics and hint types the enabled modules send, in discovery. No
  registry lists them yet.
- A line in the descriptions of the strict bodies outside messages and sync
  saying that they are strict, and a guardrail that makes a new strict body a
  listed decision.
- Swift and Kotlin clients, as generated, that decode an enum value or a
  problem code they weren't built with: [api-clients.md](api-clients.md),
  "Values a client wasn't built with".

## Making a release

1. Raise `version` in the root `Cargo.toml`, regenerate `openapi.json`
   (`cargo run -p una -- openapi --out openapi.json`) and set the same
   `version` in `docs/realtime.asyncapi.yaml`. Commit with it the lockfiles
   that carry the version, `Cargo.lock`, `examples/site/Cargo.lock` and
   `desktop/src-tauri/Cargo.lock`, which CI builds with `--locked` (a cargo
   command without it, run in each, rewrites them), and the client's version
   (`yarn workspace una-rs-client generate` from `neo/`).
2. Rename `## Unreleased` in `docs/api-changelog.md` to
   `## X.Y.Z (D Month YYYY)`.
3. Once that is on main and CI has passed on the commit, tag it `vX.Y.Z` and
   push the tag. The Release workflow checks the changelog, that the commit is
   on main and that CI passed there, then builds the server's image and
   publishes it as `ghcr.io/<owner>/una-rs:X.Y.Z`, and as `latest` when no
   higher version is tagged. Tagged too early, it fails: run its failed jobs
   again once CI is green. Any other `v*` tag, `v0.7.0-rc.1` for one,
   publishes nothing. To try the build before tagging, run the workflow by
   hand (Actions, Release, Run workflow): it builds the image and pushes
   nothing. The first image GitHub makes a package of is private until
   someone makes the package public.
   Check an image's provenance with
   `gh attestation verify oci://ghcr.io/<owner>/una-rs:X.Y.Z --owner <owner>`.
4. Run `scripts/make-upgrade-fixture.sh vX.Y.Z` and commit the
   `fixtures/upgrade/vX.Y.Z.sql.gz` it writes: a small database as that
   release makes it, which CI's `upgrade` job restores and migrates to the
   current code (`scripts/ci-upgrade-check.sh`). The script says what it
   needs.
