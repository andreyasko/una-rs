-- The UNA importer's bookkeeping. Imported rows get ids derived from their
-- original creation time (node ids 480 and up), so a re-run produces the
-- same ids; this table maps legacy ids to them for references between
-- entities, deletions on full runs, and redirects from legacy URLs.
CREATE TABLE import_ids (
    entity      text NOT NULL,
    legacy_id   bigint NOT NULL,
    id          bigint NOT NULL,
    imported_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (entity, legacy_id)
);
CREATE INDEX import_ids_target ON import_ids (id);

-- Where each entity's last run got to: the source's `changed` time or
-- highest id, so the next run reads only what's new.
CREATE TABLE import_marks (
    entity     text PRIMARY KEY,
    mark       bigint NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE import_runs (
    id          bigint PRIMARY KEY,
    source      text NOT NULL,
    full_run    boolean NOT NULL,
    started_at  timestamptz NOT NULL,
    finished_at timestamptz NOT NULL DEFAULT now(),
    report      jsonb NOT NULL
);
