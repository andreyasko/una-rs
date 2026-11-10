# Intentional differences from UNA

Behavior a parity check should expect to differ, grouped by area. Each one
is a fix or a deliberate simplification, not an omission.

## Security

| Area | UNA | una-rs |
|---|---|---|
| Passwords | `sha1(md5(password) . salt)` | argon2id; an imported UNA hash works once and is replaced at sign-in |
| Sessions | `mt_rand` ids, not rotated at sign-in | 256-bit random tokens, new on every sign-in, stored hashed |
| Two-factor | could be skipped through the API | required for every client; admin APIs need it by default |
| CSRF | off in API mode; many changes were GETs | checked on every cookie request; changes are never GETs |
| Posting into groups | membership checked when the form rendered | checked when the post is submitted |
| Realtime | public channels anyone could subscribe to | a connection gets only its own profile's messages |
| Rich text | stored as typed | sanitized to an allowlist when saved |

## Visibility

| Area | UNA | una-rs |
|---|---|---|
| Lists | filtered in PHP after the query, so pages came back short | filtered in SQL; pages are always full |
| Restricted forum categories | hidden on two pages only | hidden everywhere: lists, search, comments, notifications |
| Selected friends, relations, custom privacy | supported | not yet; imported items with them are private to their author |
| Group content after closing a group | kept its old audience | narrowed to members at once |
| Anonymous posts | author visible in some feeds and APIs | never shown, never on the author's timeline, never sent to followers |

## Features

| Area | UNA | una-rs |
|---|---|---|
| Notifications | computed on every read | written when the event happens, grouped ("A and 5 others") |
| Discussion subscribers | listed but never notified | notified of new replies |
| Unread replies | not tracked | per-person read position, unread counts |
| Hot feed | table truncated and rebuilt (empty meanwhile) | recomputed in place every five minutes |
| Home feed | built on read from up to nine queries, offset paging | written on post, keyset paging; large accounts read on demand |
| Post edit history | none | every revision kept |
| Group roles | bitmask whose meaning depended on a site option | fixed ladder: owner, admin, moderator, member |
| Friends in the home feed | friends subscribed to each other | follows only; friends who don't follow don't appear |
| Posting on another person's timeline | allowed by their privacy | not yet; imported ones move to the author's timeline |
| Page blocks | service calls stored as strings | typed block types, checked when saved |

## Not imported

Photos, videos, files and albums come with their files when `--files`
points at UNA's storage directory. Not imported: profile pictures and
fields beyond the name and about text, post covers and attachments, feed
posts' own comments, reactions and media, blocks, votes, favorites,
notifications, events, messages, settings, pages and menus (the starting
site stays), language strings, sessions, and every module una-rs doesn't
have; the import report counts their timeline events. Content with a
custom privacy list arrives private to its author.
