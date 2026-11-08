-- Private conversations: direct ones between two profiles, and groups
-- with an owner.
--
-- What each member sees of a conversation (unread, hidden, muted, the
-- read marker) lives on their member row, which also carries a copy of the
-- conversation's last message time, so "my conversations, latest first"
-- reads one index. Every change that alters members' view of a
-- conversation (a new message, an edit or deletion of the last one, a new
-- title, members coming and going) writes their rows, and each write
-- stamps the row's transaction for the change stream
-- (`migrations/*_sync_stream.sql`).

CREATE TYPE conversation_kind AS ENUM ('direct', 'group');
CREATE TYPE conversation_role AS ENUM ('owner', 'member');

CREATE TABLE conversations (
    id              bigint PRIMARY KEY,
    kind            conversation_kind NOT NULL,
    -- Groups only.
    title           text CHECK (title IS NULL OR char_length(title) BETWEEN 1 AND 100),
    created_by      bigint REFERENCES profiles (id) ON DELETE SET NULL,
    -- A direct conversation's two profiles, the lower id first: there is
    -- one per pair.
    direct_low      bigint REFERENCES profiles (id) ON DELETE CASCADE,
    direct_high     bigint REFERENCES profiles (id) ON DELETE CASCADE,
    last_message_id bigint,
    -- When the last message came, or when the conversation started.
    last_message_at timestamptz NOT NULL DEFAULT now(),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    CHECK (kind = 'group' OR title IS NULL),
    CHECK ((kind = 'direct') = (direct_low IS NOT NULL AND direct_high IS NOT NULL)),
    CHECK (direct_low < direct_high)
);

CREATE UNIQUE INDEX conversations_direct ON conversations (direct_low, direct_high)
    WHERE kind = 'direct';

CREATE TABLE conversation_members (
    conversation_id       bigint NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    profile_id            bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    role                  conversation_role NOT NULL DEFAULT 'member',
    joined_at             timestamptz NOT NULL DEFAULT now(),
    -- The newest message this member has read; only moves forward.
    last_read_message_id  bigint,
    -- The newest message someone else wrote, so "unread" is a comparison
    -- before the messages are counted.
    last_other_message_id bigint,
    -- The conversation's `last_message_at`, for sorting.
    last_message_at       timestamptz NOT NULL DEFAULT now(),
    muted                 boolean NOT NULL DEFAULT false,
    starred               boolean NOT NULL DEFAULT false,
    -- Hidden by this member ("deleted" a direct conversation); a new
    -- message brings it back.
    hidden_at             timestamptz,
    -- Left the group, or was removed from it.
    left_at               timestamptz,
    -- The transaction that last wrote the row, for the change stream.
    xact                  xid8,
    PRIMARY KEY (conversation_id, profile_id)
);

CREATE INDEX conversation_members_inbox
    ON conversation_members (profile_id, last_message_at DESC, conversation_id DESC)
    WHERE left_at IS NULL AND hidden_at IS NULL;
CREATE INDEX conversation_members_changes ON conversation_members (profile_id, xact);

CREATE TRIGGER conversation_members_xact BEFORE INSERT OR UPDATE ON conversation_members
    FOR EACH ROW EXECUTE FUNCTION una_stamp_xact();

CREATE TABLE messages (
    id              bigint PRIMARY KEY,
    conversation_id bigint NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    author_id       bigint REFERENCES profiles (id) ON DELETE SET NULL,
    -- Sanitized; empty once deleted.
    body_html       text NOT NULL DEFAULT '',
    body_text       text NOT NULL DEFAULT '',
    reply_to_id     bigint REFERENCES messages (id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    edited_at       timestamptz,
    deleted_at      timestamptz
);

CREATE INDEX messages_conversation ON messages (conversation_id, id);

ALTER TABLE conversations ADD FOREIGN KEY (last_message_id) REFERENCES messages (id) ON DELETE SET NULL;

-- Uploads attached to messages. Media rows belong to content; a message's
-- uploads stay unattached to content, with no expiry, and are listed here.
CREATE TABLE message_media (
    message_id bigint NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    media_id   bigint NOT NULL UNIQUE REFERENCES media (id) ON DELETE CASCADE,
    position   smallint NOT NULL,
    PRIMARY KEY (message_id, media_id)
);

-- When each member last said they were typing, so the announcement goes
-- out at most every two seconds. Losing it in a crash costs nothing.
CREATE UNLOGGED TABLE conversation_typing (
    conversation_id bigint NOT NULL,
    profile_id      bigint NOT NULL,
    at              timestamptz NOT NULL,
    PRIMARY KEY (conversation_id, profile_id),
    FOREIGN KEY (conversation_id, profile_id)
        REFERENCES conversation_members (conversation_id, profile_id) ON DELETE CASCADE
);

-- Connections holding a conversation re-check it when it changes.
CREATE TRIGGER conversations_items_updated AFTER UPDATE ON conversations
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('id');
