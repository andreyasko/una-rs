-- Reactions on messages: an emoji of the site's list (`messages.reactions`)
-- by a member, at most one of each emoji per member and message. A deleted
-- message loses its reactions (the handler and the importer delete them
-- with its text); a removed message or profile takes them with it.

CREATE TABLE message_reactions (
    message_id bigint NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    emoji      text NOT NULL CHECK (char_length(emoji) BETWEEN 1 AND 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, profile_id, emoji)
);

-- Deleting a profile finds its reactions.
CREATE INDEX message_reactions_profile ON message_reactions (profile_id);
