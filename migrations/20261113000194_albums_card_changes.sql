-- Album cards are kept in memory and in prebuilt documents like other
-- kinds'. An album's card shows its first published photos and videos that
-- share its author, audience and group, so besides its own row it changes
-- when items join, leave or move (`file_items`), when an item's or the
-- album's shared row changes in a way the preview checks (`content`), and
-- when an item's media changes. Each of those tells servers to forget the
-- album's card and gives its document a new version.

CREATE FUNCTION albums_changed(ids bigint[]) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    ids := ARRAY(SELECT DISTINCT x FROM unnest(ids) x WHERE x IS NOT NULL);
    PERFORM una_notify_ids('content.cards', ids);
    PERFORM content_docs_stale(ids);
END $$;

-- The album's own row.
CREATE TRIGGER albums_card_updated AFTER UPDATE ON albums
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER albums_card_deleted AFTER DELETE ON albums
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER albums_doc_updated AFTER UPDATE ON albums
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER albums_doc_deleted AFTER DELETE ON albums
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');

-- Items joining, leaving or moving within an album.
CREATE FUNCTION albums_items_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        PERFORM albums_changed(ARRAY(SELECT album_id FROM new_rows));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM albums_changed(ARRAY(SELECT album_id FROM old_rows));
    ELSE
        PERFORM albums_changed(ARRAY(
            SELECT o.album_id FROM old_rows o JOIN new_rows n ON n.id = o.id
            WHERE (o.album_id, o.album_position) IS DISTINCT FROM (n.album_id, n.album_position)
            UNION
            SELECT n.album_id FROM old_rows o JOIN new_rows n ON n.id = o.id
            WHERE (o.album_id, o.album_position) IS DISTINCT FROM (n.album_id, n.album_position)));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER file_items_album_inserted AFTER INSERT ON file_items
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_items_changed();
CREATE TRIGGER file_items_album_updated AFTER UPDATE ON file_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_items_changed();
CREATE TRIGGER file_items_album_deleted AFTER DELETE ON file_items
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_items_changed();

-- What the preview checks on an item's (or the album's) shared row.
CREATE FUNCTION albums_content_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM albums_changed(ARRAY(
        WITH changed AS (
            SELECT n.id, n.kind FROM old_rows o JOIN new_rows n ON n.id = o.id
            WHERE (o.state, o.moderation, o.audience, o.context_id, o.author_id, o.allowed_roles)
                  IS DISTINCT FROM (n.state, n.moderation, n.audience, n.context_id, n.author_id, n.allowed_roles)
        )
        SELECT id FROM changed WHERE kind = 'album'
        UNION
        SELECT i.album_id FROM file_items i JOIN changed ch ON ch.id = i.id
        WHERE i.album_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE TRIGGER content_albums_changed AFTER UPDATE ON content
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_content_changed();

-- An item's media: albums show their items' media.
CREATE FUNCTION albums_media_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        PERFORM albums_changed(ARRAY(
            SELECT i.album_id FROM file_items i
            WHERE i.id IN (SELECT content_id FROM new_rows) AND i.album_id IS NOT NULL));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM albums_changed(ARRAY(
            SELECT i.album_id FROM file_items i
            WHERE i.id IN (SELECT content_id FROM old_rows) AND i.album_id IS NOT NULL));
    ELSE
        PERFORM albums_changed(ARRAY(
            SELECT i.album_id FROM file_items i
            WHERE i.id IN (SELECT content_id FROM old_rows UNION SELECT content_id FROM new_rows)
              AND i.album_id IS NOT NULL));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER media_albums_inserted AFTER INSERT ON media
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_media_changed();
CREATE TRIGGER media_albums_updated AFTER UPDATE ON media
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_media_changed();
CREATE TRIGGER media_albums_deleted AFTER DELETE ON media
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION albums_media_changed();
