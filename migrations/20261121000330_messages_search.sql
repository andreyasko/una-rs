-- Finding messages by their words, within one conversation.
--
-- A message's words are a document here, written by a trigger on
-- `messages` whatever writes it (sending, editing, the importer, SQL): a
-- message without words or deleted has none. The table is new, so its
-- indexes are built empty in this transaction; messages already there are
-- indexed afterwards, a batch at a time, by the job
-- `messages.index_search`, up to the newest message there was when this
-- ran (`message_search_backfill`).

CREATE TABLE message_search (
    message_id      bigint PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    -- The message's, which never changes: a search reads one conversation.
    conversation_id bigint NOT NULL,
    document        tsvector NOT NULL
);

CREATE INDEX message_search_document ON message_search USING gin (document);
CREATE INDEX message_search_conversation ON message_search (conversation_id, message_id DESC);

CREATE FUNCTION message_search_write() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.deleted_at IS NOT NULL OR NEW.body_text = '' THEN
        DELETE FROM message_search WHERE message_id = NEW.id;
    ELSE
        INSERT INTO message_search (message_id, conversation_id, document)
        VALUES (NEW.id, NEW.conversation_id, to_tsvector('simple', NEW.body_text))
        ON CONFLICT (message_id) DO UPDATE SET document = EXCLUDED.document;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER messages_search AFTER INSERT OR UPDATE OF body_text, deleted_at ON messages
    FOR EACH ROW EXECUTE FUNCTION message_search_write();

-- How far the job has indexed the messages that were there before the
-- trigger: every message with an id up to `until` and above `after` is
-- still to do. One row, removed once it's done.
CREATE TABLE message_search_backfill (
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    after    bigint NOT NULL DEFAULT 0,
    until    bigint NOT NULL
);

INSERT INTO message_search_backfill (until)
SELECT max(id) FROM messages HAVING max(id) IS NOT NULL;
