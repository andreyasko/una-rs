CREATE TYPE config_revision_status AS ENUM ('draft', 'published', 'discarded');

CREATE TABLE config_revisions (
    id bigint PRIMARY KEY,
    revision integer UNIQUE,
    base_revision integer NOT NULL DEFAULT 0,
    status config_revision_status NOT NULL DEFAULT 'draft',
    title text NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 120),
    summary text NOT NULL DEFAULT '',
    operations jsonb NOT NULL,
    before_snapshot jsonb,
    after_snapshot jsonb,
    digest text NOT NULL,
    created_by bigint REFERENCES accounts(id) ON DELETE SET NULL,
    published_by bigint REFERENCES accounts(id) ON DELETE SET NULL,
    rolled_back_from integer,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz
);

CREATE INDEX config_revisions_status_id
    ON config_revisions (status, id DESC);
CREATE INDEX config_revisions_revision_desc
    ON config_revisions (revision DESC) WHERE revision IS NOT NULL;
CREATE INDEX config_revisions_created_by
    ON config_revisions (created_by) WHERE created_by IS NOT NULL;
CREATE INDEX config_revisions_published_by
    ON config_revisions (published_by) WHERE published_by IS NOT NULL;
