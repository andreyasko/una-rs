-- no-transaction
-- The invitations sent to a deleted account's address, found as it is
-- deleted (`invites_forget_address`).
CREATE INDEX CONCURRENTLY IF NOT EXISTS invites_email
    ON invites (email)
    WHERE email IS NOT NULL;
