# Workspaces

A workspace is what one server keeps apart: people, what they write, and what ties them together. Nobody in one sees, finds, counts or is tied to anything in another. All of them are in one database and served by the same processes.

Every site has the first, its own (`una_identity::HOME_WORKSPACE`), and a community is a site with no other. Others are made where a site lets people make them (the `workspaces` module, off by default).

## What is in a workspace

- **A profile** is in one for good (`profiles.workspace_id`). People, organizations and groups are profiles, so each is in one. The database refuses to move a profile.
- **An item** (a post, a comment, a thread's message) is in its author's. `content.workspace_id` says so on the item's own row, written by a trigger and by nothing else.
- **Everything else** is where the profile, item or conversation it belongs to is: a follow, a membership, a reaction, a notification, a message.
- **A handle** is one profile's in its workspace, so two workspaces can each have an `ana`.

An account is in none. It is one person's sign-in and may have a profile in several. A request acts as the session's active profile, and that profile's workspace is the one it sees (`Viewer::workspace_id`): switching profile switches workspace. What is the account's stays with it wherever it acts: what its quotas have left, its sessions, its orders, its uploads, its list of profiles, the download of its data.

Whoever isn't signed in is in the site's own, and the pages rendered for them, their previews and the sitemap show that one alone.

What is the site's is the same for all of them: pages and menus, forms, roles and what they allow, categories, languages, settings, and Studio. Studio works over the whole server.

## Making one, and who is in it

With the setting `workspaces.enabled` on, `POST /workspaces` makes one and its maker is its owner. Whoever signs up without an invitation gets one of their own, rather than a profile in the site's. Turned off again, the ones there are stay, and people can still be asked into them.

**The profile is the membership.** Somebody has one profile in each workspace they are in, apart from the site's own, where an account may have several. Its `workspace_role` is one of:

| Role | May |
| --- | --- |
| `owner` | everything below, and make others owners and admins or take that from them |
| `admin` | rename it, invite, change or remove members and guests, read its usage, handle reports in it |
| `member` | take part in all of it |
| `guest` | take part in the groups they were asked into, and know of nobody else |

A workspace always has an owner: the last can't leave, be removed or be given another role (`409 last_owner`), nor can their profile be deleted while others are in it. An account can always be deleted, and then the workspace passes to who has run it longest, or has been in it longest.

These are apart from the site's roles. A guest holds the derived member role `workspace_guest` in place of `member`, and owners and admins hold `workspace_admin` beside it, so a site changes what they may do as it does for any role. A role given to an account (the site's own `admin` among them) says nothing in a workspace other than the site's: nobody gets into one, or reads it, by running the site.

**Invitations.** An owner or admin asks somebody by email, for that address alone, or makes a link that works once. Both end after `workspaces.invite_days`, when taken back, and when whoever sent them no longer runs the workspace. One may name groups the invited person is then in, those the sender may bring people into. `GET` never answers a link again.

## Coming in without a password

A site may sign people in with codes sent by email: the setting `sign_in.email_code`, off by default, which `GET /system/discovery` answers as `sign_in.email_code`. It is how a workspace's guest comes in, by an invitation's link, their address, the code and a name, and how they come back.

- `POST /auth/email-code` mails the code and answers a secret, `flow`, which the browser that asked keeps. The code works with that secret alone, once, for 15 minutes and five tries: read over somebody's shoulder or forwarded, it signs nobody in elsewhere.
- **The answer is the same** whether or not the address has an account. Only an invitation says more: that it has ended, or is for another address.
- `POST /auth/email-code/verify` signs in. Somebody without an account gets one, with no password and the address confirmed, if a sign-up would be taken: the site takes new accounts, or they were invited where it takes only the invited. A new account takes the invitation with it; one that was there signs in and then takes it (`acceptWorkspaceInvitation`).
- **An account whose address nobody had confirmed** loses its password, its sessions and the ways in that never proved the address. Whoever made it may not be whoever reads the mail.
- **Two-factor is still asked**, and where passwords are off an account whose provider vouches for its address is told to sign in there.

In the web app an invitation's link (`/sign-up?invite=ws_…`) is `web/src/pages/entry.tsx` and the code `email-code.tsx`, which the sign-in page's "Email me a code" also shows. What one is asked into (the workspace, who asks, the group) stands beside the form, and above it where the page is narrow. With the setting off, the link is the sign-up form, with a password. NEO has no page for codes yet: it shows the form.

