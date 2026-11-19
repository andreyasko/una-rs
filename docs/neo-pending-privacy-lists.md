# Pending in NEO: items for specific friends and levels

The server side of the audience `selected` shipped in Phase 4 P2
(`docs/api-shared.md`, "Selected audiences"). NEO and Studio don't offer it
yet. Another session has uncommitted work in `neo/`, so this waits for it.
Build it, then delete this file.

## The client

- Regenerate the client (`yarn workspace una-rs-client generate`):
  `Audience` has `selected`, item types and feed items have `selected`
  (`SelectedAudience | null`), and every create and update body that
  takes `audience` takes `selected_profiles` and `selected_roles`.
- Until the picker below exists, the audience select of every form lists
  `selected` (its words are `form.audience.selected`); choosing it alone
  is refused with `422 selected_empty`. Hide the choice until the picker
  ships, or ship both together.

## The audience picker

- In the audience select of the forms for posts, discussions, events,
  photos, videos, files, albums and feed posts, add **Specific friends and
  levels** (`form.audience.selected`, UNA's "Specific friends..." and
  "Specific membership levels..."). Choosing it opens a sheet with two
  parts:
  - **Specific friends** (`form.selected_profiles`, help
    `form.selected_profiles.help`): the acting profile's friends,
    `GET /profiles/{id}/friends` paged by cursor, with a search box that
    filters what is loaded and loads more as it scrolls (the server has no
    search within friends yet). Chips for the picked ones, removable.
  - **Specific membership levels** (`form.selected_roles`, help
    `form.selected_roles.help`): `GET /content/audience-roles`, each
    role's `title` and `icon`, as checkboxes. It leaves out the roles
    given by standing (`guest`, `member`, `unconfirmed`, `pending`,
    `suspended`), which can't be picked.
- Send `audience: "selected"` with `selected_profiles` (ids) and
  `selected_roles` (keys). On an edit, send both lists whole when either
  changed; leave both out to keep the picks.
- Prefill an edit from the item's `selected` (`profiles[].id`, `roles`).
  Only the author and staff get it; for anyone else it is `null`, and the
  item shows the audience alone, never
  who was picked.
- Errors:
  - `403 selected_not_friend`: someone picked is no longer a friend;
    reload the friends and ask again.
  - `422` on `selected_profiles` or `selected_roles`: `selected_empty`
    (pick someone), `too_many` (the site's `social.max_selected`),
    `unknown_role`, `role_not_selectable`, `not_selected` (picks sent with another audience: a
    client bug).
- Album media follow the album: their own forms keep the audience select
  disabled, as now.

## Feeds and sync

- An item whose audience is `selected` shows its audience icon on cards
  and in the composer's summary ("Specific friends and levels").
- A held item that arrives `gone` after the author takes the viewer off
  is dropped like any other tombstone.

## Studio

- `max_selected` (1 to 5000, default 200) is a new key of the `social`
  settings group (`GET /admin/settings/social`); Studio's settings
  screen shows it as it shows the group's other keys.

New strings go in both `en.json` and `ru.json` (`docs/i18n-russian.md`).
The server's catalog already has the form words above in both.
