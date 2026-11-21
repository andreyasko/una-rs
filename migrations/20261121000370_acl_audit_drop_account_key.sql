-- An audit row outlives its actor: accounts aren't deleted today, and when
-- erasure comes the record of what they did stays (an opaque id), so the
-- key that would rewrite rows on a delete goes. Alone in its file:
-- dropping the key locks `accounts` as well as `admin_audit`, and only for
-- the catalog change.
ALTER TABLE admin_audit DROP CONSTRAINT IF EXISTS admin_audit_account_id_fkey;
