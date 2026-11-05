-- Servers keep what every viewer sees the same way in memory: feed cards,
-- items' media and link previews, profiles. A change to any of their rows
-- tells every server which ids to forget, whichever path made it. A
-- statement touching more than 200 ids tells servers to forget them all.

CREATE FUNCTION una_notify_ids(topic text, ids bigint[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    one bigint;
BEGIN
    IF ids IS NULL OR cardinality(ids) = 0 THEN
        RETURN;
    END IF;
    IF cardinality(ids) > 200 THEN
        PERFORM pg_notify('una_changes', 'ext:' || topic);
        RETURN;
    END IF;
    FOREACH one IN ARRAY ids LOOP
        PERFORM pg_notify('una_changes', 'ext:' || topic || ':' || one);
    END LOOP;
END $$;

-- A statement trigger naming the changed rows' ids in column TG_ARGV[1]
-- (before and after an update) under topic TG_ARGV[0].
CREATE FUNCTION una_rows_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ids bigint[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        EXECUTE format('SELECT array_agg(DISTINCT %1$I) FROM new_rows WHERE %1$I IS NOT NULL', TG_ARGV[1]) INTO ids;
    ELSIF TG_OP = 'DELETE' THEN
        EXECUTE format('SELECT array_agg(DISTINCT %1$I) FROM old_rows WHERE %1$I IS NOT NULL', TG_ARGV[1]) INTO ids;
    ELSE
        EXECUTE format(
            'SELECT array_agg(DISTINCT x) FROM (SELECT %1$I AS x FROM old_rows UNION SELECT %1$I FROM new_rows) u
             WHERE x IS NOT NULL', TG_ARGV[1]) INTO ids;
    END IF;
    PERFORM una_notify_ids(TG_ARGV[0], ids);
    RETURN NULL;
END $$;

-- Cards come from each kind's own row. New rows were never kept, so only
-- changes and deletions count.
CREATE TRIGGER posts_card_updated AFTER UPDATE ON posts
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER posts_card_deleted AFTER DELETE ON posts
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER discussions_card_updated AFTER UPDATE ON discussions
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER discussions_card_deleted AFTER DELETE ON discussions
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER file_items_card_updated AFTER UPDATE ON file_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER file_items_card_deleted AFTER DELETE ON file_items
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER feed_posts_card_updated AFTER UPDATE ON feed_posts
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER feed_posts_card_deleted AFTER DELETE ON feed_posts
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');

-- An item with no media is kept as having none, so attaching counts too.
CREATE TRIGGER media_items_inserted AFTER INSERT ON media
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('media.content', 'content_id');
CREATE TRIGGER media_items_updated AFTER UPDATE ON media
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('media.content', 'content_id');
CREATE TRIGGER media_items_deleted AFTER DELETE ON media
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('media.content', 'content_id');

CREATE TRIGGER content_links_inserted AFTER INSERT ON content_links
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('social.links', 'content_id');
CREATE TRIGGER content_links_updated AFTER UPDATE ON content_links
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('social.links', 'content_id');
CREATE TRIGGER content_links_deleted AFTER DELETE ON content_links
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('social.links', 'content_id');

-- A preview fetched (or failing) changes every item linking to it.
CREATE FUNCTION social_link_previews_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_ids('social.links', ARRAY(
        SELECT DISTINCT cl.content_id FROM content_links cl
        WHERE cl.link_id IN (SELECT id FROM old_rows)));
    RETURN NULL;
END $$;

CREATE TRIGGER link_previews_updated AFTER UPDATE ON link_previews
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION social_link_previews_changed();

CREATE TRIGGER profiles_card_updated AFTER UPDATE ON profiles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('identity.profiles', 'id');
CREATE TRIGGER profiles_card_deleted AFTER DELETE ON profiles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('identity.profiles', 'id');
