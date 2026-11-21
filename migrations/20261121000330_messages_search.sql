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

-- A message's words as a document: each word is its conversation's
-- (`<conversation id>:<word>`), so the words' index keeps one
-- conversation's entries apart from another's, and a search, for a word's
-- beginning too, reads only its own conversation's. The words are those
-- of the first 100,000 characters, at most 4,000 different ones of up to
-- 200 bytes, which keeps a document within what a tsvector holds (1 MB):
-- an imported message may be longer than one sent.
CREATE FUNCTION message_search_document(conversation bigint, body text) RETURNS tsvector
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT array_to_tsvector(ARRAY(
        SELECT conversation || ':' || l
        FROM unnest(tsvector_to_array(to_tsvector('simple', left(body, 100000)))) AS l
        WHERE octet_length(l) <= 200
        LIMIT 4000))
$$;

-- What a search for `q` in a conversation matches: every word, as
-- Postgres splits `q`, as the conversation's, each quoted as tsquery reads
-- a word, so nothing in `q` is an operator. A word's ending is left open
-- ("meet" finds "meeting") unless it is one character, which matches only
-- itself. Of more than ten words, the ten longest are looked for. NULL,
-- which matches nothing, when `q` has no words.
CREATE FUNCTION message_search_query(conversation bigint, q text) RETURNS tsquery
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    -- Read as written (a cast, not `to_tsquery`, which would split each
    -- word again at the colon).
    SELECT string_agg(
        '''' || replace(replace(conversation || ':' || l, '\', '\\'), '''', '''''') || ''''
            || CASE WHEN length(l) > 1 THEN ':*' ELSE '' END,
        ' & ')::tsquery
    FROM (SELECT l FROM unnest(tsvector_to_array(to_tsvector('simple', q))) AS l
          ORDER BY length(l) DESC, l LIMIT 10) AS w
$$;

-- A search finds a word's messages here, and walks a conversation's
-- newest first in the other for a word many of them have.
CREATE INDEX message_search_document ON message_search USING gin (document);
CREATE INDEX message_search_conversation ON message_search (conversation_id, message_id DESC);

CREATE FUNCTION message_search_write() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.deleted_at IS NOT NULL OR NEW.body_text = '' THEN
        DELETE FROM message_search WHERE message_id = NEW.id;
    ELSE
        INSERT INTO message_search (message_id, conversation_id, document)
        VALUES (NEW.id, NEW.conversation_id, message_search_document(NEW.conversation_id, NEW.body_text))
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
