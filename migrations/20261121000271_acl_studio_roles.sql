-- Studio roles (docs/access-model.md, "Studio roles (per account)"): which
-- parts of Studio an account may use, apart from the member roles of
-- `account_roles`, which no longer open Studio.

-- `owner` holds every Studio permission by declaration and has no rows in
-- `studio_role_permissions`; `operator` holds what the site gives it.
-- Sites add their own.
CREATE TABLE studio_roles (
    key         text PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9_]{1,31}$'),
    title       text NOT NULL,
    description text NOT NULL DEFAULT '',
    is_system   boolean NOT NULL DEFAULT false,
    position    integer NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- What each Studio role holds: Studio permissions only, and nothing for
-- `owner`, which can't be narrowed or scoped.
CREATE TABLE studio_role_permissions (
    role       text NOT NULL REFERENCES studio_roles (key) ON DELETE CASCADE,
    permission text NOT NULL CHECK (permission LIKE 'studio.%'),
    PRIMARY KEY (role, permission),
    CHECK (role <> 'owner')
);

-- Who holds which Studio role, by account: Studio is the account's, whichever
-- profile it acts as.
CREATE TABLE account_studio_roles (
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role       text NOT NULL REFERENCES studio_roles (key),
    granted_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    granted_by bigint REFERENCES accounts (id) ON DELETE SET NULL,
    PRIMARY KEY (account_id, role)
);
CREATE INDEX account_studio_roles_role ON account_studio_roles (role, account_id);

-- Sessions carry their account's Studio roles, as they carry its member
-- roles: a change of them drops the account's sessions from every node's
-- cache, with the functions `account_roles` uses.
CREATE TRIGGER account_studio_roles_inserted AFTER INSERT ON account_studio_roles
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_inserted();
CREATE TRIGGER account_studio_roles_updated AFTER UPDATE ON account_studio_roles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_updated();
CREATE TRIGGER account_studio_roles_deleted AFTER DELETE ON account_studio_roles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION identity_roles_deleted();

INSERT INTO studio_roles (key, title, description, is_system, position) VALUES
    ('owner', 'Owner', 'Every part of Studio, the Studio roles and the other owners. A site always has one.', true, 0),
    ('operator', 'Operator', 'The parts of Studio the site gives it.', true, 1);

-- UNA's operator uses the seven categories and manages neither roles nor
-- apps.
INSERT INTO studio_role_permissions (role, permission) VALUES
    ('operator', 'studio.appearance'),
    ('operator', 'studio.structure'),
    ('operator', 'studio.content'),
    ('operator', 'studio.users'),
    ('operator', 'studio.configuration'),
    ('operator', 'studio.extensions'),
    ('operator', 'studio.integrations');

-- Whoever has Studio today keeps it: every account holding the member role
-- `admin` (which opened Studio through `admin.manage`) becomes an owner, for
-- as long as its admin role lasts.
INSERT INTO account_studio_roles (account_id, role, granted_at, expires_at)
SELECT r.account_id, 'owner', r.granted_at, r.expires_at
FROM account_roles r JOIN accounts a ON a.id = r.account_id
WHERE r.role = 'admin' AND a.status <> 'deleted'
  AND (r.expires_at IS NULL OR r.expires_at > now());

-- A site keeps an owner with no end date (`last_owner`): where every owner
-- would have one, the one whose admin role lasts longest keeps the role
-- with none, so the owners can't all run out.
UPDATE account_studio_roles SET expires_at = NULL
WHERE role = 'owner'
  AND account_id = (SELECT s.account_id FROM account_studio_roles s JOIN accounts a ON a.id = s.account_id
                    WHERE s.role = 'owner' AND a.status = 'active'
                    ORDER BY s.expires_at DESC NULLS FIRST, s.account_id LIMIT 1)
  AND NOT EXISTS (SELECT 1 FROM account_studio_roles s JOIN accounts a ON a.id = s.account_id
                  WHERE s.role = 'owner' AND s.expires_at IS NULL AND a.status = 'active');

-- A site that gave `admin.manage` to another member role gave its holders
-- all of Studio. Each such role becomes a Studio role of its key (`_studio`
-- after the key of one named like a built-in Studio role), holding every
-- part of Studio, which the owners alone add to, and the accounts granted
-- the member role hold it until their member role ends. A role given by
-- standing (`member`, `unconfirmed`), which no account is granted, has
-- nobody to carry it to.
CREATE TEMPORARY TABLE studio_from_manage ON COMMIT DROP AS
SELECT p.role AS member_role,
       CASE WHEN p.role IN ('owner', 'operator') THEN p.role || '_studio' ELSE p.role END AS studio_role,
       coalesce(nullif(r.title, ''), p.role) AS title
FROM role_permissions p JOIN roles r ON r.key = p.role
WHERE p.permission = 'admin.manage' AND p.allowed AND p.role <> 'admin';

INSERT INTO studio_roles (key, title, description, position)
SELECT studio_role, title,
       'Every part of Studio, as the member role ' || member_role || ' had it with admin.manage.', 10
FROM studio_from_manage;

INSERT INTO studio_role_permissions (role, permission)
SELECT m.studio_role, p.permission
FROM studio_from_manage m
CROSS JOIN (VALUES ('studio.appearance'), ('studio.structure'), ('studio.content'), ('studio.users'),
                   ('studio.configuration'), ('studio.extensions'), ('studio.integrations'),
                   ('studio.roles'), ('studio.apps')) AS p (permission);

INSERT INTO account_studio_roles (account_id, role, granted_at, expires_at)
SELECT r.account_id, m.studio_role, r.granted_at, r.expires_at
FROM studio_from_manage m
JOIN account_roles r ON r.role = m.member_role
JOIN accounts a ON a.id = r.account_id
WHERE a.status <> 'deleted' AND (r.expires_at IS NULL OR r.expires_at > now());

-- `admin.manage` is retired into the Studio permissions, which member roles
-- can't hold.
DELETE FROM role_permissions WHERE permission = 'admin.manage' OR permission LIKE 'studio.%';

-- The admin API's two-factor switch is Studio's now.
UPDATE settings SET key = 'studio'
WHERE key = 'admin' AND NOT EXISTS (SELECT 1 FROM settings WHERE key = 'studio');
