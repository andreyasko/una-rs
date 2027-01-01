-- What each profile is told of and hasn't read yet: a mark for each thread
-- it takes part in or follows, and for each one started in a channel it
-- follows. A thread somebody only opened, or never did, has none, so what
-- people read is recorded nowhere but where they asked to be told.
CREATE TABLE thread_marks (
    -- The message that started the thread.
    thread_id  bigint NOT NULL REFERENCES thread_messages (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- Follows the thread or a part of it (`thread_follows`); false for one
    -- it was only told the start of.
    following  boolean NOT NULL,
    -- The thread's `active_at` when the profile was last told of it, and the
    -- one it last read to. Times and not ids: a message a moderator approved
    -- late has an old id.
    last_at    timestamptz NOT NULL,
    read_at    timestamptz,
    unread     boolean GENERATED ALWAYS AS (read_at IS NULL OR last_at > read_at) STORED,
    PRIMARY KEY (thread_id, profile_id)
);
CREATE INDEX thread_marks_profile ON thread_marks (profile_id, last_at DESC, thread_id DESC);
CREATE INDEX thread_marks_unread ON thread_marks (profile_id, last_at DESC, thread_id DESC) WHERE unread;
-- For `threads.prune_marks`.
CREATE INDEX thread_marks_told ON thread_marks (last_at) WHERE NOT following;

-- Whoever follows a thread already has read it so far.
INSERT INTO thread_marks (thread_id, profile_id, following, last_at, read_at)
    SELECT DISTINCT r.id, f.profile_id, true, r.active_at, r.active_at
    FROM thread_follows f
    JOIN thread_messages m ON m.id = f.message_id
    JOIN thread_messages r ON r.id = m.root_id
    WHERE f.following;

-- As it was, but for the last statement: each message posted moves its
-- thread's `active_at` on, also when one posted a moment later was the first
-- to take the thread. Whoever read to the time before hasn't read it.
CREATE OR REPLACE FUNCTION thread_message_shown(message bigint, now_shown boolean) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    up      bigint;
    root    bigint;
    count   integer;
    visible boolean;
    posted  timestamptz;
    step    integer := CASE WHEN now_shown THEN 1 ELSE -1 END;
BEGIN
    -- The thread's first message before any other, so that two changes in
    -- one thread wait for each other here and never in a circle further up.
    SELECT r.id INTO root FROM thread_messages r
        WHERE r.id = (SELECT m.root_id FROM thread_messages m WHERE m.id = message)
        FOR NO KEY UPDATE;
    UPDATE thread_messages
        SET shown = now_shown, posted_at = CASE WHEN now_shown THEN COALESCE(posted_at, now()) ELSE posted_at END
        WHERE id = message AND shown <> now_shown
        RETURNING parent_id, replies, posted_at INTO up, count, posted;
    IF NOT FOUND THEN
        RETURN;
    END IF;
    WHILE up IS NOT NULL AND count = 0 LOOP
        UPDATE thread_messages SET replies = replies + step WHERE id = up
            RETURNING parent_id, replies, shown INTO up, count, visible;
        -- This place came or went only if it isn't shown itself and this
        -- was its first reply, or its last.
        EXIT WHEN visible OR count <> CASE WHEN now_shown THEN 1 ELSE 0 END;
        count := 0;
    END LOOP;
    -- `now()` is one time all through a transaction: posted in this one.
    IF now_shown AND root <> message AND posted = now() THEN
        UPDATE thread_messages SET active_at = greatest(active_at + interval '1 microsecond', now()) WHERE id = root;
    END IF;
END $$;

-- Open pages: a message's id for whoever shows it, and the group's for
-- whoever has a list of its threads open. A new message is written before it
-- is shown, which is an update.
CREATE FUNCTION thread_messages_items_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_items(ARRAY(
        SELECT o.id FROM old_rows o
        UNION
        SELECT ch.context_id FROM old_rows o JOIN thread_channels ch ON ch.id = o.channel_id));
    RETURN NULL;
END $$;
CREATE TRIGGER thread_messages_items_updated AFTER UPDATE ON thread_messages
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION thread_messages_items_changed();
CREATE TRIGGER thread_messages_items_deleted AFTER DELETE ON thread_messages
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION thread_messages_items_changed();

CREATE TRIGGER thread_channels_items_updated AFTER UPDATE ON thread_channels
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('context_id');

-- The profile's own id for its lists, wherever they're open.
CREATE TRIGGER thread_marks_items_inserted AFTER INSERT ON thread_marks
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER thread_marks_items_updated AFTER UPDATE ON thread_marks
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER thread_marks_items_deleted AFTER DELETE ON thread_marks
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
