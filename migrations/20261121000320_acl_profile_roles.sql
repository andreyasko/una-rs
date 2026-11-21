-- Member roles belong to profiles (docs/access-model.md, A4), as UNA's
-- membership levels belong to profiles (`sys_acl_levels_members.IDMember`).
-- A request acts with its profile's roles and its account's: the account's
-- own roles (`account_roles`) are what belongs to the person, not to one
-- profile, and hold whichever profile it acts as.

-- UNA's level 2, *Account*: what an account acting as no profile holds in
-- place of `member`, with the roles granted to the account itself. It
-- follows from being signed in, as `member` does, and is never granted. A
-- site that made a role of this key has to rename it first.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM roles WHERE key = 'account') THEN
        RAISE EXCEPTION 'this site has a role named account, which una-rs now gives every signed-in account: rename it (a new role holding what it holds, its holders given the new one) and run the migrations again';
    END IF;
END $$;

-- It goes before `member`, which it stands in for, and the roles from
-- `member` on move one down, so that no two share a place.
UPDATE roles SET position = position + 1
WHERE position >= (SELECT position FROM roles WHERE key = 'member');

INSERT INTO roles (key, is_system, title, description, position) VALUES
    ('account', true, 'Account',
     'An account acting as no profile: it may manage itself and make a profile, and nothing that needs one.',
     (SELECT position - 1 FROM roles WHERE key = 'member'));

-- Roles of person and organization profiles. Groups keep roles of their
-- own (`group_members`) and hold none of these.
CREATE TABLE profile_roles (
    profile_id  bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- The profile's account, which the role counts for (the last-admin
    -- guard, Studio's list of holders): set from the profile by the
    -- trigger below, whatever an insert says.
    account_id  bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role        text NOT NULL REFERENCES roles (key) ON DELETE CASCADE,
    granted_at  timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz,
    granted_by  bigint REFERENCES accounts (id) ON DELETE SET NULL,
    -- When the holder was told the role is about to end.
    reminded_at timestamptz,
    PRIMARY KEY (profile_id, role)
);
-- Studio lists the accounts holding a role, newest first, and the guard
-- finds the admins.
CREATE INDEX profile_roles_role ON profile_roles (role, account_id);
CREATE INDEX profile_roles_account ON profile_roles (account_id);
CREATE INDEX profile_roles_expiring ON profile_roles (expires_at)
    WHERE expires_at IS NOT NULL AND reminded_at IS NULL;

-- Only person and organization profiles hold these, whatever writes them:
-- a group's row would count for its account (the last-admin guard) and
-- never be used, since nobody acts as a group.
CREATE FUNCTION acl_profile_roles_account() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    holder record;
BEGIN
    SELECT account_id, kind INTO holder FROM profiles WHERE id = NEW.profile_id;
    IF FOUND AND holder.kind::text NOT IN ('person', 'organization') THEN
        RAISE EXCEPTION 'profile % is a %: only person and organization profiles hold member roles',
            NEW.profile_id, holder.kind
            USING ERRCODE = 'check_violation';
    END IF;
    NEW.account_id := holder.account_id;
    RETURN NEW;
END $$;

CREATE TRIGGER profile_roles_account BEFORE INSERT OR UPDATE OF profile_id, account_id ON profile_roles
    FOR EACH ROW EXECUTE FUNCTION acl_profile_roles_account();

-- A profile that changes accounts (by hand: nothing here moves one) takes
-- its roles along.
CREATE FUNCTION acl_profiles_moved() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE profile_roles r SET account_id = n.account_id
    FROM new_rows n JOIN old_rows o ON o.id = n.id
    WHERE r.profile_id = n.id AND o.account_id <> n.account_id;
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_moved_roles AFTER UPDATE ON profiles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION acl_profiles_moved();

-- A profile that changes accounts drops the sessions of the account it
-- left too, which may be acting as it with its roles.
CREATE OR REPLACE FUNCTION identity_profiles_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT n.account_id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.status IS DISTINCT FROM n.status OR o.account_id <> n.account_id
        UNION
        SELECT o.account_id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.account_id <> n.account_id));
    RETURN NULL;
END $$;

-- Sessions carry their profile's roles: a change drops the sessions of the
-- profile's account from every node's cache.
CREATE FUNCTION identity_profile_roles_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT n.account_id FROM new_rows n
        JOIN old_rows o ON o.profile_id = n.profile_id AND o.role = n.role
        WHERE o.expires_at IS DISTINCT FROM n.expires_at OR o.account_id <> n.account_id
        UNION
        SELECT o.account_id FROM new_rows n
        JOIN old_rows o ON o.profile_id = n.profile_id AND o.role = n.role
        WHERE o.account_id <> n.account_id
        UNION
        SELECT account_id FROM new_rows n
        WHERE NOT EXISTS (SELECT 1 FROM old_rows o WHERE o.profile_id = n.profile_id AND o.role = n.role)
        UNION
        SELECT account_id FROM old_rows o
        WHERE NOT EXISTS (SELECT 1 FROM new_rows n WHERE n.profile_id = o.profile_id AND n.role = o.role)));
    RETURN NULL;
END $$;

