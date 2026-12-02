# Search (web client stage 4j)

Built 24 November 2026 for stage 4 of the web client track ([review.md](private/review.md),
"Web client track", "Stage 4: the member app" and "A design pass in every
stage"), on the member app of [web-member.md](web-member.md), the palette of
[web-frame.md](web-frame.md) ("The main navigation") and the row actions of
slice M1 (web-frame.md, "Row actions"). Before it, `/search` was a layout
page with the `search.content` and `search.profiles` blocks, which no
component drew: a member there was sent to NEO web or told "Not here yet",
and a guest saw the two blocks named by their kinds. The ⌘K palette found
people and groups by name and went to them; nothing in this app found a post.

Now anyone, signed in or not, can search the site from one page: people,
groups and every kind of content by their words, together or a kind at a
time, a page at a time; from the palette, which leads there; and come back
to what they searched for last.

## What a member can do

- **Search from anywhere.** The bar's search field (and ⌘K) opens the
  palette; once the words can be searched and people and groups have
  come, its last entry is "All results for “…”", which Arrow Up from the
  field reaches. It opens `/search?q=…`.
- **Read everything found at once** (`/search?q=kayak`): the three people
  and the three groups that match best, each with "See all" when there are
  more, then content of every kind, newest first, a page at a time ("Show
  more results"). Each found item says its kind, its title (or, for a post
  without one, its words) as the link to its page, its words clamped to
  three lines, who and when, the searched words marked. Nothing found is
  said, with what to try.
- **Search one kind** (`&kind=people`, `groups`, `feed-posts`, `posts`,
  `discussions`, `events`, `photos`, `videos`, `files`, `albums`): its list
  a page at a time, each a tab of its own address. People and groups are
  the rows their own lists have, with what their row menus offer (Follow,
  Join, Ask to join; rows/actions.tsx). Only the kinds the site has are
  tabs.
- **Search again** from the page's own field: Enter or the button, a new
  entry in the tab's history, the kind kept. Fewer than two characters ask
  nothing and say so under the field, which keeps what was typed.
- **Come back to recent searches**: `/search` with no words lists the eight
  last, newest first, each a link to it again, each removable, and Clear
  all. They are this browser's, one list for each account signed in on it
  and one for guests (`localStorage`, `una.search.recent.<account>`).
- **On a phone** the same page: the kinds are one row of chips that scrolls
  sideways, the button stays beside the field.

**A guest** can do the same, and finds what guests may see: public content,
people who show themselves to the public, groups that aren't secret; rows
offer no actions. una-rs answers `/search` with `X-Robots-Tag: noindex`.

## What's where

| Path | What |
|---|---|
| `web/src/search/routes.ts` | Which address is which (`searchAt`, `searchPath`), the tabs, the words' length. Pure, no imports: the member's page, the guests' and the palette read it. |
| `web/src/search/model.ts` | What the page decides without the page: the tabs a site's modules give (`tabsFor`), each list's route, a found item as a row (`hitRow`, `hitPath`), the words to mark (`wordsOf`, `marked`), recent searches (`withSearch`, `recalled`, `recentKey`). Node runs it. |
| `web/src/search/api.ts` | The routes the page reads; the site's modules (`GET /system/discovery`) once a tab. |
| `web/src/search/screen.tsx`, `search.css` | The page: the field, the kinds, Everything, a kind's list, a found item, recent searches. A lazy chunk. |
| `web/src/search/door.ts` | The page for a guest, by a door of its own (below, "Budgets"). |
| `web/src/member/page.tsx` | `/search` is the search page's for a member, before the layout is asked. |
| `web/src/pages/resolved.tsx` | And for a guest, through the door. |
| `web/src/frame/palette.tsx` | "All results for …", last. |
| `web/src/groups/list.tsx` | `GroupCard` is exported, for search's groups. |
| `crates/una-search/src/lib.rs` | `GET /search/people` (below, "Server changes"). |
| `crates/una-web/src/serve.rs` | `X-Robots-Tag: noindex` on `/search`. |
| `crates/una-web/src/lib.rs`, `una.example.toml` | `MEMBER_ROUTES` gains `/search`. |
| `crates/una-web/i18n/{en,ru}.json` | `web.search.*`, `web.palette.search`, `web.palette.search_all`. |
| `web/scripts/test-search.mjs`, `web/scripts/e2e-search.mjs` | The checks. |

## What UNA and NEO do

**UNA.** The header has a search icon that opens a popup
(`_page_toolbar_search_popup.html`): a field with live results under it,
grouped by module, a few each, and "See all results". That leads to
`searchKeyword.php?keyword=…`, the `search-keyword` page: the form again
(the keyword and a `section` select of the modules) and a block of results
per module, each paged on its own, units drawn by each module's own
template. `searchExtended.php` is search by fields, per module. Guests may
search; the page is open to every level. API v2 (`BxDolApiV2Search`) has
`/search/profiles`, `/search/groups` and `/search/content`, the last
section by section, newest first.

**NEO web.** On una-rs, the header's box suggests five people and five items
as one types (`lib/una-rs/search.ts`, `searchSuggestions`) and leads to
`/search?q=`, the layout's page, whose `search.content` block is the box and
the hits and `search.profiles` the people. On UNA, `search-sections.tsx`
draws one section per module with five rows and "View all"
(`/search-keyword?keyword=…&section=…`).

**The jobs.** Find a person or a group by name, to go to them or to follow
or join from the result; find a post, a discussion, an event or a file by
its words; jump to a page or a setting by its name; narrow a search to one
kind when the first look shows too much; search again for what was searched
before; and all of it from the header, on a phone as on a desktop.

## Patterns weighed

### The palette and the page

| | For | Against |
|---|---|---|
| **A. The palette jumps, the page answers; the palette's last entry leads to the page** (built) | Each does one job: ⌘K is for going somewhere by name (pages, settings, people, groups), and stays fast and small; the page has room for every kind, paging, tabs and row actions; one entry joins them | Two places that search |
| B. The palette searches content too, as UNA's popup does | One place | A post's words in a palette row read badly; paging and kinds don't fit a listbox; the palette's chunk and requests grow for every ⌘K |
| C. The bar's field leads straight to the page | One press less for content | Jumping to a person or a setting, the job done most, becomes a page load and a click |

### The page's addresses

| | For | Against |
|---|---|---|
| **A. One page, `/search?q=&kind=`, the kind by its addresses' name (`kind=posts`, `feed-posts`, `people`)** (built) | As a profile's and a group's content are kinds of one section (`?kind=photos`); one layout page for guests and NEO, which already answers `/search?q=`; the gate lists one path | — |
| B. A path per kind, `/search/posts?q=` | Reads like a folder | Ten paths in the gate's list and none of them the layout's; the kind isn't a place, it narrows a search |
| C. UNA's `section=` with module names (`bx_posts`) | UNA's links | Module names aren't the content's |

### What "everything" shows

| | For | Against |
|---|---|---|
| **A. The best three people and groups, each with See all, then content of every kind, newest first, paged** (built) | Names first, which is what most searches are for, without pushing content off a phone's screen; content in one list, as the API answers it; three requests | A post and a discussion side by side in one list |
| B. A section per kind, a few rows each (UNA's page, NEO's sections) | Each kind in its own words | Ten requests for one search; most sections empty for most words |
| C. Tabs only, no "everything" | One request | A person found under "Posts" is a person not found |

### When the page searches

| | For | Against |
|---|---|---|
| **A. When submitted** (built) | A history entry per search, so Back goes to the one before; three requests per search, not per pause; the palette is where typing searches | One key more than as-you-type |
| B. As typing pauses, the address replaced | Answers sooner | Requests for every pause across three lists; the history has no searches in it |

### People, a page at a time

| | For | Against |
|---|---|---|
| **A. `GET /search/people`, the same search paged by its ranking** (built) | The People tab goes on as every list does; the order is the one search already had; no client breaks | A route beside `searchProfiles`, the same query |
| B. `searchProfiles` answering `Page<ProfileRow>` | One route | Breaks NEO and every client that reads the array |
| C. Twenty and no more | No server work | A common name has more than twenty people |

### Guests

| | For | Against |
|---|---|---|
| **A. A guest's page too, `noindex`** (built) | UNA lets guests search; una-rs answers guests what they may see; a guest arrives at a link someone shared | The takeover carries the door's name (0.1 KB) |
| B. Members only, a guest asked to sign in | Nothing for guests to load | A visitor can't find what is public |
| C. Rendered by una-rs as stage 3's pages are | HTML at once | A query string is one page per query for a CDN, and results aren't for indexing anyway |

### Recent searches

| | For | Against |
|---|---|---|
| **A. This browser's, per account, in `localStorage`** (built) | No server work, nothing about what someone searched for kept on the server; a shared computer's next account doesn't see them | Not on the member's other devices |
| B. Kept by una-rs | Every device | A new table of what people looked for: personal data to keep, export and erase |
| C. None | Nothing kept | A search made again is typed again |

### The kinds offered

| | For | Against |
|---|---|---|
| **A. The kinds whose module is on (`GET /system/discovery`)** (built) | No tab that fails or is always empty on a site without the module | A tab of a kind with no matches for these words |
| B. Every kind always (groups' content has seven) | No request | A site without events shows Events |
| C. Only the kinds with matches | Every tab has something | A count of matches per kind for every search, a query per kind |

## Decisions made here

- **The member's page and the guests' hand `/search` to the search page
  before anything else**; the layout's `/search` page (63) stays for NEO and
  Studio, which edits its blocks for NEO; this app doesn't read it.
- **Content's rows aren't feed cards.** A feed card shows a post whole with
  its bar (react, comment); a result shows where the words are, so it is a
  row: kind, title or words, who and when, words marked. A found item opens
  its page, which has everything.
- **Marks are the words searched for**, the search's syntax left out (quotes,
  `or`, `-word`), as text: the API's words are never markup here.
- **Feed posts are "Posts" and the Posts module's are "Articles"**, as the
  app's kinds already say (`web.kind.feed_post`, `web.kind.post`); their
  addresses are their own (`feed-posts`, `posts`).
- **A search is recorded when the page runs it**, from the field, the
  palette or a link; one whose words are fewer than two characters isn't.
- **The palette's entry comes with what the search found**, so it is the
  last item as the command counts them too, and Arrow Up reaches it.
- **`searchProfiles`' order is fixed in passing**: a profile without a
  handle sorted first, before the one whose handle is the words (the
  comparison was null, and nulls come first in descending order).

## Server changes

**`GET /search/people`** (`searchPeople`, `crates/una-search`): people and
organizations matching `q` (and `where`, as `searchProfiles` takes it), a
page at a time (`cursor`, `limit`, `Page<ProfileRow>`), in `searchProfiles`'
order with no cap but the page's. The key is the order: whether the handle
is the words, `similarity` of the name as the database computes it (so the
page's last row compares equal to itself), and the id, lowest first; the
next page starts after it (`(exact, alike, -id) < cursor`). Both routes are
one query (`find_profiles`), so they find the same people, by the same
visibility rule (`visible_to` by who asks) and with blocks either way left
out. Each row has the `profile_row` actions. No migration: the query is the
one search had, with the key's condition. Not breaking (a route added); in
[api-changelog.md](api-changelog.md), with the order's fix.

**`X-Robots-Tag: noindex`** on every answer for `/search` and `/search/`
(`crates/una-web/src/serve.rs`), whatever the query.

**`MEMBER_ROUTES`** gains `/search`, and `una.example.toml`'s list too. A
site that sets `[web] member_routes` adds `/search` to have members search
here; left out, members go to NEO web's `/search` (or "Not here yet").

Tests (`cargo test -p una-search`): `people_are_found_a_page_at_a_time`
(the pages in order, each person once, the same as `searchProfiles`, a
guest's, a private profile's owner, blocked either way, no words, too few, a
bad cursor), `content_across_a_block_isnt_found` (what the viewer blocked,
and who blocked them, isn't found; others still find it);
`row_actions` in `una-layout` (the paged rows' Follow); `search_results_are_not_indexed`
in `una-web`; the gate's default list in `gate.rs`.

## Budgets and checks

Guardrails (`bin/una/tests/guardrails.rs`): `searchPeople` 2 queries warm
and 3 cold, signed in, as `listPeople` (the people, then the viewer's ties
for each row's Follow, one query a page); the world gains three
organizations for it ("Kite …").

`npm run budget`, 24 November 2026: first load **43.3 KB** (43.2 before;
+9 bytes, rounding), takeover **49.4** (49.2; +107 bytes), first view
**49.8** (49.8). Nothing of search is in any of them: the takeover's
growth is the guests' page knowing `/search` and the door's name. A guest's
page imports the door, whose only import is the screen, lazily; imported
straight from there, the screen's list of chunks to preload (the groups',
the profiles' and the rows' chunks it shares) put 0.3 KB on every takeover.
The page is a chunk of 5.3 KB (gzip) with its CSS of 0.8, the door 0.5, and shares the
groups list's, the people list's and the row actions' chunks.

`npm test` runs `scripts/test-search.mjs`: 20 tests (the addresses there and
back, the words' length as una-rs counts it, the tabs by module, each
list's route, a found item's row and page, the marks, recent searches and
what a browser kept, each kind against its module's own names, the gate's
list, every word in English and Russian, and the sources: no markup, no
timers, no writes, the routes importing nothing, the member's page and the
guests' carrying only the addresses and a lazy import).

The browser check (`scripts/e2e-search.mjs`, after the messenger's in the
owner's session; `E2E_ONLY=search` alone, as the member): 26 checks. From
the palette to the page (the entry, Arrow Up, the address, the title, three
requests), everything (three of four people with See all, the group, every
post the member may see newest first, marks, kinds, the status, the tabs),
People (its address, one request, Follow on each row), Back, Posts a page at
a time (pages of two by intercepting the request: Show more, focus, the end),
a found post's page, too short (no request, the field kept), nothing found,
recent searches (the list, remove, Clear all, focus), a phone, and a guest
(no post for members, no actions, no layout asked, the guest's own recent
list), and `noindex`. It makes no account and signs no one in: the people
and the group are the other member's, the posts the writer's, made through
the API; the guest's part clears the cookies and puts them back. The whole run passes 636 of 636 on 24 November 2026 (an earlier run stopped at the messenger's `POST /me/confirm`, `429`, before search; the next was clean).

## Not done

- **Back to a search asks again.** The member's layout pages keep what they
  held for Back (member/store.ts); the search page asks its three lists
  again and starts at the top.
- **A kind with no page here.** A module outside this repository whose kind
  una-rs finds is shown under Everything as "Other: kind", with no link and
  no tab (`CONTENT` in model.ts is this repository's kinds).
- **Comments** aren't searched (`searchContent` leaves them out), nor
  messages across conversations (the messenger searches one at a time).
- **Search by fields** (UNA's `searchExtended.php`): `GET /search/people`
  takes `where`, and the page doesn't offer it; People (`/people`) has the
  directory.
- **Tags**: `#word` isn't a search of the tag's page (`/tags/{tag}`), and
  `@handle` isn't a person's.
- **Live updates.** Results are as they were answered; a post deleted since
  leads to "no longer available".
- **Sorting** content by relevance; it is newest first, as the API answers.
- Screen readers, Safari, Firefox and touch weren't tested.

## Open questions

1. **`searchProfiles` and `searchPeople`.** Keep both, or deprecate
   `searchProfiles` (six months' notice) once NEO reads the paged route?
   *Recommended:* deprecate it when NEO moves; until then both are one
   query.
2. **The palette's entry first or last.** Last means Enter in the palette
   still goes to the best match and Arrow Up reaches all results; first
   would make Enter search everything, as UNA's popup's "See all" does.
   *Recommended:* last, as built: the palette is for jumping.
3. **Recent searches across devices.** Keep them in the browser, or have
   una-rs keep them for the account? *Recommended:* the browser, as built;
   kept by una-rs they are personal data to export and erase, for a
   convenience.
4. **Tabs for kinds with nothing found.** Every kind the site has (built),
   or only the kinds with matches, which needs a count per kind from una-rs
   for each search? *Recommended:* as built, until sites have many kinds.
5. **Content's order.** Newest first (as `searchContent` answers), or by how
   well an item matches (`ts_rank`), which can't be paged by the id alone?
   *Recommended:* newest first now; relevance with a key like
   `searchPeople`'s when people ask for it.
6. **Back to a search.** Keep the search's lists in the tab, as feeds are
   kept, so Back shows them at once and where they were left?
   *Recommended:* yes, with stage 5's local store rather than another
   cache of the page's own.
7. **A rail item for search.** The bar's field and ⌘K are the way in now;
   seed a "Search" item in the `main` menu (Studio can add one)?
   *Recommended:* no: the bar's field is on every page, phones included.
