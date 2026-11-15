-- What `una seed` has written, so a run that stopped continues from the
-- last chunk it finished instead of starting over. Empty outside load-test
-- databases.

-- The run's options and the moment its ids and dates are counted from: a
-- run that continues must draw the same world.
CREATE TABLE seed_runs (
    id          boolean PRIMARY KEY DEFAULT true CHECK (id),
    options     jsonb NOT NULL,
    now_ms      bigint NOT NULL,
    started_at  timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz
);

-- One row per finished chunk, written in the chunk's own transaction.
CREATE TABLE seed_chunks (
    step    text NOT NULL,
    first   bigint NOT NULL,
    rows    bigint NOT NULL,
    secs    real NOT NULL,
    done_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (step, first)
);
