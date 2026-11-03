-- Posts: long-form content. The shared row in `content` carries author,
-- audience, state and counters; this table carries what's specific.

CREATE TABLE post_categories (
    id         bigint PRIMARY KEY,
    slug       citext NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9-]{1,48}$'),
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    position   integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE posts (
    id              bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    title           text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    summary         text NOT NULL DEFAULT '' CHECK (char_length(summary) <= 500),
    -- Sanitized on write; safe to render.
    body_html       text NOT NULL CHECK (char_length(body_html) <= 200000),
    body_text       text NOT NULL,
    cover_media_id  bigint REFERENCES media (id) ON DELETE SET NULL,
    category_id     bigint REFERENCES post_categories (id) ON DELETE SET NULL,
    reading_minutes smallint NOT NULL DEFAULT 1,
    revision        integer NOT NULL DEFAULT 1
);
CREATE INDEX posts_category ON posts (category_id, id DESC) WHERE category_id IS NOT NULL;

-- Every saved version, including the first. UNA kept no edit history.
CREATE TABLE post_revisions (
    post_id    bigint NOT NULL REFERENCES posts (id) ON DELETE CASCADE,
    revision   integer NOT NULL,
    editor_id  bigint REFERENCES profiles (id) ON DELETE SET NULL,
    title      text NOT NULL,
    summary    text NOT NULL,
    body_html  text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (post_id, revision)
);

CREATE INDEX content_posts_recent ON content (published_at DESC, id DESC) WHERE kind = 'post' AND state = 'published';
CREATE INDEX content_updated ON content (kind, updated_at DESC, id DESC) WHERE state = 'published';
