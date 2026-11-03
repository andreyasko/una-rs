-- Interactions shared by every kind of content.

-- A comment is content too (kind `comment`), so it gets reactions,
-- reports and visibility like anything else.
CREATE TABLE comments (
    id        bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    target_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    parent_id bigint REFERENCES comments (id) ON DELETE CASCADE,
    depth     smallint NOT NULL DEFAULT 0,
    body      text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 10000),
    replies   integer NOT NULL DEFAULT 0,
    pinned_at timestamptz,
    edited_at timestamptz
);
CREATE INDEX comments_target ON comments (target_id, id) WHERE parent_id IS NULL;
CREATE INDEX comments_parent ON comments (parent_id, id);

-- One reaction per profile per item; a like is just the kind `like`.
CREATE TABLE reactions (
    target_id  bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    kind       text NOT NULL CHECK (kind ~ '^[a-z_]{1,24}$'),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (target_id, profile_id)
);
CREATE INDEX reactions_people ON reactions (target_id, created_at DESC, profile_id DESC);

CREATE TABLE reaction_counts (
    target_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    kind      text NOT NULL,
    count     integer NOT NULL CHECK (count >= 0),
    PRIMARY KEY (target_id, kind)
);

CREATE TABLE votes (
    target_id  bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    value      smallint NOT NULL CHECK (value IN (-1, 1)),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (target_id, profile_id)
);

CREATE TABLE favorites (
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    content_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, content_id)
);
CREATE INDEX favorites_recent ON favorites (profile_id, created_at DESC, content_id DESC);

CREATE TYPE report_reason AS ENUM ('spam', 'abuse', 'harassment', 'sexual', 'violence', 'illegal', 'misinformation', 'other');
CREATE TYPE report_status AS ENUM ('open', 'dismissed', 'actioned');

CREATE TABLE reports (
    id          bigint PRIMARY KEY,
    target_id   bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    reporter_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    reason      report_reason NOT NULL,
    note        text NOT NULL DEFAULT '' CHECK (char_length(note) <= 1000),
    status      report_status NOT NULL DEFAULT 'open',
    handled_by  bigint REFERENCES accounts (id) ON DELETE SET NULL,
    handled_at  timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, reporter_id)
);
CREATE INDEX reports_open ON reports (id) WHERE status = 'open';

-- Who viewed what today, to count each viewer once a day. Pruned daily.
CREATE UNLOGGED TABLE view_marks (
    content_id bigint NOT NULL,
    viewer     text NOT NULL,
    day        date NOT NULL,
    PRIMARY KEY (content_id, viewer, day)
);

CREATE TABLE tags (
    id   bigint PRIMARY KEY,
    name citext NOT NULL UNIQUE CHECK (char_length(name) BETWEEN 1 AND 64)
);

CREATE TABLE content_tags (
    content_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    tag_id     bigint NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    PRIMARY KEY (content_id, tag_id)
);
CREATE INDEX content_tags_tag ON content_tags (tag_id, content_id DESC);

CREATE TABLE content_mentions (
    content_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    PRIMARY KEY (content_id, profile_id)
);
CREATE INDEX content_mentions_profile ON content_mentions (profile_id, content_id DESC);
