-- One paid role at a time (docs/payments.md, PAY2b) and refunds (PAY3).
-- No checks are added to tables that hold rows: each would read the whole
-- table under its lock, and the module alone writes these columns.

-- A price that replaces the buyer's other paid roles now, rather than
-- starting when their paid time ends.
ALTER TABLE role_prices ADD COLUMN immediate boolean NOT NULL DEFAULT false;

ALTER TABLE payment_orders
    -- Copied from the price.
    ADD COLUMN immediate       boolean NOT NULL DEFAULT false,
    -- A subscription's checkout whose first charge waits for the buyer's
    -- paid time to end: the item starts then.
    ADD COLUMN starts_at       timestamptz,
    -- What was refunded of it, in its currency's minor unit: refunds that
    -- succeeded or may still.
    ADD COLUMN refunded_amount bigint NOT NULL DEFAULT 0,
    -- When it was refunded in full and what it gave was taken back.
    ADD COLUMN refunded_at     timestamptz;

ALTER TABLE payment_subscriptions ADD COLUMN starts_at timestamptz;

ALTER TABLE role_terms
    -- Paid for, and starting when the profile's other paid time ends.
    ADD COLUMN queued    boolean NOT NULL DEFAULT false,
    -- Taken back before its end: `refunded`, or `replaced` by a price
    -- bought to start at once.
    ADD COLUMN ended_at  timestamptz,
    ADD COLUMN ended_why text;

-- Money given back for an order, from Studio or the provider's dashboard.
CREATE TABLE payment_refunds (
    id           bigint PRIMARY KEY,
    order_id     bigint NOT NULL REFERENCES payment_orders (id) ON DELETE CASCADE,
    provider     text NOT NULL,
    -- The provider's refund (`re_…`), once it made one.
    provider_ref text,
    amount       bigint NOT NULL CHECK (amount > 0),
    currency     text NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    -- `opening` until the provider answers; `failed` when it refused.
    status       text NOT NULL CHECK (status IN ('opening', 'pending', 'requires_action',
                                                 'succeeded', 'failed', 'canceled')),
    reason       text CHECK (reason IN ('duplicate', 'fraudulent', 'requested_by_customer')),
    -- Who refunded it in Studio; NULL for one made at the provider.
    by_account   bigint REFERENCES accounts (id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX payment_refunds_ref ON payment_refunds (provider, provider_ref)
    WHERE provider_ref IS NOT NULL;
CREATE INDEX payment_refunds_order ON payment_refunds (order_id, id);
CREATE INDEX payment_refunds_by ON payment_refunds (by_account) WHERE by_account IS NOT NULL;
