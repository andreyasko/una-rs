# Lists and items: tabs, orders, facets, Back

How a module's lists are read and how a reader gets from an item back to them, the same in the web app, the server-rendered pages, NEO web and the native apps. Discussions set the pattern (`list-views`); this page applies it to every module.

## The model

- **A tab is a preset.** A section's tabs are pages whose list block has its own stored params (Popular is `sort=top&period=month`). What makes the tab what it is (a filter such as `featured`, `when` or `filter`) is never something the address can change.
- **An order is a view option.** Order chips under the list write `?sort=` to the address and start from the tab's own order. They swap the rows in place: the address is replaced, not pushed, so Back leaves the list rather than stepping through orders (`data-vt-skip`, docs/web-transitions.md).
- **A facet narrows the list.** Categories are a facet block (`BlockSpec::facet_of`) linking to the page that holds the list, with `?category=`; they keep the order, and the order keeps the category.
- **What the address may set** is declared per block kind in code (`BlockSpec::address_params`), and taken only when the block's `url_overrides` is on (Studio's switch). Anything else in the address is ignored for that block.
- **Show more** reads the next page in place. The pages read are kept per history entry, so Back to the list shows the same rows at the same place; a new visit to the list starts from its first page (`web/src/lists/controls.tsx`).
- **Guests** get the list as HTML with its chips and the item with its bar (`crates/una-web/templates/macros.html`, `up_bar.html`). A list with a query in its address is the app's to draw, as every page with a query is.

## Per module

| Module | Tabs (preset params) | Orders (chips) | Facet | Address may set |
| --- | --- | --- | --- | --- |
| Discussions | All `{}`, Popular `sort=top, period=month`, Unanswered `filter=unreplied` | Latest activity, Newest, Top, Most viewed | Categories | `sort`, `category` |
| Posts | All `{}`, Popular `sort=top, period=month`, Featured `featured=true` | Newest, Top, Most viewed, Recently updated | Categories | `sort`, `category` |
| Photos, Videos | All `{}`, Popular `sort=top, period=month` | Newest, Top, Most viewed | none | `sort` |
| Albums | All `{}`, Popular `sort=top, period=month` | Newest, Recently updated, Top, Most viewed | none | `sort` |
| Files | All `{}`, Popular `sort=top, period=month` | Newest, Recently updated, Top, Most viewed | none | `sort` |
| Events | Upcoming `when=upcoming`, Past `when=past` | none: an event list's order is its time | none | none |
| Groups, People | All, Featured (`featured=true`), Groups' Yours | none: largest first, or featured order | none | none |

- **Featured** was a sort (`sort=featured`, "featured only, most recently featured first"). It is a filter now, `featured=true`, as events, groups and people have it, so an order chip on the Featured tab doesn't drop it. `sort=featured` is still accepted.
- **The Updated tabs** (`/photos/updated`, `/videos/updated`, `/files/updated`, `/albums/updated`) were a sort alone, which an order chip now gives on any tab. They leave their section's menu (disabled, not deleted); the pages stay, so old links still open.
- **Popular** meant "most viewed ever" on every module but discussions. It is "most reacted to this month" now everywhere, and "Most viewed" is an order.
- Lists on a profile or a group (`author`, `context` from the path) keep the path's values: the address can't change them.

## An item's way back

An item's page has a bar above the item: **Back** and the item's **parents**, from the server (`ResolvedPage.up`), so every client draws the same.

- **The parents** are where the item lives: the section that holds its list (Posts, linking to the section's first tab), then its category (`/posts?category=…`) when the list has a categories facet; or, for an item in a group, the group. A group's own pages (its timeline, About, Members) lead to Groups. A person's profile has none: people are reached from everywhere they wrote, and Back returns there. The item's own title is not repeated: it is the item's heading below. Studio decides where the list lives, and the parents follow it (`BlockSpec::item_of` names the list a view's items come from).
- **Back** goes back in history when the reader came from inside the app, so the list is as they left it (its order, category, pages read and scroll). Opened from outside (a shared link, a reload, a new tab), Back goes to the nearest parent instead. Moves within the item (to `#comments`) don't count: Back goes past them to the page before the item (`backToApp`, `web/src/app/router.tsx`).
- **A new or edited item takes its form's place** in history, so Back from it goes where the reader was before the form, never to the form filled in. An edit opened from the item leaves that item's earlier entry behind the form: Back from the saved item goes to that entry once, drawn as saved, and then to the list.
- **A photo or video in an album** names Photos (or Videos) as its place, not the album: the album's title isn't something the layout reads. Back in the app still returns to the album it was opened from.
- **Phone**: a back arrow and the nearest parent's name ("‹ General"). **Tablet and desktop**: the arrow and every parent as a breadcrumb ("Posts / General"). In the desktop pane the pane's own close button stands for Back, and the bar isn't drawn.
- **Native apps**: the stack's own back button and swipe; on an item opened from a link with nothing under it on the stack, the header's back goes to the nearest parent. The parents show under the header as on tablets.
- **NEO** draws the same: order chips from `ResolvedBlock.address` (`components/una-rs/order-chips.tsx`), the categories facet for discussions and posts, and the bar from `ResolvedPage.up` (`components/una-rs/up-bar.tsx`). A chip or a category on its own list's page changes the address in place (`lib/una-rs/list-address.ts`): on the web it replaces the history entry, on a native screen it sets the screen's page, so the stack gains no screen (the screen sends the page's query as a JSON object, which `lib/una-rs/page-request.ts` turns back into the address). On a native screen a place name that is the page right under the item (the list whose sheet the item opened in, or the screen under it on the stack) returns to that page as it was left, closing the sheet or popping the stack (`lib/una-rs/screen-below.ts`), as the header's Back, Close and the swipe do; any other place name opens that place. On a native screen the categories facet sits in the Filters sheet, and the category in force shows as a chip before the orders, which clears it. On Android every sheet, Filters included, is a native Material bottom sheet (`ui/molecules/dialogs/bottomsheet-native.android.tsx`), as on iOS it is SwiftUI's: the JS bottom sheet stalled there partway open, its Reanimated animation stopping until a layout change. While a new order or category loads, the screen keeps the page it shows, so its tabs and header aren't drawn again (`components/nav/expo-screen.js`). A native list's tabs (All and Popular, Upcoming and Past) are the conductor's: a link to one of them switches it, and an item's link (`events/<id>` sits under the `events` tab) does not, so the item opens over the list and the way back finds the tab it left (`ui/molecules/sections/conductor`). A tab that is a page of its own (`discussions/popular`) is its lists' address (`lib/una-rs/list-address-context.ts`): a chip or a category there reloads that tab with the new address, and the viewer stays on it.
