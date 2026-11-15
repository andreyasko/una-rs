-- A module outside una-rs versions its files with the UTC time they were
-- written, never in hour 00, which is the platform's, and creates and
-- alters only its own tables.
CREATE TABLE hello_greetings (
    id bigint PRIMARY KEY,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    body text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- A profile's greetings, counted against the limit; deleting a profile
-- finds its greetings here too.
CREATE INDEX hello_greetings_profile ON hello_greetings (profile_id);
