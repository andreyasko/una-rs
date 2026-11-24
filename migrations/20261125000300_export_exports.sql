-- Download your data (docs/web-member-settings.md, S3): an account's
-- exports. One is asked for with `POST /me/export`, built by the
-- `export.build` job a part at a time (`parts_done`, so a build that stops
-- carries on where it was), kept `export.keep_days` once ready and then
-- deleted with its file by `export.prune`. Rows go with the account's
-- deletion (`export.forget_account`), the files with them.
CREATE TYPE export_state AS ENUM ('building', 'ready', 'failed');

CREATE TABLE exports (
    id           bigint PRIMARY KEY,
    account_id   bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    state        export_state NOT NULL DEFAULT 'building',
    -- The sources whose part is written to storage, by name.
    parts_done   text[] NOT NULL DEFAULT '{}',
    -- Runs of the build so far; the third that fails marks it failed.
    attempts     integer NOT NULL DEFAULT 0,
    -- The archive, once ready.
    storage_key  text,
    size         bigint,
    requested_at timestamptz NOT NULL DEFAULT now(),
    ready_at     timestamptz,
    failed_at    timestamptz,
    -- When the row and its file go: `keep_days` after it was ready or
    -- failed; NULL while it is building.
    expires_at   timestamptz,
    CHECK ((state = 'ready') = (storage_key IS NOT NULL AND ready_at IS NOT NULL))
);

-- The latest of an account's (`GET /me/export`, the once-a-day check), and
-- the key to `accounts`.
CREATE INDEX exports_account_time ON exports (account_id, requested_at DESC);
-- One building at a time for an account.
CREATE UNIQUE INDEX exports_one_building ON exports (account_id) WHERE state = 'building';
-- What the pruning job deletes.
CREATE INDEX exports_expiry ON exports (expires_at) WHERE expires_at IS NOT NULL;
