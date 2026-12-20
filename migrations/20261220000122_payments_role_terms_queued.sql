-- no-transaction
-- Queued terms the cron starts when they are due (docs/payments.md, PAY2b).
-- Built concurrently, role_terms holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS role_terms_queued
    ON role_terms (starts_at)
    WHERE queued AND ended_at IS NULL;
