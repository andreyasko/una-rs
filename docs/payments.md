# Payments and paid roles

Phase 4's payments: members buy what modules sell, starting with paid
member roles (UNA's paid membership levels), through one provider, Stripe.
This note says what una-rs does and why. UNA's payment module was read for
what sites use (carts, single purchases, subscriptions, levels sold by the
acl module, paid joins of groups); its code isn't ported.

## Decisions

- **Stripe first, behind a provider seam.** Checkout runs on Stripe's
  hosted page (Checkout Sessions), so card data never reaches the server.
  A provider is a struct the module holds; a second one (PayPal, credits)
  adds itself there, not in the sellers.
- **The site is the only seller** in the first slices. Orders keep a
  `payee` column (the profile paid, `NULL` for the site) so that sellers
  among members (UNA's vendors, Stripe Connect and commissions) are a
  later slice, not a migration of every order.
- **Money is an integer of the currency's minor unit and an ISO 4217
  code** (`amount: 1999`, `currency: "EUR"`). The API never sends
  formatted prices: clients format by locale. Zero-decimal currencies
  (JPY, KRW, ISK, …) count whole units. Stripe takes ISK and UGX in
  hundredths: only the call to Stripe has them so, never a price, an order
  or a page. Stripe charges a currency of three decimals (KWD) to the
  hundredth only, so a price in one must end in 0 (`createRolePrice`
  refuses another). What the server words itself, a mail, is written by one
  function, `una_core::format_money`: the currency's own decimals (none for
  JPY, three for KWD), the separators of the reader's language, and the
  code (`1,234.50 EUR`, «1 234,50 EUR»).
- **Prices are rows; orders keep a copy.** An order records the title,
  amount, currency and term it was sold with, so editing or switching off
  a price never changes what someone paid for. A price itself is never
  edited, only switched off and replaced.
- **What a module sells is a `Seller`.** A module installs one per kind of
  item (`roles.price` now; group roles, market items and donations later).
  The seller prices an item for a buyer at checkout (refusing what the
  buyer may not buy) and delivers it, in the transaction that marks the
  order paid.
- **One way an order is applied.** The webhook and the buyer's return from
  Stripe both end in the same function: it locks the order, fetches the
  Checkout Session from Stripe, checks it is the order's (the reference,
  amount, currency and mode), and delivers once. Whatever arrives twice,
  late or out of order changes nothing the second time. Nothing in the
  redirect is trusted, only the session the server asks Stripe for.
- **Webhooks are signed and acted on in a job.** `POST
  /payments/stripe/webhook` checks `Stripe-Signature` (HMAC-SHA256 over the
  timestamp and the raw body, `v1` only, five minutes' tolerance, any of
  several signatures during a secret's rotation), records the event id
  once, and queues `payments.settle_order` in the same transaction.
  Events for sessions that aren't ours, which a Stripe account shared with
  another site sends, are answered `204` and dropped, as are events of the
  other mode (test against live).
- **A payment that doesn't match its order is kept, not delivered.** A
  paid session whose amount, currency, mode or reference differs from the
  order fails it as `paid_mismatch` with the payment's id, for staff to
  refund in Stripe's dashboard. Adaptive Pricing (the buyer paying in
  their own currency) keeps the session's amount and currency the price's
  own, so it matches.
- **A delivery that may succeed later is tried again.** If delivering a
  paid order fails for a reason that may pass (the database, ids), nothing
  is committed and the job or the buyer's return settles it again. If the
  seller refuses (the price or the profile is gone), the order stays paid
  with `failure = 'undelivered'` for staff.
- **No transaction is held across a call to Stripe.** The pending order
  commits first; the session is created with the order's id as
  `Idempotency-Key`, so a retried call can't make a second one.
