-- no-transaction
-- Everything recorded about one account, newest first (`listAudit`'s
-- `subject_account`): what was done to it, and each read of its private
-- data. Built concurrently, admin_audit holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS admin_audit_subject_account
    ON admin_audit (subject_account_id, id DESC) WHERE subject_account_id IS NOT NULL;
