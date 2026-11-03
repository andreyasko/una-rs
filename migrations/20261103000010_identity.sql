-- Identity: accounts, sign-in sessions, one-time tokens, two-factor
-- credentials and profiles.

CREATE TYPE account_status AS ENUM ('active', 'suspended', 'deleted');

CREATE TABLE accounts (
    id                  bigint PRIMARY KEY,
    email               citext NOT NULL UNIQUE,
    email_verified_at   timestamptz,
    -- PHC string (argon2id), or `una-legacy$<salt>$<sha1>` for imported
    -- accounts until their first sign-in rehashes it. NULL: no password.
    password_hash       text,
    password_changed_at timestamptz,
    status              account_status NOT NULL DEFAULT 'active',
    locale              text NOT NULL DEFAULT 'en',
    last_login_at       timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

CREATE TYPE profile_kind AS ENUM ('person', 'organization', 'group');
CREATE TYPE profile_status AS ENUM ('active', 'pending', 'suspended');

-- A person, organization or group. Groups are contexts other profiles
-- post into; they belong to the account that created them.
CREATE TABLE profiles (
    id           bigint PRIMARY KEY,
    account_id   bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    kind         profile_kind NOT NULL,
    handle       citext UNIQUE CHECK (handle ~ '^[a-z0-9_]{3,30}$'),
    display_name text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 100),
    about        text NOT NULL DEFAULT '' CHECK (char_length(about) <= 5000),
    status       profile_status NOT NULL DEFAULT 'active',
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX profiles_account ON profiles (account_id, id);

CREATE TYPE session_kind AS ENUM ('web', 'native');

-- The active profile is per session, so each device chooses its own.
CREATE TABLE sessions (
    id                bigint PRIMARY KEY,
    account_id        bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    token_hash        bytea NOT NULL UNIQUE,
    kind              session_kind NOT NULL,
    active_profile_id bigint REFERENCES profiles (id) ON DELETE SET NULL,
    ip                text,
    user_agent        text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    last_seen_at      timestamptz NOT NULL DEFAULT now(),
    expires_at        timestamptz NOT NULL,
    revoked_at        timestamptz
);

CREATE INDEX sessions_account ON sessions (account_id) WHERE revoked_at IS NULL;
CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TYPE token_purpose AS ENUM ('email_verify', 'password_reset', 'mfa_challenge');

-- Single-use, purpose-bound secrets. Only their SHA-256 is stored.
CREATE TABLE auth_tokens (
    id         bigint PRIMARY KEY,
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    purpose    token_purpose NOT NULL,
    token_hash bytea NOT NULL UNIQUE,
    data       jsonb NOT NULL DEFAULT '{}'::jsonb,
    attempts   integer NOT NULL DEFAULT 0,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX auth_tokens_open ON auth_tokens (account_id, purpose) WHERE used_at IS NULL;
CREATE INDEX auth_tokens_expiry ON auth_tokens (expires_at);

-- TOTP secret, encrypted with a key derived from the server secret.
CREATE TABLE totp_credentials (
    account_id     bigint PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    secret_enc     bytea NOT NULL,
    enabled_at     timestamptz,
    last_used_step bigint,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE recovery_codes (
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    code_hash  bytea NOT NULL,
    used_at    timestamptz,
    PRIMARY KEY (account_id, code_hash)
);
