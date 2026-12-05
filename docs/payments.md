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

## Slices

| Slice | What | State |
|---|---|---|
| PAY1 | Prices of roles (Studio API), checkout of a one-off purchase, Stripe Checkout, the signed webhook, the return check, delivery as role terms, pending orders expired by cron | Built against a fake of Stripe's API; not yet run in Stripe's test mode |
| PAY2 | Subscriptions: recurring prices, trials, renewals from `invoice.paid`, cancelling at the period's end, past-due handling; whether a new paid role replaces another or runs beside it | |
| PAY3 | Refunds (from Studio, and from Stripe's dashboard by webhook) taking back the term; a member's orders and subscriptions; receipts and renewal emails; Studio's orders | |
| PAY4 | Import: UNA's level prices, active subscriptions (kept renewing on the same Stripe account) and order history | |
| PAY5 | Sellers among members: Stripe Connect accounts, commissions; then paid group roles, market items and donations (M17) | |

## Configuration

`[payments]` in `una.toml` (see `una.example.toml`). Without a provider
the routes answer `503 payments_off` and nothing is offered. The Stripe
secret key and the webhook's signing secret are configuration, inline or
as files, never settings, and never logged. Whether keys are live or test
follows from the key (`sk_live_…`, `rk_live_…`).