- **An old reading of a subscription never replaces a newer one.** Since
  nothing is locked while Stripe answers, a job's reading may arrive after a
  cancellation or a renewal was recorded. The subscription's row is read
  before Stripe is asked, and what Stripe said is recorded only if the row
  hasn't changed since (`updated_at`); otherwise Stripe is asked again, up
  to five times, and then the job is tried later. So a change is told of
  once, and a charge that went through is never said to have failed.

Stripe sends the buyer back to the web app's `/payments/orders/{id}`
(`?cancelled=1` when they gave up), whose page calls `confirmOrder` and
shows the order ("The pages").

## Paid roles

A price belongs to a role and says what a purchase gives: a term of days,
weeks, months or years, or the role for good. A role may have several
(a month, a year). Roles that can't be sold: the derived ones, the staff
roles (`moderator`, `admin`) and any role holding a sensitive permission;
both the price and the delivery refuse them.

Payments only ever add time:

- A profile without the role gets it from now to the end of the term.
- A profile holding it until a date gets the term added after that date,
  which is UNA's queued term for the same level.
- A profile holding it for good can't buy it (`409 role_held`).

A deleted profile, or one whose account is, is given nothing: an order
paid as it went stays `undelivered`, and a term that waited its turn ends
instead of starting (`refused`), for staff to refund.

Each purchase leaves a row in `role_terms` (the order, the profile, the
role, from and until), which is what a refund will take back: never
what an admin granted. A delivery is audited (`payments.role_delivered`,
no acting account, `details.by = "payments"`).

## Subscriptions

