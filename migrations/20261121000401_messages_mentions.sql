-- Profiles a message mentions (`@handle` in its text), resolved when it is
-- written, to the conversation's current members the author may mention:
-- not the author, and nobody they block or who blocks them. `text` is
-- what the message says for the mention, without the `@`: a client links
-- `@` and it in the message to the profile, whatever the profile is
-- called since. An edit writes them again; deleting a message deletes
-- them (the handler and the importer, as for reactions), and a removed
-- message or profile takes them with it. The message's words, and so
-- search, are as they were written.

CREATE TABLE message_mentions (
    message_id      bigint NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    profile_id      bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- The message's, which never changes: a member's unread mentions are
    -- counted without the messages.
    conversation_id bigint NOT NULL,
    text            text NOT NULL CHECK (char_length(text) BETWEEN 1 AND 100),
    PRIMARY KEY (message_id, profile_id)
);

-- A member's mentions in a conversation, newest last; deleting a profile.
CREATE INDEX message_mentions_profile ON message_mentions (profile_id, conversation_id, message_id);