CREATE TRIGGER profile_roles_inserted AFTER INSERT ON profile_roles
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_inserted();
CREATE TRIGGER profile_roles_updated AFTER UPDATE ON profile_roles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_profile_roles_updated();
CREATE TRIGGER profile_roles_deleted AFTER DELETE ON profile_roles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_deleted();

-- The roles accounts hold today move to their profiles, where UNA keeps
-- levels: every role but `admin` goes to each of the account's person and
-- organization profiles, whatever their status (a pending or suspended
-- profile holds it, as UNA's does, and its status outweighs it while it
-- lasts), with its grant and end as they were, and leaves the account. A
-- row the importer gave (its record of the account names the role with
-- the row's `granted_at`) goes only to the account's imported profiles,
-- where UNA has the levels it came from and the importer's records follow
-- it (below); a profile made here gets none of it, as nothing would ever
-- take it away again. An account with no such profile keeps the row as
-- its own. `admin` stays the account's: it came from `una admin
-- grant-role` or from UNA's Master, which is the account's, and the
-- last-admin guard counts it there.
CREATE TEMPORARY TABLE moving_roles ON COMMIT DROP AS
SELECT r.account_id, r.role, r.granted_at, r.expires_at, r.granted_by, r.reminded_at,
       EXISTS (SELECT 1 FROM import_ids i
               WHERE i.entity = 'account_role' AND i.id = r.account_id
                 AND (i.written -> 'roles' ->> r.role)::timestamptz = r.granted_at) AS imported
FROM account_roles r
WHERE r.role <> 'admin';

-- One term of one role is reminded about once: the first copy (the
-- account's oldest profile it goes to) keeps the reminder as it was, and
-- the others count as reminded.
INSERT INTO profile_roles (profile_id, account_id, role, granted_at, expires_at, granted_by, reminded_at)
SELECT p.id, p.account_id, m.role, m.granted_at, m.expires_at, m.granted_by,
       CASE WHEN m.expires_at IS NULL
                 OR row_number() OVER (PARTITION BY m.account_id, m.role ORDER BY p.id) = 1
            THEN m.reminded_at
            ELSE coalesce(m.reminded_at, now()) END
FROM moving_roles m
JOIN profiles p ON p.account_id = m.account_id AND p.kind IN ('person', 'organization')
WHERE NOT m.imported
   OR EXISTS (SELECT 1 FROM import_ids ip WHERE ip.entity = 'profile' AND ip.id = p.id);

-- What went to a profile leaves the account (the table is new: each of
-- its rows is a copy).
DELETE FROM account_roles r
WHERE r.role <> 'admin'
  AND EXISTS (SELECT 1 FROM profile_roles c WHERE c.account_id = r.account_id AND c.role = r.role);

-- What the importer remembers follows its rows: the roles it granted an
-- account, other than `admin`, become its grants on each of that account's
-- imported person and organization profiles, with the same `granted_at` as
-- the rows copied there, so that a later run follows UNA per profile and,
-- with `--full`, takes a role from the profiles UNA doesn't give it to. A
-- role whose row stayed the account's (it has no imported profile) stays
-- in the account's record, so that `--full` takes it from the account.
CREATE TEMPORARY TABLE import_account_roles ON COMMIT DROP AS
SELECT i.legacy_id, i.id AS account_id,
       coalesce(i.written -> 'roles', '{}'::jsonb) - 'admin' AS roles,
       coalesce(i.written -> 'removed', '[]'::jsonb) - 'admin' AS removed
FROM import_ids i
WHERE i.entity = 'account_role' AND i.written IS NOT NULL;

INSERT INTO import_ids (entity, legacy_id, id, written)
SELECT 'profile_role', ip.legacy_id, p.id,
       jsonb_strip_nulls(jsonb_build_object(
           'roles', a.roles,
           'removed', CASE WHEN a.removed = '[]'::jsonb THEN NULL ELSE a.removed END))
FROM import_account_roles a
JOIN profiles p ON p.account_id = a.account_id AND p.kind IN ('person', 'organization')
JOIN import_ids ip ON ip.entity = 'profile' AND ip.id = p.id
WHERE a.roles <> '{}'::jsonb OR a.removed <> '[]'::jsonb
ON CONFLICT (entity, legacy_id) DO NOTHING;

UPDATE import_ids i
SET written = jsonb_strip_nulls(jsonb_build_object(
        'roles', coalesce((SELECT jsonb_object_agg(e.key, e.value)
                           FROM jsonb_each(i.written -> 'roles') e
                           WHERE e.key = 'admin'
                              OR EXISTS (SELECT 1 FROM account_roles r
                                         WHERE r.account_id = i.id AND r.role = e.key)), '{}'::jsonb),
        'removed', CASE WHEN coalesce(i.written -> 'removed', '[]'::jsonb) ? 'admin'
                        THEN '["admin"]'::jsonb END))
WHERE i.entity = 'account_role' AND i.written IS NOT NULL
  AND EXISTS (SELECT 1 FROM profiles p
              WHERE p.account_id = i.id AND p.kind IN ('person', 'organization'));

DELETE FROM import_ids
WHERE entity = 'account_role' AND written IS NOT NULL
  AND coalesce(written -> 'roles', '{}'::jsonb) = '{}'::jsonb
  AND coalesce(written -> 'removed', '[]'::jsonb) = '[]'::jsonb;
