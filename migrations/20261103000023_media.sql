-- Uploaded files. An upload belongs to its uploader until it's attached to
-- content; unattached uploads expire and are deleted with their objects.

CREATE TYPE media_kind AS ENUM ('image', 'video', 'audio', 'file');
CREATE TYPE media_state AS ENUM ('processing', 'ready', 'failed');

CREATE TABLE media (
    id            bigint PRIMARY KEY,
    account_id    bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    owner_id      bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    kind          media_kind NOT NULL,
    -- Sniffed from the bytes, never taken from the client.
    mime          text NOT NULL,
    size          bigint NOT NULL CHECK (size > 0),
    width         integer,
    height        integer,
    original_name text NOT NULL DEFAULT '' CHECK (char_length(original_name) <= 255),
    storage_key   text NOT NULL UNIQUE,
    state         media_state NOT NULL,
    -- {"thumb": {"key", "mime", "width", "height"}, ...}
    variants      jsonb NOT NULL DEFAULT '{}'::jsonb,
    content_id    bigint REFERENCES content (id) ON DELETE SET NULL,
    position      smallint NOT NULL DEFAULT 0,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz
);

CREATE INDEX media_content ON media (content_id, position) WHERE content_id IS NOT NULL;
CREATE INDEX media_expiring ON media (expires_at) WHERE content_id IS NULL;
CREATE INDEX media_account ON media (account_id, created_at DESC);
