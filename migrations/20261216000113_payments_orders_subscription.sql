-- no-transaction
-- A subscription's renewals, and its key's index so deleting one doesn't
-- scan payment_orders. Built concurrently, payment_orders holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS payment_orders_subscription
    ON payment_orders (subscription_id)
    WHERE subscription_id IS NOT NULL;
