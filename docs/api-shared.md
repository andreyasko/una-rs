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
  as optional fields.
- **Media**: `variants {thumb, medium, large, mp4, poster}`,
  `download_url`, `original_name`, `duration_ms`.
- **Activities and items** carry `version` (a digest of the activity as
  the viewer sees it, which the change stream compares) and `viewer`
  (`ItemViewer`: reaction, favorited, can_react, can_comment, can_edit,
  can_delete); activities keep `reposted` and `can_repost`.
- **Writes** honour `Idempotency-Key`: the first answer is replayed to a
  retry for a day.
- **Change stream**: `POST /sync` with holds and heads, and the WebSocket
  (`docs/sync-design.md`). `GET /sync` answers the same `SyncResponse` as a
  poll: badges and notifications, no holds.
- **Caching**: GETs carry an `ETag` and answer `304` to `If-None-Match`.
- **Sign-in**: v2 uses OAuth 2 with PKCE for public clients (the desktop
  app); una-rs adds the same, beside `POST /auth/login`.
- **Spec layout**: una-rs keeps `/api/v1` in every path for now; moving it
  to `servers`, as v2 does, would let one generated client serve both.

Done on una-rs: `Idempotency-Key`, the change stream, errors, lists, ids,
images, media, `version` and `viewer`. To do: `next_cursor: null`, `ETag`,
`GET /sync`, OAuth 2 PKCE.

## Notification kinds

`Notification.kind` names what happened, with `actors` (who, newest first)
and `data`. v2 keeps UNA's own action name in an extra `source` field and
sends `other` for actions with no kind here.

| Kind | What happened | Object |
|---|---|---|
| `graph.followed` | Someone followed the recipient | the follower |
| `graph.friend_requested` | Someone asked to be friends | the requester |
| `graph.befriended` | A friend request was accepted | the new friend |
| `social.reacted` | Someone reacted to the recipient's item (`data.kind`: the reaction) | the item |
| `social.mentioned` | The recipient was mentioned | the item mentioning them |
| `social.comment` | Someone commented on the recipient's item | the item |
| `social.reply` | Someone replied to the recipient's comment | the comment |
| `discussions.reply` | A reply in a discussion the recipient follows | the discussion |
| `groups.join_requested` | Someone asked to join a group the recipient manages | the group |
| `groups.approved` | The recipient's request to join was approved | the group |
| `groups.invited` | The recipient was invited to a group | the group |
| `invites.joined` | Someone the recipient invited joined the site | the new member |
| `timeline.reposted` | Someone reposted the recipient's item | the item |

The kinds are set where each module delivers its notifications
(`una_notify::deliver`: `crates/una-notify/src/lib.rs`,
`modules/{discussions,groups,invites,timeline}/src/lib.rs`); add new ones
here.
