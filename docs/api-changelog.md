# API changelog

What changed for clients of `/api/v1` and of the WebSocket in each release,
newest first. Only what a client can see is listed: routes, fields, headers,
error codes and behaviour. Server-side work with no visible effect is left
out. The rules these entries follow are in
[api-versioning.md](api-versioning.md).

**Breaking** marks a change that can make a correct client fail. una-rs is
at 0.n and private, so breaking changes have been made without notice; from
1.0 they follow the policy.

Each release was checked by comparing `openapi.json` at its tag with the one
before, and by reading the commits between them.

## Unreleased (0.5)

### 0.5c

Document only, except the two fixes at the end.

- **Breaking for generated clients.** Unions are `oneOf` of named members
  with a `discriminator` and a mapping: `Target` (`route`, `url`,
  `action`), `ResolvedBlock` (a member per block kind, `<Kind>Block`, whose
  `data` is what that block's route answers), `Notification` (a member per
  kind, `<Kind>Notification`, whose `data` is that kind's payload) and
  `Change` in sync answers (`ActivityChange`, `NotificationChange`,
  `ConversationChange`). `Notification.data` and `Change.data` were
  untyped. `x-una-notifications` and `x-una-sync-types` list the kinds with
  a description each. A server newer than a client can send a kind the
  client's union doesn't have; clients must skip it.
- **Breaking for generated clients.** A nullable field of a plain type is
  written `type: [T, "null"]`; a nullable reference stays `oneOf` with
  `null` last. Every response has a description, the two shared problem
  responses are `components.responses.Problem` and `.Unauthenticated`, and
  `Page_<T>.items` refers to `<T>`.
- The document states headers as the server behaves: no `Idempotency-Key`
  on uploads, the chat stream, `/auth/...` and `/me/delete`; `Retry-After`
  on every `429` and on `409` of keyed writes; `Idempotent-Replayed` on
  replayed `4xx` answers too. The agents' webhook is documented with its
  own scheme, `agentKey`.
- Fixed: `/auth/...` routes were recorded under `Idempotency-Key` when a
  signed-in client sent one, although their answers carry credentials. They
  are no longer recorded or replayed.
- Fixed: a notification of a kind no module declares, or with data that
  doesn't fit its kind, is refused when it's made rather than delivered.

### 0.5b

- **Breaking for clients that tell an absent field from `null`.** Optional
  fields of answers are now always sent, as `null` when empty. They used to
  be left out. The fields: `body_html` (cards, posts, events, discussions),
  `text_html` (albums, files), `viewer` in a profile's connections, `mine` in
  an item's interactions, `csrf_token` and `token` in session answers,
  `csrf_token` in `GET /me`, `detail` in problem documents, `version` and
  `data` in sync changes (tombstones), `splash` and `submenu` in resolved
  pages, `frame`, `rounded_on`, `view` and `more_path` in layout blocks,
  `options` and `accept` in form fields, and `values` in forms. The same
  holds for `sync` frames on the WebSocket.
- **Breaking for generated clients.** Paths in `openapi.json` no longer
  start with `/api/v1`; the document has `servers: [{url: /api/v1}]`
  instead. Requests on the wire are unchanged. A client generated from the
  document must take its base URL from `servers`.
- The document describes headers the server already handled:
  `Idempotency-Key` on signed-in writes, `If-None-Match` and `ETag` on
  cacheable reads, `Idempotent-Replayed`, and `Retry-After` with `429` and
  with `409 idempotency_in_progress`. No behaviour changed.
- The document writes every nullable field one way (`oneOf` with `null`),
  and marks fields that are always sent as required (862, from 720).

### 0.5a

Document only; nothing changed on the wire.

- Every operation states its security: the `una_session` cookie with
  `X-CSRF-Token` on unsafe requests, or a bearer token. 68 operations are
  marked as open to guests.
- Every operation has a `default` problem response, and `401` where it needs
  a session.
- `Problem.code` is the enum `ProblemCode`, listing all 85 codes. It was a
  plain string.

## 0.4.0 (11 November 2026)

- `ProfileStatus` has a new value, `deleted`. Deleting a group marks its
  profile `deleted` at once; what was posted in it is removed in the
  background.
- **Breaking.** Writes that used to succeed are now refused:
  - Editing, publishing or adding to an item in a group after leaving it or
    being banned from it answers `403`. This covers posts, feed posts,
    events, albums, files and discussions.
  - A post's edit that only changes its cover counts against
    `max_attachments`, as an event's already did.
  - Items added to an album count against the author's quotas.
- A group no longer goes away, or is suspended, when its creator's account
  is deleted.
- A bad invite token for a secret group, or a post into one, answers `404`,
  so neither confirms the group exists.
- Where joining a group is reviewed, only its moderators may invite. Lifting
  a ban takes the rank of whoever set it. Both answer `403` otherwise.
- A failed upload of files no longer spends the uploader's quota.
- The dashboard's "this week" counts follow the server's clock.
- A home feed that wasn't written to while its owner was away is rebuilt
  when they return; its content is the same.

No routes or fields were added or removed.

## 0.3.0 (10 November 2026)

- **Breaking.** `POST /posts/{id}/moderation` (`moderatePost`) is removed,
  with the schemas `Decision` and `ModerationRequest`. Posts are decided in
  the shared moderation queue like every other kind.
- **Breaking for agent triggers.** The events `posts.published` and
  `discussions.started` are gone. Every kind announces
  `content.item_published`, and an agent may listen for one kind of it, such
  as `content.item_published.post`. Stored triggers were migrated.
- Held discussions are announced when a moderator approves them. They
  weren't before.
- An `Idempotency-Key` is recorded and replayed for live sessions only.
- The WebSocket reads its viewer again at every ping (30 seconds) and
  closes after two failed checks. Roles taken away stop applying to an open
  connection, and a signed-out session stops receiving.
- Recovery codes are longer (80 bits).
- `Strict-Transport-Security` is sent over https.
- An agent provider's base URL must be on the public internet unless the
  site allows private networks.
- Menu items and the followers tile carry the icons UNA gives them.

## 0.2.0 (10 November 2026)

- **Breaking.** Turning off two-factor sign-in needs a code:
  `TotpDisableRequest.code` is required.
- **Breaking.** Changing the categories of posts and discussions needs a
  recent `POST /me/confirm`, and answers `confirmation_required` without
  one.
- Password re-checks share ten tries per account per fifteen minutes, and
  sign-in tries are counted per email and per address. Past them the
  request is refused.
- Password reset links stop working when the account's email or password
  changes.
- Anonymous items stay visible across a block, so a block no longer shows
  who wrote them.
- An agent whose provider is turned off can't be chatted with.
- Events, albums and files skip review for holders of the moderation
  permission, not for a role by name.

## 0.1 (10 November 2026)

The baseline the first review was made against, at `b632dab30`; not tagged.
274 operations under `/api/v1`, the WebSocket at `/api/v1/realtime` with
the change stream and topics, one problem shape and one page shape.
Everything before it is unrecorded.
