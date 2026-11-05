-- Feeds send each item's prebuilt document: what every viewer sees the same
-- way (its card, media, link previews and poll), built once and kept until
-- the item changes. Any change to those rows bumps the item's version here
-- in the same transaction, whichever path made it, and a document is used
-- only while it was built at the item's current version. Counts, the
-- item's own row (audience, state) and the viewer's state stay live.

CREATE SEQUENCE content_doc_versions;

CREATE TABLE content_docs (
    content_id bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    -- The item's current version. Items without a row are at version 0.
    version    bigint NOT NULL,
    -- The version `doc` was built at.
    built      bigint,
    doc        jsonb,
    CHECK ((built IS NULL) = (doc IS NULL))
);

-- Gives each of `ids` that still exists a new version.
CREATE FUNCTION content_docs_stale(ids bigint[]) RETURNS void LANGUAGE sql AS $$
    INSERT INTO content_docs (content_id, version)
    SELECT u.id, nextval('content_doc_versions')
    FROM (SELECT DISTINCT x AS id FROM unnest(ids) x WHERE x IS NOT NULL) u
    WHERE EXISTS (SELECT 1 FROM content c WHERE c.id = u.id)
    ON CONFLICT (content_id) DO UPDATE SET version = EXCLUDED.version
$$;

-- A statement trigger bumping the items named in column TG_ARGV[0] of the
-- changed rows (before and after an update).
CREATE FUNCTION content_docs_rows_changed() RETURNS trigger LANGUAGE plpgsql AS $$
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
    PERFORM content_docs_stale(ids);
    RETURN NULL;
END $$;

-- Cards come from each kind's own row. Albums show other items' media, so
-- their documents aren't kept.
CREATE TRIGGER posts_doc_updated AFTER UPDATE ON posts
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER posts_doc_deleted AFTER DELETE ON posts
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER discussions_doc_updated AFTER UPDATE ON discussions
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER discussions_doc_deleted AFTER DELETE ON discussions
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER file_items_doc_updated AFTER UPDATE ON file_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER file_items_doc_deleted AFTER DELETE ON file_items
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER feed_posts_doc_updated AFTER UPDATE ON feed_posts
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER feed_posts_doc_deleted AFTER DELETE ON feed_posts
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');

CREATE TRIGGER media_doc_inserted AFTER INSERT ON media
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');
CREATE TRIGGER media_doc_updated AFTER UPDATE ON media
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');
CREATE TRIGGER media_doc_deleted AFTER DELETE ON media
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');

CREATE TRIGGER content_links_doc_inserted AFTER INSERT ON content_links
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');
CREATE TRIGGER content_links_doc_updated AFTER UPDATE ON content_links
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');
CREATE TRIGGER content_links_doc_deleted AFTER DELETE ON content_links
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');

-- A preview fetched (or failing) changes every item linking to it.
CREATE FUNCTION content_docs_previews_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM content_docs_stale(ARRAY(
        SELECT cl.content_id FROM content_links cl
        WHERE cl.link_id IN (SELECT id FROM new_rows)));
    RETURN NULL;
END $$;

CREATE TRIGGER link_previews_doc_updated AFTER UPDATE ON link_previews
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_previews_changed();

-- Polls. Votes update counts on these rows all the time; only the question,
-- the options and whether results are hidden belong in documents.
CREATE TRIGGER polls_doc_inserted AFTER INSERT ON polls
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');
CREATE TRIGGER polls_doc_deleted AFTER DELETE ON polls
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('content_id');

CREATE FUNCTION content_docs_poll_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM content_docs_stale(ARRAY[NEW.content_id]);
    RETURN NULL;
END $$;

CREATE TRIGGER polls_doc_updated AFTER UPDATE ON polls
    FOR EACH ROW
    WHEN (OLD.question IS DISTINCT FROM NEW.question
          OR OLD.hidden_results IS DISTINCT FROM NEW.hidden_results)
    EXECUTE FUNCTION content_docs_poll_changed();

CREATE FUNCTION content_docs_options_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM content_docs_stale(ARRAY(
            SELECT p.content_id FROM polls p WHERE p.id IN (SELECT poll_id FROM old_rows)));
    ELSE
        PERFORM content_docs_stale(ARRAY(
            SELECT p.content_id FROM polls p WHERE p.id IN (SELECT poll_id FROM new_rows)));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER poll_options_doc_inserted AFTER INSERT ON poll_options
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_options_changed();
CREATE TRIGGER poll_options_doc_deleted AFTER DELETE ON poll_options
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_options_changed();

CREATE FUNCTION content_docs_option_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM content_docs_stale(ARRAY(SELECT p.content_id FROM polls p WHERE p.id = NEW.poll_id));
    RETURN NULL;
END $$;

CREATE TRIGGER poll_options_doc_updated AFTER UPDATE ON poll_options
    FOR EACH ROW
    WHEN (OLD.title IS DISTINCT FROM NEW.title OR OLD.position IS DISTINCT FROM NEW.position)
    EXECUTE FUNCTION content_docs_option_changed();

-- Requesters' context (their account's profiles, their memberships and
-- what they moderate) is kept in memory by acting profile.
CREATE TRIGGER group_members_viewer_inserted AFTER INSERT ON group_members
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.viewers', 'profile_id');
CREATE TRIGGER group_members_viewer_updated AFTER UPDATE ON group_members
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.viewers', 'profile_id');
CREATE TRIGGER group_members_viewer_deleted AFTER DELETE ON group_members
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.viewers', 'profile_id');

-- A profile added to or removed from an account changes what every
-- profile of that account owns.
CREATE FUNCTION content_viewers_profiles_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        PERFORM una_notify_ids('content.viewers', ARRAY(
            SELECT p.id FROM profiles p WHERE p.account_id IN (SELECT account_id FROM new_rows)));
    ELSE
        PERFORM una_notify_ids('content.viewers', ARRAY(
            SELECT p.id FROM profiles p WHERE p.account_id IN (SELECT account_id FROM old_rows)
            UNION SELECT id FROM old_rows));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_viewer_inserted AFTER INSERT ON profiles
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_viewers_profiles_changed();
CREATE TRIGGER profiles_viewer_deleted AFTER DELETE ON profiles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_viewers_profiles_changed();

CREATE FUNCTION content_viewers_profile_moved() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_ids('content.viewers', ARRAY(
        SELECT p.id FROM profiles p WHERE p.account_id IN (OLD.account_id, NEW.account_id)));
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_viewer_moved AFTER UPDATE OF account_id ON profiles
    FOR EACH ROW WHEN (OLD.account_id IS DISTINCT FROM NEW.account_id)
    EXECUTE FUNCTION content_viewers_profile_moved();
