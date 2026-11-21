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

-- `admin.manage` is retired into the Studio permissions, which member roles
-- can't hold.
DELETE FROM role_permissions WHERE permission = 'admin.manage' OR permission LIKE 'studio.%';

-- The admin API's two-factor switch is Studio's now.
UPDATE settings SET key = 'studio'
WHERE key = 'admin' AND NOT EXISTS (SELECT 1 FROM settings WHERE key = 'studio');
