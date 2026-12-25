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
| `web/src/forms/form.tsx` | `LayoutForm`. Fields use the `ui/` wrappers over UI SDK (`TextControl`, `DateControl`, `ChoiceSelect`, `SwitchField`), the composer's editor for rich text, and the composer's uploads for media, each upload with progress, Remove and Try again. The section has a poll and a group picker (`/me/groups`, those the member may post in). Its audience follows the member's defaults (`/me/content-defaults`), and choosing `selected` lists the roles (`/content/audience-roles`). |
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
- **What is sent.** A new item sends its required fields and whatever the
  member set, so una-rs's defaults apply to the rest. An edit sends only
  what changed. A date and time is sent as an instant, from the browser's
  time zone, which also fills an event's `timezone`.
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

Three forms make no item to open, so what they came to is said in their
place (25 December 2026; before, Invite friends said "Not here yet" and the
other two were empty pages for a guest):

- **Invite friends** (`/invite`, `invites.invite`): `web/src/invites/invite.tsx`
  shows `LayoutForm` and, from its `onSaved`, the link that was made
  (`POST /invites` answers it once) in a field with Copy
  (`web/src/ui/copyable.tsx`, a group's invite link's too), whom it was
  mailed to when an address was given, and a button that brings the form
  back.
- **Asking for an invitation** (`/request-invite`, `invites.request`) and
  **an email's unsubscribe link** (`/unsubscribe?token=`,
  `identity.unsubscribe`) are for guests first, so the guests' form block
  draws them (`web/src/blocks/form.tsx` and its template,
  [web-public.md](web-public.md)) and a member's page shows the same block
  (`forEveryone`). The first says it was sent, or why it wasn't (requests are
  closed while joining is open to everyone).
- **Unsubscribing takes a press.** Opening the link changes nothing, as mail
  scanners open links too: the page has one button, which posts, and then says
  the emails are off and leads to the notification settings. The link works
  again if it is opened again. `POST /email/unsubscribe` answers every token
  alike, so as not to say which the site made; the page can only tell a link
  that lacks its token or has lost part of it, by its shape, and says that one
  is invalid.

All three pages are in the default `member_routes`. The swap from the form to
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
  - a group's Content tab opens the post form with the group chosen;
  - `/feed#compose` opens the feed's post box with focus in it;
  - Invite friends shows the link made, focused, copies it, and says whom an
    invitation was mailed to; the link opens the sign-up form with the
    invitation kept.
- `E2E_ONLY=sign-up` (`scripts/e2e-sign-up.mjs`) has the guest's two: a
  mailed unsubscribe link changes nothing until its button is pressed, a
  broken one says so, and a request for an invitation is refused in words,
  under its field, and then sent.
- By hand, at 1280 and 375 px, each of the seven pages made its item,
  including photo and PDF uploads, a select's popup and the role list.

## Where a member starts one (18 December 2026)

Every kind's `/{kind}/new` and `/{kind}/{id}/edit` is in the default
`member_routes`, so both draw their layout page here; before, a new page
was reached only because it matched `/{kind}/{id}`, and an edit page said
"Not here yet". The ways in:

- **The sidebar's Create button**: the add menu (UNA's Plus menu,
  `Navigation.add`), [web-frame.md](web-frame.md).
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
