-- Timeline: activities (something was posted or reposted), each profile's
-- home inbox, hot scores, and the timeline's own short posts.
--
-- Who may see an activity is decided by its object's row in `content`
-- through the shared visibility rule; activities copy no audience, so
-- edits, group visibility changes and category limits apply at once.

CREATE TYPE activity_verb AS ENUM ('posted', 'reposted');

CREATE TABLE activities (
    id           bigint PRIMARY KEY,
    verb         activity_verb NOT NULL,
    actor_id     bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- The author of anonymous content: never shown, never put on their
    -- timeline, never fanned out to their followers.
    actor_hidden boolean NOT NULL DEFAULT false,
    object_id    bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    -- The timeline it appears on: the actor's, or the group it was posted
    -- in. NULL for anonymous content outside groups.
    owner_id     bigint REFERENCES profiles (id) ON DELETE CASCADE,
    context_id   bigint REFERENCES profiles (id) ON DELETE CASCADE,
    -- Too many followers or members to copy into inboxes: home feeds read
    -- it from here instead.
    pull_actor   boolean NOT NULL DEFAULT false,
    pull_context boolean NOT NULL DEFAULT false,
    -- Top of its owner's timeline.
    pinned_at    timestamptz,
    -- Top of the public feed.
    sticky_at    timestamptz,
    -- Top of everyone's home feed.
    promoted_at  timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now()
);
-- One `posted` per item, so a retried event never posts twice; one repost
-- per profile and item.
CREATE UNIQUE INDEX activities_posted ON activities (object_id) WHERE verb = 'posted';
CREATE UNIQUE INDEX activities_reposted ON activities (actor_id, object_id) WHERE verb = 'reposted';
CREATE INDEX activities_owner ON activities (owner_id, id DESC) WHERE owner_id IS NOT NULL;
CREATE INDEX activities_actor ON activities (actor_id, id DESC) WHERE NOT actor_hidden;
CREATE INDEX activities_context ON activities (context_id, id DESC) WHERE context_id IS NOT NULL;
CREATE INDEX activities_pull_actor ON activities (actor_id, id DESC) WHERE pull_actor;
CREATE INDEX activities_pull_context ON activities (context_id, id DESC) WHERE pull_context;
CREATE INDEX activities_pinned ON activities (owner_id, pinned_at DESC) WHERE pinned_at IS NOT NULL;
CREATE INDEX activities_sticky ON activities (sticky_at DESC) WHERE sticky_at IS NOT NULL;
CREATE INDEX activities_promoted ON activities (promoted_at DESC) WHERE promoted_at IS NOT NULL;

CREATE TYPE feed_reason AS ENUM ('self', 'followed', 'context');

-- Each profile's home feed, written when activities happen. Hash
-- partitions keep each profile's rows together and the indexes small.
CREATE TABLE feed_inbox (
    profile_id  bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    activity_id bigint NOT NULL REFERENCES activities (id) ON DELETE CASCADE,
    actor_id    bigint NOT NULL,
    context_id  bigint,
    reason      feed_reason NOT NULL,
    PRIMARY KEY (profile_id, activity_id)
) PARTITION BY HASH (profile_id);
CREATE TABLE feed_inbox_0 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 0);
CREATE TABLE feed_inbox_1 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 1);
CREATE TABLE feed_inbox_2 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 2);
CREATE TABLE feed_inbox_3 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 3);
CREATE TABLE feed_inbox_4 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 4);
CREATE TABLE feed_inbox_5 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 5);
CREATE TABLE feed_inbox_6 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 6);
CREATE TABLE feed_inbox_7 PARTITION OF feed_inbox FOR VALUES WITH (MODULUS 8, REMAINDER 7);
-- Removing someone's activities after an unfollow or a block.
CREATE INDEX feed_inbox_actor ON feed_inbox (profile_id, actor_id);
-- Removing a group's activities after leaving it.
CREATE INDEX feed_inbox_context ON feed_inbox (profile_id, context_id) WHERE context_id IS NOT NULL;
-- Trimming old rows.
CREATE INDEX feed_inbox_age ON feed_inbox (activity_id);

-- Recent posts ranked by engagement, recomputed in place by a cron job.
-- UNA truncated and rebuilt its hot table, so the feed was empty while it ran.
CREATE TABLE hot_scores (
    activity_id bigint PRIMARY KEY REFERENCES activities (id) ON DELETE CASCADE,
    score       double precision NOT NULL,
    computed_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX hot_scores_rank ON hot_scores (score DESC, activity_id DESC);

-- Short posts written on a timeline.
CREATE TABLE feed_posts (
    id        bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    -- Sanitized on write; safe to render.
    body_html text NOT NULL CHECK (char_length(body_html) <= 40000),
    body_text text NOT NULL,
    edited_at timestamptz
);