## Leaving, and what it used

**Leaving.** Whoever leaves or is removed keeps nothing there: their sessions stop acting in it, their memberships in its groups go, and groups they own pass to another of its people. Somebody who leaves on their own gives their groups away first (`409 owns_groups`). What they wrote stays, under their name, and the profile's status is `left`. Asked back, they are the same profile, with the suspension or the ban they left with. They may also delete it, as any profile.

**What it used** is counted in the database with each write (`workspace_usage`), by day and never for the site's own: people who acted in it in a month, guests apart, what was written, agents' runs and the bytes its files hold. `GET /workspaces/{id}/usage` answers a month of it.

## Guests of a workspace

A guest sees the groups they are in or asked into, what is in them, the people in them, and whoever they have a conversation with. Anything else in the workspace answers as what doesn't exist, as another workspace would. They write in those groups and nowhere else (`403 guests_post_in_groups`), and start no group and no conversation. A group's invite link lets a guest in; an open group they weren't asked into isn't there for them. Nobody follows or befriends them whom they can't know of (`403 guest_out_of_reach`). Somebody who wrote in one of their groups without being in it, or has left it since, is named there as the author, and their profile stays closed.

In code, `Viewer::place()` is the workspace and, for a guest, who they are; the loaders of profiles and groups take it, and a query of people adds `($n::bigint IS NULL OR workspace_guest_sees($n, p.id))`. For items, `ViewerCtx::guest` closes what isn't in the viewer's contexts. A module's own gate that lets in more than a context's members leaves guests out with `ViewerValues::push_guest`.

## The rule

**What is in another workspace answers as what doesn't exist**, with the same status and the same code. A `403` would say that it's there.

That holds for staff as well. A moderator or an admin moderates, features and reads reports in the workspace they act in. No role reaches into another.

## Where it is held

1. **Items**, in `una_content`: the visibility predicate starts with the workspace, and `can_view`, `visible`, `check` and every list go through it. A `ViewerCtx` without a workspace sees no item.
2. **People**: `una_identity::load_profile` takes the viewer's place, and so do lists and searches of people, mentions and recipients.
3. **Ties**, in the database: triggers on follows, friendships, requests, blocks, mutes, memberships, conversations and notifications, and on an item's context, refuse a row that ties two workspaces, whatever wrote it (`one_workspace`). On a site with one workspace they stop at a look at `workspaces`.

The third is there for the query somebody forgets. Services still check first, because a refusal from the database is a `500`.

## A new table or route

- Say which workspace the table's rows are in, in `una_testkit::guardrails::PLATFORM_WORKSPACES` (a module outside this repository passes its own to `workspaces_are_declared`): by the column that leads to a profile, an item or another table's row, or `Site` with a word on why it is everyone's.
- A query that finds rows by something other than the viewer's own id asks for the viewer's workspace: `JOIN profiles p ON p.id = g.profile_id ... AND p.workspace_id = $n`, or `content.workspace_id` directly. One that names or lists people asks for the guest's condition too ("Guests of a workspace"). So does a change made by id under a permission.
- A table that ties two profiles has a trigger with `workspace_refuse_ties`, as the ones in `migrations/20270101000174_workspaces_ties.sql`.

## How it is tested

`bin/una/tests/guardrails.rs` fills one workspace with something of every kind, puts a member and an admin in another, and asks every route of the API document for it: every read and every write, naming each kind of thing in the path, the query and the body. An answer must name nothing of the first workspace and be what the same request gets for something that doesn't exist, and no row may be added or changed there. The same questions asked within the workspace must be answered, or the test would prove nothing. Studio's routes are left out. Somebody with a profile in both asks the same, acting in the second, and somebody signed out is asked about a second workspace. A guest of the first, in one group that holds nothing else, asks it all once more, reads and writes.

`modules/workspaces/tests` has making one, roles, invitations, leaving, guests and usage. `bin/una/tests/workspaces.rs` has the requests that take more than an id, what a client holds in its change stream (`POST /sync`; the WebSocket answers from the same sources, and has no test of its own here), mentions, and the database's own refusals. `crates/una-web/tests/public.rs` has the pages.
