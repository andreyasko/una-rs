-- Job kinds paused by an operator (`una jobs pause <kind>`). Every worker
-- skips queued jobs whose kind is listed here until `una jobs resume <kind>`
-- removes it.
CREATE TABLE paused_job_kinds (
    kind      text PRIMARY KEY,
    paused_at timestamptz NOT NULL DEFAULT now()
);
