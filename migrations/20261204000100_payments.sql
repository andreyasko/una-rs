-- Payments (docs/payments.md): prices of roles, orders, the role terms
-- payments granted, and the provider events already taken in.

-- What buying a role gives. A price is never edited, only switched off and
-- replaced, so an order's copy and the row it came from agree.
CREATE TABLE role_prices (
    id           bigint PRIMARY KEY,
    role         text NOT NULL REFERENCES roles (key) ON DELETE CASCADE,
    -- In the currency's minor unit (cents); whole units for zero-decimal
    -- currencies.
    amount       bigint NOT NULL CHECK (amount > 0),
    currency     text NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    -- The term a purchase gives; both NULL for the role for good.
    period_unit  text CHECK (period_unit IN ('day', 'week', 'month', 'year')),
    period_count integer CHECK (period_count BETWEEN 1 AND 1000),
    active       boolean NOT NULL DEFAULT true,
    created_by   bigint REFERENCES accounts (id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    CHECK ((period_unit IS NULL) = (period_count IS NULL))
);
CREATE INDEX role_prices_role ON role_prices (role, amount);
CREATE INDEX role_prices_created_by ON role_prices (created_by) WHERE created_by IS NOT NULL;

-- One purchase. It keeps what was sold (title, amount, currency, term) as
-- it was, and outlives the buyer's account and the price.
CREATE TABLE payment_orders (
    id            bigint PRIMARY KEY,
    account_id    bigint REFERENCES accounts (id) ON DELETE SET NULL,
    profile_id    bigint REFERENCES profiles (id) ON DELETE SET NULL,
    -- Who is paid: NULL for the site, the only seller so far.
    payee_id      bigint REFERENCES profiles (id) ON DELETE SET NULL,
    -- The seller's kind of item (`roles.price`) and the item.
    item_kind     text NOT NULL,
    item_id       bigint NOT NULL,
    title         text NOT NULL,
    amount        bigint NOT NULL CHECK (amount > 0),
    currency      text NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    period_unit   text CHECK (period_unit IN ('day', 'week', 'month', 'year')),
    period_count  integer CHECK (period_count BETWEEN 1 AND 1000),
    provider      text NOT NULL,
    -- Whether it went through the provider's live mode, not its test mode.
    live          boolean NOT NULL,
    status        text NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'paid', 'expired', 'failed')),
    -- The provider's checkout (a Checkout Session) and payment (a
    -- PaymentIntent), once known.
    checkout_ref  text,
    payment_ref   text,
    -- Why a failed order failed: a stable code, never the provider's prose.
    failure       text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    paid_at       timestamptz,
    CHECK ((period_unit IS NULL) = (period_count IS NULL))
);
CREATE UNIQUE INDEX payment_orders_checkout ON payment_orders (provider, checkout_ref)
    WHERE checkout_ref IS NOT NULL;
CREATE UNIQUE INDEX payment_orders_payment ON payment_orders (provider, payment_ref)
    WHERE payment_ref IS NOT NULL;
CREATE INDEX payment_orders_account ON payment_orders (account_id, id DESC)
    WHERE account_id IS NOT NULL;
CREATE INDEX payment_orders_profile ON payment_orders (profile_id) WHERE profile_id IS NOT NULL;
CREATE INDEX payment_orders_payee ON payment_orders (payee_id) WHERE payee_id IS NOT NULL;
-- Whether a price was ever sold (it can't be deleted then).
CREATE INDEX payment_orders_item ON payment_orders (item_kind, item_id);
-- The cron finds pending orders whose checkout has lapsed.
CREATE INDEX payment_orders_pending ON payment_orders (expires_at) WHERE status = 'pending';

-- A term of a role that a paid order gave a profile: what a refund takes
-- back, and never what an admin granted.
CREATE TABLE role_terms (
    order_id   bigint PRIMARY KEY REFERENCES payment_orders (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    role       text NOT NULL REFERENCES roles (key) ON DELETE CASCADE,
    starts_at  timestamptz NOT NULL,
    -- NULL for the role for good.
    ends_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX role_terms_profile ON role_terms (profile_id, role);
CREATE INDEX role_terms_role ON role_terms (role);

-- Provider events taken in, so one sent again is acted on once. Ids only:
-- what an event says is fetched from the provider when it is acted on.
CREATE TABLE payment_events (
    provider    text NOT NULL,
    event_id    text NOT NULL,
    kind        text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, event_id)
);
CREATE INDEX payment_events_received ON payment_events (received_at);
