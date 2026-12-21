-- Subscriptions (docs/payments.md, PAY2): prices that renew each period,
-- with a trial, the subscriptions bought with them, and an order for each
-- paid renewal.

-- A recurring price renews each period until cancelled; a trial gives the
-- first days free. Stripe allows a period of at most three years.
ALTER TABLE role_prices
    ADD COLUMN recurring  boolean NOT NULL DEFAULT false,
    ADD COLUMN trial_days integer NOT NULL DEFAULT 0 CHECK (trial_days BETWEEN 0 AND 365),
    ADD CONSTRAINT role_prices_recurring_period CHECK (NOT recurring OR period_unit IS NOT NULL),
    ADD CONSTRAINT role_prices_trial_recurring CHECK (trial_days = 0 OR recurring);

-- One subscription at the provider, made when its checkout settles. It
-- keeps what it renews as it was sold, and outlives the buyer's account.
CREATE TABLE payment_subscriptions (
    id                   bigint PRIMARY KEY,
    -- The checkout's order.
    order_id             bigint NOT NULL UNIQUE REFERENCES payment_orders (id) ON DELETE CASCADE,
    account_id           bigint REFERENCES accounts (id) ON DELETE SET NULL,
    profile_id           bigint REFERENCES profiles (id) ON DELETE SET NULL,
    item_kind            text NOT NULL,
    item_id              bigint NOT NULL,
    -- What one profile holds one subscription to at a time: the role, for
    -- `roles.price`.
    item_group           text NOT NULL,
    title                text NOT NULL,
    amount               bigint NOT NULL CHECK (amount > 0),
    currency             text NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    period_unit          text NOT NULL CHECK (period_unit IN ('day', 'week', 'month', 'year')),
    period_count         integer NOT NULL CHECK (period_count BETWEEN 1 AND 1000),
    provider             text NOT NULL,
    live                 boolean NOT NULL,
    -- The provider's subscription (`sub_…`).
    provider_ref         text NOT NULL,
    status               text NOT NULL
                         CHECK (status IN ('trialing', 'active', 'past_due', 'ended')),
    -- It ends when the paid period does, renewing no more.
    cancel_at_period_end boolean NOT NULL DEFAULT false,
    -- Paid (or free on trial) until.
    current_period_end   timestamptz NOT NULL,
    trial_end            timestamptz,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    ended_at             timestamptz
);
CREATE UNIQUE INDEX payment_subscriptions_ref ON payment_subscriptions (provider, provider_ref);
-- One live subscription per profile and group: two checkouts that settle
-- at once can't both renew.
CREATE UNIQUE INDEX payment_subscriptions_live ON payment_subscriptions (profile_id, item_kind, item_group)
    WHERE status <> 'ended' AND profile_id IS NOT NULL;
CREATE INDEX payment_subscriptions_account ON payment_subscriptions (account_id, id DESC)
    WHERE account_id IS NOT NULL;
CREATE INDEX payment_subscriptions_profile ON payment_subscriptions (profile_id)
    WHERE profile_id IS NOT NULL;
-- The cron looks again at live subscriptions past their period.
CREATE INDEX payment_subscriptions_due ON payment_subscriptions (current_period_end)
    WHERE status <> 'ended';

-- An order is a checkout, or a renewal the provider charged: the invoice
-- it paid, and the subscription it renewed. A checkout's order copies
-- whether the price renews, its trial and what it subscribes to.
ALTER TABLE payment_orders
    ADD COLUMN recurring       boolean NOT NULL DEFAULT false,
    ADD COLUMN trial_days      integer NOT NULL DEFAULT 0,
    -- What the subscription it starts is to, as payment_subscriptions has.
    ADD COLUMN item_group      text,
    ADD COLUMN invoice_ref     text,
    ADD COLUMN subscription_id bigint REFERENCES payment_subscriptions (id) ON DELETE SET NULL;
-- Their indexes are built concurrently in the next two files, payment_orders
-- holding rows.
