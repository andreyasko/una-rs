-- Declarative App Packs (bundled zero-DDL TypeManifests + Declared Signals)
-- and budgeted Declared Signals. Zero runtime DDL.

CREATE TABLE app_packs (
    id              BIGINT PRIMARY KEY,
    pack_key        TEXT NOT NULL,
    version         INT NOT NULL DEFAULT 0,
    status          TEXT NOT NULL
                    CHECK (status IN ('draft', 'installed', 'superseded', 'discarded')),
    label_en        TEXT NOT NULL,
    label_ru        TEXT NOT NULL,
    description_en  TEXT NOT NULL DEFAULT '',
    description_ru  TEXT NOT NULL DEFAULT '',
    manifest        JSONB NOT NULL,
    digest          TEXT NOT NULL,
    disabled        BOOLEAN NOT NULL DEFAULT FALSE,
    created_by      BIGINT REFERENCES accounts(id) ON DELETE SET NULL,
    installed_by    BIGINT REFERENCES accounts(id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    installed_at    TIMESTAMPTZ
);

CREATE UNIQUE INDEX idx_app_packs_installed_key
    ON app_packs (pack_key)
    WHERE status = 'installed';

CREATE INDEX idx_app_packs_status_id
    ON app_packs (status, id DESC);

CREATE INDEX idx_app_packs_key_id
    ON app_packs (pack_key, id DESC);

CREATE INDEX idx_app_packs_created_by
    ON app_packs (created_by)
    WHERE created_by IS NOT NULL;

CREATE INDEX idx_app_packs_installed_by
    ON app_packs (installed_by)
    WHERE installed_by IS NOT NULL;

CREATE TABLE declared_signals (
    id              BIGINT PRIMARY KEY,
    signal_key      TEXT NOT NULL UNIQUE,
    pack_key        TEXT,
    label_en        TEXT NOT NULL,
    label_ru        TEXT NOT NULL,
    event_type      TEXT NOT NULL
                    CHECK (event_type IN ('types.item_created', 'config.changed')),
    filter_type_key TEXT,
    action_kind     TEXT NOT NULL
                    CHECK (action_kind IN ('audit_event', 'log_metric')),
    action_config   JSONB NOT NULL DEFAULT '{}'::jsonb,
    daily_budget    INT NOT NULL DEFAULT 100
                    CHECK (daily_budget BETWEEN 1 AND 10000),
    fired_today     INT NOT NULL DEFAULT 0
                    CHECK (fired_today >= 0),
    budget_day      DATE NOT NULL DEFAULT CURRENT_DATE,
    enabled         BOOLEAN NOT NULL DEFAULT TRUE,
    created_by      BIGINT REFERENCES accounts(id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_declared_signals_event
    ON declared_signals (event_type, id DESC)
    WHERE enabled;

CREATE INDEX idx_declared_signals_created_by
    ON declared_signals (created_by)
    WHERE created_by IS NOT NULL;
