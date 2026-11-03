-- Discussions: forum threads. Replies are comments on the discussion, so
-- reactions, reports, mentions and search work on them as on any comment.

CREATE TABLE discussion_categories (
    id          bigint PRIMARY KEY,
    parent_id   bigint REFERENCES discussion_categories (id) ON DELETE RESTRICT,
    slug        citext NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9-]{1,48}$'),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 500),
    -- Roles that see the category and its discussions; NULL for everyone.
    -- A subcategory never shows more than its parent.
    visible_to  text[],
    position    integer NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    CHECK (parent_id <> id)
);
CREATE INDEX discussion_categories_parent ON discussion_categories (parent_id) WHERE parent_id IS NOT NULL;

CREATE TABLE discussions (
    id               bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    title            text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    -- Sanitized on write; safe to render.
    body_html        text NOT NULL CHECK (char_length(body_html) <= 100000),
    body_text        text NOT NULL,
    category_id      bigint REFERENCES discussion_categories (id) ON DELETE SET NULL,
    pinned_at        timestamptz,
    locked_at        timestamptz,
    -- Questions can be marked resolved, optionally by an answering reply.
    resolvable       boolean NOT NULL DEFAULT false,
    resolved_at      timestamptz,
    resolved_by      bigint REFERENCES profiles (id) ON DELETE SET NULL,
    answer_id        bigint REFERENCES comments (id) ON DELETE SET NULL,
    last_reply_id    bigint REFERENCES comments (id) ON DELETE SET NULL,
    last_reply_by    bigint REFERENCES profiles (id) ON DELETE SET NULL,
    -- The opening post's time until someone replies.
    last_activity_at timestamptz NOT NULL DEFAULT now(),
    CHECK (resolvable OR resolved_at IS NULL)
);
CREATE INDEX discussions_activity ON discussions (last_activity_at DESC, id DESC);
CREATE INDEX discussions_category ON discussions (category_id, last_activity_at DESC, id DESC) WHERE category_id IS NOT NULL;
CREATE INDEX discussions_pinned ON discussions (pinned_at DESC) WHERE pinned_at IS NOT NULL;

-- People told about new replies. UNA kept a subscribers connection but
-- never notified it.
CREATE TABLE discussion_subscriptions (
    discussion_id bigint NOT NULL REFERENCES discussions (id) ON DELETE CASCADE,
    profile_id    bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (discussion_id, profile_id)
);
CREATE INDEX discussion_subscriptions_by_profile ON discussion_subscriptions (profile_id, discussion_id);

-- How far each profile has read. Reply ids are time-ordered, so replies
-- after `last_read_id` are unread; 0 means only the opening post was read.
CREATE TABLE discussion_reads (
    profile_id    bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    discussion_id bigint NOT NULL REFERENCES discussions (id) ON DELETE CASCADE,
    last_read_id  bigint NOT NULL DEFAULT 0,
    read_at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, discussion_id)
);

-- Every reply on an item, nested or not, in order: unread counts and the
-- last reply.
CREATE INDEX comments_target_all ON comments (target_id, id);
