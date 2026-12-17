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
  (JPY, KRW, …) count whole units.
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
  refund. Adaptive Pricing (the buyer paying in their own currency) keeps
  the session's amount and currency the price's own, so it matches.
- **A delivery that may succeed later is tried again.** If delivering a
  paid order fails for a reason that may pass (the database, ids), nothing
  is committed and the job or the buyer's return settles it again. If the
  seller refuses (the price or the profile is gone), the order stays paid
  with `failure = 'undelivered'` for staff.
- **No transaction is held across a call to Stripe.** The pending order
  commits first; the session is created with the order's id as
  `Idempotency-Key`, so a retried call can't make a second one.

Stripe sends the buyer back to the web app's `/payments/orders/{id}`
(`?cancelled=1` when they gave up), whose page calls `confirmOrder` and
shows the order; that page comes with PAY3.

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
  trial's checkout charges nothing and its order is paid at 0.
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

A subscription's period is set, not added: a member who still has time
left from a one-off purchase and then subscribes pays for days that
overlap it. The next slice starts the subscription where the paid term
ends.

A profile holds one paid role at a time, as in UNA: buying another
starts it when the current paid term ends, or now for a price marked
`immediate`, which cancels the old subscription. That ladder is the next
slice of PAY2; until it lands, two paid roles run side by side.

## Slices

| Slice | What | State |
|---|---|---|
| PAY1 | Prices of roles (Studio API), checkout of a one-off purchase, Stripe Checkout, the signed webhook, the return check, delivery as role terms, pending orders expired by cron | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY2 | Subscriptions: recurring prices, trials, renewals from `invoice.paid`, cancelling at the period's end, past-due handling | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY2b | One paid role at a time: a new one queued after the current paid term, or `immediate` | |
| PAY3 | Refunds (from Studio, and from Stripe's dashboard by webhook) taking back the term; a member's orders and subscriptions; receipts and renewal emails; Studio's orders | |
| PAY4 | Import: UNA's level prices, active subscriptions (kept renewing on the same Stripe account) and order history | |
| PAY5 | Sellers among members: Stripe Connect accounts, commissions; then paid group roles, market items and donations (M17) | |

## Configuration

`[payments]` in `una.toml` (see `una.example.toml`). Without a provider
the routes answer `503 payments_off` and nothing is offered. The Stripe
secret key and the webhook's signing secret are configuration, inline or
as files, never settings, and never logged. Whether keys are live or test
follows from the key (`sk_live_…`, `rk_live_…`).

The webhook endpoint in Stripe's dashboard sends
`checkout.session.completed`, `checkout.session.expired`,
`checkout.session.async_payment_succeeded`,
`checkout.session.async_payment_failed`, `invoice.paid`,
`invoice.payment_failed`, `customer.subscription.updated` and
`customer.subscription.deleted`.
