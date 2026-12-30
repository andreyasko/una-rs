# The member app: layout forms

Built 15 December 2026. The pages that make an item (`/posts/new`,
`/discussions/new`, `/events/new`, `/albums/new`, `/photos/new`,
`/videos/new`, `/files/new` and, since 19 December, `/groups/new`) are layout pages holding one `layout.form`
block (`GET /forms/{name}`, [decisions.md](decisions.md), "M11,
slice 3"). Every section header's primary action links to one of them
(`migrations/20261209000110_layout_page_headers.sql`). Before this, the
member app had no renderer for the block, so these pages were blank. Only
`/groups/new` worked, through the groups module's own screen
([web-member-groups.md](web-member-groups.md)).

A member now fills in any of these forms and lands on the item made. Nothing
in the app is written for a particular form: the form's schema and hints
decide what is drawn.

## What's where

| Path | What |
|---|---|
| `web/src/forms/model.ts` | The decisions that don't need a page, which Node runs as they are. It covers which fields are shown and in what order (`describe`: the hints first, then the schema's other properties with an inferred widget), when a field applies (`applies`: `hint.when`, or `publish_at` only while `status` is `scheduled`), each field's starting value, and what a submit sends (`bodyOf`). It also maps an error's field to a shown field (`targetOf`) and the answer to the item's page (`madePath`). |
| `web/src/forms/form.tsx` | `LayoutForm`. Fields use the `ui/` wrappers over UI SDK (`TextControl`, `DateControl`, `ChoiceSelect`, `SwitchField`), the composer's editor for rich text, and the composer's uploads for media, each upload with progress, Remove and Try again. The section has a poll and a group picker (`/me/groups`, those the member may post in; an address naming another says so under the field). Its audience follows the member's defaults (`/me/content-defaults`), or the group's in a group, and choosing `selected` lists the roles (`/content/audience-roles`). |
| `web/src/forms/forms.css` | Layout only. The controls are `controls.css`'s. |
| `web/src/member/page.tsx` | Draws a `layout.form` block in the page's main column as a lazy chunk, preloaded with the page. The form's heading is the page's `h1`. |

## Decisions made here

- **One renderer, no per-form code.** NEO's renderer
  (`neo/packages/app/components/una-rs/form.tsx`) is the model: a new
  module's form appears with no change to the app.
- **Words come from the catalog.** A field's label is found under
  `form.<form>.<field>`, then `form.<module>.<field>`, then `form.<field>`
  (AGENTS.md). The app's own words (Publish, the group picker's "Not in a
  group") are `web.form.*`. A form that doesn't publish an item words its
  button and its notice itself, `form.<form>.submit` and `form.<form>.done`
  (the group form's Create group).
- **An empty choice only where it means something.** A select offers "Not
  set" when its field is nullable, or optional with no default (una-rs then
  picks). One with a default starts on it and has no empty choice
  (`clearable`).
