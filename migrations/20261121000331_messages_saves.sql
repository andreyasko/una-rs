-- Messages a member saved, to read again in one list (UNA's saved jots).
-- Only the member sees them, and only while they are a current member of
-- the conversation and the message isn't deleted: deleting a message
-- deletes its saves (the handler and the importer, as for reactions), and
-- a removed message, conversation or profile takes them with it.

CREATE TABLE message_saves (
    profile_id      bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    message_id      bigint NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    -- The message's, which never changes: which conversations hold a
    -- member's saves is read without the messages.
    conversation_id bigint NOT NULL,
    saved_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, message_id)
);

-- The member's list, the latest saved first.
CREATE INDEX message_saves_list ON message_saves (profile_id, saved_at DESC, message_id DESC);
-- The member's saves in one conversation, the latest first.
CREATE INDEX message_saves_conversation
    ON message_saves (profile_id, conversation_id, saved_at DESC, message_id DESC);
-- Deleting a message finds its saves.
CREATE INDEX message_saves_message ON message_saves (message_id);
