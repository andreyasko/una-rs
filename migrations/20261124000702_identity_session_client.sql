-- The OAuth client (`[oauth] clients`, its `client_id`) whose token a
-- session is, so the sessions list names the app (`SessionSummary.client`).
-- NULL for a session signed in to directly.
ALTER TABLE sessions ADD COLUMN oauth_client text;
