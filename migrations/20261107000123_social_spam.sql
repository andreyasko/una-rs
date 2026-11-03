-- What the spam check held or refused, for admins to review the rules.
CREATE TYPE spam_verdict AS ENUM ('held', 'refused');

CREATE TABLE spam_log (
    id         bigint PRIMARY KEY,
    verdict    spam_verdict NOT NULL,
    rule       text NOT NULL,
    account_id bigint REFERENCES accounts (id) ON DELETE CASCADE,
    content_id bigint REFERENCES content (id) ON DELETE SET NULL,
    -- An email domain or a short excerpt; never a whole text.
    detail     text NOT NULL DEFAULT '' CHECK (char_length(detail) <= 300),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX spam_log_recent ON spam_log (id DESC);

-- Recent texts by author, to notice the same text posted again and again.
CREATE UNLOGGED TABLE spam_fingerprints (
    author_id  bigint NOT NULL,
    hash       bytea NOT NULL,
    content_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (author_id, hash, content_id)
);
CREATE INDEX spam_fingerprints_age ON spam_fingerprints (created_at);
