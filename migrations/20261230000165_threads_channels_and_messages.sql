-- Channels of a group, and the messages in them.
--
-- A message is an item (`content`, behind the gate `threads`) and a place in
-- a channel's tree, which is this file's. Whatever a person said is in the
-- item and its revisions and goes with them; the place holds no words and no
-- name, and stays while replies stand under it, so deleting a message never
-- takes what others answered.
CREATE TYPE thread_readers AS ENUM ('members', 'everyone');
CREATE TYPE thread_starters AS ENUM ('members', 'admins');

CREATE TABLE thread_channels (
    id          bigint PRIMARY KEY,
    -- The group. A deleted group's channels go a batch at a time
    -- (`threads.delete_context`), which its removal waits for; the cascade is
    -- for a site that runs without this module.
    context_id  bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    slug        text NOT NULL,
    name        text NOT NULL,
    purpose     text NOT NULL DEFAULT '',
    position    integer NOT NULL DEFAULT 0,
    -- `everyone` opens it to anyone while the group itself is public, and
    -- to the members alone otherwise.
    readers     thread_readers NOT NULL DEFAULT 'members',
    -- Who starts threads. Whoever may post in the group replies.
    starters    thread_starters NOT NULL DEFAULT 'members',
    archived_at timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT thread_channels_slug UNIQUE (context_id, slug)
);
CREATE INDEX thread_channels_list ON thread_channels (context_id, position, id);

CREATE TABLE thread_messages (
    -- The item's id, also once the item is gone.
    id          bigint PRIMARY KEY,
    -- Checked at commit: a statement that removes a message and some of its
    -- replies counts them in this row once the item is gone.
    content_id  bigint UNIQUE REFERENCES content (id) ON DELETE SET NULL DEFERRABLE INITIALLY DEFERRED,
    channel_id  bigint NOT NULL REFERENCES thread_channels (id) ON DELETE CASCADE,
    parent_id   bigint REFERENCES thread_messages (id) ON DELETE CASCADE,
    -- The way up, from the message that started the thread to the parent.
    -- Messages don't move, so neither changes.
    ancestors   bigint[] NOT NULL DEFAULT '{}',
    root_id     bigint NOT NULL,
    -- Published and approved. Kept by the triggers below, whoever changes
    -- the item.
    shown       boolean NOT NULL DEFAULT false,
    -- When it was first shown: once, however often it is held and approved
    -- again after an edit.
    posted_at   timestamptz,
    -- Direct replies that are there to list: shown, or with replies of
    -- their own.
    replies     integer NOT NULL DEFAULT 0 CHECK (replies >= 0),
    -- When it was written, or the last reply under it at any depth. Kept
    -- for the messages that start threads.
    active_at   timestamptz NOT NULL DEFAULT now(),
    revision    integer NOT NULL DEFAULT 1,
    created_at  timestamptz NOT NULL DEFAULT now(),
    -- The transaction that last wrote the row, for reading what changed.
    xact        xid8,
    CHECK (content_id = id),
    CHECK ((parent_id IS NULL) = (cardinality(ancestors) = 0)),
    CHECK (root_id = COALESCE(ancestors[1], id))
);
CREATE INDEX thread_messages_started ON thread_messages (channel_id, id) WHERE parent_id IS NULL;
CREATE INDEX thread_messages_active ON thread_messages (channel_id, active_at DESC, id DESC) WHERE parent_id IS NULL;
CREATE INDEX thread_messages_replies ON thread_messages (parent_id, id) WHERE parent_id IS NOT NULL;
CREATE INDEX thread_messages_changes ON thread_messages (channel_id, xact, id);
CREATE TRIGGER thread_messages_xact BEFORE INSERT OR UPDATE ON thread_messages
    FOR EACH ROW EXECUTE FUNCTION una_stamp_xact();

-- What a message says and said: one row an edit, never changed.
CREATE TABLE thread_revisions (
    message_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    revision   integer NOT NULL,
    body_html  text NOT NULL,
    body_text  text NOT NULL,
    -- Its uploads, in order. Those an edit takes off stay on the item for
    -- the revisions that show them.
    media_ids  bigint[] NOT NULL DEFAULT '{}',
    edited_by  bigint REFERENCES profiles (id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, revision)
);
CREATE INDEX thread_revisions_editor ON thread_revisions (edited_by) WHERE edited_by IS NOT NULL;

-- A message comes or goes: its place is marked, and the count above it moves
-- when the place itself comes or goes. A place with replies is there either
-- way. One that isn't, whose last reply goes, goes too, and so on up. Rows
-- are locked from the message upwards, as posting locks them.
CREATE FUNCTION thread_message_shown(message bigint, now_shown boolean) RETURNS void LANGUAGE plpgsql AS $$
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
        UPDATE thread_messages SET active_at = greatest(active_at, now()) WHERE id = root;
    END IF;
END $$;

CREATE FUNCTION thread_content_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM thread_message_shown(OLD.id, false);
        RETURN OLD;
    END IF;
    PERFORM thread_message_shown(NEW.id, NEW.state = 'published' AND NEW.moderation = 'approved');
    RETURN NULL;
END $$;
CREATE TRIGGER content_thread_changed AFTER UPDATE OF state, moderation ON content
    FOR EACH ROW
    WHEN (NEW.gate = 'threads'
          AND (OLD.state IS DISTINCT FROM NEW.state OR OLD.moderation IS DISTINCT FROM NEW.moderation))
    EXECUTE FUNCTION thread_content_changed();
-- Before, not after: the key that empties the place's `content_id` holds the
-- place, and the thread's first message is taken before it.
CREATE TRIGGER content_thread_deleted BEFORE DELETE ON content
    FOR EACH ROW WHEN (OLD.gate = 'threads') EXECUTE FUNCTION thread_content_changed();
