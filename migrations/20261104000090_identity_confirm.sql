-- When the session's owner last confirmed it's them (password, and a code
-- with two-factor on). Admin changes need a recent confirmation.
ALTER TABLE sessions ADD COLUMN confirmed_at timestamptz;
