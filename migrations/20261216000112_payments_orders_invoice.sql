-- no-transaction
-- A renewal's invoice is settled once (docs/payments.md, PAY2). Built
-- concurrently, payment_orders holding rows.
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS payment_orders_invoice
    ON payment_orders (provider, invoice_ref)
    WHERE invoice_ref IS NOT NULL;
