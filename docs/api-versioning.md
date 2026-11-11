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
- A new optional field or parameter in a request.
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
  case rather than fail to decode. Never send back a value the server
  didn't give you.
- **Unknown problem codes:** act on the HTTP status. `4xx` means don't
  retry unchanged, `409` and `429` mean retry later (honour `Retry-After`),
  `5xx` means retry with backoff. Show a generic message for the status;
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

**Today.** The server is already lenient where it reads: client frames on
the WebSocket ignore unknown fields. `POST /sync` refuses unknown fields in
its body, and so does any request type marked `additionalProperties: false`.

## Deprecating a route or a field

**Proposed.** Nothing is removed from `/api/v1` without these steps, in
this order:

1. **The document.** The operation, parameter or property gets
   `deprecated: true`, and its description says what to use instead and
   the date it stops working.
2. **The changelog.** An entry under the release that deprecates it, marked
   **Deprecated**, with the replacement and the sunset date. A second
   entry, marked **Breaking**, in the release that removes it.
3. **Response headers**, on every answer of a deprecated operation:
   - `Deprecation: @<unix-seconds>` (RFC 9745): when it was deprecated. A
     date in the past means deprecated now.
   - `Sunset: <HTTP-date>` (RFC 8594): when it stops working.
   - `Link: <https://.../docs/api-changelog#...>; rel="deprecation"`, and
     `rel="sunset"` when a separate page explains the removal.

   A deprecated field or parameter can't be flagged per field by a header.
   It is flagged in the document and the changelog only, unless every use
   of the operation is affected.
4. **Notice.** At least **six months** between the release that deprecates
   and the date in `Sunset`, and never less than two minor releases. A
   security problem can shorten this; the changelog says why.
5. **Removal.** After the sunset date the route answers `410 Gone` with the
   problem code `gone` for at least one more release, then is removed. A
   removed field is simply no longer sent.

During the notice period the deprecated thing keeps working exactly as it
did. Deprecation is not a licence to let it rot.

A value of an enum, a problem code, a frame type or a topic is deprecated
the same way, without headers: marked in the document it lives in
(`openapi.json` or `realtime.asyncapi.yaml`) and in the changelog.

**Today.** None of this exists. No operation is marked deprecated, the
server sends no `Deprecation` or `Sunset` header, and the one route removed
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
- There is no version in the handshake, no subprotocol
  (`Sec-WebSocket-Protocol` is not read), and no version field in `hello`
  or in any server frame.
- Client frames are read leniently: unknown fields are ignored, so a client
  can already send `hello` with an extra field and nothing happens. An
  unknown frame `type` is answered with `error` (`invalid_message`) and the
  connection stays open.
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
- `hello` gains an optional field `protocol`, an integer, `1` today. A
  client that leaves it out is taken to speak `1`. The first `sync` frame
  after `hello` gains `protocol` in its envelope, next to `type` and
  `data`, with the version the server will speak on this connection (the
  lower of the client's and the server's). This lets the frames change
  inside one prefix when both sides know how, without a second socket
  route. A server that can't speak a version that low answers `error` with
  `unsupported_protocol` and closes.
- The discovery endpoint states the realtime protocol versions a server
  speaks and the topics and hint types its enabled modules send.
- Hint names are namespaced by module (`messages.created`), as job kinds
  and permissions are. Three names predate the rule: `notification`,
  `notifications_read` and `feed.new` (sent by `timeline`). Under this
  policy they stay as they are in `/api/v1`; renaming them means sending
  both names for a deprecation period.
- A server closing a connection on purpose sends a close code a client can
  act on: `4401` session ended (sign in again), `4403` profile changed
  (reconnect), `1012` restarting (reconnect with backoff).

## Discovery

**Today.** `GET /system/info` answers the server's version and the
modules with their versions and whether each is enabled. Guests may call
it. It says nothing about API prefixes, sign-in methods, limits or
clients.

**Proposed.** A discovery document (the main session is adding the
endpoint) that a client reads before anything else, cacheable, open to
guests, with at least:

- `api`: the prefixes this server speaks, each with its status (`stable`,
  `deprecated`) and sunset date.
- `server`: the semver version.
- `modules`: the enabled ones.
- `realtime`: the path, the protocol versions and the limits (frame size,
  holds, topics).
- `min_client`: per client family, the oldest version the server still
  works with, so an old app can tell its user to update instead of
  failing oddly.

## What the policy needs in code

For the main session. None of this is done.

1. **`gone` problem code** in `una_api::PROBLEM_CODES`, and a way to mount
   a removed route as `410`.
2. **Deprecation headers.** A route-level marker (an attribute or a
   `Registrar` call) carrying the deprecation date, the sunset date and the
   changelog link, and a layer that adds `Deprecation`, `Sunset` and `Link`
   to that route's answers. `una_api::spec` should set `deprecated: true`
   from the same marker so the document and the headers can't disagree.
3. **A guardrail** that fails when an operation is `deprecated` in the
   document without the marker (or the reverse), and when a sunset date is
   less than six months after the deprecation date.
4. **A breaking-change check in CI.** Compare `openapi.json` with the one
   at the last tag and fail on a removed operation, a removed or retyped
   field, a new required request field or a removed enum value, unless the
   changelog has a **Breaking** entry for it. `docs/api-changelog.md` was
   built with such a comparison by hand.
5. **The changelog as part of a release.** Tagging a release without a
   changelog section for it fails. `info.version` in `openapi.json` should
   move with the workspace version (it still says 0.4.0 after 0.5a and
   0.5b).
6. **Discovery.** The endpoint above, in `una-api` next to
   `/system/info`, with `api`, `realtime` and `min_client`. The realtime
   limits should be read from the constants in `una-realtime`, which need
   to be public for that.
7. **Lenient request bodies, or a rule.** `SyncRequest` is
   `deny_unknown_fields`, so an older server refuses a newer client's extra
   field with `422`. Either drop it, or state in the document that request
   bodies are strict and new request fields need a version check first.
8. **Realtime `protocol`.** Read the optional `protocol` in `hello`; send it
   back on the first `sync` frame; add `unsupported_protocol`.
9. **Realtime error codes.** `invalid_message` and `unavailable` are sent
   in `error` frames and are not in `PROBLEM_CODES`. Add them, or give
   realtime its own published list.
10. **Close codes.** `socket.rs` closes with no code or reason when the
    session ends or the profile changes. Send `4401` and `4403`.
11. **Generated clients.** The TypeScript client, and Swift and Kotlin when
    0.5d adds them, must decode an unknown enum value to an "unknown" case
    rather than fail. Add a test that feeds each generated client an
    answer with an extra field, an unknown enum value and an unknown
    problem code.
12. **Tag v0.1.0** at `b632dab30` if the record should be complete; the
    changelog names that commit as the baseline.
