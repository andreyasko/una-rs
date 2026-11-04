-- Studio's launcher: the site's order and featured apps (shown in every
-- admin's dock), and each admin's own bookmarks. Apps are named by Studio
-- (`settings`, `module:posts`); unknown names are kept and ignored.

CREATE TABLE studio_apps (
    app      text PRIMARY KEY CHECK (char_length(app) BETWEEN 1 AND 64),
    position integer NOT NULL DEFAULT 0,
    featured boolean NOT NULL DEFAULT false
);

CREATE TABLE studio_bookmarks (
    account_id bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    app        text NOT NULL CHECK (char_length(app) BETWEEN 1 AND 64),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (account_id, app)
);

-- The dashboard counts who's online from recent session activity.
CREATE INDEX sessions_seen ON sessions (last_seen_at);
