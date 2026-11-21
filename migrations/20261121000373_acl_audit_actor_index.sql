-- no-transaction
-- What one account did, newest first (`listAudit`'s `actor`). Built
-- concurrently, admin_audit holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS admin_audit_actor
    ON admin_audit (account_id, id DESC) WHERE account_id IS NOT NULL;
