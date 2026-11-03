-- Roles, per-site permission overrides, role assignments and quota usage.
-- Default grants are declared in code by each module; rows here override them.

CREATE TABLE roles (
    key        text PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9_]{1,31}$'),
    is_system  boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now()
);

INSERT INTO roles (key, is_system) VALUES
    ('guest', true), ('unconfirmed', true), ('pending', true), ('suspended', true),
    ('member', true), ('premium', true), ('moderator', true), ('admin', true);

CREATE TABLE role_permissions (
    role              text NOT NULL REFERENCES roles (key) ON DELETE CASCADE,
    permission        text NOT NULL,
    allowed           boolean NOT NULL,
    quota_count       integer CHECK (quota_count > 0),
    quota_period_secs integer CHECK (quota_period_secs > 0),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (role, permission),
    CHECK ((quota_count IS NULL) = (quota_period_secs IS NULL))
);

-- Roles held on top of `member`. Assigned per account, so switching
-- profiles never changes what a person may do.
CREATE TABLE account_roles (
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role       text NOT NULL REFERENCES roles (key) ON DELETE CASCADE,
    granted_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    granted_by bigint REFERENCES accounts (id) ON DELETE SET NULL,
    PRIMARY KEY (account_id, role)
);

CREATE TABLE permission_usage (
    account_id   bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    permission   text NOT NULL,
    window_start timestamptz NOT NULL,
    used         integer NOT NULL,
    PRIMARY KEY (account_id, permission, window_start)
);

CREATE INDEX permission_usage_window ON permission_usage (window_start);
