ALTER TYPE agent_provider_kind ADD VALUE IF NOT EXISTS 'scripted';
ALTER TYPE agent_run_status ADD VALUE IF NOT EXISTS 'awaiting_approval';
ALTER TYPE agent_run_status ADD VALUE IF NOT EXISTS 'stopped';

CREATE TABLE agent_budget_usage (
    day date PRIMARY KEY,
    reserved_tokens bigint NOT NULL DEFAULT 0,
    used_tokens bigint NOT NULL DEFAULT 0,
    high_severity_actions integer NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TYPE agent_rule_mode AS ENUM ('enforced', 'advisory');

CREATE TABLE agent_rules (
    id bigint PRIMARY KEY,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 120),
    mode agent_rule_mode NOT NULL,
    kind text NOT NULL,
    config jsonb NOT NULL DEFAULT '{}'::jsonb,
    guidance text NOT NULL DEFAULT '',
    enabled boolean NOT NULL DEFAULT true,
    created_by bigint REFERENCES accounts(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX agent_rules_enabled ON agent_rules (enabled, mode, id DESC);
CREATE INDEX agent_rules_created_by ON agent_rules (created_by) WHERE created_by IS NOT NULL;

CREATE TYPE agent_approval_status AS ENUM ('pending', 'approved', 'rejected', 'cancelled');

CREATE TABLE agent_approvals (
    id bigint PRIMARY KEY,
    run_id bigint NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
    agent_id bigint NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    tool_name text NOT NULL,
    severity text NOT NULL,
    input_json text NOT NULL,
    rehearsal_summary text NOT NULL DEFAULT '',
    digest text NOT NULL,
    status agent_approval_status NOT NULL DEFAULT 'pending',
    decided_by bigint REFERENCES accounts(id) ON DELETE SET NULL,
    decision_note text,
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz
);

CREATE INDEX agent_approvals_status_id ON agent_approvals (status, id DESC);
CREATE INDEX agent_approvals_run_id ON agent_approvals (run_id);
CREATE INDEX agent_approvals_agent_id ON agent_approvals (agent_id);
CREATE INDEX agent_approvals_decided_by ON agent_approvals (decided_by) WHERE decided_by IS NOT NULL;
