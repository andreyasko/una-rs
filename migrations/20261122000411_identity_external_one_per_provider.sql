-- no-transaction
-- An account has one link to a provider: its settings list one per provider, and unlinking names the provider. It leads on the account, as the index it replaces does.
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS external_identities_account_provider ON external_identities (account_id, provider);
