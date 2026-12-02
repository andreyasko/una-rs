-- `Idempotency-Key` records belong to the account now, not to the session
-- that sent them, and are kept a week (`http.idempotency_key_days`): a
-- client may send a write again after signing in anew, or days later, and
-- get the first answer back instead of doing it twice. The record also
-- names the profile the first request acted as; the key sent again acting
-- as another answers `422 idempotency_key_other_profile`.
--
-- The table keeps its shape, so servers of the last release, which still
-- write rows by session while a rolling upgrade runs, go on working: their
-- `scope` is a SHA-256 (32 bytes), an account's is its id (8 bytes), and
-- the two never meet.

-- The profile the first request acted as; null when the session acted as
-- none (and on a server without accounts).
ALTER TABLE idempotency_keys ADD COLUMN profile_id bigint;

-- A deleted account's kept answers go when it is marked deleted, by
-- whatever path marks it (the API, the importer, SQL), as its links to
-- sign-in providers do: they are what its writes answered, kept a week.
CREATE FUNCTION idempotency_keys_forget_deleted() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM idempotency_keys WHERE scope = int8send(NEW.id);
    RETURN NULL;
END;
$$;

CREATE TRIGGER accounts_deleted_forget_idempotency_keys
    AFTER UPDATE OF status ON accounts
    FOR EACH ROW
    WHEN (NEW.status = 'deleted' AND OLD.status IS DISTINCT FROM 'deleted')
    EXECUTE FUNCTION idempotency_keys_forget_deleted();

COMMENT ON COLUMN idempotency_keys.scope IS
    'Whose key: int8send(accounts.id) for a signed-in session; SHA-256 of the credential where no module checks sessions.';

-- Today's records, a day's at most, go to the accounts of the sessions that
-- made them, with the profile each session acts as now, so a write sent
-- again across the upgrade is still answered once. Where one account used
-- one key in two sessions, the newer record stays. Records of sessions gone
-- were never going to be replayed, and the prune takes them.
WITH owned AS (
    SELECT k.scope, k.key, s.account_id, s.active_profile_id,
           row_number() OVER (PARTITION BY s.account_id, k.key
                              ORDER BY k.created_at DESC, k.scope) AS n
    FROM idempotency_keys k
    JOIN sessions s ON s.token_hash = k.scope
), dropped AS (
    DELETE FROM idempotency_keys k
    USING owned o
    WHERE o.n > 1 AND k.scope = o.scope AND k.key = o.key
)
UPDATE idempotency_keys k
SET scope = int8send(o.account_id), profile_id = o.active_profile_id
FROM owned o
WHERE o.n = 1 AND k.scope = o.scope AND k.key = o.key;