A price may renew (`recurring`, with a period of at most three years,
Stripe's limit) and may give free days first (`trial_days`, 0 to 365),
for a profile that doesn't hold the role at checkout. Its checkout is
Stripe Checkout in subscription mode; the price, period and trial go
with it, so nothing has to be set up in Stripe's dashboard.

- **Starting.** When the checkout settles, una-rs reads the subscription
  back from Stripe, records it in `payment_subscriptions` and holds the
  role until the subscription's period (or trial) ends, plus
  `payments.subscription_grace_days` (3 by default, UNA's reserve). A
  trial's checkout charges nothing and its order is paid at 0. Stripe makes
  the subscription when the checkout completes, so an open one that names
  none is still being paid, never a mismatch. One that was paid for and
  names none is (`paid_mismatch`).
- **Renewing.** Each `invoice.paid` for a renewal is an order of its own
  (`payment_orders.invoice_ref`), delivered once. The role is held until
  the period that invoice paid for ends, plus the grace: set from the
  period's end, which Stripe is asked for, never added, so an invoice
  told twice or late gives nothing more. An invoice that charged less
  than the price, or in another currency, is recorded and not delivered
  (`paid_mismatch`).
- **Failed charges.** `invoice.payment_failed` marks the subscription
  `past_due`; the role stays until the paid period and its grace end,
  while Stripe retries. A renewal paid later is delivered then.
- **Missed webhooks.** The `payments.lapse` cron reads back every live
  subscription an hour past its period and delivers a paid renewal it
  hadn't been told of, or marks it ended.
- **Cancelling.** A member cancels their own subscription
  (`cancelSubscription`): it ends with the paid period and the role stays
  until then; `resumeSubscription` undoes that before the period ends. A
  subscription cancelled in its trial ends now and so does what the trial
  gave, as in UNA. Cancelling is audited
  (`payments.subscription_cancelled`).
- **Stopping what pays for nothing.** A subscription is cancelled at
  Stripe when its profile is deleted, when the seller refuses a renewal
  (the role was deleted or can no longer be sold), and when it duplicates
  another: a profile has one live subscription to a role, refused at
  checkout (`409 subscribed`) and held by a unique index if two checkouts
  are paid at once. A duplicate's order stays paid with
  `failure = 'duplicate_subscription'`, for a refund (PAY3).

A trial is given once: not to a profile holding the role, nor to a
profile or account that subscribed to the role before. A renewal that
charged other than the price (a coupon or a price changed in Stripe's
dashboard, which una-rs doesn't offer) is recorded, not delivered, and
the subscription is cancelled, so it charges no more for nothing.

## One paid role at a time

A profile holds one paid role at a time, as in UNA. Every term a payment
gives is a row in `role_terms`, and what a new purchase does depends on
the profile's paid term that ends last (one that added nothing to a longer
grant doesn't count):

- **None runs.** The new term starts now.
- **The same role runs.** A one-off term is added after the hold's end,
  as before.
- **Another role runs, or a term waits.** The new term waits: it is
  recorded as `queued`, starting when that paid time ends, and the
  `payments.start_term` job (queued for that moment, with the
  `payments.lapse` cron as a backstop) gives the role then. The other
  role's subscription, if it has one, stops renewing and ends with its
  paid period.
- **A price marked `immediate`** (UNA's "immediate") replaces the other
  paid roles now: what is left of their terms is taken back, terms that
  wait are dropped, and their subscriptions end at once. A role held for
  good by a purchase is replaced the same way, as UNA starts a new level
  at once over a lifetime one.

A subscription bought while paid time runs isn't charged until that time
ends: its checkout defers the first charge with Stripe's `trial_end`,
and the order and subscription carry `starts_at`. Nothing is given at
checkout; the first charge is a renewal and gives the role. Stripe
defers a first charge by at least 48 hours, so a subscription bought with
less paid time left starts at once and overlaps it. A deferred
subscription gets no free trial. Cancelled before it starts, it ends now
and takes nothing back.

A role with a live subscription isn't sold beside it (`409 subscribed`),
since its renewals would pay for the same time again. A subscription
whose renewals stopped because another role was bought can't be resumed
while that role waits (`409 replaced`).

## Refunds

A refund gives back money for a paid order, from Studio
(`refundPaymentOrder`, staff holding `studio.users`, after a recent
confirmation) or in Stripe's dashboard. Both end in one function that
records what Stripe says of the refund in `payment_refunds` and sums the
refunds that went through or may still into the order's
`refunded_amount`.

- **A full refund takes back what the order gave.** Once the refunded
  amount reaches the order's, the seller takes back what is left of the
  order's term from now (`Seller::take_back`): a waiting term never
  starts; a running one shortens the hold by what remains of it, and
  the role's terms bought after it move up by as much, so time given by
  another term or an admin stays; one for good leaves the hold it was
  bought over and the profile's other terms of that role, and changes
  nothing beside another purchase for good. A term records what it
  added: one paid for over a grant for good, or a longer one, added
  nothing and takes nothing back. A subscription's order
  refunded in full also ends the subscription at once. The order gets
  `refunded_at`.
- **A term waiting behind a refunded one keeps its start.** It starts
  when the refunded term would have ended, so the profile has no paid
  role in between, as in UNA.
- **A partial refund is money only.** The role stays; a second refund of
  the rest takes it back.
- **A refund that fails afterwards gives nothing back.** Staff grant the
  role again if they want.
- **An order with nothing to take back** (`undelivered`,
  `duplicate_subscription`) is refunded the same way, money only. A
  `paid_mismatch` was charged something else than its order says, so
  Studio doesn't refund it (`409 not_refundable`): staff refund the
  payment in Stripe's dashboard, and its event records it on the order
  when it is in the order's currency (another is only logged).
- **Sent once.** A refund's id is its idempotency key at Stripe. One
  Stripe never answered, answered unreadably or is still working on stays
  `opening`, and the next refund of that order goes on with it, whatever
  is asked. Stripe forgets a key after a day, so it is first looked for
  among the payment's refunds and sent again only if it isn't there: a
  lost answer can't refund twice, however late it is asked again. If the
  refund's event settles it first, asking for the same `amount` again
  answers that refund, once, and sends nothing.
- **Which payment.** A one-off order keeps its PaymentIntent. A
  subscription's order doesn't (an invoice carries none since Stripe's
  API version 2025-03-31): Studio's refund finds it through the
  invoice's payments, and a refund made in the dashboard is matched by
  its PaymentIntent, or through the invoice that payment paid.
- **From Stripe.** `refund.created`, `refund.updated` and
  `refund.failed` queue `payments.sync_refund`, which reads the refund
  back. Events come in any order: a refund of a checkout or renewal
  una-rs hasn't settled yet settles it first, and one read before
  something newer was recorded doesn't undo it. Refunds of payments that
  aren't this site's are left.

Each refund asked for in Studio is audited as it is asked for, whether or
not Stripe answers (`payments.refund`, about the buyer); a full refund
(`payments.refunded`) and the term taken back
(`payments.role_taken_back`) are audited too.

Members list their orders (`listMyOrders`); Studio lists every order
with its refunds (`listPaymentOrders`, filtered by status or profile)
and reads one (`getPaymentOrder`).

## What the pages ask

Two reads exist for the pages alone, so that a client never works out
for itself what a purchase would do:

- **`getPaymentStanding`** answers for the acting profile: whether the site
  sells anything and the account has orders (what decides whether payments
  are shown at all), the sellable roles it holds or waits for, and for each
  price what buying it would do now (`Buying`), from when, and the free days
  this buyer would get. It uses the rules a checkout uses. After a failed
  charge the role is `past_due`, and its `until` is the end of what is held,
  when it is lost unless a try goes through: Stripe has moved the
  subscription's own period on, and nobody paid for it. `renews` still says
  whether the subscription goes on, which it does unless it was cancelled.
- **`getOrderTerm`** answers what one of the member's orders gave: the
  role's term, from when, until when, and whether it waits or was ended.

`AdminOrder` carries the buyer's name and handle, so Studio's list needs no
request per row. Both are `null` from the moment the profile or its account
is deleted; the order keeps their ids (`docs/access-model.md`, "What is left
of someone who deletes their account").

## The pages

In the web app (`web/src/payments/`, `web/src/settings/payments.tsx`,
`web/src/studio/prices.tsx`, `web/src/studio/payments.tsx`):

| Address | What |
|---|---|
| `/payments/roles` | The roles on sale, a card for each: what the member has of it now, and each price with its term, its free days, whether it renews and what buying it would do. Buying another role while a subscription runs says that the subscription stops. |
| `/payments/orders/{id}` | One order, where Stripe sends the buyer back. A pending one is confirmed with the provider first, whatever the query says, and asked about again a few times, further and further apart; then the member asks. |
| `/settings/payments` | Subscriptions with the next charge or the end, cancel (asked first, saying until when the role stays) and resume; every order with what was given back. |
| `/studio/roles`, Prices | The prices (`studio.configuration`): add, switch off and on, delete one nobody ordered at. |
| `/studio/payments` | Every order (`studio.users`) by status and buyer, both kept in the address; `/studio/payments/{id}` is one with its refunds, and Refund. |

- **No trace without something to sell.** A member is offered payments (the
  settings section, the command palette's entries) only while the site sells
  something or they have orders; otherwise `/payments/roles` and
  `/settings/payments` say there is no such page, on a server built without
  the module too. An answer that fails is said to be a failure, never that
  there is no such page. On a site without a payment provider the two
  notices of payments aren't among the settings of notifications either,
  members' or the site's (`NotificationSpec::only_where`). A member who bought once
  keeps the section after the site stops selling. A guest is asked to sign
  in, and comes back.
- **Laid out as every section.** Both member pages have the shared header
  (`PageHeader`) on the 1280 px page: the roles with their title and a way to
  the member's payments, an order with that way back where a section has its
  title and its details in a side column. Studio's are in its own head and
  workspace, as every area.
- **Money** is written and read by `web/src/app/money.ts` alone, from the
  minor unit and the code. How many decimals a currency has is a table there
  and not `Intl`'s, which gives how amounts are usually written (none for
  HUF) and not how they are counted; it is the server's table, and
  `scripts/test-money.mjs` fails when the two differ. A currency of three
  decimals takes only a last digit of 0. What is typed and could be read two ways
  (`1,000`) is refused, never guessed, and the form says back what members
  will see.
- **An outcome nobody knows yet is said to be so.** An order that isn't
  settled says not to pay again. A refund Stripe never answered shows as not
  known, and the one button there goes on with that refund.
- **Nobody is told they were or weren't charged unless it is known.** A
  failed order says why (`Order.failure`): that the payment page never
  opened, or the payment was refused, so nothing was charged; that a payment
  was taken which didn't match, and where to write to have it back; or, when
  una-rs can't be sure, that the role wasn't given and where to write. One
  left at the provider says that nothing was charged only once the provider
  has said so. An order that charged nothing (a trial, a later start) isn't
  shown as paid, also when it gave nothing, and Studio offers no refund of it.
- **A status says no more than is known.** An open order is "Payment not
  confirmed", since it may be unpaid or still settling. One that failed is
  "Not completed" in its buyer's list, whether the checkout never opened or
  the payment was refused, and its page says which. Studio says it in the
  list too.
- **Past due isn't renewing.** A role whose subscription's last charge failed
  (`past_due` in the standing) is "Yours until" the day it is lost, never
  "renews" on it. An order's page looks for its subscription through as many
  pages of them as there are.
- **Pressed twice, sent once.** Refund, finishing one, and the button that
  confirms a cancellation send one request however often they are pressed
  (`studio/dialogs.tsx`, `studio/payments.tsx`, `groups/confirm.tsx`), and a
  price's button opens one checkout. A refund none of whose answers arrived
  is sent again under the same `Idempotency-Key` when it is pressed again
  for the same amount and reason, so a part isn't given back twice.
- **A refund's dialog says what becomes of the role.** A part leaves it, and
  a part that comes to all that is left takes it back, as a full refund does.

`E2E_ONLY=payments` (`web/scripts/e2e-payments.mjs`) buys, gives up,
cancels, resumes and refunds in a browser against a stand-in for Stripe
(`web/scripts/e2e-stripe.mjs`) that has a checkout page of its own.

## Mails

The buyer is mailed about what was, or is about to be, charged. Each mail
is queued in the transaction of the change it tells of, which happens
once, so whatever arrives twice from Stripe sends one:

| Mail | When |
|---|---|
| Receipt | An order is paid: a one-off purchase, a subscription's charge at checkout, each renewal. It has the item, the amount, the date, the order's number, and until when the role runs, from when a term that waits starts, or until when the subscription is paid. An order that was paid and gave nothing (`undelivered`, `duplicate_subscription`) says that. |
| Trial or later start | A checkout that charged nothing: what will be charged and when. |
| Refund | A refund went through, in Studio or in Stripe's dashboard, full or partial: the amount, and whether the role ends, stays, or runs until another date because something else gives it too. Of a role that still waited to start it says that it won't, not that it was lost. |
| Reminder | Before a charge that may be forgotten, below. |
| Failed charge | A subscription becomes `past_due`: what to do, and until when the role stays. Once for each charge, not for each time Stripe tries. |
| Cancelled | A subscription won't renew: when it ends, and until when the role stays. Of one that is past due, that the charge which failed may still be tried. |
| Ended | A subscription ended, saying so when it was for want of payment, and not when a past-due one was replaced, refunded or cancelled. One that ends when its cancellation said it would sends no second mail. |

- **When a reminder is sent.** `renewal_reminder_days` (7 by default, 0 to
  30, 0 for never; Studio > Settings > Payments) before a subscription's first charge, after a free
  trial or a deferred start, and before each renewal of a period of half a
  year or longer. A trial shorter than twice that is reminded of halfway
  through, and one of two days or less isn't: the mail that began it has
  just said it. Shorter periods, a month or a quarter, get no reminder,
  only their receipts. Nothing is sent for a subscription that is
  cancelled or past due. The `payments.remind` cron looks hourly, and
  `payment_subscriptions.reminded_for` keeps the charge last told of.
- **They can't be switched off.** All are `system` mail, without an
  unsubscribe link, as sign-in mail is.
- **Who gets them.** The account that bought, in its language, at the
  address it has confirmed when the mail is sent, which may have changed
  while it waited; never one that is suspended or deleted. What a queued
  mail is about is kept as ids only, and it is worded when it is sent, from
  the rows as they are then, so one that no longer holds (a failed charge
  paid meanwhile, a cancellation undone, a reminder of a day that has passed)
  isn't sent, and a receipt sent after its order was refunded in full doesn't
  say until when it runs.
- **What isn't in them.** Nothing about how the buyer paid. A payment that
  didn't match its order (`paid_mismatch`) has no receipt: it was charged
  something else than the order says. Stripe is told nothing more of the
  buyer than before.
- **In the app** the buyer is also notified of a failed charge
  (`payments.charge_failed`) and a charge ahead
  (`payments.renewal_ahead`). A member may switch those off; the mails go
  out all the same. They are the site's own notices, with no `actor`.

The button opens the order's page, `/payments/orders/{id}` ("The pages"),
which asks a reader who isn't signed in to do so first; a subscription's
mails open that of its checkout, which says when a charge failed, and leads
to Settings > Payments, where it is cancelled. The notices in the app open
that section. Set Stripe to cancel a
subscription when all tries of a charge have failed: the failed charge's
mail says it ends then. Switch off Stripe's own receipts and reminders to
its customers, or they get both.

## A member's data

An export of a member's data has `payments.json`: the account's orders with
the role terms they gave, its subscriptions and its refunds. It leaves out
Stripe's ids and who of the staff refunded, and why.

## Slices

| Slice | What | State |
|---|---|---|
| PAY1 | Prices of roles (Studio API), checkout of a one-off purchase, Stripe Checkout, the signed webhook, the return check, delivery as role terms, pending orders expired by cron | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY2 | Subscriptions: recurring prices, trials, renewals from `invoice.paid`, cancelling at the period's end, past-due handling | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY2b | One paid role at a time: a new one queued after the current paid term, or `immediate` | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY3 | Refunds (from Studio, and from Stripe's dashboard by webhook) taking back the term; a member's orders and subscriptions; receipts and renewal emails; Studio's orders | Refunds, the order lists, the web app's pages for members and in Studio, receipts and the other mails, the notices in the app and a member's export, built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY4 | Import: UNA's level prices, active subscriptions (kept renewing on the same Stripe account) and order history | |
| PAY5 | Sellers among members: Stripe Connect accounts, commissions; then paid group roles, market items and donations (M17) | |

## Configuration

`[payments]` in `una.toml` (see `una.example.toml`). Without a provider
the routes answer `503 payments_off` and nothing is offered. The Stripe
secret key and the webhook's signing secret are configuration, inline or
as files, never settings, and never logged. Whether keys are live or test
follows from the key (`sk_live_…`, `rk_live_…`). A restricted key also
reads PaymentIntents, invoice payments and refunds: without them a refund
told before its payment is settled fails and is tried again.

`stripe_api_url` sends the calls somewhere else than to Stripe, for tests.
The server refuses to start with it unless the address is on this machine
(`localhost` or a loopback address) and the key is a test key, so a mistake
in a site's configuration can't send its real key anywhere.

The webhook endpoint in Stripe's dashboard sends
`checkout.session.completed`, `checkout.session.expired`,
`checkout.session.async_payment_succeeded`,
`checkout.session.async_payment_failed`, `invoice.paid`,
`invoice.payment_failed`, `customer.subscription.updated`,
`customer.subscription.deleted`, `refund.created`, `refund.updated` and
`refund.failed`.
