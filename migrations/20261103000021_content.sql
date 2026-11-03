-- Shared content: every post, discussion, feed post and comment is a row
-- here, so reactions, comments, reports and visibility work the same way
-- for all of them. Kind-specific columns live in each module's own table,
-- keyed by the same id.

CREATE TYPE audience AS ENUM ('public', 'members', 'followers', 'friends', 'context', 'private');
CREATE TYPE content_state AS ENUM ('draft', 'scheduled', 'processing', 'published', 'hidden', 'deleted');
CREATE TYPE moderation_state AS ENUM ('approved', 'pending', 'rejected');

CREATE TABLE content (
    id               bigint PRIMARY KEY,
    kind             text NOT NULL,
    author_id        bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- Shown without its author to everyone but the author and staff.
    anonymous        boolean NOT NULL DEFAULT false,
    -- The group (or other context profile) it was posted into.
    context_id       bigint REFERENCES profiles (id) ON DELETE CASCADE,
    -- Who may see it. For content in a context this is already resolved
    -- from the context's own visibility when the content is written.
    audience         audience NOT NULL,
    state            content_state NOT NULL,
    moderation       moderation_state NOT NULL DEFAULT 'approved',
    publish_at       timestamptz,
    published_at     timestamptz,
    featured_at      timestamptz,
    comments_enabled boolean NOT NULL DEFAULT true,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    CHECK (audience <> 'context' OR context_id IS NOT NULL)
);

CREATE INDEX content_author ON content (author_id, id DESC) WHERE state = 'published';
CREATE INDEX content_context ON content (context_id, id DESC) WHERE state = 'published' AND context_id IS NOT NULL;
CREATE INDEX content_public ON content (kind, id DESC)
    WHERE state = 'published' AND audience = 'public' AND moderation = 'approved';
CREATE INDEX content_scheduled ON content (publish_at) WHERE state = 'scheduled';
CREATE INDEX content_moderation ON content (id) WHERE moderation = 'pending';
CREATE INDEX content_featured ON content (kind, featured_at DESC) WHERE featured_at IS NOT NULL;

-- Counters, kept apart from `content` so frequent increments don't rewrite
-- the wide row. Changed in the same transaction as the event they count.
CREATE TABLE content_stats (
    content_id bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    comments   integer NOT NULL DEFAULT 0,
    reactions  integer NOT NULL DEFAULT 0,
    reposts    integer NOT NULL DEFAULT 0,
    views      bigint NOT NULL DEFAULT 0,
    favorites  integer NOT NULL DEFAULT 0,
    reports    integer NOT NULL DEFAULT 0,
    score_up   integer NOT NULL DEFAULT 0,
    score_down integer NOT NULL DEFAULT 0
);
