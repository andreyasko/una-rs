-- no-transaction
-- Everything recorded about one item, newest first (`listAudit`'s
-- `subject_item`). Built concurrently, admin_audit holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS admin_audit_subject_item
    ON admin_audit (subject_item_id, id DESC) WHERE subject_item_id IS NOT NULL;
