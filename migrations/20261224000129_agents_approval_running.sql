-- An approval is claimed before its tool runs, so two decisions at once
-- run it once: `running` from the claim until the result is recorded.
ALTER TYPE agent_approval_status ADD VALUE IF NOT EXISTS 'running' AFTER 'pending';
