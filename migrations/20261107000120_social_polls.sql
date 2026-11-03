-- A poll any item can carry: at most one per item, deleted with it.
CREATE TABLE polls (
    id             bigint PRIMARY KEY,
    content_id     bigint NOT NULL UNIQUE REFERENCES content (id) ON DELETE CASCADE,
    question       text NOT NULL CHECK (char_length(question) BETWEEN 1 AND 300),
    -- Counts are shown only to people who voted, the author and staff.
    hidden_results boolean NOT NULL DEFAULT false,
    voters         integer NOT NULL DEFAULT 0 CHECK (voters >= 0),
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE poll_options (
    id       bigint PRIMARY KEY,
    poll_id  bigint NOT NULL REFERENCES polls (id) ON DELETE CASCADE,
    position smallint NOT NULL,
    title    text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    votes    integer NOT NULL DEFAULT 0 CHECK (votes >= 0),
    UNIQUE (poll_id, position)
);

-- One vote per profile per poll; votes are final, as in UNA.
CREATE TABLE poll_votes (
    poll_id    bigint NOT NULL REFERENCES polls (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    option_id  bigint NOT NULL REFERENCES poll_options (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (poll_id, profile_id)
);
CREATE INDEX poll_votes_profile ON poll_votes (profile_id);
