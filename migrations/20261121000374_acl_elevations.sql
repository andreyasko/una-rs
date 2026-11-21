-- Elevations: a holder of a sensitive permission opening it for a while,
-- with a reason, on one session (`POST /me/elevations`). Reads under one
-- are audited with its id. A new table: its keys lock `accounts` and
-- `sessions` only while it is created.
CREATE TABLE elevations (
    id            bigint PRIMARY KEY,
    account_id    bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    session_id    bigint NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    profile_id    bigint,
    permission    text NOT NULL,
    reason        text NOT NULL,
    reason_choice text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    ended_at      timestamptz
);
-- A session's open elevations, read once per request by its holders; also
-- the key to sessions.
CREATE INDEX elevations_session ON elevations (session_id, permission) WHERE ended_at IS NULL;
CREATE INDEX elevations_session_all ON elevations (session_id);
CREATE INDEX elevations_account ON elevations (account_id);
