# Pending in NEO: member blocks

The server side of blocks between members shipped in Phase 4 B1
(`docs/api-shared.md`, "Blocks"). NEO doesn't offer them yet. Another
session has uncommitted work in `neo/`, so this waits for it. Build it,
then delete this file.

## Profiles

- Add **Block** to the profile menu. When `GET /profiles/{id}/connections`
  answers `viewer.blocking: true`, show **Unblock** instead, put a "You
  blocked this profile" banner on the restricted copy, and hide follow and
  friend.
- Blocking is `POST /profiles/{id}/block`; unblocking is
  `DELETE /profiles/{id}/block`.
- Errors:
  - `403 blocked`: offer Unblock.
  - `403 staff_profile`: say staff can't be blocked.
  - `409 block_limit`: say the list is full.
  - `422` with `self` or `own_profile`: hide the action for one's own
    profiles.
- A `404` on an action, or a restricted profile, means the same as for any
  other profile. Never word anything as "blocked" to the blocked side.

## Conversations

- Add Block / Unblock on a direct conversation, and on a member's row in a
  group conversation.
- After a block, the direct conversation arrives as `gone` in sync; drop it
  locally.
- Sending answered `contact_restricted`: show "This profile doesn't take
  messages from you".
- In a group, a reply whose `reply_to.text` is empty and whose author the
  viewer blocks renders as "Message hidden".

## Settings

- Add a **Blocked** tab: `GET /me/blocks`, paged by cursor. Each row shows
  the profile card, the date (`since`) and an Unblock button.

## Realtime

- On `notifications_read`, reload the notification list as well as the
  badge.
- Apply `gone` tombstones that arrive unprompted after a block.

New strings go in both `en.json` and `ru.json` (`docs/i18n-russian.md`).
