# The member app: layout forms

Built 15 December 2026. The pages that make an item (`/posts/new`,
`/discussions/new`, `/events/new`, `/albums/new`, `/photos/new`,
`/videos/new` and `/files/new`) are layout pages holding one `layout.form`
block (`GET /forms/{name}`, [rewrite-plan.md](rewrite-plan.md), "M11,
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
  group") are `web.form.*`.
- **What is sent.** A new item sends its required fields and whatever the
  member set, so una-rs's defaults apply to the rest. An edit sends only
  what changed. A date and time is sent as an instant, from the browser's
  time zone, which also fills an event's `timezone`.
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

## Checks

- `npm test` runs `scripts/test-forms.mjs` on real `GET /forms` answers
  (`scripts/fixtures/forms/`).
- `E2E_ONLY=forms` (`scripts/e2e-forms.mjs`), which also runs in the whole
  run, checks:
  - a guest at `/posts/new` gets no form, and una-rs refuses a guest's post
    with 401;
  - the Discussions header's action opens the form;
  - an empty submit shows its errors under the fields, with focus on the
    title;
  - a discussion, a post (from the palette, at 1280 px) and an event (at
    375 px, at the time and in the zone written) are each made once and
    opened.
- By hand, at 1280 and 375 px, each of the seven pages made its item,
  including photo and PDF uploads, a select's popup and the role list.

## Not done

- `/posts`, `/events`, `/photos`, `/videos`, `/files` and `/albums` aren't
  member routes (`crates/una-web/src/lib.rs`, `MEMBER_ROUTES`). Their
  section headers, which hold the actions to these forms, are shown to
  members as "Not here yet". The forms themselves are reachable through the
  palette, the rail's links once those pages are drawn, and direct
  addresses.
- Edit pages (`/posts/{id}/edit`, `/discussions/{id}/edit`) hold the same
  block, and the renderer handles an edit form's `values` (sending only what
  changed, with Save), though only unit tests cover that so far. But the member app doesn't route these addresses to
  their layout page yet, so they show "Not here yet".
- The `range`, `multi_select`, `checkboxes` and `password` widgets aren't
  drawn. None of the seven forms uses them.
