-- Codes emailed to sign in with. One is for the address it went to and works
-- only with the secret the browser that asked for it holds (`flow_hash`).
-- The address may be nobody's yet, so a row names no account.
CREATE TABLE sign_in_codes (
    id         bigint PRIMARY KEY,
    flow_hash  bytea NOT NULL UNIQUE,
    email      citext NOT NULL,
    -- Keyed with the server's secret. NULL: nothing was sent, and every code
    -- is wrong, which whoever asked isn't told.
    code_mac   text,
    attempts   integer NOT NULL DEFAULT 0,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX sign_in_codes_expiry ON sign_in_codes (expires_at);
