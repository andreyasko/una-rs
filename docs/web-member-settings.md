# The member app: settings (stage 4k and 4l)

A plan, 24 November 2026, for settings in the Solid app's member app, the
last group of screens in stage 4 of the web client track.
The user approved its recommendations on 24 November 2026. The server's
slices S1 ("S1 as built") and S2 (gaps 8, 9, 10 and 12, "The build") are
built, and so is 4k, the frame with Account and Sign-in and security and
the confirm dialog ("4k as built"), and 4l, Privacy, Blocked and muted,
Your profiles and Your data ("4l as built"), and the export, S3 ("S3 as built"). It is the design pass the track asks for before a
group of screens: what UNA and NEO do, the job each screen does, the
patterns weighed with one proposed, what the server lacks, and the
questions the user answers before it's built. It sits on the member app of
[web-member.md](web-member.md) (the gate), the frame of
[web-frame.md](web-frame.md) (the account menu, the confirm dialog, the
display popover), and takes in `/settings/notifications`, built in 4b
([web-member-notifications.md](web-member-notifications.md)).

Two pieces the user put off "until account settings pages are built"
belong here: the confirm dialog for accounts without a password (Confirm
with {provider}, and the mailed link), and a page that links and unlinks
sign-in providers, warning when a link doesn't vouch for the account's
address ([sign-in-providers.md](sign-in-providers.md), "O4" and "Not
done"; [web-frame.md](web-frame.md), "Sign-in through providers", "Not
done").

Rules this plan keeps: parity means the jobs people can do, not UNA's
screens; addresses read like folders (`/settings/security`); nobody gets
past a guard without a permission or a record
([access-model.md](access-model.md)), and nothing on these pages reads
anyone's data but the viewer's own.

## What una-rs gives a client today

Everything under `/me`, and the profile routes a member uses on their own
profiles (`openapi.json`, read 24 November, before S1; "S1 as built"
below says what changed):

| Job | Routes | Whose | Notes |
|---|---|---|---|
| Who am I | `getMe` | account | `account` (`email`, `email_verified`, `locale`, `two_factor`, `email_notifications`, `email_news`, `has_password`), `profiles`, `active_profile_id`, roles, permissions, Studio roles. |
| Email | `getEmail`, `changeEmail` (`email`, `current_password`), `resendVerification` | account | The change is immediate: the new address is the account's, unverified, and a verification mail goes to it. Nothing goes to the old address. Five changes an hour. |
| Password | `changePassword` (`current_password`, `new_password`) | account | Ends every other session and open second steps. An account without one sets a first within ten minutes of a confirmation. No mail says it changed. |
| Two-factor | `startTotp` (`secret`, `otpauth_uri`), `confirmTotp` (`code`, answers ten recovery codes once), `disableTotp` (`password`, `code`) | account | Turning it on asks for no password and no recent confirmation; no mail either way. Recovery codes can't be made again or counted. |
| Confirm it's you | `confirmIdentity` (`password`, `code`, `email_token`), `sendConfirmationEmail`, `startExternalSignIn` with `purpose: confirm` | session | Ten minutes of sensitive changes for this session. Without a password: a provider (any linked one that sends `auth_time`), or a link mailed to a verified address (`{app}/confirm?token=`, 15 minutes, only for the session that asked). |
| Sign-in providers | `listExternalIdentities`, `removeExternalIdentity`, `startExternalSignIn` with `purpose: link` | account | O4: needs a recent confirmation; one link a provider; `vouches`, `can_remove` (`last_sign_in_method`); removing ends the other sessions; five links and five removals an hour; the address is mailed on each. |
| Sessions and devices | `listSessions` (`kind`, `current`, `ip`, `user_agent`, times, `push_devices`), `revokeSession`, `deletePushDevice` | account | A bare array (`SHORT_LISTS`). No "sign out all others"; an OAuth client's session is `native` with no name. |
| Language | `updateMe` (`locale`), `listLanguages` | account | The display popover already sets it. Theme is per browser (`app/theme.ts`). |
| Email switches | `updateMe` (`email_notifications`, `email_news`) | account | On `/settings/notifications` since 4b. |
| Notifications | `getNotificationSettings`, `updateNotificationSettings` | acting profile | Built in 4b. |
| Who sees and contacts a profile | `getEditableProfile`, `updateProfile` (`visible_to`, `contactable_by`, `fields[].audience`) | each profile | Edited in the profile's header since 4d (`identity.profile` form). A field's audience needs `fields.set_privacy`. |
| Blocked | `listBlocks` (`Page<Connected>`), `unblock` | acting profile | `graph.max_blocks` counts the whole account. |
| Muted | `mute`, `unmute`, `listMutes` (S2) | acting profile | `Page<Connected>`, newest first. |
| Hidden from People | `dismissProfile`, `undismissProfile` (M1), `listDismissed` (S2) | acting profile | `Page<Connected>`, newest first. |
| Default audience for new posts | `getContentDefaults`, `updateContentDefaults` (S2) | acting profile | `public`, `members`, `followers`, `friends` or `private`; a write that names no `audience` gets it outside a group. |
| The account's profiles | `getMe.profiles`, `setActiveProfile`, `createProfile` (form `identity.new_profile`: kind person or organization, name, handle, `visible_to`, `contactable_by`, sign-up fields), `deleteProfile` (S2) | account | `max_profiles_per_account` (5), `identity.profiles.create`. Deleting asks for a recent confirmation; `last_profile`, `owns_groups`, `last_admin`; `delete_content`. |
| Delete the account | `deleteAccount` (`current_password`, `delete_content`) | account | At once: sessions end, profiles suspended, the address freed, links dropped, fields forgotten; `last_admin`, `last_owner`. In the background the profiles' names, handles and about texts, the agent chats and the rest that was only the account's (docs/access-model.md). With `delete_content` (S2) what the profiles wrote is erased too. |
| Export my data | none | | Nothing in una-rs or UNA's core. |
| Apps let in | `authorizeOAuth` | account | A client's token is a `native` session; there is no list of clients let in other than the sessions. No personal access tokens (UNA's Connectors). |
| Staff's elevations | `listElevations`, `openElevation`, `closeElevation` | session | Studio's, not a member's (Not in this plan). |

The layout seeds NEO's settings as UNA has them
(`migrations/20261113000209_layout_settings_pages.sql`, `…000240`): the
`settings` menu (Email `/settings`, Password `/settings/password`,
Sessions `/settings/sessions`, Notifications `/settings/notifications`,
Delete `/settings/delete`) shown as tabs above each page's one block
(`layout.form` with `identity.email`, `identity.password`,
`identity.delete_account`; `identity.sessions`; `notify.settings`), and
Settings (`/settings`) in the `account` menu. The gate's default list has
only `/settings/notifications`; `/settings` is a fixture of what the app
doesn't answer (`crates/una-web/src/gate.rs`).

## What UNA and NEO do

**UNA** (`install/sql/system.sql`, `sys_account_settings`; a sidebar on
wide screens, a list on small ones). Two sections:

- *Account*: Info (the account's name), Profiles (`account-profile-switcher`:
  every profile, switch, create), Email (with "receive updates" and
  "receive news"), Password, Connectors (personal access tokens,
  `BxDolApiTokens`, for members whose level allows them), Delete (with
  "delete my content too", `delete_content`).
- *Profile*: Privacy (the acting profile's privacy form: who views it, who
  posts on it, who contacts it), Content filter (`cfilter`, adult ratings),
  Membership (`bx_acl`), Payment details, Notifications (`bx_notifications`).

Modules add items to the menu. Two-factor is a code by SMS at sign-in
(`sys_account_activation_2fa_enable`, Twilio), not an authenticator app,
and there is no page for it, for sessions, or for sign-in providers: the
connect modules sign in, join by email and mail a generated password, and
offer no unlinking. Blocks and mutes are undone from the profile only.
Privacy defaults for content are kept per profile and action
(`sys_privacy_defaults`). No export of one's data.

