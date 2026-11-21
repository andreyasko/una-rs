-- no-transaction
-- One kind of change, newest first (`listAudit`'s `action`: a whole
-- action, or its family, the part before its first dot, both read by the
-- family). Built concurrently, admin_audit holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS admin_audit_action
    ON admin_audit (split_part(action, '.', 1), id DESC);
