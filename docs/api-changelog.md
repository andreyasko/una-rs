# API changelog

What changed for clients of `/api/v1` and of the WebSocket in each release,
newest first. Only what a client can see is listed: routes, fields, headers,
error codes and behaviour. Server-side work with no visible effect is left
out. The rules these entries follow are in
[api-versioning.md](api-versioning.md).

**Breaking** marks a change that can make a correct client fail. una-rs is
at 0.n, so breaking changes have been made without notice; from 1.0 they
follow the policy.

Each release was checked by comparing `openapi.json` at its tag with the one
before, and by reading the commits between them.

## Unreleased

- Changed: a rich-text body (`body_html`, `text_html`) is refused with `422`
  and `too_long` when what is kept of it is over the field's limit, as well
  as when what was sent is. Escapes and the `rel` put on links make it longer.
  Posts, timeline posts, events and discussions answered `500 internal` to
  one, and a thread message was kept. A body sent too long is no longer
  reported as `empty` too.
- Changed: what rich text keeps. `lang` and `title` stay on any tag, `href`
  on links and `start` on numbered lists; other attributes go, as documented.
  What is in an `iframe`, `noscript`, `title` or `template` goes with the tag.
  A tag that isn't kept (`div`, `table`, `h1`) leaves a line break or a space,
  so the words around it stay apart, and the words of a nested list's items
  are no longer joined in summaries, search and notifications. Tags nested
  more than 100 deep lose their tags, not their words.
- Changed: a link found in text ends before a closing typographic quotation
  mark, an ellipsis or full-width punctuation.
- New: `listThreads` (`GET /threads`), the threads of every group the viewer
  belongs to, the last answered first, with an unread mark on each and
  filters for the unread, the followed and one group, and `q` for those in
  which somebody said the words (`found` is the reply that has them).
  `readThread` and `readAllThreads` take the marks away, and the threads'
  notifications with them.
- New: `listThreadGroups` (`GET /threads/groups`), the viewer's groups that
  have a channel, by name: where a thread can be started from outside a
  group, and what `listThreads` can be filtered by.
- New: the change stream has `threads` (that list's first page, held with the
  id of the acting profile), `thread_message` (a message in a thread, held
  with its id) and the badge `threads`, the number of unread threads. The
  hint `threads.unread` says it changed.
- Changed: a thread's message has a page, `/threads/{id}`. The item's `path`
  in a notification is that address, where it was `null`, and the email of a
  mention leads there rather than to whoever wrote it. The page is a
  member's: a guest signs in first.
- New: workspaces, where a site lets people make them
  (`features.workspaces_enabled` in `getClientConfiguration`; off by
  default). `createWorkspace`, `listMyWorkspaces`, `getWorkspace` and
  `updateWorkspace`; its people with `listWorkspaceMembers`,
  `setWorkspaceRole` and `removeWorkspaceMember`, which is also how one
  leaves; `inviteToWorkspace`, `listWorkspaceInvitations` and
  `revokeWorkspaceInvitation` for who runs it, `checkWorkspaceInvitation`
  and `acceptWorkspaceInvitation` for who was asked; and
  `getWorkspaceUsage`. A request sees the workspace its acting profile is
  in, and `setActiveProfile` goes to another. Somebody without an account
  gives `register` the invitation's code as `invite`. How it works is in
  [workspaces.md](workspaces.md).
- New: a profile's `status` may be `left`: its person is out of the
  workspace, and what they wrote stays.
- New: the problem codes `guest_out_of_reach`, `guests_post_in_groups`,
  `home_only`,
  `invitation_ended`, `invitation_other_address`, `one_profile`,
  `workspace_limit`, `workspace_required` and `workspaces_off`.
- New: signing in with a code sent by email, where a site allows it
  (`sign_in.email_code` in `getDiscovery`; off by default).
  `sendSignInCode` mails the code and answers the secret it works with;
  `signInWithCode` signs in, and makes the account of somebody invited or
  new, without a password. The problem code `email_code_off`. An
  invitation's check (`checkWorkspaceInvitation`) has `groups`, where to go
  once in.
- New: a workspace's guest sees the groups they are in, the people in them
  and their own conversations; the rest of it answers as what doesn't
  exist.
