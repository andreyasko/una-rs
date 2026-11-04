-- Servers keep signed-in sessions in memory for a few seconds. Whatever
-- changes what a session may do tells every server which account to forget:
-- a sign-out or revoked session, a switched profile, a suspended account, a
-- verified email, a granted or removed role, a profile's status. Sliding a
-- session's expiry forward (every request after a while) announces nothing.
-- A statement touching many accounts tells servers to forget everyone.

CREATE FUNCTION identity_forget_accounts(accounts bigint[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    account bigint;
BEGIN
    IF accounts IS NULL OR cardinality(accounts) = 0 THEN
        RETURN;
    END IF;
    IF cardinality(accounts) > 200 THEN
        PERFORM pg_notify('una_changes', 'ext:identity.sessions');
        RETURN;
    END IF;
    FOREACH account IN ARRAY accounts LOOP
        PERFORM pg_notify('una_changes', 'ext:identity.sessions:' || account);
    END LOOP;
END $$;

CREATE FUNCTION identity_sessions_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT DISTINCT n.account_id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.revoked_at IS DISTINCT FROM n.revoked_at
           OR o.active_profile_id IS DISTINCT FROM n.active_profile_id
           OR o.account_id <> n.account_id
           OR o.kind <> n.kind
           OR n.expires_at < o.expires_at));
    RETURN NULL;
END $$;

CREATE FUNCTION identity_sessions_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- Sessions already over were never kept.
    PERFORM identity_forget_accounts(ARRAY(
        SELECT DISTINCT account_id FROM old_rows
        WHERE revoked_at IS NULL AND expires_at > now()));
    RETURN NULL;
END $$;

CREATE TRIGGER sessions_updated AFTER UPDATE ON sessions
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_sessions_updated();
CREATE TRIGGER sessions_deleted AFTER DELETE ON sessions
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_sessions_deleted();

CREATE FUNCTION identity_accounts_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT n.id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.status IS DISTINCT FROM n.status
           OR o.email_verified_at IS DISTINCT FROM n.email_verified_at
           OR o.locale IS DISTINCT FROM n.locale));
    RETURN NULL;
END $$;

CREATE FUNCTION identity_accounts_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(SELECT id FROM old_rows));
    RETURN NULL;
END $$;

CREATE TRIGGER accounts_updated AFTER UPDATE ON accounts
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_accounts_updated();
CREATE TRIGGER accounts_deleted AFTER DELETE ON accounts
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_accounts_deleted();

CREATE FUNCTION identity_roles_inserted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(SELECT DISTINCT account_id FROM new_rows));
    RETURN NULL;
END $$;

CREATE FUNCTION identity_roles_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT DISTINCT n.account_id FROM new_rows n
        JOIN old_rows o ON o.account_id = n.account_id AND o.role = n.role
        WHERE o.expires_at IS DISTINCT FROM n.expires_at
        UNION
        SELECT account_id FROM new_rows n
        WHERE NOT EXISTS (SELECT 1 FROM old_rows o WHERE o.account_id = n.account_id AND o.role = n.role)
        UNION
        SELECT account_id FROM old_rows o
        WHERE NOT EXISTS (SELECT 1 FROM new_rows n WHERE n.account_id = o.account_id AND n.role = o.role)));
    RETURN NULL;
END $$;

CREATE FUNCTION identity_roles_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(SELECT DISTINCT account_id FROM old_rows));
    RETURN NULL;
END $$;

CREATE TRIGGER account_roles_inserted AFTER INSERT ON account_roles
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_inserted();
CREATE TRIGGER account_roles_updated AFTER UPDATE ON account_roles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_updated();
CREATE TRIGGER account_roles_deleted AFTER DELETE ON account_roles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_deleted();

CREATE FUNCTION identity_profiles_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT DISTINCT n.account_id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.status IS DISTINCT FROM n.status OR o.account_id <> n.account_id));
    RETURN NULL;
END $$;

CREATE FUNCTION identity_profiles_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(SELECT DISTINCT account_id FROM old_rows));
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_updated AFTER UPDATE ON profiles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_profiles_updated();
CREATE TRIGGER profiles_deleted AFTER DELETE ON profiles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_profiles_deleted();
