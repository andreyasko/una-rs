# Parity with a stock UNA: pages, splash, Studio

Compared against UNA's master branch (`17f34a80`, 2026-11-05), installed
with its command-line installer: core, English, Artificer, persons,
organizations, posts, groups, forum, timeline, photos, videos, files,
albums, invitations, notifications and polls.

The rule: reproduce what UNA does well, as it does it. Replace UNA's way
only where una-rs's design makes something genuinely better (typed blocks
and settings, sanitized rich text, the REST API, caches), and say so here.

## Pages and content

| UNA | una-rs | State |
|---|---|---|
| About, Terms, Privacy pages (`sys_about`, `sys_terms`, `sys_privacy`), one translatable `lang` block each, undeletable | `/about`, `/terms`, `/privacy` with UNA's texts, system pages (editable, not deletable or movable) | Done |
| `sys_footer` menu: about, terms, privacy, then copyright and switchers | `footer` menu, shown by NEO for `sys_footer` | Done |
| Sign-up text "By signing up, you agree to the Terms of Service and Privacy Policy" | Same, with links | Done |
| `lang` blocks translated per language through generated language keys | `layout.text` carries `translations` by locale; clients pick the viewer's | Done; better: no key per block |
| `{site_title}` in texts | Replaced at resolve, escaped | Done |
| Contact page and form (`bx_contact`) | Missing: a small module with settings, a rate-limited `POST`, a mail job | Planned |
| Guest splash (`splash.php`, per-platform switches, free HTML) | Typed splash settings (web and native), shown to guests on `/`; the sign-in form in a titled block with the links under it, as UNA's splash draws its login block | Done, but one switch for both apps where UNA has iOS and Android; better: no admin-written HTML, CSS or script |
| Page settings: SEO meta, cover, page type, submenu, sticky columns, cache, injections | Missing: typed `meta` and `cover`; no injections | Planned |
| 21 layouts | 4 | Later, if sites need them |
| Block settings: design box, title, background and padding hidden on phone, tablet, desktop and the mobile app | `design` on each block: the frame's parts and the screens it and each part are hidden on, in Studio's block settings; NEO draws it with UNA's block wrapper | Done |
| Block settings: icon, description, class, help, empty text, tabs, cache | Missing | Planned |
| Feed cards 2px apart on phones (the page shows through as a separator), 12px from tablets up | Same | Done |
| Search: the header box with live results (`get_data_search_api`), "See all results" to `searchKeyword.php?keyword=` with results per module | Header box suggests people and content from `/search/profiles` and `/search/content`; `/search?q=` is a page of the starting site with a search box, found content (cards with authors, anonymous hidden) and people; `/search-keyword?keyword=` opens it | Done; better: one full-text index over every kind, keyset pages, visibility checked in the query |
| Plus menu (`sys_add_content`): Post, Group, Discussion, Update, Photo, Video, File, Album, Poll, and Event where events are installed | `add` menu with the same items in the same order, each opening its form page (Update: the home page's post box); the create items left the account menu | Done, but no Poll item: polls go on posts and feed posts |
| Events (`bx_events`): an event is a context profile with fans (join, with or without confirmation), dates and time zone, location, repeating intervals, reminders, questionnaires, sessions and paid tickets | Events are a content kind (`events`): title, rich text, cover and attachments, start and end with an IANA time zone, all-day, place, online link and capacity, audience and group, comments and reactions, the timeline and search; people answer Going or Maybe (`PUT /events/{id}/rsvp`), a full or past event refuses, and attendees are listed; pages `/events`, `/events/new`, `/events/{id}`, `/events/{id}/edit`, the main menu and the Plus menu | First cut. Missing: an event's own feed and posting into it, join confirmation, repeating events, reminders, questionnaires, sessions, tickets, a calendar view, the date on feed cards, and notifying people who answered |
| Form pages (`1_column` with the cover for create and edit pages, `1_column_thin` with it for sign-up and passwords, without it for sign-in), titled "Create Group", "New Post", "Upload Photos" …; fields worded per form ("Group Name", "Description", "Visible to" with its help line, "Who can post", "Topic", "Header Image", "Allow comments"), audiences named Public, Members, Followers, Friends, Only me | The same layouts, cover and titles; NEO finds each field's label, help line and choices in una-rs's catalog (`form.<form>.<field>`, then `form.<module>.<field>`, then `form.<field>`, with `.help` and `.<value>`), each module wording its own forms with UNA's words, the API's field names as the fallback. Sign-in as UNA's: labels above, "Forgot password?" above a full-width button, "Create account" and the terms line | Done, but no Category or Location on groups, no group "Invite Members", and "Who can join" is a choice where UNA has an "Approval required to join" switch |
| Messenger (`bx_messenger`): talks (one-to-one and group), messages with replies, files, reactions, saved messages, mute and star, participants, search, calls (Jitsi), the header's messenger count | A `messages` module: direct and group conversations, members with read markers, mute and star, messages with replies and pictures, edits and deletions, unread counts, typing, realtime to members and a `conversations` sync source, and email and push notifications of new messages (one per conversation while something in it is unseen, worded at send time, never the same message twice, ended by reading, pushed after a short delay, then quiet for a while on each channel). NEO's own messenger (the same screens, list and conversation, phone and desktop) runs on it: `lib/una-rs/messenger.ts` answers its calls from the new API, una-rs's socket feeds its channels, and a una-rs composer sends and edits text | First cut. Missing: attaching pictures and files from NEO (the API takes uploads), reactions, saved messages, clearing a talk, talk settings, search inside a talk, calls, the "Direct" list's own kind rules, and importing UNA's messenger and convos |
| Account menu: the profile switcher, Dash, Settings, Add…, Studio, Sounds, Sign out, "Create a new profile" | The switcher and "New profile", Dashboard, Notifications, Invite friends, Settings, Sign out; sounds and theme in NEO's menu footer | Studio for admins (a `studio` menu action NEO links to its Studio). Missing: "Add…" |
| Member dashboard (`dashboard`, `TemplDashboardServices` stat block): the profile with its switcher, a tile per module with the member's count, settings, Sign out | `/dashboard` with the `identity.dashboard` block (`GET /me/dashboard`): modules install a `DashboardSource` (graph: friends and followers; posts, groups, discussions, events) with UNA's keys; NEO draws it with its own `dashboard_stat` element, as on UNA | Done, but no growth chips, unread counts on tiles or "Membership Limits" and "Invite" blocks; friends' and followers' tiles lead to the profile, having no pages of their own yet |
| Tab bar (`sys_tabbar`): Home and Explore, About, Terms, Privacy for guests; Home, Friends, Activity, Dashboard and the own profile for members | A `tabbar` menu with the same items but Friends (no friends page yet); `profile` is a menu action NEO draws as the member's avatar tab | Done |
| Feed post box: NEO shows a "Create new post" trigger (`get_create_post_form`) that opens the form in a modal | The same trigger on una-rs feeds (and a group's): the post form loads when it opens; the media button picks files first | Done |
| Page App config (`sys_objects_page.config_api`): `padding` and `gap` per screen, so a feed runs to the screen's edges on phones | `design` on a page (`padding_hidden_on`, `gap_hidden_on`), returned by `/layout/resolve` and saved from Studio's page API; NEO reads it as UNA's page config. Home and Explore run edge to edge on phones | Done; the page's default `designbox` isn't there yet, and Studio's page settings don't show it |
| Timeline item's manage menu (`bx_timeline_menu_item_manage`): Pin, Stick, Promote and their undos, Report, Notes, Mute, Edit, Delete, behind "…" | The same "…" menu on feed cards (`components/una-rs/item-menu.tsx`): pin (the timeline's owner or staff), stick and promote (staff), edit (feed posts in a modal, other kinds on their edit page), delete (feed posts), mute the author, report with a reason | Done, but no Notes |
| Account settings (`account-settings-*`): tabs Profiles, Account (account name), Email (email, current password, newsletter switches), Password (current, new, confirm), Notifications, Delete (with "delete content") | `/settings` with tabs from the page's `submenu` (the `settings` menu): Email (`POST /me/email`: current password; the new address is unconfirmed until its emailed link is opened, and links sent earlier stop working), Password (`POST /me/password`, other sessions signed out), Sessions (each signed-in device, with Sign out), Notifications (each kind of notification by group with a switch per channel, on site, email and push, and the account's activity and news email switches; `PUT /me/notification-settings`, `PATCH /me`), Delete (`POST /me/delete`: current password; refused for the site's last administrator; sessions end, profiles are hidden, the email is freed) | First cut. Missing: the Profiles tab, two-factor setup in NEO (the API has it), confirming the new password twice, and deleting or anonymising a deleted account's content (it stays, its profiles hidden). Better: the active sessions, which UNA doesn't show |
| Page submenus (`sys_objects_page.submenu`) | `submenu` on a page names a menu clients show as tabs above its blocks; NEO draws it with the layout UNA's submenus use | Done for pages added by modules; Studio doesn't edit it yet |
| Profile switcher in the account menu (`account_profile_switcher`, `switch_profile`) and "See all profiles", with the account's add-profile items | Same menu and sheet, from `GET /me` (people and organizations) and `PUT /me/active-profile`, per session; "New profile" opens `/profiles/new`, a form page of the starting site (`identity.new_profile`), when the account may add one | Done; better: the active profile belongs to the session, so devices don't switch each other |
| Profile fields (`sys_form_inputs` of `bx_person` and `bx_organization`, pre-lists, per-field privacy with "set form fields privacy", `getProfileInfo`): gender, birthday (18 to 99), last name, an organization's category and join approval, Studio's custom fields | Definitions and lists are rows (`field_defs`, `field_lists`), UNA's standard fields and its `Sex`, `Country` and organization category lists seeded with UNA's names, order and words; `GET /profiles/fields?kind=` lists them; sign-up, new-profile and profile edits send `fields` with typed values, checked by type and rule (lengths, pattern, bounds, age, choices, unique) and saved with the profile; each value keeps its audience, the field's default or the owner's choice with `fields.set_privacy`; `GET /profiles/{id}/info` (and the `fields.profile_info` block on profile pages) shows each value to its audience by the viewer's relation to the owner, with role limits and blocks; the profile forms carry the fields, with date, choice, multi-choice, checkbox, range and audience widgets, and NEO draws them | Slices F1 to F7: Studio's Forms app adds, changes, orders and deletes fields and lists, with labels per language; people and profiles are searched by field; `una import` brings the forms' standard and custom fields, their pre-lists, displays, level limits, captions in the languages una-rs serves, values and each owner's privacy choice, bounded by the profile's own privacy; an organization field named like a person's is imported as `<name>_org` (`crates/una-importer/src/fields.rs`). A field limited to some roles binds its owner too, as UNA's level masks do. Missing: location, file and nested-form fields (counted and skipped by the import), UNA's search forms (imported fields aren't searchable until an admin says so), PHP-pattern checkers, and profile cards with fields. Different: `getProfileInfo` answers typed values and label keys rather than v2's display text (`docs/api-shared.md`); the organization category isn't required until clients send fields; the join approval is hidden, organizations having no members to approve |
| Page blocks take values from the URL's query (`keyword`) | `/layout/resolve` passes the path's query values to blocks that declare them (8 at most, plain names, 200 characters); a value that doesn't fit a block is left out; guests' pages with a query string aren't kept in memory | Done |
| Rich text editor for posts, comments and descriptions (`react-native-enriched-html` on native, the same editor field on web), with mentions, link embeds and inline pictures | Composers and form fields are plain text boxes; NEO already ships the editor and its form fields (`components/form-fields/editor-*`), which call UNA for mentions, embeds and uploads | Planned: use NEO's editor field in una-rs forms and composers, with una-rs's profile search for mentions, link previews for embeds and uploads for pictures, and `*_html` sanitized on the server as now |
| Block types `raw`, `custom`, `service`, `creative` | Typed blocks only | Not reproduced, on purpose |

## Studio

| UNA | una-rs | State |
|---|---|---|
| Designer: template, logo and mark (light and dark), icons, cover, splash, injections, PWA, settings | Designer with logo, icon, cover, splash and app pages (`/admin/branding`) | First cut. Missing: templates and PWA colours; no code injection, on purpose |
| Page builder: sidebar of system, custom and module pages; real-layout canvas; drag and drop; add-block modal; block and page settings modals; layout pictures | A list page and an inline editor | Planned |
| Menu builder: menus, sets, items grids, import | One card per item | Later |
| Polyglot: key search and overrides, email templates | Partial | Overrides per locale and key in `i18n_messages`, merged over the catalogs on every server and used by emails (`/admin/i18n`); key search, new languages and Studio's page later |
| Shell, navigators and components (`docs` of the visual spec below) | Close, with many value differences | In progress |

### Studio look, from UNA's CSS

The values below are what Studio's shell and components must match.
Sources: `template/css/tailwind.css` (Studio section), `studio/template/css`.

- **Page:** flat `gray-100` (launcher) and `gray-200` (apps), black in dark;
  no wallpaper, no max width; a 12px gutter everywhere.
- **Glass surfaces** (header, sidebar, blocks): `white/60`, inset
  `white/50` ring, `smooth-shadow-sm`, 24px radius; dark `white/10`.
- **Header:** 68px (16px padding, 36px controls), 12px margins; dock right
  next to the toolbar, 36px tiles 18px apart, hover and active as 8px
  `black/5` and `black/10` rings; header buttons are gradient plates
  (white to `black/5`) with 24px glyphs, a press scale of 95%.
- **Account menu:** at least 12rem, 12px radius, 4px padding, 36px rows
  with 8px radius and 20px icons; name, Visit Web App, Manage Apps, Tour,
  Language, Sign out, Theme (icon-only toggle), Sounds.
- **Launcher:** full width (more columns on wide screens); tiles 72px,
  16px radius, layered shadow with an inset ring, hover halo; context
  menu on right-click and long press (pin, feature, active, uninstall).
- **Sidebar:** 320px glass column, full height; 52px rows, 16px radius,
  36px icon plates (not recoloured when active), 16px labels; 6.5rem strip
  with 88px squares; a scrolling tab row on phones.
- **Blocks:** 68px caption with a 20px semibold title over a hairline.
- **Buttons:** gradient plates with double hairlines, 36px (44px in
  forms), 8px and 12px radii; primary is the neutral dark plate, not an
  accent fill.
- **Inputs:** `black/5` fill with an inset ring, no border, 36px (44px and
  16px text in forms); focus an inset 2px blue ring.
- **Popups:** scale 0.97 to 1 over 250ms; Escape, outside click, focus
  trap; full screen on phones.
- **Tabs:** segmented pills. **Switches:** 24×44, green knob when on.
  **Empty states:** a `black/5` message box.
