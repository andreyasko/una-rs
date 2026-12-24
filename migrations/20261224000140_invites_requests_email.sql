-- no-transaction
-- The requests for an invitation from a deleted account's address, found as
-- it is deleted (`invites_forget_address`): decided ones too, which the
-- unique index on pending ones doesn't hold.
CREATE INDEX CONCURRENTLY IF NOT EXISTS invite_requests_email
    ON invite_requests (email);
