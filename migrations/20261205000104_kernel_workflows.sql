-- Durable multi-step workflows on Postgres (una_kernel::workflow):
-- checkpointed step replay, non-blocking durable sleeps (`wait_until`), and
-- event / digest-bound approval pauses (`wait_for_event` / `wait_for_approval`).
-- Driven by `kernel.workflow_run` on the existing `jobs` table so suspended
-- workflows hold zero worker threads across deploys and restarts.

CREATE TYPE workflow_status AS ENUM (
    'running',
    'waiting',
    'completed',
    'failed',
    'cancelled'
);

CREATE TYPE workflow_step_status AS ENUM (
    'completed',
    'waiting',
    'failed'
);

CREATE TABLE workflows (
    id           bigint PRIMARY KEY,
    kind         text NOT NULL CHECK (char_length(kind) BETWEEN 1 AND 128),
    status       workflow_status NOT NULL DEFAULT 'running',
    input        jsonb NOT NULL DEFAULT '{}'::jsonb,
    output       jsonb,
    error        text,
    unique_key   text,
    wait_kind    text CHECK (wait_kind IN ('sleep', 'event', 'approval')),
    wait_step    text,
    wait_key     text,
    wait_digest  text,
    wait_payload jsonb,
    wake_at      timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    finished_at  timestamptz
);

-- Keyset pagination newest-first, plus filtered status and kind listings.
CREATE INDEX workflows_status_id ON workflows (status, id DESC);
CREATE INDEX workflows_kind_id ON workflows (kind, id DESC);
-- Fast signal routing to workflows waiting on a named event key.
CREATE INDEX workflows_waiting_event
    ON workflows (wait_key)
    WHERE status = 'waiting' AND wait_kind = 'event';
-- Optional idempotent deduplication while a workflow is active.
CREATE UNIQUE INDEX workflows_unique_active
    ON workflows (kind, unique_key)
    WHERE unique_key IS NOT NULL AND status IN ('running', 'waiting');

CREATE TABLE workflow_steps (
    workflow_id bigint NOT NULL REFERENCES workflows (id) ON DELETE CASCADE,
    step_key    text NOT NULL CHECK (char_length(step_key) BETWEEN 1 AND 128),
    status      workflow_step_status NOT NULL,
    output      jsonb,
    error       text,
    attempts    integer NOT NULL DEFAULT 1,
    started_at  timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    PRIMARY KEY (workflow_id, step_key)
);
