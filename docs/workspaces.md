# Workspaces

A workspace is what one server keeps apart: people, what they write, and what ties them together. Nobody in one sees, finds, counts or is tied to anything in another. All of them are in one database and served by the same processes.

Every site has the first, its own (`una_identity::HOME_WORKSPACE`), and a community is a site with no other. No route makes a second one yet: this page is the boundary that has to hold before one does.

## What is in a workspace

- **A profile** is in one for good (`profiles.workspace_id`). People, organizations and groups are profiles, so each is in one. The database refuses to move a profile.
- **An item** (a post, a comment, a thread's message) is in its author's. `content.workspace_id` says so on the item's own row, written by a trigger and by nothing else.
- **Everything else** is where the profile, item or conversation it belongs to is: a follow, a membership, a reaction, a notification, a message.
- **A handle** is one profile's in its workspace, so two workspaces can each have an `ana`.

An account is in none. It is one person's sign-in and may have a profile in several. A request acts as the session's active profile, and that profile's workspace is the one it sees (`Viewer::workspace_id`): switching profile switches workspace. What is the account's stays with it wherever it acts: what its quotas have left, its sessions, its orders, its uploads, its list of profiles, the download of its data.

Guests are in the site's own, and the pages rendered for them, their previews and the sitemap show that one alone.

What is the site's is the same for all of them: pages and menus, forms, roles and what they allow, categories, languages, settings, and Studio. Studio works over the whole server.

## The rule

**What is in another workspace answers as what doesn't exist**, with the same status and the same code. A `403` would say that it's there.

That holds for staff as well. A moderator or an admin moderates, features and reads reports in the workspace they act in. No role reaches into another.

## Where it is held

1. **Items**, in `una_content`: the visibility predicate starts with the workspace, and `can_view`, `visible`, `check` and every list go through it. A `ViewerCtx` without a workspace sees no item.
2. **People**: `una_identity::load_profile` takes the workspace, and so do lists and searches of people, mentions and recipients.
3. **Ties**, in the database: triggers on follows, friendships, requests, blocks, mutes, memberships, conversations and notifications, and on an item's context, refuse a row that ties two workspaces, whatever wrote it (`one_workspace`). On a site with one workspace they stop at a look at `workspaces`.

The third is there for the query somebody forgets. Services still check first, because a refusal from the database is a `500`.

## A new table or route

- Say which workspace the table's rows are in, in `una_testkit::guardrails::PLATFORM_WORKSPACES` (a module outside this repository passes its own to `workspaces_are_declared`): by the column that leads to a profile, an item or another table's row, or `Site` with a word on why it is everyone's.
- A query that finds rows by something other than the viewer's own id asks for the viewer's workspace: `JOIN profiles p ON p.id = g.profile_id ... AND p.workspace_id = $n`, or `content.workspace_id` directly. So does a change made by id under a permission.
- A table that ties two profiles has a trigger with `workspace_refuse_ties`, as the ones in `migrations/20270101000174_workspaces_ties.sql`.

## How it is tested

`bin/una/tests/guardrails.rs` fills one workspace with something of every kind, puts a member and an admin in another, and asks every route of the API document for it: every read and every write, naming each kind of thing in the path, the query and the body. An answer must name nothing of the first workspace and be what the same request gets for something that doesn't exist, and no row may be added or changed there. The same questions asked within the workspace must be answered, or the test would prove nothing. Studio's routes are left out. Somebody with a profile in both asks the same, acting in the second, and a guest is asked about a second workspace.

`bin/una/tests/workspaces.rs` has the requests that take more than an id, what a client holds in its change stream (`POST /sync`; the WebSocket answers from the same sources, and has no test of its own here), mentions, and the database's own refusals. `crates/una-web/tests/public.rs` has the pages.
