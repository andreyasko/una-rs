-- When the account was last used: fan-out skips accounts idle for longer
-- than `identity.dormant_days`, and their home feed is rebuilt when they
-- come back.
ALTER TABLE accounts ADD COLUMN active_at timestamptz NOT NULL DEFAULT now();

UPDATE accounts a SET active_at = GREATEST(
    a.created_at,
    a.last_login_at,
    (SELECT max(s.last_seen_at) FROM sessions s WHERE s.account_id = a.id)
);
