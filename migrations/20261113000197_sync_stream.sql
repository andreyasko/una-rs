-- The change stream (docs/sync-design.md, slice 2).
--
-- Lists a viewer owns are read "since a cursor". A cursor is a transaction
-- id: rows remember the transaction that last wrote them, and a reader's
-- next cursor is the oldest transaction still running when it read. Every
-- transaction older than that had committed and was seen, so nothing is
-- missed however transactions interleave; rows written at or after it may
-- be sent twice, which clients ignore by id.

-- Notifications: new, coalesced into and marked read.
ALTER TABLE notifications ADD COLUMN xact xid8;

CREATE FUNCTION una_stamp_xact() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.xact := pg_current_xact_id();
    RETURN NEW;
END $$;

CREATE TRIGGER notifications_xact BEFORE INSERT OR UPDATE ON notifications
    FOR EACH ROW EXECUTE FUNCTION una_stamp_xact();

-- Rows written before this migration have no transaction and are older
-- than any cursor.
CREATE INDEX notifications_changes ON notifications (recipient_id, xact) WHERE xact IS NOT NULL;

-- Answers to requests sent with an `Idempotency-Key`, by the session that
-- sent them, so a retried request is answered again instead of run twice.
CREATE TABLE idempotency_keys (
    -- SHA-256 of the session's credential.
    scope       bytea NOT NULL,
    key         text NOT NULL CHECK (char_length(key) BETWEEN 1 AND 255),
    -- SHA-256 of the method, path, query and body.
    fingerprint bytea NOT NULL,
    -- Null while the first request runs.
    status      smallint,
    headers     jsonb,
    body        bytea,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (scope, key)
);

CREATE INDEX idempotency_keys_age ON idempotency_keys (created_at);

-- Items that may look different now, for connections holding them: their
-- row (state, audience), document, counts, poll and reactions. Servers
-- re-render the item for each connection that holds it, which checks who
-- may still see it. View counts alone don't count.
CREATE FUNCTION una_notify_items(ids bigint[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    unique_ids bigint[];
    i integer := 1;
BEGIN
    SELECT array_agg(DISTINCT x) INTO unique_ids FROM unnest(ids) x WHERE x IS NOT NULL;
    IF unique_ids IS NULL THEN
        RETURN;
    END IF;
    -- 300 ids of up to 20 digits fit a NOTIFY payload.
    WHILE i <= cardinality(unique_ids) LOOP
        PERFORM pg_notify('una_items', array_to_string(unique_ids[i:i + 299], ','));
        i := i + 300;
    END LOOP;
END $$;

-- Like una_rows_changed: the ids in column TG_ARGV[0], before and after.
CREATE FUNCTION una_items_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ids bigint[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        EXECUTE format('SELECT array_agg(%1$I) FROM new_rows', TG_ARGV[0]) INTO ids;
    ELSIF TG_OP = 'DELETE' THEN
        EXECUTE format('SELECT array_agg(%1$I) FROM old_rows', TG_ARGV[0]) INTO ids;
    ELSE
        EXECUTE format(
            'SELECT array_agg(x) FROM (SELECT %1$I AS x FROM old_rows UNION SELECT %1$I FROM new_rows) u',
            TG_ARGV[0]) INTO ids;
    END IF;
    PERFORM una_notify_items(ids);
    RETURN NULL;
END $$;

CREATE TRIGGER content_items_updated AFTER UPDATE ON content
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('id');
CREATE TRIGGER content_items_deleted AFTER DELETE ON content
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('id');

-- A new document version: the card, media, links or poll changed.
CREATE TRIGGER content_docs_items_inserted AFTER INSERT ON content_docs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('content_id');
CREATE FUNCTION una_doc_versions_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_items(ARRAY(
        SELECT n.content_id FROM new_rows n JOIN old_rows o USING (content_id)
        WHERE n.version IS DISTINCT FROM o.version));
    RETURN NULL;
END $$;
CREATE TRIGGER content_docs_items_updated AFTER UPDATE ON content_docs
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_doc_versions_changed();

-- Column triggers: a statement setting only `views` doesn't fire them.
CREATE FUNCTION una_stats_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_items(ARRAY[NEW.content_id]);
    RETURN NULL;
END $$;
CREATE TRIGGER content_stats_items_updated
    AFTER UPDATE OF comments, reactions, reposts, favorites ON content_stats
    FOR EACH ROW
    WHEN (OLD.comments IS DISTINCT FROM NEW.comments OR OLD.reactions IS DISTINCT FROM NEW.reactions
          OR OLD.reposts IS DISTINCT FROM NEW.reposts OR OLD.favorites IS DISTINCT FROM NEW.favorites)
    EXECUTE FUNCTION una_stats_changed();

-- A reaction changed from one kind to another keeps the count.
CREATE TRIGGER reactions_items_updated AFTER UPDATE ON reactions
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('target_id');

CREATE TRIGGER polls_items_voted AFTER UPDATE OF voters ON polls
    FOR EACH ROW WHEN (OLD.voters IS DISTINCT FROM NEW.voters)
    EXECUTE FUNCTION una_stats_changed();

-- Pinning, sticking, promoting and deleting activities.
CREATE TRIGGER activities_items_updated AFTER UPDATE ON activities
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('object_id');
CREATE TRIGGER activities_items_deleted AFTER DELETE ON activities
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('object_id');
