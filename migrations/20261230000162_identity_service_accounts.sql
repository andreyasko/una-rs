-- Each service that acts on the site, such as an AI agent, gets an account
-- of its own. They shared one, `services@una.invalid`, and what goes by
-- account (whose item it is, quotas, storage) went for all of them at once.
--
-- One statement, which changes nothing where there is no such account, so
-- it can be run again: a server of the last release still running during
-- the upgrade puts the services it makes under the shared account, which it
-- makes anew (docs/upgrade.md).
DO $$
DECLARE
    shared bigint;
BEGIN
    SELECT id INTO shared FROM accounts
    WHERE email = 'services@una.invalid' AND password_hash IS NULL AND status <> 'deleted'
    FOR UPDATE;
    IF NOT FOUND THEN
        RETURN;
    END IF;

    -- A service's account takes its profile's id: ids are never made twice,
    -- so no account has it. It is as old as the service, and holds what the
    -- shared account was given for all of them. What was used of a quota
    -- isn't known by service, so each starts with its own unused.
    INSERT INTO accounts (id, email, email_verified_at, status, locale, email_notifications, email_news,
                          created_at, active_at)
    SELECT p.id, 'service-' || p.id || '@una.invalid', a.email_verified_at, a.status, a.locale,
           a.email_notifications, a.email_news, p.created_at, a.active_at
    FROM profiles p JOIN accounts a ON a.id = p.account_id
    WHERE p.account_id = shared AND p.kind <> 'group' AND p.status <> 'deleted';

    INSERT INTO account_roles (account_id, role, granted_at, expires_at, granted_by, reminded_at)
    SELECT p.id, r.role, r.granted_at, r.expires_at, r.granted_by, r.reminded_at
    FROM profiles p JOIN account_roles r ON r.account_id = p.account_id
    WHERE p.account_id = shared AND p.kind <> 'group' AND p.status <> 'deleted';

    INSERT INTO account_studio_roles (account_id, role, granted_at, expires_at, granted_by)
    SELECT p.id, r.role, r.granted_at, r.expires_at, r.granted_by
    FROM profiles p JOIN account_studio_roles r ON r.account_id = p.account_id
    WHERE p.account_id = shared AND p.kind <> 'group' AND p.status <> 'deleted';

    -- Its profile's roles follow it (`acl_profiles_moved`), and the bytes
    -- counted per account follow the files (`media_account_storage`). The
    -- session keeps its token.
    UPDATE profiles SET account_id = id
    WHERE account_id = shared AND kind <> 'group' AND status <> 'deleted';
    UPDATE media m SET account_id = p.id
    FROM profiles p WHERE p.id = m.owner_id AND p.account_id = p.id AND m.account_id = shared;
    UPDATE sessions s SET account_id = p.id
    FROM profiles p WHERE p.id = s.active_profile_id AND p.account_id = p.id AND s.account_id = shared;

    -- Nobody is left under the shared one, so it is closed as any account
    -- is; `identity.erase_earlier` erases what is left of it.
    UPDATE sessions SET revoked_at = now() WHERE account_id = shared AND revoked_at IS NULL;
    UPDATE accounts
    SET status = 'deleted', email = 'deleted-' || id || '@deleted.invalid', email_verified_at = NULL,
        updated_at = now()
    WHERE id = shared;
END $$;