- **What is shown is what is sent.** A new item sends its required fields and
  whatever differs from the schema's defaults, also a value the form started
  with (the group in the address, the member's own audience), so una-rs's
  defaults apply only to what the form shows as such. An edit sends only what
  changed. Text taken out is sent as empty text, since `null` in an edit means
  "as it is" for most fields.
- **An edit shows the item's files.** The form comes with their ids
  (`media_ids`, `cover_media_id`), and their names and pictures are read from
  `GET /media/{id}`. The list is sent whole once a file is added or taken
  away. Rich text nobody touched isn't sent: the editor would write it anew.
- **A time is its form's zone's.** Where the form has a `timezone` field (an
  event), its times are read and written by the clocks of that zone, wherever
  the browser is. Another form's are in the browser's zone, which also fills a
  new event's `timezone`.
- **Only choices una-rs keeps are offered.** In a public group: Public,
  Members, Group members and roles; in a closed or secret one, Group members
  and roles (`audiencesAt`, the server's `effective_audience`). The feed's post
  box goes by the same rule. A new item isn't offered Hidden, and one that is
  out isn't offered Draft or Scheduled (`statusesFor`). The status and
  audience of an item have no empty choice. An album's photo isn't asked who
  sees it: una-rs leaves the field out of its form (`FormSpec::without`).
- **What una-rs can't name, the form does.** An empty date or a number that
  isn't whole makes the whole body invalid and names no field, so the form
  finds these itself (`problemsOf`) and says them where una-rs's own errors
  go. What the browser can't read (half a date) is held back the same way
  (`forms/unfinished.ts`).
- **Every refusal has words.** `scripts/test-forms.mjs` reads the codes from
  the modules' sources and fails for one no catalog words.
- **What an edit leaves alone stays.** una-rs keeps a summary the author
  wrote when only the text changes, and makes anew one that was the start of
  the old text. A new publish time alone moves a scheduled post, and must be
  in the future as on creation. A cover that is replaced or taken off leaves
  the item: it doesn't stay among the attachments.
- **A cover is placed before it goes up.** The field `cover_media_id` opens
  its picture in a 16:9 frame ([web-controls.md](web-controls.md), "Placing a
  cover"), and the one there was is replaced only on Apply. A new group's
  picture, `avatar_media_id`, goes up as it is, as in its Settings.
- **Uploads come first.** Publish waits for files still uploading and says
  so. A failed file holds the submit and takes focus on its Try again.
- **Errors go under their fields.** A `422 invalid_input` puts each
  error under its field and focuses the first one. An error for a field the
  form doesn't show (for example `selected_roles`, which lands on its
  audience) is said above the button, as is any other problem.
- **Lazy.** The form and UI SDK load only with a page that has the block.
  The first view's budget is unchanged (56.0 of 57 KB).
- **No view transition to the item made.** The app's code moves to the new
  item with `navigate`, which swaps at once
  ([web-transitions.md](web-transitions.md), "What the app's own code
  navigates swaps at once"). Following a header's action to the form is a
  link, and it animates like any other.

## Forms with an outcome

Four forms make no item to open, so what they came to is said in their
place (25 December 2026; before, Invite friends said "Not here yet" and
asking for an invitation and unsubscribing were empty pages for a guest):

- **Invite friends** (`/invite`, `invites.invite`): `web/src/invites/invite.tsx`
  shows `LayoutForm` and, from its `onSaved`, the link that was made
  (`POST /invites` answers it once) in a field with Copy
  (`web/src/ui/copyable.tsx`, a group's invite link's too), whom it was
  mailed to when an address was given, and a button that brings the form
  back.
- **Asking for an invitation** (`/request-invite`, `invites.request`),
  **writing to the site** (`/contact`, `contact.send`, 26 December 2026) and
  **an email's unsubscribe link** (`/unsubscribe?token=`,
  `identity.unsubscribe`) are for guests first, so the guests' form block
  draws them (`web/src/blocks/form.tsx` and its template,
  [web-public.md](web-public.md)) and a member's page shows the same block
  (`forEveryone`). The first two are one form (`AskForm`, and `ask` in the
  template) with the fields each names (`ASKS`). It says it was sent, or why
  it wasn't: under each wrong field, the first one focused, or above the
  button (requests are closed while joining is open to everyone). What was
  typed stays.
- **Contact fills in who writes.** A signed-in person finds the acting
  profile's name and the account's email there, from the `/me` the app
  holds, and may change both. `GET /forms/contact.send` has no `source`, so
  another client fills them in the same way.
- **Unsubscribing takes a press.** Opening the link changes nothing, as mail
  scanners open links too: the page has one button, which posts, and then says
  the emails are off and leads to the notification settings. The link works
  again if it is opened again. `POST /email/unsubscribe` answers every token
  alike, so as not to say which the site made; the page can only tell a link
  that lacks its token or has lost part of it, by its shape, and says that one
  is invalid.

All four pages are in the default `member_routes`. The swap from the form to
what it came to is a view transition (`same`), and focus goes to the link or
the words that took the form's place.

## Checks

- `npm test` runs `scripts/test-forms.mjs` on real `GET /forms` answers
  (`scripts/fixtures/forms/`).
- `E2E_ONLY=forms` (`scripts/e2e-forms.mjs`), which also runs in the whole
  run, checks:
  - a guest at `/posts/new` gets no form, and una-rs refuses a guest's post
    with 401;
  - the Discussions, Posts and Events headers' actions open their forms;
  - an empty submit shows its errors under the fields, with focus on the
    title;
  - a discussion, a post (at 1280 px) and an event (at 375 px, at the time
    and in the zone written) are each made once and opened.
  - a guest has no Create button; a member's lists every kind, and its
    Discussion opens that form;
  - the post's ⋯ menu has Edit, whose page holds its title, and saving it
    changes the title;
  - a group's Content tab opens the post form with the group chosen, and the
    post is made there for the audience shown, with its file;
  - an edit shows the item's files and sends only what changed; a file added
    joins the ones there;
  - a poll's answers keep focus as they are typed, and its refusals are said
    at the question or the answers; a draft is said to be one; Cancel on a
    page opened by itself leads to the list;
  - an event with no start sends nothing and says so; one written in another
    zone than the browser's is made at that zone's time, and its edit shows
    the same;
  - `/feed#compose` opens the feed's post box with focus in it;
  - Invite friends shows the link made, focused, copies it, and says whom an
    invitation was mailed to; the link opens the sign-up form with the
    invitation kept.
- `E2E_ONLY=sign-up` (`scripts/e2e-sign-up.mjs`) has the guest's three: a
  mailed unsubscribe link changes nothing until its button is pressed, a
  broken one says so; a request for an invitation is refused in words,
  under its field, and then sent; and a message to the site is refused under
  each wrong field, then sent, said as one view transition, and mailed to the
  site alone. A member's has their name and email filled in, and a refusal
  leaves what they changed.
- By hand, at 1280 and 375 px, each of the seven pages made its item,
  including photo and PDF uploads, a select's popup and the role list.

## Where a member starts one (18 December 2026)

Every kind's `/{kind}/new` and `/{kind}/{id}/edit` is in the default
`member_routes`, so both draw their layout page here; before, a new page
was reached only because it matched `/{kind}/{id}`, and an edit page said
"Not here yet". The ways in:

- **The sidebar's Create row**: the add menu (UNA's Plus menu,
  `Navigation.add`), beside the sidebar, [web-frame.md](web-frame.md).
- **A list's header**: its New action, as before.
- **A group's Content tab**: a button over each kind's list opens its new
  form with `?context_id=` set, which the form takes as the group
  ([web-member-groups.md](web-member-groups.md)).
- **An item's ⋯ menu**: Edit opens its edit page, the layout's form with the
  item's values (sending only what changed). A feed update is still edited
  where it stands.
- **The add menu's Update**: `/feed#compose`, which opens the feed's post box
  with focus in it and takes the hash off the address.
- **A group's Settings** (`/groups/{id}/edit`): `groups.edit`, with
  `onSaved`, which keeps the form where it is and hands the answer back (the
  group's header takes the new name) in place of opening the item. Deleting
  the group stays under it, in `groups/settings.tsx`.
- **More to create** in the post box: a plus button beside Poll lists the
  add menu's other kinds (`compose/kinds.ts`: all but Update, and no new
  group inside a group), each a link to its form; in a group's box each
  address carries `?context_id=`, so the form starts in that group.

## Not done

- The `range`, `multi_select`, `checkboxes` and `password` widgets aren't
  drawn. None of the seven forms uses them.
