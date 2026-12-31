-- Who is told of what is written: of new threads in a channel, and of
-- replies under a message.
CREATE TABLE thread_channel_follows (
    channel_id bigint NOT NULL REFERENCES thread_channels (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, profile_id)
);
CREATE INDEX thread_channel_follows_profile ON thread_channel_follows (profile_id, channel_id);

-- A choice stands for everything under the message, until another one further
-- down. Writing makes the choice for whoever has made none.
CREATE TABLE thread_follows (
    message_id bigint NOT NULL REFERENCES thread_messages (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- False where the profile asked not to be told.
    following  boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, profile_id)
);
CREATE INDEX thread_follows_profile ON thread_follows (profile_id, message_id);