**NEO** (`neo/packages/app`). The layout pages above: Email, Password,
Sessions (`components/una-rs/sessions.tsx`: each session with its browser
and system read from the user agent, Sign out on the others, "this
device" not signable out there), Notifications, Delete, as tabs. Switching
profiles is in the account menu (`nav/menu-account.js`,
`profile-switcher.tsx`). No two-factor setup in the app (the Next Studio's
Security page has one, for admins), no providers, no blocked list, no
privacy page apart from the profile's edit form.

**The web app today.** `/settings/notifications` (4b); the display popover
(theme, language); the account menu (profiles to act as, the `account`
menu with Settings, Studio, Sign out); the confirm dialog (password and
code only). Studio tells an account whose Studio role needs two-factor to
turn it on (`studio/studio.tsx`), and nothing in the app lets it.

## The jobs

1. **Keep my way in working.** Know which address the site writes to and
   whether it's confirmed; change it; change or set a password.
2. **Make my account hard to take.** Turn on a second factor and keep its
   recovery codes; see where I'm signed in and end what I don't know.
3. **Sign in with what I already use.** Link Google or Microsoft, see
   what's linked and what that means, remove one without locking myself
   out.
4. **Prove it's me before a sensitive change**, whatever I sign in with:
   a password, a provider, or my mailbox.
5. **Decide who sees and reaches this profile**: its page, its fields, who
   may write to it, and who sees what I post unless I say otherwise.
6. **Undo what I did to others**: unblock, unmute, bring back someone I hid
   from People.
7. **Choose what reaches me** (built in 4b) **and in which language and
   look.**
8. **Run my profiles**: make an organization, switch, delete one I don't
   need.
9. **Take my data with me** (GDPR's access and portability).
10. **Leave**: delete the account, knowing what happens to what I wrote.

## What is per account and what is per profile

UNA splits its settings the same way, and una-rs keeps the split in the
API: a block, a mute, a dismissal and notification settings belong to the
acting profile, privacy to each profile; everything about signing in to
the account.

| Account (the same whichever profile acts) | The acting profile |
|---|---|
| Email, password, two-factor, sign-in providers, sessions and devices, language, the two email switches, the account's profiles, export, deletion | Privacy (its own audiences, its fields', the default for new posts), notifications by kind, blocked, muted and hidden people |

Profile settings follow the profile the session acts as: switching profile
switches what those pages show, as it switches the feed and the
notifications. Editing another profile's settings without switching would
need the API to take a profile on each of these routes; nothing asks for
it.

## The proposed structure

Settings is the app's own screen under `/settings`, not a layout page
(as the messenger is): a list of sections and the open one. It fills the
main column beside the rail, with no side column.

| Address | Section | What's on it | Whose |
|---|---|---|---|
| `/settings` | Settings | Phones: the list of sections, with what needs attention on top. Wide screens: the list and, in the pane, the checkup. | |
| `/settings/account` | Account | Email (confirmed or not, resend, change), Language, Appearance (theme, this browser) | account |
| `/settings/security` | Sign-in and security | Ways to sign in (password, providers), Two-factor, Where you're signed in (sessions and their push devices) | account |
| `/settings/profiles` | Your profiles | Every profile with its kind, Acting now or Switch, Edit (its page), Delete; New profile | account |
| `/settings/data` | Your data | Download your data; Delete your account | account |
| `/settings/payments` | Payments | Subscriptions (next charge or end, cancel, resume) and orders with refunds; listed only while the site sells something or the member has orders (docs/payments.md, "The pages") | account |
| `/settings/privacy` | Privacy | Who sees this profile, who may write to it, its fields' audiences, the default audience for new posts | acting profile |
| `/settings/notifications` | Notifications | As built in 4b, moved into the frame | acting profile (email switches: account) |
| `/settings/blocked` | Blocked and muted | Blocked, Muted, Hidden from People: three short lists | acting profile |
| `/settings/profiles/new` | New profile | The `identity.new_profile` form | account |
| `/confirm` | Confirm it's you | The mailed link's page (`{app}/confirm?token=`, the server's address) | session |

The section list has two groups: **Account** (Account, Sign-in and
security, Your profiles, Your data, Payments where there are any) and **the acting profile by name**
(Privacy, Notifications, Blocked and muted), with the profile's picture
and, when the account has more than one, a Switch menu beside the name.
Whether Payments is there is asked of una-rs, and nothing moves when the
answer comes: the browser keeps the last one until the account signs out
(`una.payments` in local storage) and draws from it at once. The first time,
the list waits 200 ms at most, then keeps the row's room, which stays empty
if there is nothing to link to.
The group's heading says whose these are, so nobody changes an
organization's privacy thinking it is their own.

### Wide screens (the settings screen 720 px or wider)

```
1280: rail expanded, /settings/security
+------------------------------------------------------------------------------+
| [mark] Site       [ Search              Ctrl K ]          [bell 3] [Ana v]   |
+----------+----------------------+--------------------------------------------+
| Home     | Settings             | Sign-in and security                       |
| Messages |                      |                                            |
| People   | ACCOUNT              | Ways to sign in                            |
| Groups   |  Account             |  Password     changed 3 May      [Change]  |
| ...      | >Sign-in & security !|  Google       ana@gmail.com, used today    |
|          |  Your profiles       |                                  [Remove]  |
|          |  Your data           |  Microsoft                         [Link]  |
|          |                      |                                            |
|          | (A) ANA LEE [Switch] | Two-factor authentication                  |
|          |  Privacy             |  Off. Studio needs it for your role.       |
|          |  Notifications       |                                  [Set up]  |
|          |  Blocked and muted   |                                            |
|          |                      | Where you're signed in   [Sign out others] |
|          |                      |  Chrome on macOS    this browser           |
|          |                      |  App on iOS         2 days ago  [Sign out] |
|          |                      |    push: com.site.app             [Stop]   |
+----------+----------------------+--------------------------------------------+
```

The list is 240 px (220 under 900) and stays as the pane scrolls; a
section is a link (`aria-current="page"` on the open one), so Back and
Forward move between sections and every section has an address to send
someone to. A row may carry a mark (`!`, said as "needs attention") from
the checkup below. Under 720 px of its own width (a container query, as
the messenger's) the screen is one pane.

### Phones (640 px and less)

One pane at a time: `/settings` is the list, a section is a page with Back
to the list, and the phone bar stays (settings aren't a place one types in
for long).

```
390: /settings                          390: /settings/security
+--------------------------------+      +--------------------------------+
| [mark] Site         [Ana v]    |      | [<] Sign-in and security       |
+--------------------------------+      +--------------------------------+
| Settings                       |      | Ways to sign in                |
| ! Confirm your email           |      |  Password  changed 3 May       |
|   ana@site.test   [Resend]     |      |                      [Change]  |
|--------------------------------|      |  Google  ana@gmail.com         |
| ACCOUNT                        |      |    used today        [Remove]  |
|  Account                     > |      |  Microsoft             [Link]  |
|  Sign-in and security  !     > |      |--------------------------------|
|  Your profiles               > |      | Two-factor authentication      |
|  Your data                   > |      |  Off               [Set up]    |
|                                |      |--------------------------------|
| (A) ANA LEE          [Switch]  |      | Where you're signed in         |
|  Privacy                     > |      |  Chrome on macOS  this browser |
|  Notifications               > |      |  App on iOS  2 days ago        |
|  Blocked and muted           > |      |                  [Sign out]    |
+--------------------------------+      +--------------------------------+
| Home  Messages 2  ...  More    |      | Home  Messages 2  ...  More    |
+--------------------------------+      +--------------------------------+
```

### The checkup

What `/settings` shows in the pane on wide screens and above the list on
phones: the few things that put the account at risk, each with the action
that settles it, worked out from `/me` and the providers' list without a
request of its own beyond those.

| When | Says | Action |
|---|---|---|
| `email_verified` false | Confirm your email, the address shown | Resend (`resendVerification`), Change |
| Studio permissions held, `two_factor` false, Studio requires it | Studio needs two-factor for your role | Set up |
| A link with `vouches` false and two-factor on | A reset by email would remove {provider} and your two-factor | Read more (the Security section's row) |
| Only one way in (no password where passwords sign in, one link) | You have one way to sign in | Add a password, Link another |
| A provider link not `offered` | {provider} no longer signs you in here | Remove |

Nothing else: no score, no nagging about optional things. With nothing
to say it says "Nothing needs your attention" and shows the sections'
summaries (the address, two-factor on or off, how many sessions).

### Sections in detail

**Account.** The address with "Confirmed" or "Not confirmed" (and Resend);
Change opens a form in place (the new address, the password when the
account has one; without one, the change asks for a confirmation first).
Language: the same select as the display popover, saved to the account.
Appearance: Light, Dark, Device, for this browser, said as such. The
popover in the bar stays: a guest has it, and a member changes the theme
without leaving the page.

**Sign-in and security.**

- *Ways to sign in*: one row for the password (Set or Change; where
  passwords are off, the row is absent and a line says the site signs in
  through providers), then one row per provider the site offers, linked or
  not, then links to providers no longer offered. Detail in "The
  providers" below.
- *Two-factor*: Off with Set up, or On with Turn off and New recovery codes.
  Setting up is a step list in place: the QR code and the secret to type,
  a field for the first code, then the ten recovery codes once, with Copy
  and Download (a text file made in the page), and a box to tick that
  they're kept before Done. Turning off asks for a code (and the password,
  or a confirmation) as the API does.
- *Where you're signed in*: the sessions, newest first, "This browser"
  first; each with its browser and system (from the user agent, as NEO
  does), or the app's name for an app's session (gap 4), the address it
  last came from, when it started and was last seen; Sign out on each
  other one; its push devices beneath it with Stop. Sign out others at
  the top (gap 4).

**Your profiles.** The account's profiles from `/me`: picture, name,
kind (Person, Organization), handle, "Acting now" or Switch; Edit goes to
the profile's page, where 4d edits in place; Delete after a question
(gap 10). New profile (`/settings/profiles/new`), when `/me` holds
`identity.profiles.create` and the account has fewer than the site
allows, else a line saying why not: the form `identity.new_profile` drawn
from `GET /forms/…` as the sign-up form is, the kind first. Made, the
session switches to it and goes to its page.

**Your data.** Download your data: Request, then its state (Preparing,
Ready until a date with Download, Failed with Try again), and a mail when
ready (gap 11). Delete your account, in a box of its own at the end: what
happens (signed out everywhere, profiles gone from the site, the address
freed, what stays: what you wrote, unless gap 12 gives a choice), the
blockers said before the button (`last_admin`, `last_owner`: "Hand
Studio to another owner first"), a field where the person types the
site's word for delete, then the confirmation (password or the dialog).
Done, the app signs out and says so on the home page.

**Privacy.** For the acting profile: Who can see this profile
(`visible_to`, its five audiences with a line each), Who can start a
conversation (`contactable_by`), each saved as it changes; then its
fields with a value and an audience the owner may choose
(`fields.set_privacy`), each with its audience select; then the default
audience for new posts (gap 9). The same `visible_to` and
`contactable_by` stay in the profile's own form (4d): this page is where
all of a profile's audiences are seen at once, not a second way to edit
its words.

**Notifications.** As 4b built it, inside the frame: no change but its
place and its heading's level.

**Blocked and muted.** Three short lists of the acting profile's, each a
keyset page with Show more (blocked from `listBlocks`, muted and hidden
from gap 8): picture, name, since when, and Unblock, Unmute or Show in
People, each done at once and kept on screen as "Unblocked" with Undo
until the page is left. Each list says what it does in one line ("They
can't see your profile or write to you, and you don't see theirs").

### Variants

**1. How settings are grouped.**

| | For | Against |
|---|---|---|
| **A. One list in two groups: Account, then the acting profile by name** (proposed) | UNA's split, which the API keeps; whose a setting is reads off its group; one place for everything | A person with one profile sees a group named after themself, which says little |
| B. A flat list, each profile-level page saying whose it is at its top | Simplest list | Easy to change an organization's privacy thinking it's yours |
| C. Account settings under `/settings`, profile settings on the profile's own page (an Edit mode with tabs) | Each profile's settings beside it, like 4d's edit in place | Blocks and notifications are the acting profile's, not the page's: editing them on another profile's page would need switching anyway |

**2. The layout on wide screens.**

| | For | Against |
|---|---|---|
| **A. A list of sections beside the open one** (proposed) | Every section one press away, each with an address; the pattern people know from Studio and from most apps' settings | Two columns beside the rail at 1024 leave the pane about 520 px, enough for forms and lists |
| B. One long page with every section and a table of contents | Find in page finds any setting; one request set | Long; the sessions and the lists load for someone who came to change the language |
| C. Tabs across the top (NEO's submenu) | The least chrome | Eight tabs don't fit a phone; the two groups don't show |

**3. `/settings` on a wide screen.**

| | For | Against |
|---|---|---|
| **A. The list and the checkup in the pane** (proposed) | Says what needs doing, the one thing a settings home can say that the list doesn't; the same content as the phone's page | One more view to build |
| B. Opens Account | Nothing new | `/settings` and `/settings/account` the same page; the checkup has no place |
| C. An empty pane, as the messenger's | Nothing new | Empty space where something useful fits |

**4. Where the list of sections comes from.**

| | For | Against |
|---|---|---|
| **A. The app's own sections, then the items of the site's `settings` menu the app doesn't know, as links** (proposed) | The sections are the app's screens and stay in one order; a site or module that adds a page to the menu (UNA's modules do) still shows in it; NEO's tabs stay as seeded | The seeded menu's five items are ignored here, so Studio's edits to them change only NEO |
| B. The `settings` menu drives the list, its items moved to the new addresses | One menu for both, editable in Studio (as M1's row menus are) | NEO's pages are at UNA's addresses; moving the menu breaks NEO's tabs, or the layout needs pages at the new addresses for NEO too |
| C. Fixed in the app | Simplest | A module's settings page has nowhere to go |

**5. Saving.**

| | For | Against |
|---|---|---|
| **A. Choices save as they change; what is typed (email, password, a new profile) is a form with its own button** (proposed) | As 4b's switches; nothing to forget to save; a form where a typo shouldn't go out half-typed | Two behaviours on one page (each says which by its button or its absence) |
| B. A Save button per section | One rule | A switch that doesn't apply until Save, and unsaved changes to warn about on leaving |

**6. Blocked, muted and hidden.**

| | For | Against |
|---|---|---|
| **A. One page, three short lists** (proposed) | Everything one undid in one place; each list is usually short | Three requests; a long list pushes the next down (each pages by Show more) |
| B. Three pages (`/settings/blocked`, `/settings/muted`, `/settings/hidden`) | One list a page | Three entries in the section list for a rare job |
| C. Tabs on one page | Short page | Hides two of the three |

## Confirming it's you

The dialog that a `403 confirmation_required` opens (stage 2b,
`frame/confirm.tsx`) asks only for a password. An account without one, a
provider-only account, can't get past it, so its email, password,
deletion, two-factor and links, and an admin's Studio changes, all fail
in this app. The redesign offers whatever the account can confirm with,
best first, and keeps the write it interrupted.

**What the dialog offers.** It reads `/me` (`has_password`, `two_factor`,
`email_verified`) and, once a tab, `listExternalIdentities` for the links
whose provider is `offered`:

| The account | The dialog |
|---|---|
| Has a password | The password, and the code with two-factor (as now). Under it, "Use {provider} instead" for each linked provider. |
| No password, linked to a provider offered | "Continue with {provider}", one button each (the code field first with two-factor: `start` takes it). Under them, "Email me a link instead" when the address is confirmed. |
| No password, no provider offered, address confirmed | "Email me a link". |
| None of these | Why not, and what settles it: "Confirm your email address first" with Resend. |

```
+-------------------------------------------+   +-------------------------------------------+
| Confirm it's you                      [x] |   | Confirm it's you                      [x] |
| For the next 10 minutes you can make      |   | Check ana@site.test                       |
| changes like this one.                    |   | We sent a code and a link. Enter the code |
|                                           |   | here, or open the link in this browser.   |
| Code from your authenticator  [______]    |   |                                           |
|                                           |   | Code from the email      [________]       |
| [ Continue with Google               ]    |   | Code from your authenticator [______]     |
| [ Continue with Microsoft            ]    |   |                                           |
|                                           |   | Didn't get it? Send again (in 0:45)       |
| Email me a link instead                   |   |            [Cancel]  [Confirm]            |
|                          [Cancel]         |   +-------------------------------------------+
+-------------------------------------------+
```

**Through a provider: a window of its own.** The write that asked is
waiting in this page; a redirect would lose it and what was typed. So the
button opens a small window at once, in the press (a window opened after
an answer is blocked), posts `startExternalSignIn` with `purpose:
confirm`, `client: web`, this origin and the code, and sends that window
to the provider. The provider returns it to `/auth/callback/{id}`, which
needs the flow's secret: the opener answers for its state over a
`BroadcastChannel` (`una.external`), since the new window's
`sessionStorage` was copied before the secret existed, and the callback
page posts the callback, says "Confirmed", tells the opener over the same
channel and closes itself. The dialog then closes and the write goes again
with its key, as after a password. Phones open the window as a tab, which
closes the same way. When the window is blocked, or the person prefers it,
"Continue in this tab" does a plain redirect with `?next=` the page they
were on, and the dialog says the change will have to be pressed again
(the write fails as `dismissed`; ten minutes are open when they return).

Refusals said in the dialog: `external_token_invalid` from a provider that
sends no `auth_time` ("{provider} couldn't confirm it's you. Email me a
link instead"), `external_identity_mismatch` ("That isn't the {provider}
account linked here"), `provider_unavailable` with Try again, a window
closed without an answer (nothing said, the buttons back).

**By mail.** "Email me a link" posts `sendConfirmationEmail` and the
dialog waits on its own screen. The link opens `/confirm?token=`, which
says what pressing does and waits for the press (a mail scanner opening
the link confirms nothing, as `/recover-account` does), asks the code
with two-factor, posts `confirmIdentity` with `email_token`, says
"Confirmed. You can go back to your other tab", and tells that tab over a
`BroadcastChannel` (`una.confirm`), whose dialog then sends the write. A
link opened in another browser (a phone's mail app) is another session's:
`invalid_token`, said as "Open the link in the browser where you asked
for it". That is why the plan proposes a code in the same mail (gap 5):
typed into the waiting dialog, it works from any device, and the link
stays for those who click.

**The confirmation's window.** Once confirmed, the frame knows until when
(`Confirmed.until`, and `/me` after a reload with gap 4), so pages that
need it say "You can make changes for 9 more minutes" rather than asking
again, and a write after it ends opens the dialog as now.

**Variant 7: when to confirm.**

| | For | Against |
|---|---|---|
| **A. When a write asks (as now), the provider in a window of its own, a redirect as the fallback** (proposed) | Nothing asked until needed; the write and the form survive; the same dialog in Studio and in settings | A window to manage, and a channel between tabs |
| B. Up front: sensitive sections show "Confirm to make changes" and unlock for ten minutes | No write is ever interrupted; a redirect loses nothing | Asks of people who came only to look; Studio's admin writes still need A |
| C. A redirect only | Simplest | The write and what was typed are lost each time, for every provider-only account |

**Variant 8: the mailed confirmation.**

| | For | Against |
|---|---|---|
| **A. A code in the mail beside the link; the dialog takes the code** (proposed; gap 5) | Works when the mail is read on a phone; no tab to find | A code is guessable where a link isn't: tries count with the password's, 15 minutes, this session only, eight characters |
| B. The link only (as the server has it) | No server change | Fails whenever the mail opens in another browser, which on a phone is most of the time |

## The providers

The *Ways to sign in* rows on `/settings/security`, from
`listExternalIdentities` and discovery's providers:

```
Ways to sign in
  Password            changed 3 May                                [Change]
  Google              ana@gmail.com · linked 2 Mar · used today    [Remove]
  Microsoft           a.lee@contoso.com · linked today             [Remove]
    ! Microsoft didn't confirm ana@site.test. If your account is reset
      from a link sent to ana@site.test, this link and your two-factor
      authentication are removed with it.             [What this means]
  Okta                                                              [Link]
  Old provider        no longer signs you in here                  [Remove]
```

- **Linked**: the provider's name, the address it gave (said as the
  provider's), when linked and last used, Remove. Remove is
  `aria-disabled` with its reason when `can_remove` is false: "It's your
  only way to sign in. Set a password or link another first", with those
  two as links. Pressed, a question: "Remove {provider}? You'll be signed
  out everywhere else." Then `removeExternalIdentity` (the dialog first if
  the window has passed), and the row becomes "Link".
- **Not linked, offered**: Link. Pressed: the confirmation if there is
  none open, then `startExternalSignIn` with `purpose: link` and a plain
  redirect: nothing is pending, so a window buys nothing, and the provider
  may want the whole screen to choose an account. The callback page
  learns a new outcome, `linked`: back to `/settings/security` (its
  `?next=`) with "{provider} linked" and focus on the new row. Its
  refusals in words there: `external_identity_taken` ("That {provider}
  account is linked to another account here", nothing more about it),
  `external_provider_linked`, `confirmation_required` (the window ran out
  while at the provider: "Confirm again, then link"), `rate_limited`.
- **Doesn't vouch** (`vouches` false). The warning sits on the row, not in
  a toast, as long as the link doesn't vouch, and the checkup counts it
  when two-factor is on (that is when it costs something: a reset by mail
  drops the link and the second factor, so whoever reads the mailbox gets
  back in without it). "What this means" opens a short explanation and the
  two ways out: link a provider account that confirms the same address,
  or change the account's address to the one the provider confirmed (when
  `email_verified` is true for another address). Before linking, when
  two-factor is on, the Link button's line says "Link an account with the
  address ana@site.test to keep two-factor safe".
- **Not offered** (`offered` false): "no longer signs you in here",
  Remove always allowed, never counted as a way in.
- **The password row** where `has_password` is false: "No password. Set
  one", which sets a first password within the confirmation (`/me/password`
  without `current_password`). Where passwords are off, no row.

## Addresses and the gate

`MEMBER_ROUTES` (`crates/una-web/src/lib.rs`, `una.example.toml`) gains
`/settings`, `/settings/account`, `/settings/security`,
`/settings/profiles`, `/settings/profiles/new`, `/settings/data`,
`/settings/privacy`, `/settings/blocked` and `/confirm` beside
`/settings/notifications`; the gate's fixtures move `/settings` from
"not answered" to "answered". A site lists them together: a member sent
to NEO for one gets NEO's pages, whose addresses differ.

When una-web answers `/settings` (gap 1):

- a guest's `GET` of `/settings…` is `302 /sign-in?next=`, as
  `/messages…` is; `/confirm` too, though the link then fails (another
  session's) and says so;
- NEO's old addresses go where their jobs went: `/settings/password` and
  `/settings/sessions` to `/settings/security`, `/settings/delete` to
  `/settings/data`; `/settings` itself is now the index, which is where
  the account menu's Settings leads;
- the mails that say "in your account settings"
  (`identity.email.sign_in_method_added`, `…_removed`, `two_factor_off`,
  and the new ones of gap 2) link to `/settings/security`.

**How the app answers them.** Through the catch-all, as the messenger's
addresses are: `member/page.tsx` sees a `/settings` or `/confirm` address
before asking the layout and shows the settings chunk. The
`/settings/notifications` route and its lazy import leave `main.tsx`, so
the entry loses a route rather than gaining eight.

**In the palette.** Each section is a Go to command ("Security",
"Blocked", "Download your data", with their words as keywords: password,
two-factor, sessions, provider names), loaded with the palette's own
commands, nothing in the first load.

## What the API lacks

Each is server work. 1 to 4 are wanted before 4k (5 if question 7 says
so), 8 and 10 before 4l, 11 is its own slice.

1. **The gate and the addresses.** The routes above in `MEMBER_ROUTES`
   and the fixtures; una-web's `302` for guests and `301`s from NEO's
   old addresses when the app answers `/settings`
   (`crates/una-web/src/messenger.rs` is the pattern). `settings` stays
   out of the layout's `RESERVED_PATHS`: the seeded pages there are
   NEO's. The mails' links (`/settings/security`).
2. **Turning two-factor on asks who is there, and changes are told.**
   `startTotp` and `confirmTotp` need the recent confirmation (`403
   confirmation_required`), as turning it off does: today a session
   someone took can turn two-factor on with their own authenticator and
   keep the owner out after a reset with passwords on. Mails to the
   account's address, keyed so a job run twice sends once: two-factor
   turned on and off, recovery codes made again, the password changed,
   and the address changed (to the old address, naming the new one). A
   security fix as much as a settings need.
3. **Recovery codes.** `POST /me/2fa/recovery-codes` (confirmed; the old
   ones stop working, the new ten answered once) and how many are left
   (`Account.recovery_codes_left`, null without two-factor), so the page
   can say "2 recovery codes left. Make new ones".
4. **Sessions.** `DELETE /me/sessions?others=true` (or `POST
   /me/sessions/revoke-others`): every session but this one, in one
   statement, its push devices with them. `SessionSummary.client`: the
   OAuth client's name for a session it made, or the app that signed in.
   `Me.confirmed_until` (this session's window, null when closed), so a
   reload knows it. Tests for each and the guardrails' `SHORT_LISTS`
   entry unchanged.
5. **A code in the confirmation mail** (if question 7 says so).
   `sendConfirmationEmail` mails eight characters beside the link, and
   `confirmIdentity` takes `email_code` for this session, tried as
   `email_token` is (counted with the password's, single use, 15
   minutes, retired by a password change and a reset).
6. **Pending email changes** (if question 8 says so). `changeEmail` keeps
   the old address until the new one is confirmed: a `pending_email`, a
   link to it that swaps them, `AccountEmail.pending`, cancel. The vouch
   rules read the address in use, so nothing there changes until the
   swap.
7. **Which providers can confirm.** Not lacking: the dialog offers every
   linked provider offered, and one that sends no `auth_time` answers
   `external_token_invalid`, which the dialog turns into the mail
   (sign-in-providers.md decided discovery doesn't say).
8. **The muted and the hidden lists.** `GET /me/mutes` and `GET
   /me/dismissed`: `Page<Connected>` of the acting profile's, newest
   first, keyset as `listBlocks` pages (both tables have `created_at`;
   an index leading on the owner and `created_at` where the primary key
   doesn't serve, built concurrently), a guardrail budget and seeded
   data each. *Built in S2*: `listMutes` (`graph`) and `listDismissed`
   (`identity`, which now holds `Connected`, the document's schema
   unchanged), each 1 query warm and 3 cold as `listBlocks` is, on
   `mutes_muter_time` and `dismissed_profiles_profile_time`. `listBlocks`
   already paged so, on `blocks_blocker_time`.
9. **A default audience for new posts** (if question 11 says so). The
   acting profile's default per kind or one for all (UNA's
   `sys_privacy_defaults`), on `getEditableProfile`/`updateProfile` or
   its own `/me/content-defaults`, and the composer's form starting from
   it. *Built in S2* as one default for every kind (question 11):
   `GET`/`PUT /me/content-defaults` (`ContentDefaults { audience }`,
   `social`, table `content_defaults`), `public` until chosen; `context`
   and `selected` are refused (`422`, `audience_not_allowed` on
   `audience`), needing a group or picks. Every kind's create route
   (posts, feed posts, discussions, events, albums, photos, videos,
   files) takes `audience` as optional now: absent or `null` outside a
   group is the author's default (one query in `resolve_audience`), in a
   group `public` before the group's visibility narrows it, as before.
   The composer reads it with `getContentDefaults` (4l).
10. **Deleting a profile.** `DELETE /profiles/{id}` for a person or
    organization of the viewer's account, confirmed: refused for the
    account's last profile (`409 last_profile`: delete the account) and
    while it owns groups (`409 owns_groups`, with their count: hand them
    over first); otherwise as account deletion treats profiles (suspended,
    fields forgotten, unique values freed), its roles gone (the
    `last_admin` guard counts profiles), and a session acting as it moved
    to another of the account's profiles. Audited only when staff do it.
    *Built in S2* as `deleteProfile` (`DELETE /profiles/{id}`, optional
    `?delete_content=true`): the owner only (another account's profile is
    `404`), a confirmation in the last ten minutes (`403
    confirmation_required`), `409 last_profile`, `409 owns_groups` (the
    groups module's check, through `una_identity::deletion`; the count is
    in `detail`, as the problem document has no field for it) and `409
    last_admin` (its roles go through `take_role_in`). The profile becomes
    `deleted`: out of `/me`, its page `404` for everyone, its owner
    included, not to be acted as or edited, no longer counted toward
    `max_profiles_per_account`; fields forgotten; sessions acting as it
    act as the account's person. Its handle stays taken, as a deleted
    account's does (the user's answer, 24 November); since 24 December only
    as a hash that refuses it, the profile's row keeping no name, handle or
    about text (docs/access-model.md, "What is left of someone who deletes
    their account"). Its ties go in the
    background, the others' counts with them (`graph.forget_profile`:
    follows both ways, friendships, friend requests, the mutes and blocks
    it made; `groups.forget_member`: its memberships, as leaving goes, an
    owner's kept), for account deletion too, which kept them before;
    conversations stay. Its avatar and cover go too
    (`media.forget_profile`, docs/access-model.md, "Pictures of who is
    gone"). It is recorded
    in the audit log every time (`profile.delete`, about the profile, with
    its roles and `delete_content`), the owner's own deletion too: a
    profile going is what a data access request asks about. Every profile
    that goes, by itself or with its account, publishes
    `identity.profile_deleted`, which other modules clean up from.
11. **Export (its own slice).** `POST /me/exports` starts one (one a day
    per account, `429` with when), `GET /me/exports` lists them (state,
    size, `expires_at`), `GET /me/exports/{id}/file` sends the archive to
    this account's sessions only. A heavy job (`Job::HEAVY`,
    `identity.export`) builds a zip: `account.json`, each profile's
    fields, and each module's own rows about the account's profiles
    through an `ExportSource` registry installed in `Registrar::install`
    (posts, comments, reactions, messages the account wrote and received
    in its conversations, connections, notification settings, sessions),
    the files they own, and the audit rows about the person (who read
    what of theirs under an elevation, and why: GDPR's "recipients").
    Kept seven days, then deleted by a pruning job; a mail says it's ready.
    Each module's source is tested for what it includes and that it
    includes nothing of anyone else's private data (another member's
    messages in a group are theirs and the conversation's; the plan
    includes them only for conversations the person was in, as a
    recipient sees them). *Built in S3* as one export at a time on `/me/export` ("S3 as
    built"), without others' messages at first; since 25 November with
    them as the person saw them, the notifications received, the agents'
    threads, and `DELETE /me/export` (question 18).
12. **What deletion does to content** (if question 12 says so). UNA's
    "delete my content too": `deleteAccount` (and gap 10) take
    `delete_content`, which queues the profiles' items, comments and
    media for deletion in batches (`in_batches`), tombstones going out by
    the stream. Today they stay stored behind suspended profiles. *Built
    in S2*, at once with no grace period (question 12): `delete_content`
    on `deleteAccount` (also erasing what profiles deleted before wrote)
    and on `deleteProfile`. Subscribers of `identity.profile_deleted`
    queue `social.erase_profile` (its items deleted with what hangs on
    them, the comments on them included, 200 a statement; then its
    comments, newest first: deleted when unanswered, else kept as a
    placeholder, `Comment.deleted` with no body or author) and
    `messages.erase_profile` (each message deleted as its author would,
    under the conversation's lock, its members told), each a minute at a
    time, queueing the rest. As the user answered on 24 November:
    erasing an item takes others' comments on it and an event's chat with
    it; the uploads of an item deleted for good expire at once, unless
    something else shows them, as a profile's picture (a trigger
    on `media`, which covers a deleted group's content too) and
    `media.prune_uploads` deletes them with their files; a placeholder
    goes once its last reply does (deleted by its author, a moderator or
    an erasure); and what a profile marked (reactions, votes, poll votes,
    favorites, reactions to and saves of messages) is erased with its
    counts on account deletion always, on profile deletion with
    `delete_content`.

Not lacking, and not built: browser push (a service worker, stage 5);
personal access tokens (UNA's Connectors; Phase 5's operator SDKs).

## The build

**Server slice S1, before 4k** (gaps 1 to 4, 5 and 6 as the questions
decide): `una-web`, `una-identity`, `una-mail` templates in English and
Russian; `openapi.json`, `.sqlx/` and the client's types regenerated;
`docs/api-changelog.md` for `startTotp`'s new `403` (not breaking: a
client already meets it on the other two-factor routes).

### S1 as built (24 November 2026)

Gaps 1 to 6, the questions answered as recommended (Open questions).

- **The gate** (gap 1). S1 ships ahead of 4k, since the two-factor gap
  is live, so the default `MEMBER_ROUTES` and `una.example.toml` keep
  `/settings/notifications` alone: **4k adds back** `/settings`,
  `/settings/account`, `/settings/security`, `/settings/profiles`,
  `/settings/profiles/new`, `/settings/data`, `/settings/privacy`,
  `/settings/blocked` and `/confirm` (and moves them into the gate's
  fixtures of answered addresses). una-web
  (`crates/una-web/src/settings.rs`, the messenger's pattern) is built
  and waits on the list: each redirect applies where the gate answers the
  address it leads to. A guest's `GET` of a settings address or `/confirm`
  the app answers goes to `/sign-in?next=` (`302`, `private, no-store`;
  today only `/settings/notifications`), and NEO's `/settings/password`
  and `/settings/sessions` go to `/settings/security`, `/settings/delete`
  to `/settings/data` (`301`), once the gate answers those. Until then
  the mails' links to `/settings/security` (and `/settings/account`) send
  a member to NEO at the same address when the site has `neo_url`, or to
  the app's "Not here yet": accepted for now.
- **Two-factor asks who is there** (gap 2). `startTotp`, `confirmTotp`
  and the new `renewRecoveryCodes` answer `403 confirmation_required`
  without this session's confirmation in the last ten minutes;
  `disableTotp` takes that confirmation in place of the password (a code
  is still asked). Mails, each queued in the change's transaction under a
  key of its own (`SendEmail::queue`, `mail_deliveries`), so a job run
  twice sends once: `identity.email.two_factor_on`,
  `…two_factor_disabled`, `…recovery_codes_new`, `…password_changed`
  (`…password_set` for a first password; a reset by mail sends it too),
  `…email_change_requested` and
  `…email_changed` (both to the address being replaced, naming the new
  one). Each links to `/settings/security` (`/settings/account` for the
  address's), as `sign_in_method_added`, `…_removed`, `…_removed_by_staff`,
  `two_factor_off` and `two_factor_cleared` now do. Each change is in the
  audit log about the account, by it: `account.two_factor_on`,
  `account.two_factor_off`, `account.recovery_codes`,
  `account.password_change`, `account.email_change_request`,
  `account.email_change`, `account.email_change_cancel`,
  `account.sessions_revoke`.
- **Recovery codes** (gap 3). `POST /me/2fa/recovery-codes`
  (`renewRecoveryCodes`): ten new codes answered once, the old ones gone;
  `409 totp_not_enabled` with two-factor off; five an hour.
  `Account.recovery_codes_left`, `null` without two-factor.
- **Sessions** (gap 4). `POST /me/sessions/revoke-others`
  (`revokeOtherSessions`, `RevokedSessions.revoked`): one statement, the
  push devices with them (their trigger), and the other sessions' second
  steps, authorization codes and mailed confirmations retired.
  `SessionSummary.client`, the OAuth client's name (`sessions.oauth_client`,
  set by `/oauth/token`). `Me.confirmed_until`. `listSessions` stays in
  `SHORT_LISTS` as it was.
- **A code in the confirmation mail** (gap 5). `sendConfirmationEmail`
  mails eight characters of Crockford's base32 (`XXXX-XXXX`) beside the
  link; `confirmIdentity` takes `email_code`. What is kept is an HMAC of
  the code with the account and the session that asked, under a key of
  the server secret, compared in constant time, in the link's token row:
  single use, 15 minutes, retired with the link (a new mail, a password,
  a reset, a new address), counted with the password's tries
  (`password:account`, ten in 15 minutes) and by its own (five wrong spend
  it). `401 invalid_email_code`.
- **Pending address changes** (gap 6). `accounts.pending_email` and
  `pending_email_until` (the link's 48 hours). A confirmed address stays
  the account's until the link mailed to the new one is opened; an
  unconfirmed one is still replaced at once, and isn't told.
  `verifyEmail` swaps them in one statement (`409 email_taken` when
  another account took the address meanwhile), retires the reset links and
  confirmations mailed to the old address, and tells it.
  `AccountEmail.pending`, `DELETE /me/email/pending`
  (`cancelEmailChange`); `resendVerification` sends to the pending
  address. The squatting paths that moved an account onto someone's
  address with `/me/email` now need that someone to open the link
  ([sign-in-providers.md](sign-in-providers.md), "From settings slice
  S1").

Tests: `crates/una-identity/tests/security.rs` (the denied paths: no,
another account's, another session's and an aged confirmation; a wrong,
used, expired, spent and another session's mail code; a guest; the old
address before the swap; mail counts with every job run twice),
`flows.rs` (the OAuth session's `client`), `crates/una-web/tests/public.rs`
(the redirects).

**4k: the frame, account and security, confirming.** `web/src/settings/`:
`routes.ts` (which address is which, read by the member's page),
`api.ts`, `model.ts` (the sections, whose each is, the checkup's rules,
what the dialog offers, a session's device name, the providers' rows and
their warnings; pure, run by Node), `settings.tsx` (the list and the
pane), `account.tsx`, `security.tsx`, `two-factor.tsx` (its own chunk,
with the QR encoder), `sessions.tsx`; the notifications page moved in;
`frame/confirm.tsx` rewritten with the provider window and the mail;
`pages/confirm.tsx` (`/confirm`); `pages/external.tsx` and
`app/external.ts` learn `linked`, `purpose: link` and answering a window
over the channel; Studio's two-factor note links to Security. Jobs 1 to
4 and 7.

### 4k as built (24 November 2026)

What a member can do, as the plan has it but where this says otherwise:

- **The screen.** `/settings` and its sections are the settings chunk's,
  handed over by the member's page (`settings/routes.ts`, as the
  messenger's), so the entry lost the `/settings/notifications` route and
  gained none. From 720 px of its own width the list (240 px, 220 under
  900) stays beside the pane; below, `/settings` is the checkup above the
  list and a section a page with Back; the phone bar stays. Each section is
  a link with `aria-current`, its heading focused after a move and named in
  the tab. The groups: Account (Account, Sign-in and security), and the
  acting profile by name and picture (Notifications), with Switch, a short
  list of the account's other profiles, when it has more than one. After
  them, the site's `settings` menu items that aren't under `/settings`
  (`GET /layout/menus/settings`; a module's page), as links under More.
  **4l's sections are left out of the list** until built, rather than shown
  disabled: a row that can't be opened says nothing a later stage won't
  say better, and their addresses aren't the gate's yet. A section is
  listed only where the gate answers its address. NEO's
  `/settings/password` and `/sessions` reached in the page take
  `/settings/security`'s address (una-web's `301` does it for a load).
- **The checkup** is the plan's table, from `/me`, discovery and the
  providers' list. With nothing to say it shows the address and whether
  two-factor is on; not how many sessions, which would be a request of its
  own. Sections an item is about carry `!` in the list ("needs attention"
  to a screen reader).
- **Account**: the address, Confirmed or not, Resend (to the pending
  address while a change waits), a change waiting on its link with Cancel
  (`DELETE /me/email/pending`), Change as a form in place (the password
  only when the account has one). Language saves to the account and shows
  the page in it; Appearance is this browser's, said so.
- **Sign-in and security**: the password row (Set a first one, within a
  confirmation; Change with the current one; a line where passwords are
  off), a row per provider offered and per link no longer offered (Link,
  Remove after a question in the row, Remove `aria-disabled` with "It's
  your only way to sign in" and the ways out, the vouch warning on the row
  with What this means, Link's line about the address that keeps
  two-factor safe); two-factor (Set up; On with the recovery codes left,
  red at two or fewer, New recovery codes, Turn off with the code, and the
  password only when the account has one and no confirmation is open); the
  sessions (`sessions.tsx`): this browser first, each by its app
  (`client`) or its browser and system, where it came from, since when and
  last seen, Sign out, Sign out others with how many, the push devices
  with Stop. While a confirmation is open the page says for how many more
  minutes (whole minutes, one at least, ten at most, so two clocks a few
  seconds apart don't say eleven).
- **Two-factor's setup** (`two-factor.tsx`, a chunk with `qr.ts`): the QR
  code drawn as one SVG path, dark on white whatever the theme, beside the
  secret in groups of four; the first code; the ten codes once, with Copy,
  Download (a text file made in the page: what they are, the site, the
  address, the day, the codes) and the box to tick before Done. The
  encoder is byte mode at level M, versions 1 to 40, the mask by the
  standard's penalties; zxing read back what it drew at every version on
  24 November, and `test-settings.mjs` holds two symbols to their hashes.
  An account without a password turning two-factor off confirms first
  (`askConfirmation` in `app/send.ts`), since a dialog opened by the
  refusal would spend the code the form then sends again.
- **The confirm dialog** (`frame/confirm.tsx`): `confirmOffer` in
  `model.ts` decides; the providers' list is read once a tab
  (`settings/api.ts`, which the dialog shares with Security). With a
  password: the password, the code, and "Use {provider} instead" for each
  linked provider offered, which takes the same code. Without: the code
  first with two-factor, "Continue with {provider}", "Email me a link
  instead". "Continue with" opens a window in the press; once `start` has
  answered, the dialog keeps the flow and sends the window to the
  provider; the callback page there asks over `una.external` for its
  state, posts the callback, says Confirmed, tells the dialog and closes
  (the dialog closes it too, a moment after). A window closed without an
  answer brings the buttons back; a refusal there is said in the dialog. A
  blocked window says so, with "Continue in this tab": a plain redirect,
  the write given up (`dismissed`), the callback page coming back to the
  same page with "Confirmed for ten minutes. Make your change again." The
  mail: "Email me a link" waits on its own screen for the mailed code (case
  and dashes aside) and the authenticator's, Send again, and closes when
  `/confirm` says over `una.confirm` that the link was opened. With nothing
  to confirm with: `problem.email_unverified` and Resend. Not built: the
  countdown on Send again (una-rs's five an hour stand); the dialog says
  Too many attempts in its words.
- **`/confirm`** (`pages/confirm.tsx`): the press, the authenticator's code
  with two-factor, Confirmed and "go back to your other tab";
  `invalid_token` as "Open the link in the browser where you asked for it".
  The API client no longer takes `invalid_token` for the session ending
  (`app/api.ts`): it is a bearer token's, which the app never sends, and a
  mailed link's, which signed a member out of the page that showed it.
- **The callback page** learns `linked` (back to `?next=`, which says
  "{provider} linked" and focuses the row, or says the refusal:
  `external_identity_taken`, `external_provider_linked`,
  `confirmation_required`, a refusal at the provider), a confirmation in a
  window, and a confirmation in the tab (on to `?next=`); a confirmation
  refused in the tab leads Back to the page, never to a new sign-in. What
  it leaves for Security is in `sessionStorage` (`una.linked`), read once.
- **Studio**'s two-factor note links to Set up two-factor where the gate
  answers Security.
- **The palette**'s Go to lists the sections with their words as keywords
  (password, two-factor, sessions, providers…), from `routes.ts`, which the
  palette's chunk carries.

Routes added to the default `member_routes` (and `una.example.toml`):
`/settings`, `/settings/account`, `/settings/security`, `/confirm`; so a
guest's `GET` of those signs in first (`302`), and NEO's
`/settings/password` and `/settings/sessions` lead to
`/settings/security` (`301`). `/settings/delete` stays NEO's until 4l lists
`/settings/data`. No API change.

Budgets: first load 43.2 KB (0.1 less: the entry lost a route), takeover
49.3, first view 49.7. Chunks (gzip): settings 3.7 with its CSS 1.2,
account 2.5, security 6.0, two-factor 4.2, the confirm dialog 3.1 and the
shared settings model 1.4 (5.5 KB together with the dialog), `/confirm` 1.3.

Checks: `scripts/test-settings.mjs` (30 tests; in `npm test`),
`test-external.mjs` gains the purposes and the window's exchange (9).
`scripts/e2e-settings.mjs` (`E2E_ONLY=settings`, which makes the provider
scenario's two accounts first; in the whole run, last): 40 checks, the
member's screen at 1280 and 390, right to left and dark; Eda linking the
stand-in and then a person whose address differs, with the warning and the
checkup; Pia's dialog with the code, recovery codes, two-factor off and on
again from the QR code (Chrome's `BarcodeDetector` reads it back), the
person Eda linked refused, a session signed out and the password changed;
Ana's window, her cancelled change, her last way in, the blocked window
and her first password; Bea's checkup and Resend, then the mailed code and
the mailed link in another tab. The whole run passes 697 of 697.
`scripts/e2e-server.sh` logs `una_mail` at
`info` and hands the run the log (`E2E_SERVER_LOG`), where the mails are.

**Server slice S2, before 4l** (gaps 8 and 10, 9 and 12 as the questions
decide): `una-graph`, `una-identity`; budgets for the two lists. *Built*
(gaps 8, 9, 10 and 12, as each gap's note says): `una-graph`,
`una-identity` (`deletion`, `events::ProfileDeleted`), `una-social`
(`defaults`, `erase`), `una-messages` (`erase`), the groups module's
`owns_groups`; five migrations (`20261124000800` to `…804`);
`openapi.json`, `.sqlx/` and the client's types regenerated;
`docs/api-changelog.md`. The web app's comment thread says "Deleted
comment" for a placeholder.

**4l: privacy, people, profiles, data.** `privacy.tsx`, `blocked.tsx`,
`profiles.tsx`, `new-profile.tsx`, `data.tsx` (deletion; export once S3
is in). Jobs 5, 6, 8 and 10.

### 4l as built (24 November 2026)

Jobs 5, 6, 8 and 10, on S2's routes. What a member can do, as the plan has
it but where this says otherwise:

- **The list** has every section now: Account, Sign-in and security, Your
  profiles, Your data; then, under the acting profile's name, Privacy,
  Notifications, Blocked and muted (`SECTIONS` in `routes.ts`, the palette's
  Go to with them). Each is a chunk loaded with its address or on intent.
  The acting profile's sections follow Switch: each is drawn again for the
  profile acting.
- **Privacy** (`privacy.tsx`): the acting profile's edit form
  (`GET /forms/identity.profile?id=`, which has the audiences chosen) gives
  Who sees the profile (five audiences, each with a line), Who can contact
  it, and its fields with a value whose audience its owner may choose
  (`fields.set_privacy`), each with its select; then New posts, the default
  audience (`GET`/`PUT /me/content-defaults`, the five a profile has: no
  group's, no picks). Each saves as it changes, says Saved, and goes back
  with the refusal's words when una-rs refuses. A field's audience is sent
  as its entry with no value, which leaves the value alone. **The
  composer** starts a new post outside a group from that default, unless a
  draft kept an audience or the person chose one before it came.
- **Blocked and muted** (`blocked.tsx`): Blocked, Muted and Hidden from
  People on one page, each with its line, twenty at a time with Show more,
  each row the person's picture, name (a link to their page) and when.
  Unblock, Unmute and Show in People are done at once; the row stays, said
  as done, with Undo, which does it again (`POST`), focus kept on the row's
  button and the change said to a screen reader.
- **Your profiles** (`profiles.tsx`): the account's people and
  organizations from `/me` (never a group), each with its kind and handle,
  Acting now or Switch, Edit (its page, where its header edits it) and
  Delete. Delete asks in the row: at once and for good, what goes and that
  conversations stay, and "Also delete what it wrote" (`delete_content`);
  then the confirmation, the dialog when the window has passed. The last
  profile's Delete is `aria-disabled` with why and a link to Your data;
  `owns_groups` and `last_admin` are una-rs's to say, in the row
  (`problem.owns_groups` and `problem.last_profile` are new words in the
  groups' and identity's catalogs). New profile leads to
  `/settings/profiles/new` where `/me` holds `identity.profiles.create`
  (else a line says it can't); how many the site allows isn't in any
  answer, so `profile_limit` is said when the form is sent.
- **New profile** (`new-profile.tsx`, a page of Your profiles, Back to it):
  the form `identity.new_profile` as una-rs gives it, the kind first
  (Organization unless Person is chosen), the name focused, a handle, the
  two audiences, then the site's sign-up fields for that kind
  (`hint.when`). The fields' audiences aren't asked here: each starts at
  its default, and Privacy changes it. The other kind's fields stay in the
  form, unseen and disabled, so a change of kind and back loses nothing. An
  optional choice drawn as radios starts at Not set. Formatted text is typed
  as plain text and sent as its paragraphs. Nothing is sent while a field
  holds what can't be read or a range has one end (`forms/unfinished.ts`,
  the profile editor's check too). Made, the session acts as it and goes to
  its page.
- **Your data** (`data.tsx`): Download your data says it isn't here yet,
  and that the staff can send a copy meanwhile (S3 replaces it). Delete
  your account, in a box of its own: at once, no time to change one's mind,
  signed out everywhere; the profiles by name gone and the address freed;
  what stays unless "Also delete what I wrote" is ticked, and that groups
  stay with their owners. An administrator or a Studio owner is told before
  the button that the last one can't go (only una-rs knows who is last:
  `last_admin`, `last_owner` are said after the press). The site's word
  for delete (`web.settings.data.delete.word`: DELETE, УДАЛИТЬ, any case)
  typed, the password where the account has one; without one, the
  confirmation through the dialog. Done, the app forgets the drafts, signs
  out, goes home and says so.

Routes added to the default `member_routes` (and `una.example.toml`):
`/settings/profiles`, `/settings/profiles/new`, `/settings/data`,
`/settings/privacy` and `/settings/blocked`, so every settings address
signs a guest in first and NEO's `/settings/delete` leads to
`/settings/data` (`301`). Server changes: those; the two problems' words;
and `getMe`'s `profiles` no longer holds a group the account created (the
browser check found Mira's group listed beside her profiles, and offered
by the account menu's and settings' Switch, which `setActiveProfile`
refuses), with a test in the groups module's. No route or schema change.

Budgets: first load 43.2 KB, takeover 49.3, first view 49.7, as they were.
Chunks (gzip): settings 4.0 (it imports the four new sections lazily),
privacy 2.2, blocked 1.7, profiles 2.3, new profile 3.1, data 1.7, and
4l's rules (`rules.ts`, pure, apart from `model.ts` so the confirm dialog
doesn't carry them) 0.9; the composer is 4.9 with the default's read.

Checks: `scripts/test-settings.mjs` has 38 tests (the sections and the new
profile's address, the gate's list and `una.example.toml`'s the same,
Privacy's fields and the body of a field's audience, the new profile's
body, the last profile, what may keep the account, the typed word, the
composer reading the default, every word of 4l's in both catalogs).
`scripts/e2e-settings.mjs` adds 20 checks (60 in all; the whole run
passes 717 of 717): Mira's Privacy (a field Studio
lets her choose for, read back through the API), the composer starting
from her default, Yuri blocked and muted from his profile and hidden from
People, each undone and done again; an organization made, acted as and
deleted; 390 px for each new section; then, last of the run, the owner told
before the button and refused as the last administrator in the session the
run brings (nothing deleted), and Bea's last profile kept, her account
deleted with what she wrote through the stand-in, signed out, her link
gone with it. 4k's blocked-window check failed on every run once S2 was
merged: Continue in this tab leaves for the provider from
`/settings/security` and comes back to it, and the check took the page it
was leaving (the same address, the same button) for the one it came back
to, read `/me` before the provider had answered, and then pressed a button
the navigation took away. It now marks the page before the press and waits
for a new one. The race was the check's; the app confirmed and came back
each time, and S2's merge only changed how often the check lost it.

**Server slice S3: export** (gap 11), beside 4l or after it; then Your
data's download, a few hundred bytes in `data.tsx`. Job 9.

### S3 as built (25 November 2026)

Job 9, "Download your data", server and web. Where it differs from gap 11:
the routes are one export at a time, `/me/export` (singular), as the
brief for the slice asked; the job is `export.build` in a crate of its own,
`una-export` (module `export`), since the archive goes to media's storage
and media depends on identity, so identity can't hold it; and the
download goes through a signed link as well as the session.

- **Asking.** `POST /me/export` (`requestExport`) needs the session's
  recent confirmation (`403 confirmation_required`) and is one a day: a
  request within 24 hours of the last that didn't fail is `429` with
  `Retry-After`, read from the `exports` table under the account's row
  lock (not `rate_limits`, whose fixed windows would count a failed one);
  one building at a time (`409 export_in_progress`, a partial unique
  index). It writes the row, queues the build and records
  `account.export` about the account in one transaction, and answers `202
  DataExport` (`building`).
- **The status.** `GET /me/export` (`getMyExport`, `x-una-secret`):
  `MyExport { export, next_request_at }`, the latest export not yet
  deleted (`building`, `ready`, `failed`; `requested_at`, `ready_at`,
  `expires_at`, `size`) and when another may be asked for. While ready,
  `download_url` is `GET /me/export/download?id&expires&signature`
  (`downloadExport`): an HMAC of the export, the account and the time,
  working `export.link_ttl_secs` (600), and answered only to that
  account's sessions (any other, a changed link, an expired one or an
  export past its days is `404`). The download is recorded
  (`account.export_download`) before a byte is sent, and sent as
  `application/zip`, `private, no-store`. The link is never stored or
  mailed: the mail links to `/settings/data`.
- **The build** (`export.build`, `Job::HEAVY`): each source's part is
  made and written to storage (`exports/<id>/parts/<name>.json`) and
  recorded on the row (`parts_done`), so a run that stops carries on with
  the parts left; then the zip is put together on a blocking thread in a
  temporary file (`export.work_dir`), JSON deflated, uploads stored as they
  are (zip64 for one past 4 GiB), copied to `exports/<id>/data.zip`, the
  row made `ready` with `expires_at` (`export.keep_days`, 7) and the mail
  queued under the export's id in that transaction, so a second delivery
  finds it ready and does nothing, and mails nothing more. The third run
  that fails marks it failed (a test source that always fails proves it)
  and deletes its parts; a failed one doesn't count toward the day.
  `export.prune` (hourly) deletes exports past `expires_at` with their
  files (a row whose files can't be deleted stays for the next run) and
  marks failed a build not done in a day. An account's deletion takes its
  exports (`export.forget_account` on `identity.profile_deleted` with
  `account_deleted`), and a build that finds its account deleted deletes
  what it made.
- **What's in it.** A registry in identity (`una_identity::export`):
  `ExportSource { name, export(state, scope) -> ExportPart { data, people,
  files } }`, installed in `Registrar::install`, a name once
  (`ExportSources::install` refuses a second and the archive's own names).
  The scope is the account and its person and organization profiles,
  deleted ones too, never its groups. Each part is `<name>.json`; besides
  them `manifest.json` (site, account, profiles, when, the parts, the
  files, those left out past `export.max_files_mb` or missing from
  storage), `people.json` (the other profiles the parts name: kind, handle
  and name for an active profile any member may see and that doesn't
  block one of the account's profiles, else its id alone)
  and `files/<media id>.<ext>`. The built-in sources:
  - `account` (identity): the account (address, the address waiting,
    language, status, dates, whether it has a password and since when,
    two-factor since when, recovery codes left, the two mail switches), its
    links to sign-in providers, its sessions with their push devices
    (provider, app, language, dates; never the token), its member, Studio
    and profile roles, the elevations it opened as staff with its reasons,
    its profiles with every field value and its audience, and whom they hid
    from People. No password, code, token or authenticator secret, hashed
    or not.
  - `audit` (identity): the log's rows about the account, the member's own
    with their address, staff's naming them (profile, name, handle) with
    the permission, the reason, `via`, what was read and the item, never
    the staff's address or the rest of the row (access-model.md, "The
    audit log").
  - `content` (social): every item of every kind the profiles wrote, with
    its card through the kinds' `CardSource`s (title, text, body for kinds
    whose card is the whole of it), audience, state, tags, poll and whom it
    was shown to; their comments (not erased ones); the reactions, votes,
    favorites and poll answers they gave; the reports they made (reason,
    note, status; not who handled them); their default audience.
  - `posts`, `events`, `discussions`, `albums` and `file_items` (photos,
    videos and files, one table; their modules): the whole of what the
    card leaves out, which for these is an excerpt or a summary (a post's
    body, an event's time, place and body, a discussion's body and
    category, an album's or an item's text, an item's upload, link and
    album), an event's answers, the discussions followed and how far
    each opened one was read, and a post's earlier versions
    (`earlier_versions`, as `listPostRevisions` shows its author; the one
    that stands is the post).
  - `type_items` (types): the same for items of custom types: the type,
    the version of it each was saved under, and what was filled in, by
    the fields' names. A type since switched off is in it. The profiles
    its fields name go to `people.json`.
  - `studio` (admin): the Studio apps an account keeps at hand.
  - `views` (layout): the tabs the profiles added to their pages, and the
    views of the sections' lists they saved for themselves.
  - `graph`: whom the profiles follow and who follows them, friends,
    friend requests either way, whom they block and mute; never who blocks
    or mutes them.
  - `messages`: the conversations they are or were in (kind, title, group
    or event, the members now, their own place: since, left, read up to,
    muted, starred; one they left only by kind and their dates, with no
    title or members, which they no longer see), the messages they wrote (not deleted ones), and their
    reactions to and saves of messages. Since 25 November also what others
    sent them (`received`), as each profile saw it: only what was sent
    while it was a member, from when it last joined (a rejoin starts its
    window again, so an earlier stint is lost) until it left; nothing at or
    before a clear of its history; in a group conversation nothing from a
    profile it blocks, as the conversation hides them; a deleted message as
    the placeholder (`deleted`, no words); one edited after it left without
    its words or edit time (`edited_after_you_left`), which it never saw;
    a reply by the id of what it answers, never its words; others' uploads
    by id, not carried. The authors go to `people.json`, named only as it
    names anyone. Read as rows streamed from one statement, ordered by
    conversation and message, never gathered into one value.
  - `notifications` (notify): their choices per kind and channel, and
    since 25 November the notifications each profile received
    (`received`): kind, when, read and when, the channels it was for, who
    from (`people.json`) and how many, and `item` as `listNotifications`
    shows it to them now, through the same resolution (`about`) with the
    profile's audience alone (`recipient_ctx`, never staff's view
    permissions): null for an item they may no longer see, so no title of
    it. A notification's stored `data` stays out, since a kind may keep
    words there (a discussion reply's title) its item's audience no longer
    allows. Read 500 at a time with the list's own key, each page's items
    resolved in one query.
  - `agents`: the account's chats with the site's agents, as
    `getMyAgentThread` shows them: each thread's agent (id, name, profile),
    title and dates, and its messages as text, theirs and the agent's.
    What tools were asked and answered stays out (what the agent read as
    its own profile), as do the agents' instructions and runs. In passing,
    `getMyAgentThread` stopped showing an OpenAI-shaped tool answer
    (`role: tool`) as the agent's words; both read one function
    (`turn_text`).
  - `contact`: what the account wrote to the site through the contact form
    while signed in, for the 30 days it is kept.
  - `groups`: their memberships, requests, invitations and bans, with role
    and dates; not the groups' other members.
  - `media`: every upload of the account (kind, type, size, the name it was
    uploaded with, what it's attached to), each as uploaded under
    `files/`, named by its id.
- **Not in it** (open question 18, answered 25 November): invitations
  sent by address (the address is the invitee's), the spam check's log,
  quota counters, what is derived (feeds, counts, search). Every column
  that refers to an account or a profile, and every content kind's table,
  is listed with the part that has it or why none does in
  `una_testkit::guardrails::PLATFORM_EXPORT`; `export_is_declared` fails
  for one that isn't, so a new table is in the export or left out on
  purpose.
- **Deleting it early** (25 November). `DELETE /me/export`
  (`deleteMyExport`) deletes every copy of the account's that is ready or
  failed (up to seven may be kept, one a day for `keep_days`, and only
  the latest shows, so deleting it alone would bring the one before back),
  the archive first (one whose files can't go keeps its row for the next
  try or the prune), then the rows and `account.export_delete` about the
  account, naming them, in one transaction; `204`. Any signed-in session
  of the account's, with no recent confirmation: it removes only the
  person's own copy, which can be asked for again. `404` with nothing
  kept, which is what another account's delete finds; `409
  export_in_progress` while one is built (the build stores its archive
  before it marks the row ready, so deleting the row then would leave the
  archive with nothing to find it by). The links given for a deleted copy
  answer `404`. A copy deleted early still counts toward the day it was
  asked for: `export_deleted` (one row per account, written in the
  deletion's transaction, only for one that didn't fail) is read beside
  `exports` by the once-a-day check and `next_request_at`, so Delete and
  Ask again can't make builds more often; an account's deletion takes its
  row (`export.forget_account`, as the account's row stays). In Your data, Delete is beside
  Download while a copy is ready (`exportView`'s `canDelete`); it asks in
  the card first (the profiles' row question's pattern: what goes, that
  deleting doesn't make the next copy sooner, Delete the copy focused,
  Cancel giving the focus back), then deletes through `send`, says so and
  reads the state again.
- **Your data** (`data.tsx`, in the data chunk with its rules in
  `rules.ts`): what a copy holds, then from `GET /me/export`: Ask for a
  copy (through `send`, so the confirm dialog asks when the window has
  passed); being prepared, with a mail to come and Check again, asked
  again when the tab is shown again (never on a timer); ready, with its
  size, the day it's kept until and Download, which asks for a fresh link
  at the press (one works for minutes) and downloads it through this
  origin's path; failed, with Try again; and the day another may be asked
  for. Words in English and Russian (`web.settings.data.export.*`, the
  "not here yet" line gone); the mail's in `una-export`'s catalog.

Migration `20261125000300` (`exports`, its key to `accounts` indexed by
`exports_account_time`). Configuration `[export]`: `keep_days`,
`link_ttl_secs`, `max_files_mb`, `work_dir`. Metrics
`una_export_builds_total{outcome}` and `una_export_build_duration_seconds`
(docs/operations.md, "Members' data exports"). `Storage::objects` is
media's object store for a module that keeps files beside its own;
`TestApp::raw_as` downloads as a member. Migration `20261125000301`
(`export_deleted`, keyed by the account) since the delete.

Checks: `crates/una-export/tests/export.rs` (8: built, mailed once and
downloaded, its parts gone; guests, no confirmation; once a day, a failed
one not counting, a day later; the link: another account, a changed id,
time or signature, another export's id, ten minutes, past its days; pruned
with its files, a stuck build failed; account deletion; a build that keeps
failing; a build that stopped carrying on without making a recorded part
again) and `bin/una/tests/export.rs` (every module's part for a member
who wrote, reacted, reported, followed, muted and wrote a message, read
by a moderator under an elevation, against another member's private post,
reply, mute and block of her, and a group conversation she left: hers in,
none of his, the left conversation without its title or members, Bob
unnamed in `people.json` since he blocks her, the moderator by name with
the reason and no address, no secret named); the metrics test builds
one. `scripts/test-settings.mjs` has 40 (2 new: what the card shows
when, the download's path); `e2e-settings.mjs` 4 more (Mira asks in the
page, it is built by the worker, shown ready with Download, and its link
downloads a zip in her session and is `404` for Pia's), and the owner's
Your data check reads the card's new words; the whole run passes 721 of
721.

Budgets: first load 43.2 KB, takeover 49.3, first view 49.7, as they
were. The data chunk is 2.7 KB gzip (1.7 before), `rules.ts` 1.1 (0.9).

The follow-up (25 November, what else it holds and Delete):
`crates/una-export/tests/export.rs` has 10 (2 new: a guest `401`, nothing
kept `404`, another account's delete `404` with her link still working,
one being built `409`, both of her copies and their files gone, her old
link `404`, nothing shown instead, Ask still `429` and `next_request_at`
still set, a second delete `404`, one audit row naming both, a day later
open again; a failed copy deleted leaves the day open) and
`bin/una/tests/export.rs` 4 (3 new: in a group she joined late, cleared
and left, what was sent before she joined, at or before her clear, after
she left, by a profile she blocks, and an edit after she left are out, a
deleted message is its placeholder, her own words only in `written`, and
Bob's archive of the same conversation has what he saw; 521 notifications
across two pages, the one about a post she may not see with no item, and
its stored title, out, Bob's out; her agent chat as text, a tool's
question and answers in both shapes, the agent's instructions and Bob's
thread out, and `getMyAgentThread` the same). Every job runs twice there,
as `run_pending` delivers. `scripts/test-settings.mjs` has 41 (1 new:
Delete asks first, then deletes through `send`, says so and reads again;
`exportView` with `canDelete`); `e2e-settings.mjs` 2 more (Delete asks in
the card, Cancel gives the focus back; confirmed, the copy is gone with
its link, Ask not offered, when another may be said); the whole run
passes 740 of 740. The data chunk is 3.1 KB gzip, `rules.ts` 1.2; the
budgets as they were.

## Budgets

The first load is 43.2 KB, the takeover 49.2 of 50, the first view 49.8.

- First load and takeover: nothing, or a little less. Settings goes
  through the catch-all, so the entry gains no route, and loses
  `/settings/notifications`' (about 0.1 KB).
- The member's chunk: `settings/routes.ts` and the lazy import, about
  0.3 KB, as the messenger's were.
- `settings` (the list, the pane, the checkup, `model.ts`, the CSS):
  about 5 KB gzip, loaded on a `/settings` address and on intent when the
  pointer or focus reaches the account menu's Settings.
- Each section its own chunk, loaded with its address or on intent from
  the list: account 2, security 6, two-factor 2 plus the QR encoder
  (about 4, only when setting up), privacy 3, blocked 2.5, profiles 3 with
  the new profile's form reusing the sign-up form's widgets, data 2,
  notifications as now.
- The confirm dialog: 4.8 KB now, about 6.5 with the providers and the
  mail; still loaded when a write first asks. `/confirm`: about 1.5.
- `test-settings.mjs` reads the sources: no `blocks/` import, writes only
  through `settings/api.ts` and `app/send.ts`, no request on a timer
  (the checkup reads what `/me` and the providers' list already hold).

## Checks

**Unit** (`web/scripts/test-settings.mjs`, in `npm test`): which address
is which and its group; per profile or per account; the checkup's rules
for each case in its table; what the dialog offers for each kind of
account (password, two-factor, links offered or not, address confirmed or
not); the providers' rows (Remove's state and words, the vouch warning
only when it applies, a provider no longer offered); a session's device
name; recovery codes' file; the sources' rules above. `test-external.mjs`
gains `linked` and the window's exchange of the flow's secret.

**Browser** (`scripts/e2e-settings.mjs`, `E2E_ONLY=settings`; in the
whole run last, since some of it ends sessions and deletes an account).
The run is at its ten sign-ups an hour, so it makes no account and signs
in as little as it can:

- *The member* (Mira, in her session): the list and the pane at 1280 and
  390, Back between sections, the checkup against what `/me` says of
  her address (Confirm your email with Resend while it is unconfirmed);
  Account's language and theme; Privacy's two
  audiences and a field's, read back through the API; Blocked and muted:
  block Yuri from his profile, find him on the page, unblock with Undo,
  the same for a mute and a dismissal; Notifications in its new place;
  Your profiles: make an organization, switch to it (the group heading
  changes), delete it (S2). Her Node token is a session the password
  change would end, so the member's password isn't changed.
- *The page editor* (Pia, whom nothing after needs): set up two-factor
  with the TOTP the script already computes for the owner, the recovery
  codes shown once and downloaded, a confirmation needing the code, new
  recovery codes, turn it off; change the password, which ends her other
  sessions (her Node token is checked to be refused); sign out another
  session from the list; the confirm dialog's password path and its
  remaining time.
- *A passwordless account* (the provider scenario's first sign-up, by
  the stand-in, which sends `auth_time`): the dialog offers Continue with
  Stand-in and no password; the window opens, comes back, closes, and the
  waiting write (changing the address) goes through once; a blocked
  window (the script refuses `window.open`) falls back to the redirect;
  Remove on its only link is refused with its reason; set a first
  password, after which Remove is allowed; confirm by mail, the link read
  from the server's log (`e2e-server.sh` would export the log's path and
  log the mail transport at `info`; the run has no mailbox today) and
  opened in the same browser, the waiting tab
  sending its write; and the code from the same mail (gap 5).
- *Linking* (the editor, Eda, whom nothing after needs): link the
  stand-in as a person no account has (the stand-in takes the person per
  grant), the callback's `linked` landing on Security with the row; the
  same person again for another account is `external_identity_taken`; a
  person whose address differs shows the vouch warning, and the checkup
  counts it once two-factor is on.
- *Deleting* (the provider scenario's second account, last): the box's
  words, the typed word, the dialog, signed out and told; `last_owner`
  said for the owner without deleting anything.
- Keyboard alone through the list and each section, 390 px with nothing
  sideways, right to left, dark.

Sign-ins: Pia and Eda once more each by password (within the ten in
fifteen minutes an address may make), the provider accounts through the stand-in (no password
limit), the owner none (the run returns to its session by cookies, as the
groups' scenario does). `cargo test` for S1 to S3; the guardrails for the
new lists and the export's routes.

## Not in this plan

Personal access tokens (UNA's Connectors), the content filter (una-rs
has no ratings), membership and payment details (Phase 4's payments),
staff's elevations (Studio), passkeys (una-rs has none), browser push and
its permission (stage 5), and settings a module outside this repository
adds (they reach the list through the `settings` menu, variant 4).

## Open questions

Decided 24 November 2026: the recommendations.

Each with the recommended answer; the variants above carry theirs.

1. **Grouping** (variant 1): two groups, Account and the acting profile by
   name? Recommended: yes (A).
2. **Wide layout** (variant 2): the list beside the open section?
   Recommended: yes (A).
3. **`/settings` on a wide screen** (variant 3): the checkup in the pane,
   Account, or empty? Recommended: the checkup (A).
4. **The list's source** (variant 4): the app's sections, then the site's
   own items from the `settings` menu, leaving the seeded menu to NEO?
   Recommended: yes (A); moving NEO to the new addresses is NEO's
   coordinator's change, if wanted.
5. **Confirming through a provider** (variant 7): when a write asks, in a
   window of its own with a redirect as the fallback? Recommended: yes
   (A).
6. **Old addresses**: `/settings/password` and `/settings/sessions` to
   `/settings/security`, `/settings/delete` to `/settings/data`, `301`
   when the app answers settings? Recommended: yes.
7. **The mailed confirmation** (variant 8): a code beside the link (gap
   5)? Recommended: yes.
8. **Changing the address**: tell the old address (gap 2) and keep it
   until the new one is confirmed (gap 6)? Recommended: both; a typo in
   the new address otherwise takes away the way back in by mail, and the
   vouch rules hang on the address.
9. **Two-factor on asks for a confirmation, and security changes are
   mailed** (gap 2)? Recommended: yes, in S1, as a fix whatever the
   settings pages do.
10. **Sign out others**: a server route (gap 4) or one `DELETE` a session
    from the page? Recommended: the route; one statement, and the page's
    own session can't be caught between.
11. **A default audience for new posts** (gap 9): a setting per profile on
    Privacy, the composer starting from it? Recommended: yes, one default
    for every kind (UNA's per action is more than anyone sets), in S2.
12. **Deleting the account**: add "also delete what I wrote" (gap 12)?
    And a grace period to change one's mind? Recommended: the content
    choice yes (it is what erasure asks for); no grace period now, and the
    box says plainly that deletion is at once.
13. **Deleting a profile** (gap 10): refused while it owns groups and for
    the last one? Recommended: yes.
14. **Export** (gap 11): a zip of JSON and files, mailed when ready, kept
    seven days, once a day, including who on the staff read what of the
    person's and why? Recommended: yes; the audit rows are what a data
    access request has to answer, and staff answer it today by hand
    (`GET /admin/audit?subject=`).
15. **The QR code for two-factor**: drawn in the page by a small encoder
    in the two-factor chunk, or sent by the server as SVG? Recommended:
    in the page; no markup in JSON, and the secret never leaves the
    answer it came in.
16. **Language and theme in two places**: the bar's popover and Account?
    Recommended: both; the popover is a guest's too and changes nothing
    else on the page.
17. **The phone bar in settings**: kept? Recommended: kept; unlike a
    conversation, nothing here is typed at length.
18. **What else an export holds** (S3; answered 25 November: received
    messages as the person saw them, only while a member and after a
    clear, deleted ones as placeholders; the notifications received, with
    the item as the list shows it now; the agents' threads; and Delete
    for one's copy. Invitations by address and the spam check's log stay
    out. "S3 as built" says how). Built first: what the person
    wrote, chose and marked, the ties they are in, their uploads, and the
    audit rows about them. Left out for now: other members' messages in
    the person's conversations (the plan had them "as a recipient sees
    them", which means honouring when each member joined, left or cleared
    the history), the notifications they received, the invitations they
    sent by address (the address is the invitee's), their threads with
    agents, the spam check's log about them. Recommended: add received
    messages as the conversation shows them to the person, and agents'
    threads; leave the rest out.
