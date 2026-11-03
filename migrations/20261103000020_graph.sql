-- The social graph between person and organization profiles.

CREATE TABLE follows (
    follower_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    followee_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (follower_id, followee_id),
    CHECK (follower_id <> followee_id)
);
CREATE INDEX follows_followee ON follows (followee_id, created_at DESC, follower_id DESC);
CREATE INDEX follows_follower ON follows (follower_id, created_at DESC, followee_id DESC);

CREATE TABLE friend_requests (
    from_id    bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    to_id      bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (from_id, to_id),
    CHECK (from_id <> to_id)
);
CREATE INDEX friend_requests_to ON friend_requests (to_id, created_at DESC, from_id DESC);

-- One row per pair, smaller id first.
CREATE TABLE friendships (
    a_id       bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    b_id       bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (a_id, b_id),
    CHECK (a_id < b_id)
);
CREATE INDEX friendships_b ON friendships (b_id, a_id);

CREATE TABLE blocks (
    blocker_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    blocked_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (blocker_id, blocked_id),
    CHECK (blocker_id <> blocked_id)
);
CREATE INDEX blocks_blocked ON blocks (blocked_id, blocker_id);

-- Muted profiles stay connected but drop out of the muter's feeds.
CREATE TABLE mutes (
    muter_id   bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    muted_id   bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (muter_id, muted_id),
    CHECK (muter_id <> muted_id)
);

CREATE TABLE profile_stats (
    profile_id bigint PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    followers  integer NOT NULL DEFAULT 0,
    following  integer NOT NULL DEFAULT 0,
    friends    integer NOT NULL DEFAULT 0
);