- Fixed: two changes of one account at the same moment (two sign-ins, a
  second step beside a new password, new recovery codes beside two-factor
  going off or the account's deletion) could answer one of them `500
  internal`. Each waits for the one before it now.
- Fixed: `Media.width` and `height` of a video filmed upright on a phone are
  the size it shows at, as those of its `mp4` and `poster` in
  `Media.variants` already were. They were those of the frames as stored, on
  their side. Videos already stored are not changed.
- Fixed: a photo whose EXIF says it is to be turned, as most phones' portrait
  photos do, has upright copies (`Media.variants`, `getImage` with a `size`,
  a link preview's picture), and `Media.width` and `height` are the upright
  picture's. They were stored on their side. `Media.url` is still the file as
  it was uploaded, EXIF included. Pictures already stored are not changed.
- New: `listAdminDiscussionCategories` and `listAdminPostCategories`, every
  category for whoever may change them (`studio.content`, or the kind's own
  `manage_categories`). The discussions' has those limited to roles the
  caller doesn't have, which `listDiscussionCategories` leaves out; the
  posts' says each one's `position`, which `updatePostCategory` writes and
  `listPostCategories` doesn't tell.
- Fixed: `getImage`, which anyone may call, never sends an upload as it was
  stored. Without a `size`, with `size=original`, and at any size until the
  upload's copies were made, it sent the file itself, with the EXIF that may
  say where a photo was taken. `original` and no `size` are now the largest
  copy (at most 2560 pixels on the longer side, a JPEG, or a PNG when the
  upload can be transparent), so an animated GIF or WebP is its first frame
  there too. Until the copies are made the answer is made for the request,
  with `Cache-Control: no-store`; it is a `404` with the same header for an
  image too large for that (over 32 MB, or about 50 megapixels) and while
  many are asked for at once, so ask again a little later. `Media.url` and
  `Media.download_url` are still the file as it was uploaded.
- Fixed: the cover an admin sets on a page or a page section
  (`ResolvedPageHeader.cover_image`, `PageDefinition.cover_image`,
  `SectionDefinition.cover_image`) loads: `getImage` answered `404` for it
  to everyone. It is sent to whoever may open a page that shows it, and to
  who may change pages in Studio (`studio.structure`), and is `404` for
  anyone else. Where guests may not open the page (`visible_to`), ask with
  the session, as for the page: a browser's cookie goes along by itself, a
  native client sends its `Authorization` header. The answer is then
  `Cache-Control: private`. Every `404` of `getImage` is now `no-store`.

## 0.7.0 (31 December 2026)

- New: threads. A group's admins make channels (`listThreadChannels`,
  `createThreadChannel`), a message starts a thread in one
  (`createThreadMessage`), and every reply takes replies of its own
  (`createThreadReply`, `listThreadReplies`). An edit names the revision it
  was made from and keeps the one before (`updateThreadMessage`,
  `listThreadRevisions`). `followThread` and `followThreadChannel` say what
  to be told of, in the notifications `threads.reply` and
  `threads.started`. The new problem codes are `channel_archived`,
  `channel_limit`, `message_under_review` and `thread_too_deep`. How it
  works is in [threads.md](threads.md).
- Changed: the starting site's dashboard page (`/dashboard`) is for everyone
  signed in, not members alone. `resolvePage` at `/` answers it, rather than
  the guests' page, for an account whose email isn't confirmed yet, a profile
  waiting for approval, someone suspended and an account with no profile. A
  site that changed the page's audience keeps its own.
- New: `Me.rights`, a short name for what the account may do (its roles and
  permissions), and `rights` beside `protocol` in the first `sync` frame
  after a `hello`, and in a later one once it is another. Where it isn't
  what `getMe` answered, ask `getMe` again.
- Changed: someone suspended, unconfirmed or waiting for approval runs no
  group and no conversation while that lasts, whatever their role in it.
  `updateGroup`, `setMemberRole`, what
  answers requests, removes, bans and invites, a group's pictures and tabs,
  and in a conversation `updateConversation` with a `title`,
  `addConversationMembers`, `removeConversationMember` of another and
  `deleteMessage` of another's are `403` with the standing's code
  (`account_suspended`, `profile_pending`, `email_unverified`).
  `listGroupMembers` shows them the active members alone. `editMessage` of
  their own is refused as `sendMessage` is, and `openGroupConversation`
  and `openEventConversation` as `startConversation` is where there is no
  talk yet. An owner may still give the group away or delete it. `Group.viewer` and
  `Message.viewer` say so.
- Fixed: `decidePendingContent` with `reject` on an album rejects its photos
  and videos too, as rejecting it through a report does. They stayed in
  `listPendingContent`, where one could be approved by itself.
- New: a landing's intro (`IntroBlockData`) says which `picture` it has,
  `shapes` or `phone` (a phone with a sample feed, beside the words), and may
  have an `action`: a button with a `label` and an `href`, a path on the site
  or an http or https address. A translation may word the button too. An
  intro saved without them is answered with `shapes` and no button.
- New: a deleted item or comment is erased with its files once the site has
  kept it for `social.deleted_items_days`, a setting of 1 to 365 days, 30
  unless changed. Its files stop counting against the member's storage limit
  as soon as it is deleted.
- Changed: `config.changed` is also sent when an admin changes settings
  (`updateSettings`; not for a group saved as it was), turns a module on or off (`setModule`), changes what a
  role may do (`setGrant`, `resetGrant`) or stops the agents, not only when
  a revision, a type or an app pack is published. Its `data` is then empty:
  with no `revision` in it, ask for the configuration again.
- Fixed: a deleted profile's answers to events go with it, as its group
  memberships do, whether it was deleted alone or with its account:
  `Event.going_count` goes down and a full event has its place again. Those
  deleted before lose theirs with the upgrade.
- Fixed: text with a NUL character is `422 invalid_input` with the field code
  `invalid_characters`, where a route that didn't check for one itself was
  `500 internal`. `chatWithAgent` refuses one before it answers, and a link's
  preview shows a page's as U+FFFD.
- New: `ResolvedBlock.from_path`: whether a segment of the page's path is
  among the block's parameters, so that it is about what the address names. A
  person's, a group's or an item's own block that says so is what the page is
  about, and its `404` is the page's; one an admin set to a certain group
  beside it says nothing about the page.
- Fixed: a workflow whose job is out of attempts is `failed`, with the job's
  error in `error` and a `finished_at`, and another may start under its key.
  It stayed `running` for good. `retryJob` and `retryDeadJobs` on that job
  set the workflow going again from the step it had come to. While another
  workflow is active under its key, `retryJob` is `409 job_unique_key_taken`
  and `retryDeadJobs` counts the job in `skipped_conflict`.
  One that failed as its wait ran out keeps `wait_kind`, `wait_step` and
  `wake_at`, which say where it goes on; `listWorkflows` with `wait_kind`
  has only those that still wait.
- Changed: `forgetJob` on the queued job a workflow would go on with cancels
  the workflow, where it left it `running` or `waiting` with nothing to go
  on with.
- Fixed: `retryJob` on the queued job that wakes a waiting workflow keeps
  the job's time. The job ran at once, found nothing to do and was gone, and
  the workflow never woke.
- Changed: the server closes a connection that asks nothing: 30 seconds after
  it opens without the headers of a request, and 130 seconds after an answer
  without those of the next. A process that has 8,192 open closes one more
  unanswered. A request being answered, an upload, a download and an open
  WebSocket aren't concerned, and a site can set each of the three
  (`una.example.toml`, `[http]`). A client that keeps connections opens
  another when one was closed, as most libraries do.
- Changed: `inviteToGroup` has a limit, 100 new invitations an hour
  (`groups.invite`, which an admin can change for a role): past it `429
  rate_limited`, or `403 quota_used_up` where the limit is for good. Inviting
  someone invited already, or letting in someone who asked, costs no use of
  it. A role without `groups.invite` is refused by `inviteToGroup` and
  `createInviteLink`, and `Group.viewer.can_invite` says so.
- Changed: `createGroup` and `updateGroup` refuse a handle the site reserves
  (`admin`, `support`, ...) as `createProfile` does: `422 invalid_input` on
  `handle` with `reserved`. A group that has one keeps it.
- Fixed: a quota counts what was made. `createGroup`, `createProfile`,
  `createTypeItem`, `createPhotos`, `createVideo`, `createFiles`,
  `addToAlbum`, `report` and `reportSubject` refused for any reason
  (`handle_taken`, `invalid_input`, `already_reported`) cost no use of it,
  and a batch of uploads with more items than are left costs none, where it
  used up the rest. An answer that the quota is spent now comes after those.
- Fixed: `resolveReport` at the moment another moderator resolves another
  report of the same subject, or its author is erased, is `404`, as after
  it; it could be `500`.
- Fixed: `listOpenReports` no longer has reports of comments that went with their
  item, or with the comment they answered, when that was deleted for good.
- Fixed: an edit (`updatePost`, `updateEvent`, `updateDiscussion`,
  `updateFeedPost`, `updatePhoto`, `updateVideo`, `updateFileItem`,
  `updateTypeItem`, `editComment`) at the moment its item is deleted, hidden
  or published answers as after it. One of an item deleted is `404`; it could
  be `200`, and one naming a `status` brought the post or the event back. One
  that didn't see the item hidden leaves it hidden, and a post published as
  its time came can't go back to a draft (`409` `already_published`). What an
  edit doesn't name of the audience and `comments_enabled` stays as it is by
  then, not as the edit read it.
- Fixed: `updateDiscussion` and `updatePost` that name no category, or the one
  the item was in, at the moment it is moved to another leave it where it was
  moved; they moved it back, a discussion without the limit of the category it
  was taken out of. One whose category is deleted meanwhile is no longer `500`.
- Fixed: `deleteDiscussionCategory` with `move_to` at the moment one of its
  discussions is edited or deleted waits for it; either could be `500`.
- Fixed: `updateGroup` that makes a group closed or secret,
  `updateDiscussionCategory`, `deleteDiscussionCategory`, `updateAlbum`,
  `deleteAlbum`, `resolveReport` and `deleteRole`, at the moment something
  else changes many of the same items, wait for it; either could be `500`.
- Fixed: `deleteComment`, and `resolveReport` and `decidePendingContent` for a
  comment, at the moment another comment in its thread is deleted, its item or
  group is for good, its group is made closed or secret, or somebody who
  reacted to the thread is erased, wait for it and answer as after it; any
  could be `500`.
- Fixed: `editComment` at the moment the comment's group is made closed or
  secret waits for it, on a site with a CDN; either could be `500`.
- Fixed: `react`, `vote` and `favorite` on a comment that goes for good at
  that moment, with the last answer to a deleted one, are `404`, and
  `resolveDiscussion` with one as its answer is `422` `unknown_answer`, as
  after it; they could be `500`.
- Fixed: `updateDiscussion` that takes a discussion out of its category at the
  moment that is limited to some roles leaves it without a limit. It
  kept the category's, and stayed hidden from everybody else.
- Fixed: `inviteToGroup` at the moment somebody else invites or bans the same
  person, `joinGroup` twice at once, and two members who act on each other
  (`inviteToGroup`, `removeMember`, `banMember`, `setMemberRole`) answer one
  after the other; any could be `500`.
- Fixed: `createPost` and `updatePost` with a category deleted at that moment
  are `422` `unknown_category`, as after it; they could be `500`.
- Fixed: `updateAlbum` at the moment the album is deleted or taken down
  waits for it, and is `404` for one deleted; either could be `500`.
- Fixed: `deletePhoto`, `updatePhoto`, `deleteVideo`, `updateVideo`,
  `resolveReport` and `decidePendingContent` for one photo or video of an
  album, at the moment the whole album is deleted, approved or taken down,
  wait for it and answer as after it; either could be `500`.
- Fixed: `decidePendingContent` for an item another moderator decides about at
  the same moment is `409` `not_pending`, as after it. Two decisions at once
  both went through.
- Fixed: the document no longer gives `withdrawEventRsvp` a `404`, which it
  never answered, and `setBrandingImage` says that an image something else
  still shows doesn't expire.
- Added: `Order.failure` tells the buyer why an order `failed`
  (`checkout_not_opened`, `payment_failed`, `mismatch`, `paid_mismatch`), or
  why a `paid` one gave nothing (`undelivered`, `duplicate_subscription`);
  `null` for any other. It was only in `AdminOrder`. A member's export has it
  with their orders.
- New: the contact form. `sendContactMessage` (`POST /contact`), for guests
  too, takes a `name` (1 to 150 characters), an `email`, a `subject` (5 to
  250) and a `body` (10 to 5000) of plain text, and answers `202` with no
  body; the site is mailed, nobody else is. `422 invalid_input` names every
  wrong field (`invalid_length`, `invalid_characters`, `invalid_email`),
  `403 contact_closed` (a new code) says that the site has nobody to send
  it to, and `429 rate_limited` comes after five in an hour from one
  address or a hundred to the site. Its form is `contact.send`, on the new
  page `/contact`, which the footer and the visitors' menu lead to
  (`menu.contact`); the permission is `contact.send`, and the settings group
  `contact` has `email` and `reply_to`. A member's export gains
  `contact.json`. A guest's message sent again with the same
  `Idempotency-Key` is taken once and counted once.
- Changed: limits counted by address (`429 rate_limited` when signing in,
  registering, asking for an invitation and so on) count an IPv6 /64 as one
  address, as `http.max_in_flight_per_client` does. Before, one subscriber
  could take another address of theirs for another allowance.
- Changed: `deleteComment`, and a report resolved with `delete`, keep a
  comment that has replies as a placeholder (`Comment.deleted`, with no
  `body` and no `author`), as erasing its author does; before, its replies
  could no longer be read and were still counted. It counts as the comments
  shown do and goes with its last reply. A placeholder's `viewer.can_delete`
  is `false`, and deleting it again is `404`. It can't be reported (`404`),
  isn't a reply for a discussion's participants, unread count or answer, and
  a report on it shows it as `gone`.
- Fixed: `updatePost` with `publish_at` and no `status` gives a scheduled
  post its new time, checked as `createPost` checks it; it was ignored.
- Fixed: `updatePost` and `updateEvent` with a new `body_html` and no
  `summary` keep a summary the author wrote. One that was only the start of
  the old text is still made anew from the new one, as an empty `summary`
  is.
- Fixed: a `cover_media_id` that replaces a cover, or `null`, takes the old
  cover off the post or event; it stayed in `media`. One that `media_ids`
  of the same request names stays as an attachment.
- Changed: the cover of a post or an event is an image: `422 invalid_input`
  on `cover_media_id` with `not_an_image` for any other upload.
- Changed: an event's `timezone` is one of the tz database, under any of its
  names (`invalid_timezone` otherwise), and is answered as the database
  spells it. An event that has another from before keeps it until it is
  changed.
- Changed: a publish time that is missing or past is refused with the
  field's code `not_in_future`, where it was `invalid_schedule`, and an
  event's `online_url` that isn't `https://` with `https_required`, where it
  was `invalid_url`: those two are the agents' and say something else.
- Changed: `updatePhoto`, `updateVideo` and `updateFileItem` refuse an empty
  `title` (`invalid_length`), where they kept the old one and said nothing.
- Changed: `inviteToGroup` answers `409 already_member` (a new code) for
  someone who is in the group, where it was `204` and did nothing.
- New: tabs added to a profile's page. `createProfileTab`,
  `updateProfileTab`, `deleteProfileTab` and `orderProfileTabs`
  (`/profiles/{id}/tabs`) keep up to 10 tabs (`409 profile_tabs_full`) on a
  person's or an organization's page, by its account, and on a group's, by
  its admins, for everyone who sees the page. A tab has a name, the list it
  shows (`kind`: `discussions.list`, `posts.list` and so on) and what that
  list is asked for (`params`: `sort` and `category`, or an events list's
  `when`). `422 invalid_input` names `name`, `kind` (`not_a_list`), `params`
  (`not_in_list`) or `ids` (`not_every_tab`).
- New: `ResolvedPage.profile_tabs`, those tabs on a profile's or a group's
  page and its sections' addresses, `null` on any other page and where the
  profile doesn't let the viewer in. `/people/{id}/tabs/{tab}`,
  `/organizations/{id}/tabs/{tab}` and `/groups/{id}/tabs/{tab}` resolve to
  the same page with `shown`, the tab's id, and `list`, what it shows with
  its first page filled; a tab that isn't there is `404`.
- New: `setProfileAvatar`, `clearProfileAvatar`, `setProfileCover` and
  `clearProfileCover` take a group's id from its admins, with an upload of
  their own; before, a group was `404`. `Group` answers `avatar` and `cover`,
  and `cover_size`, the `width` and `height` the cover was uploaded with
  (`null` without one, and while there is no picture to show: a new upload is
  being processed, or couldn't be).
- Added: `avatar_media_id` and `cover_media_id` on `createGroup`
  (`NewGroup`), and media fields for them in the form `groups.new`: images
  the account uploaded, the new group's from the start. `422 invalid_input`
  names the field, with `unknown_media` or `not_an_image`; no group is made
  then.
- Changed: a deleted profile's `avatar` and `cover` become `null`, where it
  is still named (as the author of what it wrote), and `setProfileAvatar`,
  `clearProfileAvatar`, `setProfileCover` and `clearProfileCover` answer
  `404` for one, or for one whose account is deleted, to staff too.
- New: `/events/{id}/attendees` and `/events/{id}/comments` resolve to the
  event's page with `ResolvedPage.section` naming the part, as a profile's
  sections do.
- Changed: the starting site's pages of a person, an organization, a group
  and an event answer `design.width` as `wide`, where it was still the
  seeded `auto`.
- New: `getPaymentStanding` (`GET /payments/standing`): whether the site
  sells anything and the account has orders, the sellable roles the acting
  profile holds or bought and waits for, and for each price of
  `listRoleOffers` what buying it would do now (`Buying`: `starts_now`,
  `added`, `waits`, `replaces`, or refused as `held` or `subscribed`), from
  when, and the free days this buyer would get.
- Added: `past_due` on the roles of `getPaymentStanding` (`RoleStanding`):
  the subscription's last charge failed, and `until` is when the role is
  lost unless a try goes through. `renews` may be true at the same time, so
  say "renews" only when `past_due` is false.
- New: `getOrderTerm` (`GET /payments/orders/{id}/term`): the role's term one
  of the viewer's orders gave, from when, until when and whether it waits for
  another paid role to end. `null` when it gave none.
- Changed: `createRolePrice` refuses an amount that doesn't end in 0 in a
  currency of three decimals (`422 invalid_input` on `amount`): Stripe
  would refuse every checkout at it.
- Added: `buyer_name` and `buyer_handle` on `AdminOrder`, so that a list of
  orders says whose each is without asking for every profile. Both are
  `null` once the profile or its account is deleted; `account_id` and the
  order's `profile_id` stay.
- New: buyers are mailed receipts, refunds, reminders before a trial's end
  or a long period's renewal, failed charges, and the end of a subscription
  (`docs/payments.md`, "Mails"). The settings group `payments` has how many
  days before a charge they are reminded (`renewal_reminder_days`).
- New: the notification kinds `payments.charge_failed` and
  `payments.renewal_ahead` in `Notification`. They are the site's own:
  `actor` is `null` and `actors` is 1, so word them without a name. They are
  listed by `getNotificationSettings` and `listNotificationDefaults` only on
  a site with a payment provider.
- New (module API): `NotificationSpec::only_where`, for a kind only some
  sites send, by their configuration.
- New: a member's export has `payments.json`, their orders, subscriptions
  and refunds.
- Changed (module API): an email with `una_mail::SendEmail.account` goes to
  the address that account has confirmed when it is sent, not to the `to` it
  was queued with, and isn't sent to an account that is no longer active.
  Leave `account` out of one about an address itself.
- Added: refunds (`docs/payments.md`, "Refunds"). `refundPaymentOrder`
  gives back money for a paid order from Studio, all that is left or an
  `amount`; refunding all of it takes back what is left of the role's term
  and ends the order's subscription. `listPaymentOrders` and
  `getPaymentOrder` show Studio every order (`AdminOrder`) with its
  `refunds`, and members list their own with `listMyOrders`. An `Order`
  carries `refunded_amount`, `refunded_at` and `starts_at`. The webhook
  takes `refund.created`, `refund.updated` and `refund.failed`. New codes:
  `not_refundable`, `refunded`, `payment_unknown`.
- Added: one paid role at a time (`docs/payments.md`, "One paid role at a
  time"). A role bought while another paid role runs waits for its end;
  a price with `immediate` (`RolePrice`, `RoleOffer`, `createRolePrice`)
  replaces it now. A subscription bought while paid time runs is charged
  first, and starts, when that time ends (`Subscription.starts_at`).
  `resumeSubscription` answers `409 replaced` while a role bought since
  waits for the subscription's end.
- Changed: `createCheckout` answers `409 subscribed` for any price of a
  role the profile has a live subscription to, a one-off term too; before,
  only a second subscription was refused.
- New: `listPeople` and `listEvents` take `q` (2 to 200 characters, `422
  invalid_input` otherwise): people whose name holds the words or whose handle
  starts with them, featured or not, in the list's own order; events by the
  words other content is found by, upcoming or past. `events.list`,
  `groups.list` and `identity.people` are lists a page's `?q=` may search
  (`ResolvedBlock.searchable`), and a searchable list says which of its
  section's tabs hold it (`section_views`) whether or not the address may
  change it otherwise.
- Changed: what a site switches off in `ClientConfiguration.features` is
  refused by the server, with the new code `feature_off` (403), for everyone:
  comments (`createComment`, `editComment`), reactions (`react`, `vote`,
  `votePoll`, `reactToMessage`), uploads (`upload`) and reports
  (`report`, `reportSubject`). Reading, taking back one's own
  reaction, vote or comment, favorites and moderation go on. `Me.permissions`
  and the offered row actions leave out what is off, and `can_react`,
  `can_comment`, a comment's `can_edit`, a poll's `can_vote` and a form's
  `allowed` are `false` for it.
- Changed: `ClientFeatures.invite_only_signup` is whether an account needs an
  invitation (the `invites` settings' `invite_only`), and
  `member_agents_enabled` whether the agents module is on and agents aren't
  stopped. The settings group `feature_switches` no longer has either: `true`
  for one is `422` with the field's code `moved`.
- New: `HeaderBreadcrumb.icon`, the Lucide name of a place's icon in
  `ResolvedPage.up`: the one its page's header has, or its category's
  (`folder` for a discussions category with none set). `null` for a group, a
  post's category and in `ResolvedPageHeader.breadcrumbs`.
- Changed: `decideAgentApproval` runs an approved tool that uses the admin API
  with the permissions of whoever approved it, not the agent's, so
  `config_propose`, `type_publish` and `pack_install` work once approved. The
  viewer must also hold the permission the tool needs (`403
  permission_denied` otherwise, and the approval stays pending).
- New: `AgentApprovalStatus` `running`, from the decision until the tool's
  result is recorded; deciding again meanwhile is `409 approval_not_pending`.
- New: `AgentApprovalInfo.run_error`, why the run an approval belongs to
  failed or was stopped, `null` when it didn't.
- Fixed: a profile's `avatar` or `cover` became `null` when a message or an
  item that had the same upload attached was deleted, or was edited to no
  longer have it. It stays until the profile lets it go.
- Fixed: `deleteMedia` deleted an upload that was in use as an avatar, a
  cover, one of the site's images or a message's file. It is `404` until
  nothing uses it, as one attached to an item already was.
- Fixed: `listDiscussions` left out discussions pinned past the site's
  `max_pinned`. They keep their own place in the list now, and only those put
  first are left out further down.
- New: `listDiscussionCategories` and `listPostCategories`, and the blocks that
  show them, say how many items the viewer would find in each category:
  `count`, up to 99, those of its subcategories too, and `count_more` when
  there are more, or may be (show it with a plus, and nothing for 0). A list's tab, filters and
  words don't change them. Their schemas are `ListedDiscussionCategory` and
  `ListedPostCategory`; admins' changes still answer `DiscussionCategory` and
  `PostCategory`.
- New: lists searched in place. `listDiscussions`, `listPosts`, `listAlbums`
  and the photo, video and file lists take `q` (2 to 200 characters, `422
  invalid_input` otherwise; the last word matches as the start of one, one
  left out with `-` as a whole word), with their other filters and orders, and
  no discussion is pinned first. A resolved
  page's `?q=` reaches the lists that say so (`ResolvedBlock.searchable`, always
  sent); it is no param of a saved view or a tab.
- Changed: a resolved page's `discussions.list` beside its categories is
  titled by the category it shows (`ResolvedBlock.title`), or by `title_key`
  `web.discussions.all_categories` with none chosen. A title an admin gave the
  block stands until the address chooses a category.
- Changed: `updateGroup` takes `"handle": null` and takes the group's handle
  away; before, `null` left it as it was, the same as leaving `handle` out.
- New: `Navigation.add`, the menu of what the viewer can make (the
  settings group `navigation`'s `add_menu`, `add` by default, UNA's Plus
  menu), which the web app shows behind the sidebar's Create button. Empty
  for guests and when the menu it names is gone. The starting site's Update
  item in it now goes to `/feed#compose`, as `/` is no longer the feed.
- New: a section's tabs from its list. `createListTab`, `updateListTab` and
  `removeListTab` (`/admin/layout/tabs`, Studio's `studio.structure`) save
  what a list shows as a tab of its section for everyone (a copy of the
  page at `path` with the list's `params`, at the section's path and `slug`,
  after the submenu's other tabs; `409 uri_taken` when a page has that
  path), rename a tab or change what its list shows, and turn a tab's item
  off, keeping its page; a section's first tab isn't removed. `422
  invalid_input` names `path` (`no_list`, `no_tabs`, `first_tab`), `slug`,
  `name` (neither a name nor params to change) or `params`
  (`not_in_address`).
- New: saved views. `listSavedViews`, `createSavedView`, `updateSavedView`
  and `deleteSavedView` (`/me/saved-views`) keep a member's own views of a
  section's list: a name, the section page's `path` it was saved on and the
  `params` the list shows in it, a value (empty for none) for each param the
  page's list lets the address set (`ResolvedBlock.address`), checked when
  saved (`422 invalid_input`). A client opens one at the section's tab nearest
  to it, so an admin's change to a tab leaves it as saved. `submenu` names the
  tabs it shows among, read from the layout as it is now. A profile keeps at
  most 50 (`409 saved_views_full`). Clients hold them in the change stream as
  `saved_views`, named by the acting profile.
- New: `ResolvedBlock.preset`, what the block itself sets of the params in
  its `address` (the view its page is), and `ResolvedBlock.section_views`,
  each of the section's tabs whose page holds the same list, with its path
  and what it sets, so a client can tell a changed list from its view and
  show a change that makes it another tab's view as that tab. The
  discussions list's address may now set `filter` and `period` as well as
  `sort` and `category`, so `/discussions/unanswered?filter=` is All.
- New: a page's address can change a block's settings. A block saved with
  `url_overrides` (`BlockInput`) takes the values of `resolvePage`'s query
  string over its own for the settings its kind lets the address set (a
  list's order and category, not what makes a tab the tab it is: Unanswered's
  `filter`, Popular's `period`, Featured's `featured`), which become
  defaults, and an empty value removes one; values the path gives
  (`{"author": "{id}"}`) never change. Other blocks still only take values
  for settings they leave unset. `ResolvedBlock.address` names the settings
  the address sets on the block, so a client offers those as chips. The
  starting site's tabs of discussions, posts, photos, videos, files and
  albums have it on, so `/discussions/popular?sort=recent` reorders that
  tab's list.
- New: `ResolvedPage.up`, an item's way back: the places it is in, nearest
  last, each a `HeaderBreadcrumb`. A post is in its list's page and its
  category on that page (`/posts?category=7`), an item in a group is in the
  group; pages that show no item have none.
- New: `listPosts`, `listAlbums` and the photos, videos and files lists take
  `period` (`ListPeriod`) as discussions do, and `featured`, only items
  featured, in any order. The starting site's Popular tabs are the month's
  top, Featured posts are a filter, and the Updated tabs of photos, videos,
  files and albums left the menus (their pages stay); `/posts` and its tabs
  show the new `posts.categories` block beside the list.
- New: `ResolvedBlock.target`, for a block that filters a list (the
  discussions' and posts' categories): the page its links go to, the one it's on when
  that shows the list, else the list's own page (`/discussions`).
- New: `listDiscussions` and the `discussions.list` block take `period`
  (`ListPeriod`: `day`, `week`, `month`, `year`), discussions started
  within that long. The starting site's Popular tab is the most reacted to
  this month.

- Changed: `/` is a page per audience. `resolvePage` at `/` answers the
  page the settings group `navigation` names for the viewer's audience
  (`guest_home`, `/home` by default; `member_home`, `/dashboard` by
  default; a page's own address, checked against the pages there are,
  `unknown_page`), with that page's own `uri`. The page at each address is
  the same page however it is reached, so a member opening `/home` gets the
  landing. The starting site's feed home moved from `/` to `/feed`, with a
  Feed item after Home in the rail's and the phone bar's menus for members,
  and the new `/home` holds the landing. A signed-in viewer the members'
  page doesn't let in (no member role yet, before the email is confirmed)
  gets the guests' page at `/` rather than `404`.
- New: the `layout.intro` block (`IntroBlockData`), a landing's title,
  slogan and illustration, plain text with `{site_title}` filled in, their
  `translations` by locale, and `signed_in`: a member is shown the way to
  their dashboard where a guest has the page's sign-in form.
- Changed: the splash is a stage before the home page. The settings group
  `splash` has `web` off by default (a site that had it on was turned off;
  its words went to the landing's intro) and `native` on; where it is on,
  `splash` is answered at `/` only, beside the sign-in form of the page `/`
  shows guests.
- New: the header's width. `getNavigation` answers `header_width`
  (`HeaderWidth`: `full` or `contained`, a 1280 px column in the middle),
  as the viewer's audience has it. The settings group `navigation` takes
  `member_header` (`full`) and `guest_header` (`contained`).
- New: the site's footer. `getNavigation` answers `footer`, the footer
  menu for the viewer (UNA's `sys_footer`: About, Terms, Privacy, the
  copyright line, the language and Powered by UNA), and `footer_style`
  (`FooterStyle`: `full`, `compact` or `none`), how much of it the
  viewer's audience sees. The settings group `navigation` takes
  `footer_menu` (`footer`), `member_footer` (`compact`) and
  `guest_footer` (`full`).
- New: the navigation per audience and screen size. `getNavigation` answers
  `arrangement` (`NavArrangement`): for the viewer's audience, whether the
  navigation is `vertical` (a sidebar; a drawer on phones) or `horizontal`
  (the top bar) on `desktop`, `tablet` and `phone`, and whether phones have
  the bar at the bottom (`phone_bar`). `layout` stays, as the viewer's
  desktop's. Guests' `rail` is now the guests' main menu, `visitor` by
  default (Home, About, as UNA's `sys_site_visitor`). The settings group
  `navigation` takes `guest_menu`, `member` and `guest`, and no longer
  `layout`, which is ignored when sent (a site that had `top` was moved to
  horizontal for both audiences).
- New: payments and paid member roles, first slice (docs/payments.md,
  PAY1). `listRoleOffers` (`GET /payments/role-prices`, guests too) lists
  the roles on sale with their prices (`amount` in the currency's minor
  unit, `currency` as ISO 4217, `period` or `null` for good);
  `createCheckout` (`POST /payments/checkout` with `kind: "roles.price"` and
  the price's `id`) answers a pending `Order` and the provider's `url` to
  send the buyer to; `getOrder` and `confirmOrder` (`POST
  /payments/orders/{id}/confirm`, called when the buyer comes back) answer
  the viewer's order, `404` for anyone else's. A paid order adds its term to
  the acting profile's hold on the role. Studio prices roles with
  `listRolePrices`, `createRolePrice`, `updateRolePrice` (switch on or off)
  and `deleteRolePrice` (`studio.configuration`). `receiveStripeEvent` is
  Stripe's webhook, signed with the `stripeSignature` scheme. New problem
  codes: `payments_off`, `payment_provider_unavailable`, `price_off`,
  `price_limit`, `price_ordered`, `role_held`, `role_not_for_sale`,
  `signature_invalid`.
- New: `Me.standing` (`AccountStanding`), always sent: what limits the
  account and what it may do about it, as codes. `state` is `unconfirmed`
  (the email isn't confirmed where the site asks for that), `pending` (the
  acting profile waits for approval), `suspended` (the account or the
  profile it acts as is), or `null` in good standing. `actions` lists
  `resend_verification` and `change_email` for `unconfirmed`, nothing
  otherwise; `email` is the address the link goes to (the one a waiting
  change asked for), for `unconfirmed` only; `until` is always `null` for
  now, as a suspension lasts until it is lifted.
- New: the WebSocket sends `{"type": "me", "data": ...}`, `getMe`'s answer
  without `csrf_token`, when what the account may do changes while it is
  connected: its email confirmed (in another tab or device), its or its
  profile's status, a role granted or taken. It comes at once, on every
  server holding one of its sockets, and what the socket holds is checked
  again. A change that leaves roles and standing as they were sends nothing.
- **Breaking (behaviour).** A permission refused to a limited account
  answers its standing's code rather than `403 permission_denied`:
  `email_unverified` while the email is unconfirmed, `profile_pending`
  (a new `ProblemCode`) while the profile waits for approval, and
  `account_suspended` while suspended. Other refusals still answer
  `permission_denied`. A client that only checked for `permission_denied`
  should treat these three as refusals too.
- Changed: a person's `gender` is no longer on the sign-up and new-profile
  forms by default (`field_defs.displays` is `edit` and `info`), as an
  account may be a business's; the birthday stays, for the age check. A
  site that had changed the field keeps its own displays, and an admin can
  put it back in Studio's Forms. Clients draw the forms from
  `GET /forms/{name}`, so nothing in them changes.
- New: views in the change stream (docs/sync-design.md, section 2,
  "Views"). A client may hold, in `POST /sync` and the WebSocket's `hello`
  and `hold`, three new types, each named by what it is about: `page` (an
  item's, a profile's or a group's layout page as `resolvePage` answers it
  for the web, by the item's or the profile's id), `messages` (a
  conversation's newest messages as `listMessages` answers them with
  `limit=30`, by the conversation's id, for its members) and `connections`
  (`getConnections`, by the profile's id). Each is answered again, whole,
  only when it is different, and is a tombstone once the endpoint refuses
  the viewer (`403`, `404`, `410`; for a page, also when its own item,
  profile or group block does). At most 64 views of a type in one request
  (`422 invalid_input`, `holds: too_many`). `Change` has `PageChange`,
  `MessagesChange` and `ConnectionsChange` members, and `x-una-sync-types`
  lists the three.
- New: `ResolvedPage.version`, a digest of the page as the viewer is
  answered it (signed file links' expiry and signature and view counts left
  out), which a client holds the page at as a `page`. Empty in
  `previewPage`'s answers.
- **Breaking (behaviour).** `Idempotency-Key` is kept per account for a
  week, not per session for a day. A write sent again with its key from any
  live session of the same account (one signed in since, or another device)
  within `http.idempotency_key_days` (7 by default, 7 to 365) gets the
  first answer back with `Idempotent-Replayed: true` and doesn't run again;
  until now a new sign-in, or a day, ran it again. Another account's same
  key is still a key of its own: it neither sees nor reuses the first
  account's answer. The key is bound to the profile the first request
  acted as: sent again acting as another profile of the account it answers
  `422 idempotency_key_other_profile` (a new `ProblemCode`), and the write
  isn't run; a switch (`setActiveProfile`) or the deletion of the profile
  acted as (`deleteProfile`) is kept as the profile the session acts as
  after it, so its own retry is answered. A record left pending by a server
  that died answers `409 idempotency_in_progress` until it is older than
  twice the request timeout (a minute at least, as before with the default
  timeout), then runs again. A client that makes a fresh random key for
  each write, as the web app and NEO do, sees no change. One that used a
  key again for another write in a later session, or a day later, now gets
  the first write's answer (the same body) or `422 idempotency_key_reused`
  (another) instead of the write running: make a key per write. An
  account's kept answers go when it is deleted.
- New: `DELETE /me/export` (`deleteMyExport`) deletes the account's
  copies of its data before their time, every ready or failed one with its
  archive, and the links given for them stop working (`204`; `404` with
  none kept, `409 export_in_progress` while one is built). It needs no
  recent confirmation. A copy deleted early still counts toward the day it
  was asked for: `requestExport` stays `429` and `next_request_at` keeps
  saying when. The archive holds more: `messages.json` has `received`,
  the messages others sent in the person's conversations as they saw them
  (only while they were a member, none at or before a clear, none in a
  group from a profile they block, a deleted one as its placeholder);
  `notifications.json` has `received`, the notifications they got with the
  item as the list shows it now (`item` null for one they may no longer
  see); and a new `agents.json` has their chats with the site's agents, as
  text. `getMyAgentThread` no longer shows what a tool answered in an
  OpenAI-shaped turn (`role: tool`) as part of the agent's message.
- New: "Download your data" (docs/web-member-settings.md, "S3 as
  built"). `POST /me/export` (`requestExport`) asks for an archive of what
  the site holds about the account, built in the background (`202
  DataExport`, `state: building`); it needs this session's recent
  confirmation (`403 confirmation_required`), and one a day: a request in
  the day after the last that didn't fail is `429` with `Retry-After`, one
  while another builds `409 export_in_progress` (a new `ProblemCode`).
  `GET /me/export` (`getMyExport`, marked `x-una-secret`) answers
  `MyExport`: the latest `export` (`building`, `ready` or `failed`, with
  `requested_at`, `ready_at`, `expires_at`, `size`) or `null`, and
  `next_request_at`. While it's ready, `download_url` is a link to `GET
  /me/export/download` (`downloadExport`) that works for ten minutes and
  only for the account's own sessions (`404` for any other, an expired
  link or an export past its days); ask `getMyExport` again for a new one.
  The archive is a zip: `manifest.json`, a JSON file per module
  (`account`, `audit`, `content`, `graph`, `groups`, `media`, `messages`,
  `notifications`, `posts`, `events`, `discussions`, `albums`,
  `file_items`), `people.json` and
  the account's uploads under `files/`. A mail says when it's ready.
- **Breaking (a security fix).** `deleteAccount` takes this session's
  recent confirmation (`confirmIdentity` in the last ten minutes, which
  asks for the authenticator's code when two-factor is on), and no
  password is needed with one. Without one, `current_password` still
  deletes an account that has a password and two-factor off; with
  two-factor on, or with none sent, the answer is `403
  confirmation_required`, where it was `401 invalid_credentials` for a
  missing password. A client confirms and sends the request again, as for
  admin changes. Allows: `deleteAccount`.

- `getMe`'s `profiles` are the account's people and organizations, the
  profiles a session may act as: a group the account created is no longer
  among them (`setActiveProfile` always refused it with `404`). A client
  that listed `profiles` to switch between, or counted them, needn't leave
  groups out itself.
- **Breaking (a security fix).** Turning two-factor on needs this
  session's recent confirmation: `startTotp` and `confirmTotp` answer `403
  confirmation_required` unless the session posted `confirmIdentity` in
  the last ten minutes, as Studio's changes and linking a provider do.
  Before, a session someone else held could put their own authenticator in
  front of the owner. A client confirms (`confirmIdentity`) and sends the
  write again, as it already does on the other routes that answer the
  code; one that sends the two-factor writes straight after signing in
  confirms first. `disableTotp` takes the recent confirmation in place of
  `password` (the code is still required), so a client that has just
  confirmed needn't ask for the password again (docs/web-member-settings.md,
  gap 2).
- **Breaking (behaviour).** `changeEmail` on an account whose address is
  confirmed no longer changes it at once: the new address waits
  (`AccountEmail.pending`) until the link mailed to it is opened
  (`verifyEmail`), which makes it the account's, confirmed; until then
  sign-in, mail and which provider links vouch for the address go on using
  the old one, which is mailed about the change when it's asked and again
  when it's made. `verifyEmail` answers `409 email_taken` when another
  account took the new address meanwhile. An unconfirmed address is still
  replaced at once. A client that showed the new address after a `204`
  reads `getEmail` instead (gap 6).
- New: `GET /feeds/composer` (`getComposer`) and the block kind
  `timeline.post`, the composer as a layout block of its own, as UNA's
  "post to timeline" block beside its timeline. It answers where a post
  written on the page goes (`Composer.context_id`: null for the acting
  profile's own timeline, a group's id for a group it may post into) and
  refuses everywhere else (`404` on another profile's page or a group the
  viewer can't see, `403 not_a_member`, `admins_only` or
  `permission_denied`, `401` for guests), so a client shows the block only
  where it answers. The starting site's home, person's, organization's and
  group's pages get one above their timeline (migration `20261125000100`,
  on pages still as seeded). A client that drew a composer above the feed
  itself may keep doing so and leave the block out, as NEO does; the web
  app draws the block instead (docs/web-member.md, "What the page draws
  first").
- New: `DELETE /me/email/pending` (`cancelEmailChange`) drops the change
  that waits, and its link stops working; asking `changeEmail` for the
  address in use does the same. `resendVerification` sends the link to the
  address a change waits for, while one does.
- New: `POST /me/2fa/recovery-codes` (`renewRecoveryCodes`) makes ten new
  recovery codes (`RecoveryCodes`, answered once) and the old ones stop
  working; it needs the recent confirmation and two-factor on (`409
  totp_not_enabled`), five an hour. `Account.recovery_codes_left` counts
  the unused ones, `null` without two-factor (gap 3).
- New: `POST /me/sessions/revoke-others` (`revokeOtherSessions`) signs out
  every session of the account but this one in one statement, with their
  push devices, open second steps, authorization codes and the mailed
  confirmations of other sessions; it answers how many
  (`RevokedSessions.revoked`). `SessionSummary.client` names the OAuth
  client a session is a token of, `null` for one signed in to directly.
  `Me.confirmed_until` says until when this session may make sensitive
  changes without confirming again, `null` when it may not (gap 4).
- New: the mail `sendConfirmationEmail` sends carries an eight-character
  code beside the link, and `confirmIdentity` takes it as `email_code`
  (case, spaces and dashes don't matter): only from the session that
  asked, within the 15 minutes, once, tried as `email_token` is and counted
  with the password's tries; five wrong codes spend it. A wrong, used,
  expired or another session's code answers `401 invalid_email_code`, a
  new `ProblemCode`, as does `totp_not_enabled`, which was answered before
  without being listed (gap 5).
- Changed: two-factor turned on and off, new recovery codes, a new or first
  password (from settings or a reset link), and a change of address are
  mailed to the account's address
  (the old one for an address), and recorded in the audit log about the
  account (`account.two_factor_on`, `account.two_factor_off`,
  `account.recovery_codes`, `account.password_change`,
  `account.email_change_request`, `account.email_change`,
  `account.email_change_cancel`, and `account.sessions_revoke` for signing
  out the others). The mails about how an account signs in link to the
  app's `/settings/security` (or `/settings/account` for its address).
- Changed: where the web app answers a settings address for members
  (`[web] member_routes`; by default only `/settings/notifications`, until
  stage 4k lists the rest and `/confirm`), a guest's `GET` of it is `302
  /sign-in?next=`; NEO's `/settings/password` and `/settings/sessions`
  are `301` to `/settings/security` and `/settings/delete` to
  `/settings/data` once the app answers those.

- New: `GET /me/mutes` (`listMutes`) and `GET /me/dismissed`
  (`listDismissed`) page the profiles the acting profile mutes and the
  people it hid from its People, newest first, as `listBlocks` pages its
  blocks (`Page_Connected`, `cursor` and `limit`; each `since` when);
  profiles that aren't active since are listed too, so they can be
  unmuted or brought back (docs/web-member-settings.md, gap 8).
- New: a default audience for new items, the acting profile's, one for
  every kind: `GET /me/content-defaults` (`getContentDefaults`) and `PUT`
  (`updateContentDefaults`), `ContentDefaults { audience }`, `public`
  until chosen. `context` and `selected` are refused (`422
  invalid_input`, `audience_not_allowed` on `audience`). Changed: the
  create routes of every kind (`createPost`, `createFeedPost`,
  `createDiscussion`, `createEvent`, `createAlbum`, `createPhotos`,
  `createVideo`, `createFiles`) take `audience` as optional and nullable, with
  no `default: public` in the document: absent or `null` outside a group
  is the author's default, which is `public` for a profile that never
  chose, so a client that left it out gets what it got; in a group the
  group decides from `public`, as before (gap 9).
- New: `DELETE /profiles/{id}` (`deleteProfile`) deletes one of the
  account's person or organization profiles at once, with no grace
  period: gone from `/me`, its page `404` for everyone, its owner too, no
  session acts as it (one that did acts as the account's person), its
  fields forgotten, its roles taken, its handle kept taken. It asks for a
  confirmation in the last ten minutes (`403 confirmation_required`) and
  answers `404` for a profile of another account, `409 last_profile` for
  the account's only profile (delete the account instead), `409
  owns_groups` while it owns groups (`detail` says how many) and `409
  last_admin`. In the background its ties go, the others' counts with
  them: follows both ways, friendships, friend requests, the mutes and
  blocks it made, its group memberships (the groups' member counts down,
  and their chats follow). With `delete_content=true`, what it wrote is
  erased too: its items with what hangs on them (others' comments on
  them, an event's chat, which goes first a batch at a time) and their
  uploads with their files, its comments (deleted, or placeholders while
  replies hang under them) and its messages (deleted messages); and what
  it marked: reactions, votes, poll votes, favorites, reactions to and
  saves of messages, with the counts they added to. Recorded in the audit
  log (`profile.delete`). New problem codes `last_profile` and
  `owns_groups` (gap 10).
- Changed (behaviour): deleting an account (`deleteAccount`) now drops
  its profiles' ties as `deleteProfile` does, where it kept them (a
  deleted account's follows went on counting in others' followers), and
  erases what they marked, with or without `delete_content`.
- New: `deleteAccount` takes `delete_content` (default `false`): what the
  account's profiles wrote is erased as `deleteProfile` erases it, also
  what profiles it deleted before wrote, starting at once; the request
  says plainly that deletion is at once and can't be undone (gap 12). The
  `identity.delete_account` form has the field (`delete_content`, a
  toggle, `form.identity.delete_account.delete_content`).
- New: `Comment.deleted`, `true` for a placeholder kept because replies
  hang under it, whose author's content was erased (left out for any
  other comment); its `body` is empty and its `author` null, and it can't
  be edited (`404`). It goes once nothing answers it any more: when its
  last reply is deleted, by its author, a moderator or an erasure.
- Changed: uploads attached to an item deleted for good (a group's
  content, an erased profile's items) expire at once and are deleted
  with their files by `media.prune_uploads`; they were kept.
- Changed: a profile its account deleted is no longer the account's own
  anywhere: `getProfile` answers its owner `404` as everyone else, and
  `updateProfile` and `setActiveProfile` refuse it. Profiles that were
  deleted before an account's deletion stay `deleted` rather than
  `suspended`.

- New: `listConversations` takes `filter=mentions`, the viewer's
  conversations with unread messages that mention them (`mentions` above
  0), in the inbox's order and pages, with `q` as the other filters take it
  (docs/web-member-messenger.md, gap 7).
- New: `GET /search/people` (`searchPeople`) finds people and
  organizations by name or handle a page at a time (`Page_ProfileRow`,
  `cursor` and `limit` as every list takes them): whom `GET
  /search/profiles` finds, in its order (the profile whose handle is the
  words first, then by how alike the name is), with no cap of 20. It takes
  `q` and `where` as `searchProfiles` does, answers the same refusals, and
  each row carries the `profile_row` menu's `actions`. `searchProfiles` is
  unchanged but for the next line (docs/web-member-search.md).
- Fixed: `searchProfiles` put profiles without a handle (an organization
  made without one) before the profile whose handle is the words; they
  are ranked by their name now, as the rest are.
- Changed: the web app's search page (`/search`, any query) is answered
  with `X-Robots-Tag: noindex`: a site's search results aren't pages for
  search engines to keep.
- New: reports of everything people write that isn't a mark: people and
  organizations, groups and messages besides items and comments
  (docs/api-shared.md, "Reports"). `POST /reports` (`reportSubject`,
  `NewReport`: `subject_type`, `subject_id`, `reason`, `note`) reports a
  subject of a type: `content` (an item or a comment, as `report` does),
  `profile` (an active person or organization), `group` (as the reporter's
  own membership shows it: a secret group only by its members and
  invitees) or `message` (by a current member of its conversation), or a
  type a module adds. Once per profile per subject (`409
  already_reported`); one the reporter's audience doesn't show them is
  `404`, except what only their own block hides; their own is `422
  own_content` (`subject_id`) and an unknown type `422 unknown`
  (`subject_type`), under `errors`. `report` is unchanged and is the
  same report as `reportSubject` with `content`. `listOpenReports` lists
  every type, or one (`subject_type`), and each `OpenReport` has its
  `subject_type`, what the moderator is shown of it (`subject`,
  `ReportSubject`: `kind`, `author`, `title`, `text`, `path`, `gone`,
  `sealed_by`), the `reporter` and the `actions` `resolveReport` may take
  (`dismiss`, and `reject` and `delete` for an item or a comment, `delete`
  for a group or a message; `dismiss` alone for a person or for a subject
  gone since). `target_kind` is a profile's kind (`person`,
  `organization`), `group` or `message` for the new types. A message's
  words are sent only to a moderator with an open elevation of
  `messages.moderate`, recorded (`elevation.read`, `via: reports`) for each
  member of its conversation; without one `text` is null and `sealed_by`
  is `messages.moderate`. What a subject's audience keeps from the
  moderator (a private item or the item a comment is on, a profile's
  `about` shown only to some, a secret group) is shown and recorded
  (`report.read`, `via: reports`). `resolveReport` refuses an action the
  subject's type doesn't take, or anything but `dismiss` for a subject
  gone, with `422 not_available` (`action`); deleting a group deletes it
  as its owner's delete does, and a message leaves a tombstone. Its audit
  rows carry the subject's `type`.
- Changed: a profile's page is named by its type, and each section of it
  by a path: a person's `/people/{id}`, an organization's
  `/organizations/{id}`, a group's `/groups/{id}` as before, and
  `/people/{id}/about` (`content`, `followers`, `following`,
  `friends`) in place of `?section=` (docs/web-member-profiles.md, "Types
  of profile and their addresses"). The addresses una-rs writes are these:
  `DashboardTile.path` of the Followers and Friends tiles
  (`/people/{id}/followers`, `/people/{id}/friends`; the profile's page
  before), a push's `path` and an email's link to a person, the sitemap and
  the guests' pages. `/profiles/{id}` (and a section under it, and
  `?section=` on a profile's page) answers a `301` to the page of the
  profile's type, so clients that follow the paths they are given, or keep
  writing the old ones, work as before. Not breaking: no field, route or
  type changed, only the values of paths.
- New: `ResolvedPage.section`. `GET /layout/resolve` (`resolvePage`)
  answers a section of a profile's page that has no page of its own
  (`/people/12/followers`) as the profile's page, `uri` its pattern
  (`/people/{id}`), with `section` naming it (`followers`); null on every
  other page. It answers the old `/profiles/{id}` as the page of the
  profile's type (`uri` `/people/{id}`, `/organizations/{id}` or
  `/groups/{id}`), so a client asking for it gets the page it did before.
  The starting site's profile page is now `/people/{id}`, and
  organizations have their own, `/organizations/{id}` (title key
  `page.organization`), a copy of it Studio composes apart.

- New: row actions, the buttons beside each row of a list, which a site
  composes in Studio's navigation builder (docs/web-frame.md, "Row
  actions"). Each row of `listPeople`, `searchProfiles` (both now
  `ProfileRow`: the `Profile` and `actions`), `listFollowers`,
  `listFollowing`, `listFriends` (`Connected.actions`), the active
  members of `listGroupMembers` (`Member.actions`) and `listGroups`
  (`Group.actions`) carries `actions`: what its row menu (`profile_row`
  or `group_row`) offers the viewer on it, in the menu's order, each a
  `RowAction` with the `action` (`graph.follow`, `graph.friend`,
  `identity.dismiss`, `groups.join`), its `state` (`follow` or
  `following`; `add`, `requested`, `accept` or `friends`; `dismiss`;
  `join`, `ask`, `requested` or `accept`), the catalog's words for it
  (`label_key`, and `named_key` with `{name}`), an `icon` and, for a
  toggle, `pressed`. Absent for guests, for one's own account's profiles
  and when the menu offers nothing on the row. Signed-in pages cost one
  query more for each module whose actions the menu holds.
- New: `dismissProfile` and `undismissProfile` (`POST`/`DELETE
  /profiles/{id}/dismiss`): hide a person from the acting profile's
  People and bring them back; `422 own_profile` for a profile of one's
  own account. While `profile_row` holds `identity.dismiss`,
  `listPeople` leaves out the people the acting profile dismissed.
- New: menus have a `kind` (`MenuKind`: `links` or `actions`) and a
  `subject` (`profile`, `group`, null for links) in `listMenus` and
  `putMenu`'s answer, and `Target` has a `row_action` member
  (`TargetRowAction`, `{ "type": "row_action", "action": … }`), the only
  item an action menu holds. `putMenu` makes `profile_row` and
  `group_row` action menus whatever it is sent, and refuses
  (`422`, at the item's `target`) an action not declared for the menu's
  subject (`unknown_action`), one given twice (`duplicate_action`), an
  item that isn't an action (`invalid_target`) and sub-items
  (`too_deep`); a menu of links refuses `row_action` items. New:
  `listRowActions` (`GET /admin/layout/row-actions`), the declared
  actions and the menus lists use, for Studio. `GET
  /layout/menus/{name}` leaves `row_action` items out, and the
  `navigation` settings refuse an action menu for a slot
  (`unknown_menu`).
- New, for the web app's messenger (docs/web-member-messenger.md, "What
  the API lacks", 1 to 5): `GET /conversations/direct/{profile_id}`
  (`findDirectConversation`) answers the direct conversation the viewer
  has with a profile, hidden or not, without making one (`404` when there
  is none). `GET /conversations/{id}/members`
  (`listConversationMembers`) pages a conversation's current members
  (`ConversationMember`: `profile`, `role`, `moderator`, `joined_at`), the
  first to join first, for its members alone (`404` otherwise).
  `ConversationViewer` gains `can_send` and `send_refusal`
  (`ConversationSendRefusal`: `admins_only`, `blocked`,
  `contact_restricted`, the code `sendMessage` would answer; `null` when
  the viewer may write), and `Conversation` gains
  `other_read_message_id`, the other member's read marker in a direct
  conversation (`null` in groups and talks). Both are in the
  conversation's `version`: a read in a direct conversation, a block
  either way, and a change of a group's post policy or of its members'
  roles reach those holding the conversation through the stream. The
  messages notifications (email and push) lead to `/messages/{id}` and
  `/messages` instead of `/messenger/inbox/{id}` and `/messenger`. The
  layout keeps `/messages` for the app (`RESERVED_PATHS`), a menu item
  leading to `/messages` or under it carries the `messages` badge as one
  leading to `/messenger` does, and the seeded `main` and `application`
  menus gain Messages (`menu.messages`) after Home for members. Where the
  web app answers `/messages` for members, a guest asking for an address
  under it is sent to `/sign-in?next=` (`302`), and `/messenger…` moves to
  its `/messages` address (`301`).
- New: `Notification.item` (`NotificationItem`), in `listNotifications`
  and in the change stream's `notification` changes: what a notification
  is about, as its reader may see it when it is read: the item's `id`,
  content `kind`, `path` (its page, `/posts/12`; null for a kind with no
  page), `title` (its title or the start of its text; null when it has
  neither), `comment_id` (the comment written, replied, reacted to or
  mentioned in) and `comment_parent_id` (the comment that one answers).
  For a reaction to a comment or a mention in one, the item is the one the
  comment is on. Null when the notification is about no item, or about
  one the reader may no longer see (deleted, its audience narrowed, its
  author blocked either way), whose title is then not sent.
  (docs/web-member-notifications.md, "Server: what a notification is
  about".)
- New: a signed-in account links a sign-in provider to itself and
  removes a link (docs/sign-in-providers.md, O4).
  `startExternalSignIn` takes `purpose: link` (new in the request's
  `purpose`), from a session that confirmed in the last ten minutes
  (`403 confirmation_required`), and `completeExternalSignIn` then
  answers `status: linked` with the link as `identity` (a new member of
  `ExternalResult`); only the session that started finishes it (`401
  external_state_invalid` otherwise), and it starts or changes no
  session. New in `ProblemCode`: `external_identity_taken` (409, the
  provider's person is linked to another account),
  `external_provider_linked` (409, the account has a link to that
  provider already; also from `startExternalSignIn`) and
  `last_sign_in_method` (409). `GET /me/external-identities`
  (`listExternalIdentities`) lists the account's links
  (`ExternalIdentityLink`: `provider`, `name`, `kind`, `offered`,
  `email`, `email_verified`, `vouches`, `can_remove`, `created_at`,
  `last_used_at`), one per provider at most, and `DELETE
  /me/external-identities/{provider}` (`removeExternalIdentity`) removes
  one from a session confirmed in the last ten minutes: `409
  last_sign_in_method` while nothing else would sign the account in (a
  password where passwords sign in, or a link to another provider the
  site offers). Removing a link ends the account's other sessions. The
  account's address is mailed when a way in is added or removed, and an
  account makes five links from its settings in an hour and removes five
  (`429 rate_limited` past them). A link whose session ended while the
  provider answered is `401 external_state_invalid`.
- New: `GET /admin/accounts/{id}/external-identities`
  (`listAccountExternalIdentities`) and `DELETE
  /admin/accounts/{id}/external-identities/{provider}`
  (`removeAccountExternalIdentity`), both for `studio.users`: the staff
  see which providers an account is linked to (`provider`, `name`,
  `kind`, `offered`, `vouches`; not the address the provider gave, nor
  when the link was made or used) and remove a link, the last way in too,
  with a recent confirmation. Every session of the account ends, its address is
  mailed, and the audit log gets `external_identity.remove`.
- Changed: signing in or confirming through a provider that verified the
  account's very address (and whose word on it the site takes) marks the
  address verified, as signing up through it does. A link by a verified
  email at sign-in is refused (`409 external_link_required`) for an
  account that has a link to that provider already, and mails the
  address when it is made.
- New: `getNavigation` (`GET /layout/navigation`, guests too) answers the
  frame's navigation for the viewer in one request: `layout` (`rail` or
  `top`), `bar_items`, and the `rail`, `bar` and `account` menus as
  `getMenu` answers each. Which menus they are is the new settings group
  `navigation` (`rail_menu` `main`, `bar_menu` `application`,
  `account_menu` `account`, `bar_items` 4, `layout` `rail`), which
  `studio.structure` changes as well as `studio.configuration`:
  `listSettings` and `updateSettings` name it in `x-una-permission`. A
  `bar_menu` that is missing, or has no item a phone shows the viewer (not
  hidden on phones, leading to a page, another site or an action that
  opens one), answers the rail's menu as `bar`, its `name` saying so.
  `updateSettings` refuses a menu name the group is given anew that no
  menu has (`422 invalid_input`, `unknown_menu` under `errors`); a name
  kept from before isn't checked. A new menu `application`,
  seeded as UNA's `sys_application` (Home and About), fills the bar by
  default.
- New: every menu link (`getMenu`, `getNavigation`, menu blocks of
  `resolvePage`) has `count`: where a client reads the number to show on
  it, null for most. `{"source": "badge", "badge": "notifications"}` on
  `/notifications` and `"messages"` on `/messenger` (the sync stream's
  `badges`); `{"source": "studio_notices", "fields": [...]}` on the
  `studio` action (the fields of `getStudioNotices` to add up).
- New: `listGroups` takes `q`, 2 to 200 characters (`422 invalid_input`
  with `invalid_length` under `errors` otherwise): only groups whose name
  holds it or whose handle starts with it. Secret groups are never listed.

- New: a group's `viewer` (`ViewerMembership`, in `getGroup`,
  `listMyGroups`, `createGroup`, `updateGroup` and `transferGroup`) says
  what the acting profile's role allows beside `can_post` and
  `can_edit`: `can_moderate` (answer requests to join, list who asked,
  was invited or is banned, remove and ban members below its role, make
  invite links: moderators and above), `can_invite` (any member of an
  open group, moderators and above of any other) and `can_delete`
  (delete the group and give it away: its owner). Staff's powers over
  a group they don't run (`groups.manage_any`) aren't in it.

- New: elevations (docs/access-model.md, A5). `POST /me/elevations`
  (`openElevation`) opens a sensitive permission the viewer holds on the
  session for `elevation.minutes` (15), with `reason` (10 to 500
  characters) and, where the site lists reasons, `reason_choice`; it needs
  a recent `POST /me/confirm` (`403 confirmation_required`), refuses a
  permission not held (`403 permission_denied`) and one that isn't
  sensitive (`422`, `not_sensitive`). `GET /me/elevations`
  (`listElevations`) answers the open ones, the sensitive permissions the
  viewer may open and the site's reasons; `DELETE /me/elevations/{id}`
  (`closeElevation`) ends one. `listPermissions` marks each permission
  `sensitive`.
- Changed: sensitive permissions have no holders by default, `admin`
  included: `messages.moderate`, `fields.view_hidden`, `content.view_picks`
  and the new `content.view_private`. A holder reaches what they open only
  under an open elevation, by id, and each read is in the audit log. Staff
  reading a conversation they aren't in (`listMessages`, `getMessage`),
  hidden profile field values (`getProfileInfo`), whom a `selected` item
  is shown to, or an item whose audience leaves them out now get `404`
  without one. `content.view_any` is gone: `content.view_unpublished`
  opens waiting, rejected and scheduled items by id (moderators and admins
  by default), and lists, feeds and search show staff only what their
  audience shows them. A moderator (`social.moderate`) opens an item with
  an open report, or one a reported comment is on, by id, audited. The
  settings groups `audit` and `elevation` are new, and owners' only.
- New: `listAudit` filters on the server: `action` (one, or a family before
  the first dot), `actor`, `subject_account` or `subject_item` (not both,
  `422` `one_subject`) and `since`/`until` (`422` `invalid_range`), on the
  same keyset. Each `AuditEntry` also answers `profile_id`,
  `subject_account_id`, `subject_profile_id`, `subject_item_id` and
  `elevation_id`. The log records moderation decisions
  (`moderation.approve`, `moderation.reject`, `moderation.report_*`),
  staff edits and deletes of others' items (`moderation.edit`,
  `moderation.delete`), elevations (`elevation.open`, `elevation.close`)
  and reads under them (`elevation.read`), and reads of reported items
  (`report.read`).
- Changed: what an elevation or report access opens is read, never
  joined. `createComment` (and replies), `react`, `vote`, `favorite`,
  `recordView`, `report`, `votePoll`, `repost`, answering an event and
  `subscribeToDiscussion` answer `404` for an item the viewer's own
  audience doesn't show them, staff included.
- Changed: a profile's `visible_to` and blocks bind staff: holders of
  `identity.profiles.edit_any` get a restricted profile, `403
  profile_restricted` for its connections and zero counts, unless they
  have the new sensitive `identity.profiles.view_restricted` open (each
  read audited). `getConnections`' `can_contact` is unchanged for them.
  The profile edit form fills in values hidden by their fields' audiences
  only under an open elevation of `fields.view_hidden`.
- Changed: `setGrant` of a sensitive permission with `"allowed": true`,
  and `createRole` with a `copy_from` that holds one, are owners' only
  (`403 owners_only`); a sensitive permission isn't given to `guest`,
  `account`, `unconfirmed`, `pending`, `suspended` or `member` (`422`,
  `sensitive_role`). `role.create` entries name `sensitive_copied`.
- New: problem code `staff_self_membership` (`403`): staff acting as a
  group's owner can't invite or approve themselves (or another profile of
  their account), nor join by an invite link they made. Staff actions in
  groups are in the audit log (`group.*`), and so are discussions' staff
  locks, pins and resolutions (`moderation.lock`, `.unlock`, `.pin`,
  `.unpin`, `.resolve`, `.unresolve`), waiting items a moderator's
  `listPendingContent` showed past their audience (`moderation.read`) and
  each `listAudit` page asked with a subject (`audit.read`, which that
  page also answers).
- New: `AdminAccount.email_shown`. `listAccounts` masks other accounts'
  addresses (`b***@e***.com`) unless the viewer has the new sensitive
  `identity.accounts.view_email` open, each account on the page recorded
  (`elevation.read`); the viewer's own address and one searched for by
  address are shown whole. `email` stays a string.
- New: `listAccounts` takes `id`, one account by its id (the other filters
  ignored), as a client reloads a card it shows. A search by address that
  finds another account is recorded about it (`account.lookup`, `by:
  email`).
- Changed: `grantRole` of a role that holds a sensitive permission is
  owners' only (`403 owners_only`), and `role.grant` entries name the
  sensitive permissions it reaches (`sensitive`). `joinGroup` answers
  `403 staff_self_membership` to staff using a link any profile of their
  account made, or joining an open group they opened as staff; other
  joins by holders of `groups.manage_any` are recorded (`group.join`).

- New: clearing a conversation for oneself (messenger MS4).
  `clearConversation` (`POST /conversations/{id}/clear`) starts the
  viewer's history after the conversation's newest message, which they've
  then read, and answers the conversation; the other members keep theirs.
  `listMessages`, `searchMessages`, `getMessage`, `listSavedMessages`,
  `filter=saved`, reactions, saves and edits of a cleared message answer as
  if it weren't there (`404` by id), and a reply to one shows no words of
  it. Clearing again before anything new changes nothing. The viewer's
  other devices get `messages.cleared` (`conversation_id`, `message_id`)
  and the change stream sends the conversation, whose
  `viewer.cleared_message_id` is new. What the viewer saved of the cleared
  history leaves their saved messages.
- New: mentions in messages. `@handle` in a message's text mentions a
  current member its author may mention (not themself, nobody either
  blocks), resolved when it is sent or edited: `Message.mentions` lists
  them (`profile_id`, `text`, what follows the `@`), for a client to link,
  and `Conversation.mentions` counts the viewer's unread messages that
  mention them. The words, and search, are as written. A mentioned member
  is notified by the new kind `messages.mention` (`MentionNote`:
  `conversation_id`, `message_id`; email and push, not shown in the app,
  sent when the conversation is muted too, ended by reading past it), and
  isn't sent `messages.message` for that message. A mention counts only at
  the start of a word (`a@bob.org` is none).
- New: talks of groups and events. `openGroupConversation` (`PUT
  /groups/{id}/conversation`) and `openEventConversation` (`PUT
  /events/{id}/conversation`) start a group's or an event's talk, with all
  who belong (`201`), or answer it (`200`), putting a member who had left
  it back; `404` for whoever isn't an active member of the group, nor the
  event's organizer or someone who answered it. `Conversation.context`
  (`kind` `group` or `event`, `id`) says whose talk it is; `null` for a
  conversation of its own. Its members follow the group or the event, at
  once for reads and writes: who leaves, is removed or banned, or takes
  back an answer is out. Nobody adds, removes or renames them
  (`409 context_conversation`, a new code); a member may leave
  (`hideConversation`) and come back by opening it again; a group's or an
  event's membership events don't bring them back, but leaving the group
  or event and joining again does. In a group whose posts are its admins',
  only its owner and admins write or edit (`403 admins_only`); the group's
  owner, admins and moderators delete the messages of those its roles put
  below them, and the event's organizer anyone's (`viewer.can_delete`). A
  talk has at most `messages.max_talk_members` members (a new setting,
  default 500): opening one of a group or event with more, or a full one,
  is `409 talk_too_large`, a new code. Saved messages, saved conversations
  and the unread count leave a talk out as soon as the viewer leaves the
  group or event. Deleting the group or the event deletes its talk,
  however it is deleted (a report resolved by deleting the event too).
- New: `messages.saved` (`conversation_id`, `message_id`, `saved`) goes to
  the viewer's own devices when `saveMessage` or `unsaveMessage` changes
  something.

- New: member roles held by profiles (docs/access-model.md, A4).
  `grantRole` takes an optional `profile` in its body and `revokeRole` a
  `profile` query parameter: one of the account's person or organization
  profiles, which holds the role while it acts and on no other profile of
  the account (`404 profile` for another account's profile or a group).
  Without it `grantRole` gives the role to the account itself, which holds
  it whichever profile it acts as, and `revokeRole` takes it from the
  account and every profile of it, which is what both did before. The new
  `revokeRole` query parameter `account_only` takes only the account's own
  grant (`422 invalid_input` with `profile`). Taking a role that isn't
  held still succeeds and changes nothing. `listAccounts` answers each account's `profiles`
  (person and organization, with `kind`, `status` and their own `roles`);
  its `roles` are the account's own, and `role` lists the accounts holding
  it either way. `listRoles` counts an account once among `holders`,
  however it holds the role.
- Changed: an account's roles in `getMe` (and every check) are its active
  profile's and its own, so they change with `setActiveProfile`. Roles an
  account held before are on each of its person and organization profiles
  now, except `admin`, which stays the account's (docs/upgrade.md). An
  account acting as no profile holds the new derived role `account` (UNA's
  level 2) in place of `member`: it may make a profile
  (`identity.profiles.create`) and see what everyone sees, and nothing that
  needs a profile. `account` can't be given (`role_not_assignable`) or
  picked for an item (`role_not_selectable`).
- **Breaking.** The writes whose body or answer carries a secret no longer
  document `Idempotency-Key`, since una-rs records nothing of them: a
  client may still send the header, which is ignored, but a resend after a
  dropped connection runs the write again instead of replaying its first
  answer (below). Allows: `POST /api/v1/me/confirm`,
  `POST /api/v1/me/password`, `POST /api/v1/me/email`,
  `POST /api/v1/me/2fa/totp`, `POST /api/v1/me/2fa/totp/confirm`,
  `POST /api/v1/me/2fa/totp/disable`, `POST /api/v1/admin/agents/providers`,
  `PATCH /api/v1/admin/agents/providers/{id}`,
  `POST /api/v1/admin/agents/{id}/webhook-key`,
  `POST /api/v1/groups/{id}/invite-links` (its answer is the link's token,
  shown once). `deleteAccount` isn't listed: it never documented the header.
- New: operations whose request body or answer carries a secret say so
  as `x-una-secret: true`: `confirmIdentity`, `changePassword`,
  `changeEmail`, `deleteAccount`, `startTotp`, `confirmTotp`,
  `disableTotp`, `createAgentProvider`, `updateAgentProvider`,
  `issueAgentWebhookKey` and `createInviteLink`. una-rs records nothing of them under
  `Idempotency-Key` (no fingerprint of the body, no answer), so each runs
  every time it is sent, key or not; a client shouldn't resend one by
  itself.
- Changed: a write refused `403 confirmation_required` or `403
  two_factor_required` is no longer kept under its `Idempotency-Key`: sent
  again with the same key once the session confirmed (or the account turned
  two-factor on), it runs instead of replaying the refusal.
- Changed: `listSettings` and `updateSettings` answer each group's
  `schema` self-contained: the types it refers to (`SpamAction`,
  `LabelStyle`, `OAuthClient`, `ProviderSwitches`, `SplashText`) are in its
  `$defs` and referred to as `#/$defs/<name>`, where they pointed into the
  API document's components, which lack some of them.
- New: catalog words (`GET /i18n/{locale}`, English and Russian) for every
  settings group (`settings.<group>`, `settings.<group>.about`), its fields
  (`form.<group>.<field>`, `.help`, and a choice's `.<value>`), Studio's
  parts (`permission.studio.*`, `.about`), the problems
  `confirmation_required`, `two_factor_required`, `last_admin`,
  `origin_not_allowed`, `overloaded`, `timeout`, `idempotency_in_progress`,
  `idempotency_key_reused`, `malformed_json`, `invalid_body`,
  `payload_too_large`, `contended` and `ids_unavailable`, and the field
  codes settings answer with (`out_of_range`, `invalid`, `required`,
  `too_long`, `too_many`, `duplicate`, `invalid_email`, `invalid_uri`,
  `unserved_locale`), all as `problem.<code>`.
- New: Studio roles (docs/access-model.md). `listStudioRoles`,
  `createStudioRole`, `updateStudioRole`, `deleteStudioRole` and
  `listStudioPermissions` manage them, and `grantStudioRole` and
  `revokeStudioRole` give and take them on an account, behind
  `studio.roles`; `owner` is given and taken only by another owner
  (`403 owners_only`), never from the site's last owner (`409
  last_owner`), and with `studio.owner_changes_need_passkey` on not at all
  through the API (`403 passkey_required`). `listAccounts` answers each
  account's `studio_roles` and takes `studio_role` to list one role's
  holders. `getMe` answers `studio_roles` and lists the Studio permissions
  they hold (`studio.*`) in `permissions`; `getMyPermission` answers them
  too.
- Changed: Studio is opened by Studio roles, not by the member role
  `admin`, and `admin.manage` is gone. Every admin operation names what
  opens it in the document as `x-una-permission`: a Studio permission,
  `studio` for any, or a member permission (a module's categories,
  `admin.assign_roles`). An account without it gets `403
  permission_denied`, as before. Accounts that held `admin` hold `owner`,
  so nothing changes for them. `deleteAccount` refuses the site's last
  owner (`409 last_owner`).
- Changed: `admin`'s member permissions can be overridden and its storage
  limits set like any role's; `setGrant` refuses a Studio permission (`403
  studio_permission`), and `updateStudioRole` changing `owner`'s (`403
  owner_holds_everything`). `admin_holds_everything` is no longer sent.
- Changed: the settings group `admin` (`require_two_factor`) is `studio`,
  with `owner_changes_need_passkey` beside it, and `updateSettings`
  changes it for owners only (`403 owners_only`); `listSettings` lists it
  to owners only.
- Changed: `listSettings` and `updateSettings` open to
  `studio.appearance`, `studio.content` and `studio.extensions` as well as
  `studio.configuration`: each part lists and changes the groups of its
  apps (the designer's, content modules', timeline's and invitations'),
  and `studio.appearance` changes `site` when nothing but its
  `default_locale` changes (`403 permission_denied` otherwise).
  `updateSettings` answers `404` for a group that doesn't exist. The
  posts' and discussions' category routes open to `studio.content` as well
  as to their member permission. `getLauncher`, `getStudioNotices`,
  `bookmarkApp` and `unbookmarkApp` open to `admin.assign_roles` too.
- Changed: `listInviteRequests` and `decideInviteRequest` open to
  `studio.extensions` as well as to `invites.manage`, and name both in
  `x-una-permission`. Through `studio.extensions` they ask what Studio
  asks: two-factor where the site wants it (`403 two_factor_required`)
  and, to decide, a recent confirmation (`403 confirmation_required`).
  The `queue.invites` topic opens to the same two.
- Changed: `grantStudioRole` refuses an owner changing their own `owner`
  role (`403 owners_only`), an end date for an owner unless another owner
  holds the role with none (`409 last_owner`), and a suspended or deleted
  account (`409 account_not_active`, a new `ProblemCode`). An owner given
  an end date, or an earlier one, is announced to every owner. Only owners
  change `owner`'s wording or place through `updateStudioRole` (`403
  owners_only`).

- Changed: no role skips a permission check. `admin` holds every declared
  permission by default, and each power staff had by role name is a
  permission held by default by the same roles (`content.view_any`,
  `content.reveal_anonymous`, `content.view_picks`,
  `social.view_hidden_results`, `social.skip_spam_check`,
  `identity.profiles.view_inactive`, `graph.block_exempt`,
  `agents.chat_any`), so a site's overrides narrow or widen them. The
  content view permissions granted to `guest` reach guests.
  `graph.block_exempt` counts the roles a target's standing gives it
  (`member`) as well as those granted to its account. `deletePoll` on
  another's poll asks `social.moderate`, and a feed post's
  `viewer.can_delete` asks `timeline.moderate`: a role a site granted
  either to now deletes polls or sees the delete answer. `updateRole`
  refuses storage limits for `admin` (`403 admin_holds_everything`), as
  `setGrant` refuses overrides for it.
- New: discovery (`getDiscovery`) says how people sign in, in `sign_in`
  (`SignIn`): `password`, whether email and password sign in;
  `registration`, whether a visitor may sign up with them (the site's
  `allow_registration` and `password` both on); and `providers`
  (`SignInProvider`: `id`, `kind` of `SignInProviderKind`, `name`,
  `ios_client_id`, `android_client_id`), always empty until provider
  sign-in ships. A site may turn passwords off (the `sign_in` settings,
  `SignInSettings`): `login`, `register`, `forgotPassword` and
  `resetPassword` then answer `403 password_sign_in_off`, a new code in
  `ProblemCode`, and so does `verifyTwoFactor` for a challenge a password
  sign-in got before; sessions already open go on. Each documents the
  response. `updateSettings` refuses `sign_in` with `password: false`
  while no other way in is offered, which until provider sign-in ships is
  always (`422`, field `password`, `no_other_way_in`). `GET
  /admin/sign-in/providers` (`listSignInProviders`) lists the providers
  `una.toml` configures, whether each is switched on and whether the
  server has reached it (`SignInProviderState`), never a secret.
- New: signing in and up through a provider (docs/sign-in-providers.md).
  Discovery's `sign_in.providers` now lists the providers offered (not
  Apple's yet). `POST /auth/external/{provider}/start`
  (`startExternalSignIn`, `ExternalStartRequest`) answers the provider's
  page to send the person to and a `flow` secret the client keeps
  (`ExternalStart`); the provider sends them back to
  `{origin}/auth/callback/{provider}` on the web app's (or `return_to`'s
  trusted) origin, and the client posts the `code` and `state` it got with
  its `flow` to `POST /auth/external/{provider}/callback`
  (`completeExternalSignIn`). The answer is `ExternalResult`, by `status`:
  `signed_in` (`session`, `new_account`), `two_factor_required` (the
  challenge goes to `verifyTwoFactor`, which passwords being off doesn't
  refuse for it), `signup_required` (`token`, `suggested`,
  `email_required`: fill in the form `identity.external_signup` and post
  it to `POST /auth/external/complete`, `completeExternalSignup`,
  `ExternalSignupRequest`) or `confirmed` (`until`). New codes in
  `ProblemCode`: `provider_unknown` (404), `provider_disabled` (403),
  `provider_unavailable` (503), `external_state_invalid` and
  `external_token_invalid` (401: start again), `external_link_required`
  (409: an account has the email; sign in to it, or have a link mailed to
  reset its password or recover it),
  `external_identity_mismatch` (409), `external_signup_off` (403) and
  `signup_token_invalid` (401); a sign-up there may also answer
  `registration_closed`, `account_suspended` or a sign-up check's code.
  Accounts made this way have no password: `Account.has_password` says
  so, and `current_password` (`changeEmail`, `changePassword`,
  `deleteAccount`) and `password` (`confirmIdentity`, `disableTotp`) are
  no longer required. An account without one confirms with its provider
  (`startExternalSignIn` with `purpose: confirm`, its code there when
  two-factor is on, and a token whose `auth_time` is after the start);
  without that in the last ten minutes those operations answer `403
  confirmation_required`, and `confirmIdentity` answers the window a
  provider's confirmation opened. `verifyTwoFactor` answers `403
  provider_disabled` for a sign-in through a provider switched off since,
  and `409 contended` when the person it links by email was linked
  elsewhere meanwhile. `resetPassword` also drops the account's links to
  providers that never vouched for its address. `updateSettings` lets
  Studio turn passwords off once a provider is offered and the admin's
  own account is linked to one of those offered. The form
  `identity.external_signup` carries the site's sign-up fields
  (`fields.<name>`) and the sign-up agreement, as `identity.register`
  does.
- Changed: where passwords are off, `forgotPassword` no longer answers
  `403 password_sign_in_off`: it mails a link to recover the account
  (`{app}/recover-account?token=`), and `resetPassword` with that token
  and no `password` (now optional in `ResetPasswordRequest`; where
  passwords are on it is still required, `422`) recovers it: the address
  is confirmed, the links that never vouched for it, every session and any
  password go, and the holder is signed in: `200` with a `LoginResult`
  (`client`, new in `ResetPasswordRequest`, picks a web or an app
  session), or `two_factor_required` when the account keeps a second
  factor, finished at `verifyTwoFactor` with passwords off. Only an active
  account is recovered (`403 account_suspended` or `account_not_active`).
  Given a password there, it answers `403 password_sign_in_off`. A reset
  link now confirms the address it was mailed to. The account's
  authenticator and recovery codes go when the reset drops a link that
  never vouched for the address, or when the account has no password and
  the link is what confirms its address, and a mail then says so.
- Changed: where passwords are off, an account linked to a provider the
  site still offers that vouches for its address gets no recovery link:
  `forgotPassword` still answers `202` and mails the provider's name to
  sign in through, and `resetPassword` refuses a link mailed before with
  `403 sign_in_with_provider`, new in `ProblemCode`.
- Changed: `resetPassword` and `changePassword` retire the account's open
  two-factor challenges and mailed confirmations (`verifyTwoFactor` then
  answers `401 invalid_token`). `verifyTwoFactor` also answers `401
  invalid_token` for a sign-in through a provider whose link the account
  no longer has, and `403 account_suspended` or `account_not_active` for
  an account suspended or deleted since the challenge.
- New: an account without a password may confirm by mail. `POST
  /me/confirm/email` (`sendConfirmationEmail`) mails a link
  (`{app}/confirm?token=`) to the account's verified address; the session
  that asked posts the token to `confirmIdentity` as `email_token` (new
  in `ConfirmRequest`), with `code` when two-factor is on, within 15
  minutes. New codes in `ProblemCode`: `email_unverified` (403, the
  address isn't confirmed) and `confirm_with_password` (409, the account
  has a password). A token another session posts, used, expired or for an
  address the account no longer has is `401 invalid_token`.
- New: reactions on private messages. `PUT /messages/{id}/reactions/{emoji}`
  (`reactToMessage`) reacts with one of the site's emoji, percent-encoded in
  the path; `DELETE` the same path (`unreactToMessage`) takes it back. Each
  emoji counts once per member: doing either again changes nothing, and
  both answer `204`. An emoji the site doesn't offer is refused (`422`,
  field `emoji`, code `not_allowed`); one it no longer offers can still be
  taken back. A variation selector (U+FE0F) doesn't tell two emoji apart:
  either spelling reacts or takes back the same reaction, a member never
  holds both, and `MessageReaction.emoji` is spelled as the site's list
  spells it now. `GET /messages/reactions` (`listMessageReactions`) lists the site's emoji
  in the order to offer them (the setting `messages.reactions`, 1 to 20).
  Who may react is who may write: a member who left, someone who isn't a
  member, staff too, and a deleted message answer `404`, and so does, in a
  group, a message by a profile the viewer blocks; a direct conversation
  across a block answers `403 blocked` or `403 contact_restricted`, as
  `sendMessage` does. Taking a reaction back asks only that the viewer is
  a current member and the message isn't deleted: a block doesn't stop
  it. Reacting has its own permission, `messages.react`, 600 an hour
  (`429`); a `PUT` of a reaction the viewer already has spends nothing,
  and taking back isn't counted. `Message` has
  `reactions` (`MessageReaction`: `emoji`, `count`, `mine`), the first used
  first, always sent, empty for a deleted message; in a group, reactions of
  profiles the viewer blocks aren't counted. A deleted message loses its
  reactions. The socket sends `messages.reacted` (`conversation_id`,
  `message_id`) to the members who see the message, never to those who
  block its author or the one who reacted.
- New: finding messages. `GET /conversations/{id}/messages/search`
  (`searchMessages`, a `Page<Message>`, newest first) finds a
  conversation's messages with every word of `q` (2 to 100 characters,
  each word's ending open: `meet` finds `meeting`, but for a word of one
  character, which finds only itself; of more than ten words the ten
  longest; `422 invalid_length` otherwise, and `422 invalid` for a control
  character), for its current members only: staff who aren't members get
  `404`, as do a member who left and a conversation that is gone. In a
  group a member doesn't find what profiles it blocks wrote; a direct
  conversation is searched across a block, as it is read. Deleted messages
  have no words. `listConversations` takes `q` (1 to 100 characters, `422
  invalid_length` over, `422 invalid` with a control character): only
  conversations whose title, or the name or handle of another current
  member, has those characters, in any case.
- New: opening history at a message. `listMessages` takes `from` (a
  message id) and `order` (`older`, the default, or `newer`): `older`
  starts with `from` and goes back, newest first; `newer` starts after it
  and goes forward, oldest first, and its `next_cursor` goes on upward, so
  the two pages meet without repeating `from`. A cursor goes the way its
  page went. `GET /messages/{id}` (`getMessage`) answers one message as
  `listMessages` does, for a current member who sees it (`404` for a
  non-member, staff too, a member who left, a deleted message
  and, in a group, one by a profile the viewer blocks), so a client
  refreshes a message after `messages.updated` or `messages.reacted`.
- New: saved messages. `PUT /messages/{id}/save` (`saveMessage`) and
  `DELETE` the same path (`unsaveMessage`) save a message for the viewer
  and take it back, both `204` and idempotent, with the `404`s of
  `getMessage` (taking back asks only for current membership and a
  message not deleted). `GET /me/saved-messages` (`listSavedMessages`, a
  `Page<Message>`, the latest saved first, `conversation_id` for one
  conversation's) lists them from the conversations the viewer is a
  current member of, hidden ones too: a group they left shows none until
  they're back, a deleted message leaves the list, and in a group one by a
  profile the viewer blocks isn't listed. `MessageViewer.saved` says whether the
  viewer saved a message, and `listConversations` takes `filter=saved`
  for the conversations holding the viewer's saved messages, which lists
  hidden ones too.

- Changed: a site that has a permanent administrator (an active account
  holding `admin` with no end date) keeps one. `grantRole` giving the last
  one's `admin` an end date and `revokeRole` taking it away, by another
  admin too, answer `409 last_admin`; both document the response. `POST
  /me/delete` (`deleteAccount`) goes on refusing the site's last
  administrator, and now also refuses its last permanent one while every
  other administrator's role has an end date, with the same code.
  `updateRole` refuses to switch `admin` off (`422 role_required`).
- New: items for people their author picks (UNA's "Specific friends" and
  "Specific membership levels"; `docs/api-shared.md`, "Selected
  audiences"). `Audience` has the value `selected`. Every write that
  takes an `audience` (`createPost`, `updatePost`, `createDiscussion`,
  `updateDiscussion`, `createEvent`, `updateEvent`, `createPhotos`,
  `createVideo`, `createFiles`, `updatePhoto`, `updateVideo`,
  `updateFileItem`, `createAlbum`, `updateAlbum`, `createFeedPost`) takes
  `selected_profiles` (the author's friends) and `selected_roles`
  (optional; an edit that leaves them out keeps the picks). With
  `selected` at least one is needed (`422 selected_empty`) and at most
  `social.max_selected` together (`422 too_many`); a role must exist
  (`422 unknown_role`) and not be one the platform gives by standing,
  `guest`, `member`, `unconfirmed`, `pending` or `suspended` (`422
  role_not_selectable`); picks with another audience are
  refused (`422 not_selected`); a profile newly picked that isn't the
  author's friend is refused with `403 selected_not_friend`, a new code
  in `ProblemCode`. A picked profile sees the item while it is the
  author's friend, a holder of a picked role without being one; in a
  group, only its members among them. Answers carry `selected`
  (`SelectedAudience`: `profiles`, `roles`), always sent, `null` for
  anyone but the author and staff; feed items (`Item.selected`) too. `GET
  /content/audience-roles` (`listAudienceRoles`) lists the roles an author
  may pick. A friend picked by a later edit gets the item in their home
  feed. A role an admin deletes is taken out of the items that pick it. A change of picks reaches held copies: one a viewer may no
  longer see comes back `gone`.
- **Breaking for generated clients.** `Audience`, which answers carry,
  has a new value, `selected`; generated Swift and Kotlin clients fail to
  decode an unknown one (`api-versioning.md`). Allows: `Audience.selected`.

- New: blocks between members are complete (`docs/api-shared.md`,
  "Blocks"). `GET /me/blocks` lists the acting profile's blocks, newest
  first (`Page<Connected>`). `POST /profiles/{id}/block` refuses a
  profile of the viewer's own account (`422 own_profile`), a moderator's
  or an admin's (`403 staff_profile`) and more than `graph.max_blocks`
  for the account (`409 block_limit`), new codes in `ProblemCode`. Across
  a block, either way, `GET /profiles/{id}` and `/by-handle/{handle}`
  answer the restricted copy, `/connections` counts 0 and the lists of
  connections `403 profile_restricted`, whatever the profile's
  `visible_to`. The one blocked is no longer told `403 blocked`:
  following, befriending, muting or inviting to a group the profile that
  blocks it answers `404`, and starting a conversation with it, adding
  it to one or writing in their direct conversation `403
  contact_restricted`. The one who blocks gets `403 blocked` as before.
  Group members, event attendees and anyone's followers, following and
  friends leave out profiles across a block, but for moderators. In a
  group conversation the one who blocks doesn't see the other's
  messages, nor hints of them; their direct conversation is hidden from
  it. A block deletes the blocker's notifications of the blocked's doing
  alone (`notifications_read` follows), withdraws group invitations and
  friend requests between the two, and has both profiles' connections
  check what they hold, so held activities of the other come back
  `gone`. The one who blocks may still report what the other wrote.

- New: `Discussion.media`, always sent: the files attached to a
  discussion, in order, each a `Media` as on posts. Only
  `GET /discussions/{id}` and the other single-discussion answers fill
  it; in lists it is empty. Discussions started through the API have
  none yet (`POST /discussions` takes no uploads): the list holds what
  `una import` brought of a UNA discussion's cover, photos, videos and
  files.
- New: a Russian catalog ships with the server, beside the English one:
  every built-in key has a Russian message, with the plural forms
  Russian has. A site is offered it, not given it: Russian is *offered
  until the site takes it*, and it takes it by switching it on,
  changing its name or direction, switching it off, or making it the
  default language. `GET /admin/i18n/languages` always lists `ru`
  (`builtin: true`, `translated` equal to `total`); until the site takes
  it, with `enabled: false` and `taken: false`, after the site's own
  languages. `PATCH /admin/i18n/languages/ru` with `enabled: true`
  serves it. Until it is served `GET /i18n` doesn't list it, `GET
  /i18n/ru` is `404`, `PATCH /me` refuses it (`locale_not_served`) and
  nobody is written to in it. `POST /admin/i18n/languages` with
  `locale: "ru"` answers `409 language_exists`, and `DELETE
  /admin/i18n/languages/ru` `409 language_builtin`: it is switched off
  instead.
- New: `AdminLanguage.taken`, always sent: whether the site has taken
  the language up (it serves it, or its row says something of it).
  `false` only for a built-in language the site is offered and hasn't
  touched. *Switched off* means a row that says off (`taken: true`,
  `enabled: false`): a decision, which neither the default language nor
  an import undoes.
- Changed: `PUT /admin/i18n/languages/order` places the languages the
  site has taken up. A built-in language it hasn't taken may be named
  in `locales`, anywhere, or left out: it gets no place and no row, and
  stays listed after the others. `PATCH /admin/i18n/languages/{locale}`
  with `position` alone doesn't take such a language either.
- Changed: `PUT /admin/settings/site` and `default_locale`.
  - Left out, it stays as it is stored; it was reset to `en`. Saving
    the site's name no longer changes the site's language.
  - Given, it is a language whose row is switched on, English without
    a row, or a built-in language the site hasn't taken, which this
    takes: the language is switched on in the same write and stays on
    when the default moves elsewhere.
  - A language that is switched off is refused with
    `locale_not_served`, English too. English switched off was
    accepted where it was the only language the site could fall back
    to.
- Changed: the admin's field and list editors (`AdminFields.locales`,
  `AdminLists.locales`, and the `labels` and `help` they take) are in the
  languages the site has taken up: the ones it serves and the ones
  switched off. A built-in language the site hasn't taken isn't among
  them (`unserved_locale`). To label fields in Russian before anyone is
  served it, take it switched off (`PATCH /admin/i18n/languages/ru` with
  `enabled: false`), label them, then switch it on. Its catalog can be
  reworded at any time (`PUT /admin/i18n/ru/{key}`).
- Changed: which catalogs a site serves. 0.6.0 served every language a
  compiled-in module shipped a catalog for; the platform shipped
  English alone, so this showed only on a site built with modules of
  its own ([modules-outside-the-tree.md](modules-outside-the-tree.md)).
  From this release English is served, and a catalog in another
  language is offered, as Russian is: until an admin switches the
  language on or makes it the default, `GET /i18n/{locale}` for it is
  `404` and accounts in it are worded in the site's default language
  ([upgrade.md](upgrade.md), "From 0.6: catalogs in other languages").
- Changed: the email that tells an account of a role with an end date is
  worded by its own messages, `admin.email.role_granted_until.subject`
  and `.body`, which take `{role}`, `{site}` and `{date}`;
  `admin.email.role_granted.body` no longer takes `{until}`, which was
  an English clause joined on. A site's own wording of that message that
  names `{until}` is listed as stale (`GET /admin/i18n/keys`).

- New: plural forms in messages. A message chooses words by a number
  with `{name, plural, one {# item} other {# items}}`: selectors `=N`
  and `zero`, `one`, `two`, `few`, `many`, `other` (required), `#` for
  the number and `##` for a literal `#` in a branch. The branch is `=N`,
  else the CLDR cardinal category of the number in the language the
  message is written in, else `other`. `MessageCatalog` (`GET
  /i18n/{locale}`) gains `plurals`, always sent: for each message with a
  plural that the language borrows from another (its base language, or
  English), that language's tag, so a client chooses by `plurals[key] ??
  locale`. A client that fills arguments in itself and doesn't read
  plurals shows one as written, as it shows any `{…}` it has no value
  for. The English messages with a count now have one (`{count} new
  notifications on {site}` reads "1 new notification"). `PUT
  /admin/i18n/{locale}/{key}` and `PUT
  /admin/i18n/languages/{locale}/import` refuse a malformed plural with
  the field error `invalid_plural`, whose `message` says what is wrong;
  a plural's argument and those in its branches count as the message's
  arguments (`unknown_argument`, `MessageKey.arguments`). `AdminLanguage`
  (`GET /admin/i18n/languages`, and the answers that add or change a
  language) gains `plural_forms`: the forms a plural in that language is
  written with by the server's rules, `["one", "few", "many", "other"]`
  for Russian. The grammar is under "The message format" in
  [api-shared.md](api-shared.md). A server now refuses to start with a
  built-in catalog whose message doesn't read by that grammar, or whose
  plural lacks a form its language uses: a site's own modules are held
  to it too ([modules-outside-the-tree.md](modules-outside-the-tree.md),
  "A module crate").
- New: languages. `GET /i18n` (`listLanguages`, guests too) answers the
  languages a site serves, the default first and never empty: `{ default,
  languages: [{ locale, title, direction }] }`, `direction` being `ltr`
  or `rtl`. `MessageCatalog` (`GET /i18n/{locale}`) gains `direction`. A
  site knows the locales built into the server and those its admins add,
  and serves the ones not switched off, so `GET /i18n/{locale}` now
  answers for an added language and `404` for one switched off, and the
  `switch_language` menu item's `locales` follow. See "Languages and
  message catalogs" in [api-shared.md](api-shared.md).
- Changed: `GET /i18n/{locale}` answers `locale` as the served language
  the request was answered in, not as the tag asked for: `ru-RU` and
  `en_GB` answer `"ru"` and `"en"` unless the site has those regions as
  languages of their own. A malformed tag is `404`. A catalog no longer
  carries stored messages nothing looks up (a key no catalog defines
  that is neither under `custom.` nor a module's label).
- New: a member's language. `PATCH /me` takes `locale` (optional): a
  language the site serves, or a region of one, stored as the served
  language (`de-AT` as `de`); `422 locale_not_served` otherwise.
- Changed: `Account.locale` (`GET /me`, `PATCH /me`) is the served
  language the member is worded in, not the stored tag as it is: the tag
  itself, else its base language (`en-US` as `en`, as accounts
  registered before this hold), else the site's default, as when the
  site switched the member's language off or removed it. The stored
  choice is kept. Emails and pushes are worded by the same rule, a push
  device's `locale` included, so nobody is written to in a language the
  site doesn't serve.
- Changed: `POST /auth/register` stores a `locale` the site doesn't
  serve as the site's default language instead of as sent, and a region
  of a served language as that language; a malformed one is still `422
  invalid_locale`. Without `locale` the account gets the site's default,
  which is always a language it serves (`site.default_locale`, else
  `en`, else the first one served).
- New for admins: `GET` and `POST /admin/i18n/languages`, `PATCH` and
  `DELETE /admin/i18n/languages/{locale}` list, add (optionally switched
  off, `enabled: false`, to word it first), change (title, direction,
  position, enabled) and delete languages, with how many of the built-in
  keys each words. `409 language_exists`, `language_is_default` (the
  default language, and so the last one served, can't be switched off or
  deleted), `language_builtin` (a built-in language is switched off, not
  deleted) and `language_limit` (a site adds at most 50; renaming,
  moving or switching off a built-in language doesn't count). Deleting a
  language deletes every message stored for it and for its regions that
  aren't languages themselves. A title has no control or format
  characters. `PUT /admin/i18n/languages/order` (`orderLanguages`) takes
  `{ locales }`, every language once, and sets their order in one
  request: `422` with `duplicate`, `unserved_locale` or `invalid_locale`
  under `locales.<n>`, or `incomplete` under `locales`, otherwise.
- New for admins: `GET /admin/i18n/keys` lists every message key for one
  language (`locale`: exactly one of the site's, served or not) with its
  `module`, `arguments`, the `english` message, the language's own
  `builtin` one and the site's `message`; `q` searches keys and text,
  `module` narrows (`GET /admin/i18n/modules` lists them with counts),
  `state` is `all`, `missing`, `overridden` or `orphaned`. `stale` flags
  a stored message that names an argument its key doesn't take.
  `orphaned` flags, and `state=orphaned` lists (for every locale when
  `locale` is left out), stored messages nothing answers with: a key that
  is neither built in, nor under `custom.`, nor a module's label, or a
  locale that isn't one of the site's languages. `GET
  /admin/i18n/languages/{locale}/export` answers a language's messages
  as a flat object (`?missing=true`: the keys it lacks, with the text to
  translate), and `PUT /admin/i18n/languages/{locale}/import` stores such
  an object, all or nothing, at most 5000 entries (`too_many_entries`).
  The server that takes a change to the wording or the languages answers
  with it from its next request on.
- Changed for admins: `PUT /admin/i18n/{locale}/{key}` and `PUT
  /admin/i18n/languages/{locale}/import` take any of the site's
  languages, served or not, and only those: a region of one that isn't a language itself
  (`en-GB` beside `en`) is now refused with `unserved_locale`, where it
  was stored before. Rows stored for such tags stay readable in `GET
  /admin/i18n` and are orphans. A message with a control character other
  than a line break or a tab is refused (`invalid_characters`). `PUT
  /admin/i18n/{locale}/{key}` answers `204` and stores nothing when the
  message is the locale's built-in one, removing the site's wording of
  the key if there was one.
- Changed for admins: `PUT /admin/i18n/{locale}/{key}` also takes keys
  under `custom.`, which no catalog defines: a site's own titles and
  labels, without arguments, at most 2000 per locale (`invalid_key`,
  `too_many` under `errors`). `DELETE /admin/i18n/{locale}/{key}` now
  answers `422` with `unknown_key` for a label a module words through
  its own API in one of the site's languages (a profile field's, which
  `/admin/fields` owns) instead of deleting it; it still deletes
  everything else, orphans included. `DELETE /admin/i18n/{locale}?key=`
  (`deleteMessageOverrideByKey`) is the same with the key in the query,
  for the keys `.` and `..`, which a URL's path can't carry. `/admin/fields` takes labels in any
  of the site's languages, served or not, and lists those as `locales`.
  `PUT /admin/settings/site` refuses a `default_locale` the site doesn't
  serve (`422`, `locale_not_served` under `errors`) and stores it in
  lower case.
- New: profile privacy. A person or an organization has `visible_to` and
  `contactable_by`, each `public` (the default), `members`, `followers`,
  `friends` or `private`: `PATCH /profiles/{id}` and `POST /profiles`
  take both, optional, and the forms `identity.profile` and
  `identity.new_profile` offer them as selects (`form.identity.visible_to`,
  `form.identity.contactable_by` and their choices in the catalog).
  `Profile` gains `visible_to` and `restricted`: `restricted` copies
  come without `about` and `cover`. Every embedded profile that isn't
  public is `restricted`, for every viewer. `GET /profiles/{id}` and `GET
  /profiles/by-handle/{handle}` still answer `200`: in full to a viewer
  `visible_to` reaches (the owner and staff who may edit any profile
  always), `restricted` to anyone else. `GET
  /profiles/{id}/connections` gains `can_contact`. `GET
  /profiles/{id}/editable` answers `EditableProfile`: `Profile` and
  `contactable_by`, which no other read tells. See "Profile privacy" in
  [api-shared.md](api-shared.md).
- Changed: a profile that isn't public is closed to viewers its
  `visible_to` doesn't reach. `GET /profiles/{id}/info`, `GET
  /profiles/{id}/timeline`, `GET /profiles/{id}/followers`, `GET
  /profiles/{id}/following` and `GET /profiles/{id}/friends` answer them
  the new `403 profile_restricted` (guests too, never `401`); `GET
  /profiles/{id}/connections` answers its counts as 0; `GET /people` and
  `GET /search/profiles` leave out, for guests, every profile that isn't
  public, and for anyone signed in the private ones that aren't theirs,
  and a `where` condition matches only profiles open to the public, or to
  members once signed in; `GET /layout/resolve` leaves out a block that
  answers `profile_restricted` instead of carrying its error, and
  answers such a profile's own page (the profile its path names) with
  its `identity.profile` block alone; pages kept for guests are dropped
  when a profile's `visible_to` changes. Profiles are `public`
  until their owner says otherwise (or `una import` brings UNA's
  `allow_view_to`), so nothing changes for a site until then.
- Changed: `POST /conversations` and `POST /conversations/{id}/members`
  answer the new `403 contact_restricted` when a profile named doesn't
  take a conversation from the viewer (`contactable_by`). A direct
  conversation that already exists is answered as before, and sending is
  untouched.
- New: email and push notifications of new private messages, the
  `messages.message` kind. It goes out by email and push only, on by
  default: `GET /me/notification-settings` offers it with its `email` and
  `push` channels, a push's `data.kind` names it, and it is never listed
  by `GET /notifications` nor counted in `GET
  /notifications/unread-count`, so it is no member of the `Notification`
  union. A recipient has one per conversation while something in it is
  unseen, worded when it's sent from the newest message they haven't
  seen; the same message is never announced twice on a channel. Reading
  the conversation to its end (`POST /conversations/{id}/read`) or
  writing in it ends it, and what waited isn't sent. Its pushes wait the
  new `messages.push_delay_seconds` setting (10, 0 to 300; 0 at once)
  from the first message of a burst; after a push no other goes out
  about the conversation for `messages.push_quiet_seconds` (300, 0 to
  86400), and after an email none for `messages.email_quiet_seconds`
  (3600, 0 to 86400), unless what was announced has been seen. Emails and
  pushes link to `/messenger/inbox/{conversation_id}` (the push's
  `data.path`); an email of several conversations leads to `/messenger`.
- Changed: the `badge` of every push is the account's unread
  notifications plus its conversations with unread messages (it was the
  notifications alone).
- Changed: a notification email is worded when it's sent, not when it's
  queued: what was deleted or edited in between goes out as it is then,
  or not at all. An email of several notifications that aren't all in
  the app's list leads to the site instead of `/notifications`.
- Changed: a profile field limited to roles (`visible_to`) now binds its
  owner too, as UNA's level limits do. An owner without one of the roles
  no longer sees the field in `GET /profiles/{id}/info` or in the profile
  forms, and a write of it is refused with `not_in_form`; sign-up doesn't
  require it.
- New: finding people and profiles by their fields. `GET /people` and
  `GET /search/profiles` take `where`, repeated for each condition (at
  most 8, all of which must hold), each `<field>:<op>:<value>`: `eq` for
  a line of text (exact, case included), a list value (one of a
  multi-choice field's too), a number, a boolean (`true`, `false`) or a
  date (`gender:eq:2`); `any` of up to 20 comma-separated list values
  (`country:any:FR,DE`); `range`, `lo..hi` inclusive with either end left
  out, of a number, a date or a date and time (RFC 3339); and `age` in
  whole years of a date, on today's UTC date (`birthday:age:25..35`).
  Dates and times are from year 1 to 9999. Only fields that are
  `searchable` and shown on profiles (`displays` holding `info` or
  `card`) may be named, and a value matches only where the field says now
  that its audience lets the viewer see it: public values for everyone,
  members-only ones once signed in, never ones for followers, friends or
  the owner alone, for anyone. Conditions on one single-valued field that
  leave no value (`gender:eq:1` and `gender:eq:2`) match no one. `/people`
  takes a person's fields only; on search, the fields' kind of profile is
  the only one found. A filtered page of `/people` reads a bounded number
  of profiles, so it may hold fewer items than `limit`, or none, while
  `next_cursor` is still set: keep paging until it is `null` (`Page`'s
  `next_cursor` says so). Refusals answer `400` with an entry for the
  condition under `where[i]`: `invalid_filter` (its entry's code
  `malformed`, `unknown_operator`, `invalid_value`, `not_a_choice`,
  `too_long`, `empty_range`, `min_above_max` or `mixed_kinds`),
  `too_many_filters` (more than 8 conditions, or more than 20 values in
  `any`: `too_many_values`), `unsupported_operator` (an operator the
  field's type doesn't take), `unknown_field` (no such field, a deleted
  one, or a site without fields) and `field_not_searchable`. The
  `identity.people` block takes `where` as a list; `search.profiles`
  doesn't. A query parameter given more than once is a list where the
  document says so; one that takes a single value is still refused given
  twice, and a query string of more than 256 parameters is refused
  (`400 invalid_query`).
- New: profile fields, as UNA's profile forms have them.
  `GET /profiles/fields?kind=person` (or `organization`), open to guests,
  lists a kind's fields in display order, at most 100: each
  `ProfileField` has its `name`, `type` (`text`, `textarea`, `rich_text`,
  `number`, `date`, `datetime`, `boolean`, `select`, `radio`,
  `multi_select`, `checkboxes` or `range`), `label_key`
  (`form.fields.<name>`), `required`, `unique`, `displays` (`signup`,
  `edit`, `info`, `card`; none: hidden), `audience_default`,
  `audience_choosable`, `searchable`, `rules` (`min_length`,
  `max_length`, `pattern`, `min`, `max`, `integer`, `min_age`, `max_age`,
  `min_choices`, `max_choices`, each `null` when unset), the `list` a
  choice field draws from, its `choices` (`value` and `label_key`,
  `list.<list>.<value>`) and `module` (`identity` for UNA's standard
  fields, which can be hidden but not deleted). The standard fields are
  UNA's: a person's `gender` (list `Sex`), `birthday` (aged 18 to 99) and
  `last_name` (hidden), an organization's `org_cat` (list
  `bx_organizations_cats`) and `join_confirmation` (hidden); the `Country`
  list is there for fields that want it.
- New: `POST /auth/register`, `POST /profiles` and `PATCH /profiles/{id}`
  take `fields`, a list of `FieldInput`: the field's `name` in `field`, a
  `value` tagged with the field's type (`{ "type": "date", "value":
  "1990-04-01" }`; rich text as `value_html`, sanitized; `null` clears it;
  left out, only the audience changes) and an optional `audience`
  (`public`, `members`, `followers`, `friends` or `private`). They are
  saved with the profile, in one transaction. A sign-up or new profile
  must give the required fields its form shows, and an edit may not clear
  one. Choosing an audience needs a field that lets its owner choose
  (`audience_fixed` otherwise) and the `fields.set_privacy` permission
  (`403 permission_denied` otherwise), which every signed-in role holds by
  default; without one, a new value gets the field's default and a
  changed one keeps its own. A field whose owner may not choose always
  has its default, as the field says now, also for values written before
  the site took the choice away or changed the default. An `audience`
  without a `value`, for a field with no value to keep, is refused
  (`no_value` under `fields.<name>.audience`) rather than dropped. One-line `text` holds no line breaks (`\r`, `\n`,
  U+2028, U+2029 are `invalid_characters`); `textarea` may. Problems answer `422 invalid_input`, each
  under `fields.<name>` (`required`, `not_in_form`, `audience_fixed`,
  `wrong_type`, `too_long`, `too_short`, `invalid_characters`,
  `pattern_mismatch`, `not_integer`, `out_of_range`, `age_out_of_range`,
  `not_a_choice`, `too_many`, `too_few`, `duplicate_choice`,
  `min_above_max`) or `fields[i].field` (`unknown_field`, `duplicate`), or
  `fields` for more than 100 (`too_many`), with the form's other
  problems. A value another profile has, in a field no two may share,
  answers `409 field_value_taken`, its `errors` naming each such field
  (`fields.<name>`, `taken`); two writes contending for each other's
  values at once may answer `503 contended`, to be retried. Deleting an
  account (`POST /me/delete`) removes its profiles' values and frees the
  unique ones. A field deleted while a write naming it was being saved
  answers `422` (`fields`, `unknown_field`).
- New: the forms builder's API, for admins (`admin.manage`; changes need
  a recent `POST /me/confirm` and are audited as `fields.*`).
  `GET /admin/fields?form=person` (or `organization`) answers
  `AdminFields`: the site's `locales`, default first, and its `fields`
  in order, at most 100. Each `AdminField` (also `GET
  /admin/fields/{id}`) has what `ProfileField` says
  plus its `id`, `form`, `position`, `visible_to`, `standard`, the
  `types` it may change to (UNA's related types: `select` and `radio`,
  `multi_select` and `checkboxes`, `date` and `datetime`), its `labels`
  and `help` by language as the site shows them, and `rules_invalid`
  when the stored rules don't decode (they are kept, and the field left
  out of forms and profiles, until a change sends `rules`).
  `POST /admin/fields` (`NewField`) adds one after the others;
  `PATCH /admin/fields/{id}` (`FieldUpdate`) changes its type, list,
  rules, requirement, displays, roles, default audience, whether owners
  choose it, searchability, position, labels and help (`null` for a
  language restores the built-in words); the name and `unique` stay.
  Labels and help are taken only for the site's `locales`, by their tag
  (`en-US` is not `en`: `422 unserved_locale`), and `visible_to` only
  for roles the site has (`unknown_role`). Letting owners choose who
  sees a field keeps each value's audience as it was shown until then,
  the field's default.
  `PUT /admin/fields/order` (`FieldOrder`) orders a form's fields and
  answers them as `AdminFields`.
  `DELETE /admin/fields/{id}` removes a field from every form and read at
  once and its values in the background; until they are gone its name
  stays taken. Labels and help are written as message overrides of
  `form.fields.<name>` and `form.fields.<name>.help`, so
  `GET /i18n/{locale}` has them. Values are never converted: a type or
  list change some value wouldn't fit answers `409
  field_values_dont_fit`; a type outside the field's group is `422`
  (`type`, `unrelated_type`). Other answers: `409 field_name_taken`,
  `field_name_in_other_form` (the other kind of profile has a field of
  that name, whose label it would share),
  `field_limit` (100 per form) and `standard_field` (UNA's standard
  fields can be hidden by clearing their displays, not deleted).
  Lists: `GET /admin/fields/lists` (`AdminLists`: the `locales` and the
  `lists`, at most 200, each `AdminList` with its `size`, the fields
  that draw from it in `used_by` and those of them being deleted, which
  hold it until their values are gone, in `being_deleted`),
  `POST /admin/fields/lists` (`NewList`), `GET`, `PATCH` (labels of
  `list.<key>`) and `DELETE /admin/fields/lists/{key}`
  (`AdminListDetail`), `POST /admin/fields/lists/{key}/values`
  (`NewListValue`), `PATCH` and `DELETE
  /admin/fields/lists/{key}/values/{value}` (labels of
  `list.<key>.<value>`) and `PUT /admin/fields/lists/{key}/order`
  (`ListOrder`). Answers: `409 field_list_taken`, `field_list_limit`
  (200 lists), `field_list_value_taken`, `field_list_value_limit` (200
  values; UNA's countries, over it, can't grow), `field_list_in_use` (a
  field draws from it), `field_list_value_in_use` (a profile chose it)
  and `standard_field_list` (UNA's lists stay).
- New: `GET /profiles/{id}/info` (`getProfileInfo`, as UNA's API v2),
  open to guests: a person's or organization's `ProfileInfo`, the values
  of its fields shown in profiles' information (`displays` has `info`)
  that the viewer may see, in the fields' order. Each `InfoField` has the
  field's `name`, `label_key` (`form.fields.<name>`), its `value` tagged
  with the field's type as `FieldInput` takes it, `choice_keys` for a
  choice field (`list.<list>.<value>` of each chosen value, left out
  otherwise) and `audience`, sent to the profile's owner and staff and
  `null` to others. A value reaches the viewer its audience names: a guest
  sees `public` values, anyone signed in `members` ones too, followers
  `followers` ones, friends `friends` ones, and only the owner and staff
  with the new `fields.view_hidden` permission (admins only, as UNA lets
  only them past field privacy; moderators see what their relation
  reaches) see `private` ones. A field limited to some roles (`visible_to`) is left
  out for others, except the owner and staff. A viewer either profile
  blocks gets no fields. A profile the viewer may not see answers `404`.
  Page layouts gain the `fields.profile_info` block, at the top of the
  starting site's profile page's side column, titled `block.profile_info`.
- New: the profile forms carry the site's profile fields. `GET
  /forms/identity.register`, `/forms/identity.new_profile` and
  `/forms/identity.profile?id=` add each field the form shows (sign-up
  for the first two, edit for the third) as a schema property named
  `fields.<name>`, or `fields.organization.<name>` for an organization's,
  so a new profile's form has one for each kind even where both have a
  field of that name (the value as its widget holds it, `null` to clear it;
  bounds from its rules; required ones in the schema's `required`) and a
  hint after the form's own. `FieldHint` gains `label_key` (the catalog
  key of a site-defined field's label), `required` (left out when
  `false`), `choices` (each `FormChoice` with `value` and `label_key`;
  left out when empty), `audience` (an `AudienceHint`: the `default` and
  the `choices` a viewer with `fields.set_privacy` may pick, worded by
  `form.audience.<value>`), `entry` (a `FieldEntry`: the field goes in the
  body's `list` array, `fields`, as `{ "field": name, "value": { "type":
  value_type, ... } }`) and `when` (a `FieldCondition`: shown and sent only
  while the form's `field` equals `equals`, as a new profile's fields are
  by its `kind`); all `null` on the forms' own fields. `Widget` gains
  `date`, `radio`, `multi_select`, `checkboxes` and `range`. The edit form's
  `values` carry the profile's values under their properties and the
  audience chosen for each field with a chooser under
  `<property>.audience`: all of them for the owner, and for staff who may
  edit the profile only those its information would show them. A write's
  problems with a field stay under `fields.<name>`, the entry's name,
  whatever its property. A field defined or changed is in the forms on
  the next request.
- New: a site's own wording. `PUT /admin/i18n/{locale}/{key}` with
  `{ "message": ... }` replaces one built-in message in one locale, and
  `DELETE` on the same path restores the built-in one (deleting one that
  isn't there answers `204` too). Both need a confirmed admin
  (`confirmation_required` otherwise) and are written to the audit log as
  `i18n.set` and `i18n.delete`. `GET /admin/i18n` (`?locale=` optional)
  pages through the overrides by locale and key; each `MessageOverride`
  carries the `builtin` message it replaces (`null` for an imported key no
  catalog defines) and its `source`, `admin` or `import`. A `PUT` answers
  `422 invalid_input` when the locale isn't one the site serves
  (`unserved_locale`) or isn't a language tag (`invalid_locale`), when no
  catalog defines the key (`unknown_key`), or when the message is empty
  (`required`), longer than 10,000 characters (`too_long`), has a `{` that
  is neither `{{` nor an argument `{name}` (`invalid_placeholder`), or
  names an argument the built-in message doesn't take
  (`unknown_argument`).
- Changed: `GET /i18n/{locale}` answers with the site's overrides merged
  over the built-in messages, and its `ETag` changes when one changes. An
  override for a language (`en`) answers for its regions (`en-gb`) unless
  a region has a message of its own. Emails are written with the same
  wording.
- New: blocks carry UNA's header. `ResolvedBlock` (and every typed block)
  has `description` (plain text, `""` when none) with `description_key`
  (the catalog's words, shown when `description` is empty), `icon` (a small
  icon before the title, UNA's "Title icon") and `header_icon` (a larger
  icon in a tile before the title and the description, UNA's "Header
  icon"), Lucide names or `null`. `BlockInput` takes the same four fields,
  all optional; a save answers `422 invalid_input` for a description over
  300 characters (`too_long`), a malformed key (`invalid_key`) or icon
  (`invalid_icon`). The starting site's sign-in blocks get `user-round-key`
  and `block.sign_in.description`, its sign-up blocks `user-plus` and
  `block.sign_up.description`, where the site set none.
- New: `Form` has `label_style`, `regular` or `adaptive` (labels inside the
  fields that can hold one), from the new `forms` settings group
  (`label_style`, and `label_style_overrides` by form name), and `notice`:
  the words drawn under the form, `{ key, links }`, a catalog key whose
  `{name}` arguments stand for the `links` (`name`, `path`, `label_key`),
  or `null`. `identity.login` and `identity.register` carry the terms and
  privacy notice. `GET /forms/{name}?notice=false` and a `layout.form`
  block's `notice: false` leave it out. `switch`, of the same shape or
  `null`, is the line to the other form under it: sign-in's "Don't have an
  account? {sign_up}" (to `/register`, and `null` while the `identity`
  settings' `allow_registration` is off) and sign-up's "Already have an
  account? {sign_in}" (to `/login`).
- New: `FieldHint` has `link`, `{ label_key, path }` or `null`: a link drawn
  on the field's label line. `identity.login`'s `password` links to
  `/forgot-password` ("Forgot password?").
- New: menu targets `{"type": "text"}` (the label as words),
  `{"type": "copyright"}` (the site's copyright line; the item carries
  `owner`, the site's name, for `menu.copyright`'s `{owner}` and `{year}`)
  and `{"type": "powered_by"}` (the UNA logo, drawn by the client), and the
  action `switch_language`, whose item carries `locales`, the locales the
  site serves with the site's default language (`site.default_locale`)
  first, and is left out of the menu while it serves fewer than two.
  The starting site's footer gets all three after Privacy.
- Changed: a menu item whose action is `sign_up` is left out while the
  `identity` settings' `allow_registration` is off, as sign-up then answers
  `403 registration_closed`.

- New: notification settings, as UNA's. Each kind of notification goes
  out on channels, `in_app`, `email` and `push`, and is in one of UNA's
  groups, `personal`, `following`, `context` or `other`.
  `GET /me/notification-settings` (`getNotificationSettings`) answers
  every kind for the acting profile, in group order: a
  `NotificationSetting` has its `kind`, `group` and `channels`, each a
  `ChannelSetting` with `channel`, `enabled` (the profile's choice, or the
  site's default), `site_default`, `chosen`, `reachable` (whether what
  the channel needs besides the choice is there: email needs the
  account's `email_notifications`, a confirmed address and an active
  account; push needs a device, which can't be registered yet, so it's
  `false`) and `delivered` (`enabled` and `reachable`: it goes out now). A channel the site switched
  off for a kind is left out, and a kind with none. `PUT
  /me/notification-settings` takes `changes`, at most 200 of `{ kind,
  channel, enabled }` (`enabled: null` or left out goes back to the
  site's default), and answers the settings; `422 invalid_input` with
  `unknown_kind`, `not_offered` (a channel the kind doesn't offer or the
  site switched off) or `too_many`. A profile without a choice follows
  the site's default; each profile of an account has its own. The labels
  are catalog keys: `<module>.notification.<name>.label` for a kind,
  `notify.group.<group>` and `notify.channel.<channel>`.
- New: the `notify.settings` block (data: `GET
  /me/notification-settings`), on the new page `/settings/notifications`,
  with a Notifications tab in the `settings` menu between Sessions and
  Delete.
- New: `Account` (in `GET /me`) has `email_notifications` (emails about
  activity, UNA's "receive updates", on by default) and `email_news`
  (news from the site, UNA's "receive news", off by default). `PATCH /me`
  (`updateMe`) with either changes them and answers the `Account`.
- Changed: the notifications list, the unread count, `POST
  /notifications/read` and the change stream's `notification` changes are
  of notifications shown in the app. A kind switched off in the app for a
  profile isn't listed for it, isn't counted, and doesn't join (or bump)
  an unread notification shown in the app.
- New: `GET /admin/notifications/defaults` (`listNotificationDefaults`,
  admins) lists every kind with its `module`, `group`, `description` and,
  per channel, what the module `declared`, the site's default `enabled`
  and whether it's `allowed`. `PUT /admin/notifications/defaults` takes
  `changes` of `{ kind, channel, enabled, allowed }` and answers the list;
  `allowed: false` switches the channel off for the kind for everyone,
  whatever profiles chose. It needs a recent `POST /me/confirm` and is
  in the audit log as `notify.defaults_changed`.
- Module API (sites built outside this repository): `Registrar::notification`
  takes a `NotificationSpec` instead of a `PayloadSpec`:
  `NotificationSpec::new::<T>(kind, description)`, with `.group(..)` and
  the channels it offers, `.in_app(on)`, `.email(on)`, `.push(on)`. A kind
  needs its English label, `<module>.notification.<name>.label`, and for
  email and push `email.subject`, `email.body`, `push.title` and
  `push.body` under the same prefix (arguments `{actor}`, `{others}`,
  `{count}`, `{title}`, `{site}` and `{link}`), or the server doesn't
  start. `una_notify::deliver_all` delivers many notes for one event (a
  fan-out to followers) and reads every recipient's channels for a kind
  in one query. Nothing changes for API clients.
- New: emails come as text and HTML, in one layout with the site's name
  or logo (the `logo` branding image) and its accent colour, the wording
  from the catalogs in the recipient's language (`identity.email.*`,
  `invites.email.*`, `admin.email.*`, `<module>.notification.<name>.email.*`,
  changed with message overrides). A message's `{link}` is the email's
  button, labelled `<template>.action` (`identity.email.verify.action` ...)
  or `mail.action.open`; the footer is `mail.footer.*`. Emails about the
  account (confirming an address, a new password, invitations, roles) can't
  be unsubscribed from; notification and news emails have an unsubscribe
  link to `<app_url>/unsubscribe?token=` and the `List-Unsubscribe` and
  `List-Unsubscribe-Post: List-Unsubscribe=One-Click` headers (RFC 8058).
- New: `POST /email/unsubscribe` (`unsubscribeEmail`), open to guests,
  switches off the emails an unsubscribe link came with, for the account
  it went to: notification emails (`email_notifications`) or news
  (`email_news`). It takes the token as `?token=` (as mail apps send it,
  with the form-encoded body `List-Unsubscribe=One-Click`), or in a JSON
  (`UnsubscribeRequest`) or form-encoded body. It answers `204` for any
  token, so it tells nothing about accounts; `422 invalid_input`
  (`token`, `required`) without one.
- New: `GET /email/unsubscribe` (`openUnsubscribeLink`), open to guests,
  answers `303 See Other` to `<app_url>/unsubscribe?token=` with the token
  it was given (the page alone without one), for mail apps that open the
  `List-Unsubscribe` address instead of posting to it. It changes nothing.
- New: the page `/unsubscribe`, open to everyone, with the
  `identity.unsubscribe` form (its hidden `token` comes from the link).
- New: `BrandingSettings` and `Branding` have `accent_color` (`#2563eb`
  by default): buttons and links in emails.
- New: notifications go out by email. A notification whose recipient
  gets its kind by email waits `email_hold_seconds` (the new `notify`
  settings group, 120 by default, 0 to 3600); whatever else comes for the
  recipient meanwhile goes in the same email, one notification as its
  kind's email, several as "N new" (`notify.email.digest.*`) with the
  newest ten. One read in the app during the hold isn't sent, nor one the
  recipient can no longer see, and the recipient's settings, account
  switch, confirmed address and account status are read again when it
  goes out, as is whether either has blocked the actor since. Each email
  goes out once; a notification that gathers more actors after it was
  emailed goes out again, and one not shown in the app starts afresh
  after its email. A notification that gathered
  several actors names them as `notify.email.actor_and_one` or
  `notify.email.actor_and_others` in `{actor}`.
- Module API (sites built outside this repository): `KindSpec` has `path`,
  the item's page (`/posts/{id}`), which `una_social::kind::install_path`
  installs for links in emails; `una_social::kind::Paths` also takes the
  page of a profile kind (`install_profile`). `NotificationSpec::about_profile(field)`
  names the field of `data` holding the profile (a group) a notification
  is about. `una_mail::SendEmail` has `class` (`EmailClass::System` by
  default), `account`, `items` and `action`, and `queue_once` to queue it
  under a key; `SentEmail` has `html`, `headers` and `raw`. Emails take the
  site's branding from the `una_mail::Branding` registry.
  `una_content::load_all` reads many items' rows in one query, and
  `una_graph::blocked_among` which of some profiles one blocks or is
  blocked by.
- New: push devices. `POST /me/push-devices` (`registerPushDevice`)
  registers the device the session runs on: `provider` (`PushService`,
  `apns`, `fcm`, `onesignal` or `webpush`, one of those discovery lists), the provider's `token`,
  and optionally `app` (bundle id or package name) and `locale` (the
  language its pushes are worded in; the account's otherwise). It answers
  the `PushDevice` (`id`, `provider`, `app`, `locale`, `created_at`,
  `last_used_at`; never the token). A token already registered moves to
  this session and account, and a session keeps one device per provider,
  so registering a new token replaces its old one. An account keeps
  `push.max_devices` (10 by default): registering one more removes those
  registered or sent to longest ago. A token is at most 2048 characters.
  Problems answer `422
  invalid_input` under `provider` (`not_enabled`), `token`
  (`invalid_token`), `app` (`invalid_app`) or `locale` (`invalid_locale`).
  `DELETE /me/push-devices/{id}` (`deletePushDevice`) removes one of the
  account's devices; another account's is `404 not_found`. Signing a
  session out or revoking it removes its devices.
- New: `SessionSummary` (in `GET /me/sessions`) has `push_devices`, the
  devices the session registered.
- New: `Discovery` has `push`, `{ providers }`: the services this server
  sends pushes through, empty when none.
- New: notifications go out by push, at once, to every device of the
  recipient's account (any of its profiles), when the kind offers push and
  the profile wants it. In the notification settings, push is `reachable`
  once the account has a device. The title and body are the kind's
  `<module>.notification.<name>.push.title` and `.push.body`, in the
  device's language, with the arguments emails have. The push's data has
  `notification_id`, `kind`, `profile_id` (the profile it went to, for an
  app to switch to), `object_id` (when it's about content) and `path` (the
  page to open); its collapse id is the notification's id, so one that
  gathers more actors replaces itself, and its badge is the unread count
  of all the account's profiles. When it goes out the session, the account and profile,
  the settings, blocks and whether the profile can still see what it's
  about are read again, and one read in the app meanwhile isn't sent. A
  device gets `push.per_minute` pushes a minute at most (10 by default).
  A device whose token the provider no longer takes is removed, and so is
  one whose token it refused three times in a row; a refusal about the
  server's configuration or credentials, or the provider failing, never
  counts against the device.
- Module API (sites built outside this repository): the `[push]`
  configuration section (`transport`, `providers`, `per_minute`,
  `max_devices` and each
  service's credentials; the keys from files or the environment).
  `una_identity::SessionDevices` is where the sessions list reads devices
  from, and `una_kernel::PushInfo` what discovery states;
  `una_notify::push::Pusher` sends, and with `transport = "capture"` keeps
  what it sent (`captured`), as the test kit configures it.
- New: push through OneSignal and to browsers. `PushService` has
  `onesignal` (the token is the OneSignal subscription id, a UUID) and
  `webpush` (the token is the browser's `PushSubscription` as JSON,
  `{"endpoint", "keys": {"p256dh", "auth"}}`). A web push endpoint must be
  `https` on a push service the site allows and on a public address,
  otherwise `422 invalid_input` with `endpoint_not_allowed` under `token`;
  a key that isn't a P-256 point is `invalid_token`; a push service whose
  name doesn't resolve right now is `503 push_service_unreachable` (new
  code), worth trying again. The endpoint is kept in its canonical form,
  so one subscription written two ways is one device.
  `DiscoveryPush` has `vapid_public_key`, the key a browser subscribes with
  (base64url), or `null`. A browser's push is encrypted for it (RFC 8291)
  and its JSON has `title`, `body`, `badge`, `tag` and `data`, the body
  and then the title shortened to fit 3993 bytes. Apps register again
  whenever their token or subscription changes.
- Module API (sites built outside this repository): `[push]` has
  `onesignal_app_id`, `onesignal_api_key`, `onesignal_api_key_path` and
  `onesignal_url`, and `vapid_private_key`, `vapid_private_key_path`,
  `vapid_subject`, `webpush_hosts` and
  `webpush_allow_private_networks`. `una_kernel::PushInfo` has
  `vapid_public_key`. `una_kernel::outbound::resolve` tells a failed lookup
  from a private answer.

- Changed: a scheduled post its author may no longer publish when its time
  comes goes back to their drafts, with `publish_at` empty: they have left the
  group, it no longer takes their posts, or their profile or account is
  suspended, pending or deleted. Before, it was published. No notification
  says so yet.
- Changed: `withdrawEventRsvp` answers `204` whether or not the viewer still
  sees the event, so someone who left its group can take their answer back.
  It no longer answers `404`.
- Changed: `deleteMedia` answers `404` for an upload in use as a profile's
  picture or cover, a page's or the site's image, or a message's file.
  Before, it deleted the file under them. An upload past its expiry can't be
  attached (`unknown_media` on the field), also before the cleanup has taken it.
- Module API (sites built outside this repository): `una_media::thumbnail`
  takes the most bytes a picture may decode to, and `ModerationHooks` has
  `deleted` and `rejected`, which do nothing unless a module answers them.
- Fixed: a comment deleted through a report leaves its item's and its
  parent's counts, and is no longer a discussion's answer. An album deleted or
  rejected through a report takes its photos and videos along.
- Fixed: a reaction, a vote or a comment's delete sent twice at once counts
  once.
- Fixed: friends made by an invitation follow each other and are in both
  friend counts.
- Changed: an export of one's data also has the fields filled in on items of
  custom types (`type_items.json`), the earlier versions of one's posts
  (`earlier_versions` in `posts.json`), how far each discussion opened was
  read (`read` in `discussions.json`) and the Studio apps kept at hand
  (`studio.json`).
- Module API (sites built outside this repository):
  `una_testkit::guardrails::export_is_declared` fails for a table that keeps
  something of a member and is neither in their export nor left out on
  purpose.
- Changed: a deleted profile, alone or with its account, no longer answers
  what it was called where it is still named, as the author of what it wrote:
  `handle` is `null`, `about` is empty and `display_name` says that it was
  deleted, in the site's language. Its handle stays refused to others (`409
  handle_taken`), and its conversations, notifications to others and comments
  show the same name.
- Changed: `deleteAccount` also erases the account's agent chats, the
  notifications it received, its preferences, saved views and roles, and
  takes its address off invitations and requests for one. `Invite.email` is
  `null` once the account with that address, or the one that joined by the
  invitation, is deleted.
- Fixed: deleting an account also ends its open links (a password reset, a
  confirmation) and removes its recovery codes.
- Changed: someone suspended may send the contact form while signed in:
  `getForm` for `contact.send` says `allowed`, and `sendContactMessage`
  takes it, where it was `403 account_suspended`. An admin can take
  `contact.send` from the `suspended` role; a grant of any other permission
  to it has no effect.
- Changed: a group's owner, admins and moderators may delete the comments on
  what is in it (`deleteComment`), as they may the items, and
  `Comment.viewer.can_delete` says so to them.
- Changed: someone suspended, unconfirmed or waiting for approval can't
  change what they wrote, as they can't write anything new. `updatePost`,
  `updateDiscussion`, `updateEvent`, `updateAlbum`, `addToAlbum`,
  `updateFeedPost`, `updatePhoto`, `updateVideo`, `updateFileItem`,
  `updateTypeItem`, `editComment`, `addPoll`, `resolveDiscussion` and
  `unresolveDiscussion` are `403` with what creating one answers
  (`account_suspended`, `profile_pending`, ...), and `viewer.can_edit` is
  `false`. They may still delete it. Nor do they delete, lock or pin what
  others wrote in a group they moderate.
- Changed: someone suspended (their account, or the profile they act as)
  shows nothing new of themselves: `updateProfile` with a new
  `display_name`, `handle` or `about`, or with a value for a field,
  `setProfileAvatar`, `setProfileCover`, `createProfileTab`,
  `updateProfileTab`, `joinGroup`, `rsvpEvent` and `typingInConversation`
  are `403 account_suspended`, as is putting oneself back in a group's or
  an event's conversation (`openGroupConversation`,
  `openEventConversation`). What changes a profile is refused for a suspended
  profile too when its account acts as another. They may still clear a text,
  a picture or a tab, choose who may see or write to the profile, order its
  tabs, leave a group and take an answer back; someone waiting for approval
  completes their profile, joins and answers as before. `getProfile`,
  `getProfileByHandle`, `getProfileInfo`, `getConnections`,
  `listFollowers`, `listFollowing` and `listFriends` answer an account its
  own profiles whatever its standing.
- Fixed: rows offer `graph.follow` and `graph.friend` only to those who may
  connect, or will once their address is confirmed or their profile
  approved, and `groups.join` and `events.rsvp` to nobody suspended, but for
  taking back a follow, a friendship, a request or an answer of `going`.
- Changed: a text the spam check refuses (`403 spam`) costs no use of the
  quota for writing one, for posts, discussions, events, albums, feed posts
  and comments, as for the other kinds.
- Changed: `listMyInvites` and `listInviteRequests` no longer have an
  invitation 90 days after its `expires_at`, nor a request 90 days after it
  was decided: both are deleted then. A request that waits for an answer
  stays.
- Module API (sites built outside this repository): a
  `RowActionSource::load` also gets the acting profile's `roles`, and leaves
  out what its routes would refuse them. `una_acl::RoleSet::check_not_suspended`
  and `una_identity::check_shows` refuse someone suspended what takes no
  permission and others would see.
- Module API (sites built outside this repository): `KindSpec` has `create`,
  the permission to write one of the kind. `una_social::kind::check_author`
  takes the place of `still_posts_in`: it also refuses an author who is
  suspended or waits for approval. `una_content::Contexts::moderates` takes
  the viewer, not a profile. A module that counts a use of its quota
  before the spam check should count it in the same transaction
  (`Acl::consume_in`), as the modules here do.

## 0.6.0 (16 November 2026)

- New: `GET /system/info` answers `commit`, the full hash of the commit the
  server was built from, or `null` when the build wasn't given one
  (`UNA_BUILD_COMMIT` at compile time; the Dockerfiles take it as a build
  argument). Guests read it like the rest of the answer. `GET
  /system/discovery` is unchanged.
- New problem code `ids_unavailable` (`503`, with `Retry-After: 1`): a
  write that needs a new id while the server has none to give, which lasts
  until it has renewed its node id's reservation (docs/operations.md, "Node
  ids"). Nothing was changed by the request; send it again. `GET /readyz`
  answers `503 not_ready` while a server could make no id: it holds no
  node id, or the reservation of the one it holds has run out.
- New problem code `overloaded` (`503`, with `Retry-After: 1`): the server
  is answering as many requests as it takes at once (`http.max_in_flight`,
  512 per process unless a site sets otherwise), or had no database
  connection free in time. The request was refused before it did anything;
  send it again after `Retry-After`. Any route can answer it, the WebSocket
  handshake included; `GET /healthz` and `GET /readyz` never do. A request
  that found no connection free used to answer `500 internal`.
- New: one client address may have 64 requests in flight on one server
  process unless a site sets otherwise (`http.max_in_flight_per_client`).
  One more from it answers `429 rate_limited` with `Retry-After: 1`, on any
  route, before the request did anything. Clients that send many requests
  at once should bound how many they have open.
- New problem code `timeout` (`503`, with `Retry-After: 5`): the server
  gave up on a request it hadn't answered within its time limit (30 s
  unless a site sets otherwise). This answer used to be a `503` with an
  empty body. A write may or may not have happened: repeat it with the same
  `Idempotency-Key`, or read before writing again.
- New: every operation in the document lists `503` as the shared response
  `Unavailable`, a problem with `Retry-After`. `ids_unavailable` is one of
  its codes.
- New: a server that is stopping closes every WebSocket with `1012`
  (reason `restarting`) instead of dropping it. Reconnect with backoff and
  say `hello` with the last cursor.
- New: one profile may have 8 WebSocket connections open on one server
  process unless a site sets otherwise. One more is upgraded and closed at
  once with `1013` (reason `too_many_connections`); the ones already open
  stay. `GET /system/discovery` states the number as
  `realtime.limits.max_connections_per_profile`, 0 for no limit. A client
  that opens a socket per tab should retry slowly after `1013`, and not
  start its backoff over because the handshake succeeded.
- New: a server process holding as many WebSocket connections as it takes
  (20,000 unless a site sets otherwise) answers the handshake `503
  overloaded` with `Retry-After: 5`. Open connections aren't closed for it.
- `RealtimeCloseCode` in `docs/realtime.asyncapi.yaml` gains `1012` and
  `1013`.

## 0.5.0 (13 November 2026)

### 0.5e

- New problem code `gone` (`410`): what a route answers for at least one
  release after it was removed. Mounted with `una_kernel::http::gone`,
  which leaves the route out of the document. No route answers it yet.
- New: a deprecated operation carries `x-una-deprecation` in the document
  (`deprecated` and `sunset`, both dates, and `link`, the changelog entry),
  with `deprecated: true` and a line in its description made from it.
  Every answer of such an operation, errors and `304` included, has the
  headers `Deprecation` (`@` and Unix seconds, RFC 9745), `Sunset` (an HTTP
  date, RFC 8594; the operation keeps answering until a release removes
  it, which then answers `410 gone`) and `Link` with `rel="deprecation"`;
  the document lists them on each of its responses, and CORS exposes them.
  No operation is deprecated yet, so the document has none of this today.
- New: `GET /system/discovery` (`getDiscovery`), open to guests, for a
  client to read first. It answers `api` (the prefixes this server speaks,
  each with `status` and `sunset`), `server` (the version), `modules` (the
  enabled ones), `realtime` (the socket's path, its protocol versions and
  its limits: frame size, holds, topics, list round size, cursor length,
  ping interval; `null` on a server without the socket) and `min_client`
  (per client family, the oldest version the server still works with).
- New settings group `clients` with `min`, the map `min_client` answers.
  Empty by default: no client is told to update.
- `info.version` in `openapi.json` and in `docs/realtime.asyncapi.yaml` is
  the server's version, the one `server` in discovery and `version` in
  `/system/info` answer; a test fails when one of them differs.
- Realtime: `hello` takes an optional `protocol`, the frames' version the
  client speaks (an integer, `1` when left out). The first `sync` frame
  after each `hello` carries `protocol` beside `type` and `data`: the
  version the connection uses, `1` today. A version the server no longer
  speaks is answered with an `error` frame, `unsupported_protocol`, and the
  socket closes with `4400`; no version is refused today except `0`.
- Realtime, **changed**: the `sync` frame that answers `hello` is always
  sent, even when nothing changed. Before, a `hello` with nothing to report
  got no answer.
- Realtime: the socket closes with a code a client can act on. `4401`: the
  session ended (signed out or expired, exactly when the handshake would
  answer `401`), ask `/me` before reconnecting. A suspended account's
  session keeps its socket with the roles it has left, as it keeps
  answering requests. `4403`: the session acts as another profile, reconnect at
  once. `1011`: the session couldn't be read twice in a row, reconnect with
  backoff. Before, all three were a close with no code.
- Realtime: the `error` frame's own codes, `invalid_message`, `unavailable`
  and `unsupported_protocol`, are published as `RealtimeErrorCode` in
  `docs/realtime.asyncapi.yaml`, and the close codes as `RealtimeCloseCode`;
  a test fails when the document and the server differ. They are not
  problem codes and are not in `ProblemCode`.
- `[realtime] check_seconds` in the server's configuration sets how often a
  socket is pinged and its session read again (30 by default); discovery's
  `realtime.limits.ping_seconds` states the interval in use.
- The document says which request bodies are strict: `SyncRequest`,
  `NewConversation`, `ConversationChanges`, `ConversationMembersAdd`,
  `ConversationRead`, `NewMessage` and `MessageEdit` refuse a field they
  don't know with `422 invalid_body`, as they always have, and their
  descriptions now say so. A client sends a field added to one of them
  later only to a server whose version has it. `BlockDesign` and `Frame`,
  inside the admin's page layout writes, are strict as well, and their
  descriptions don't say so yet; every other body ignores what it doesn't
  know. No behaviour changed.
- From here on a release is compared with the one before by
  `api/breaking.mjs`, in CI: a removed route, field, enum value or union
  member, a retyped field, a new required request field, or a lenient
  request body made strict fails unless a **Breaking** entry here ends with
  `Allows:` and names it in backticks after that (`` `METHOD /path` ``,
  `` `Schema.field` `` or `` `Schema` ``). Backticks in the rest of an entry
  are prose and allow nothing, so none of 0.5's entries is an allowance. A
  version can't be raised or tagged without its dated section in this file
  (`api/release.mjs`), and the same check holds a new deprecation's
  `deprecated` date to the date of the release that first carries it.

### 0.5c

Document only, except the two fixes at the end.

- **Breaking for generated clients.** Unions are `oneOf` of named members
  with a `discriminator` and a mapping: `Target` (`route`, `url`,
  `action`), `ResolvedBlock` (a member per block kind, `<Kind>Block`, whose
  `data` is what that block's route answers), `Notification` (a member per
  kind, `<Kind>Notification`, whose `data` is that kind's payload) and
  `Change` in sync answers (`ActivityChange`, `NotificationChange`,
  `ConversationChange`). `Notification.data` and `Change.data` were
  untyped. `x-una-notifications` and `x-una-sync-types` list the kinds with
  a description each. A server newer than a client can send a kind the
  client's union doesn't have; clients must skip it.
- **Breaking for generated clients.** A nullable field of a plain type is
  written `type: [T, "null"]`; a nullable reference stays `oneOf` with
  `null` last. Every response has a description, the two shared problem
  responses are `components.responses.Problem` and `.Unauthenticated`, and
  `Page_<T>.items` refers to `<T>`.
- The document states headers as the server behaves: no `Idempotency-Key`
  on uploads, the chat stream, `/auth/...` and `/me/delete`; `Retry-After`
  on every `429` and on `409` of keyed writes; `Idempotent-Replayed` on
  replayed `4xx` answers too. The agents' webhook is documented with its
  own scheme, `agentKey`.
- Fixed: `/auth/...` routes were recorded under `Idempotency-Key` when a
  signed-in client sent one, although their answers carry credentials. They
  are no longer recorded or replayed.
- Fixed: a notification of a kind no module declares, or with data that
  doesn't fit its kind, is refused when it's made rather than delivered.

### 0.5b

- **Breaking for clients that tell an absent field from `null`.** Optional
  fields of answers are now always sent, as `null` when empty. They used to
  be left out. The fields: `body_html` (cards, posts, events, discussions),
  `text_html` (albums, files), `viewer` in a profile's connections, `mine` in
  an item's interactions, `csrf_token` and `token` in session answers,
  `csrf_token` in `GET /me`, `detail` in problem documents, `version` and
  `data` in sync changes (tombstones), `splash` and `submenu` in resolved
  pages, `frame`, `rounded_on`, `view` and `more_path` in layout blocks,
  `options` and `accept` in form fields, and `values` in forms. The same
  holds for `sync` frames on the WebSocket.
- **Breaking for generated clients.** Paths in `openapi.json` no longer
  start with `/api/v1`; the document has `servers: [{url: /api/v1}]`
  instead. Requests on the wire are unchanged. A client generated from the
  document must take its base URL from `servers`.
- The document describes headers the server already handled:
  `Idempotency-Key` on signed-in writes, `If-None-Match` and `ETag` on
  cacheable reads, `Idempotent-Replayed`, and `Retry-After` with `429` and
  with `409 idempotency_in_progress`. No behaviour changed.
- The document writes every nullable field one way (`oneOf` with `null`),
  and marks fields that are always sent as required (862, from 720).

### 0.5a

Document only; nothing changed on the wire.

- Every operation states its security: the `una_session` cookie with
  `X-CSRF-Token` on unsafe requests, or a bearer token. 68 operations are
  marked as open to guests.
- Every operation has a `default` problem response, and `401` where it needs
  a session.
- `Problem.code` is the enum `ProblemCode`, listing all 85 codes. It was a
  plain string.

## 0.4.0 (11 November 2026)

- `ProfileStatus` has a new value, `deleted`. Deleting a group marks its
  profile `deleted` at once; what was posted in it is removed in the
  background.
- **Breaking.** Writes that used to succeed are now refused:
  - Editing, publishing or adding to an item in a group after leaving it or
    being banned from it answers `403`. This covers posts, feed posts,
    events, albums, files and discussions.
  - A post's edit that only changes its cover counts against
    `max_attachments`, as an event's already did.
  - Items added to an album count against the author's quotas.
- A group no longer goes away, or is suspended, when its creator's account
  is deleted.
- A bad invite token for a secret group, or a post into one, answers `404`,
  so neither confirms the group exists.
- Where joining a group is reviewed, only its moderators may invite. Lifting
  a ban takes the rank of whoever set it. Both answer `403` otherwise.
- A failed upload of files no longer spends the uploader's quota.
- The dashboard's "this week" counts follow the server's clock.
- A home feed that wasn't written to while its owner was away is rebuilt
  when they return; its content is the same.

No routes or fields were added or removed.

## 0.3.0 (10 November 2026)

- **Breaking.** `POST /posts/{id}/moderation` (`moderatePost`) is removed,
  with the schemas `Decision` and `ModerationRequest`. Posts are decided in
  the shared moderation queue like every other kind. Allows:
  `POST /posts/{id}/moderation`.
- **Breaking for agent triggers.** The events `posts.published` and
  `discussions.started` are gone. Every kind announces
  `content.item_published`, and an agent may listen for one kind of it, such
  as `content.item_published.post`. Stored triggers were migrated.
- Held discussions are announced when a moderator approves them. They
  weren't before.
- An `Idempotency-Key` is recorded and replayed for live sessions only.
- The WebSocket reads its viewer again at every ping (30 seconds) and
  closes after two failed checks. Roles taken away stop applying to an open
  connection, and a signed-out session stops receiving.
- Recovery codes are longer (80 bits).
- `Strict-Transport-Security` is sent over https.
- An agent provider's base URL must be on the public internet unless the
  site allows private networks.
- Menu items and the followers tile carry the icons UNA gives them.

## 0.2.0 (10 November 2026)

- **Breaking.** Turning off two-factor sign-in needs a code:
  `TotpDisableRequest.code` is required.
- **Breaking.** Changing the categories of posts and discussions needs a
  recent `POST /me/confirm`, and answers `confirmation_required` without
  one.
- Password re-checks share ten tries per account per fifteen minutes, and
  sign-in tries are counted per email and per address. Past them the
  request is refused.
- Password reset links stop working when the account's email or password
  changes.
- Anonymous items stay visible across a block, so a block no longer shows
  who wrote them.
- An agent whose provider is turned off can't be chatted with.
- Events, albums and files skip review for holders of the moderation
  permission, not for a role by name.

## 0.1 (10 November 2026)

The baseline the first review was made against, at `b632dab30`; not tagged.
274 operations under `/api/v1`, the WebSocket at `/api/v1/realtime` with
the change stream and topics, one problem shape and one page shape.
Everything before it is unrecorded.
