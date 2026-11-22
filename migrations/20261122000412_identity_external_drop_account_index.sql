-- no-transaction
-- The unique index on (account_id, provider) finds an account's links.
DROP INDEX CONCURRENTLY IF EXISTS external_identities_account;
