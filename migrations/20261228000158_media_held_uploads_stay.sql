-- One upload may be several things at once: a message's file its author then
-- made their avatar, an avatar also attached to a post. Letting go of the
-- message or the post expired the upload whatever else showed it, and
-- `media.prune_uploads` then deleted it: the profile lost its picture. Both
-- triggers now ask first, and what still shows an upload keeps it; it goes
-- when the last of them lets it go.
--
-- Not refused where an upload is taken up instead: that would keep nothing of
-- what sites already share this way, each place that takes one would have to
-- know all the others, and one picture for several profiles is meant to work.

-- Whether something other than an item (`media.content_id`) shows an upload.
-- The one list of them: `una_media::release_pictures` asks it too. A new
-- column that names an upload which isn't also attached to an item goes here.
--
-- Ask with the upload's row locked, in a statement after the one that locked
-- it: two holders letting go at once would else each see the other's hold.
CREATE FUNCTION media_held(media bigint) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM profiles WHERE avatar_media_id = $1)
        OR EXISTS (SELECT 1 FROM profiles WHERE cover_media_id = $1)
        OR EXISTS (SELECT 1 FROM site_images WHERE media_id = $1)
        OR EXISTS (SELECT 1 FROM pages WHERE cover_media_id = $1)
        OR EXISTS (SELECT 1 FROM page_sections WHERE cover_media_id = $1)
        OR EXISTS (SELECT 1 FROM message_media WHERE media_id = $1)
$$;

CREATE OR REPLACE FUNCTION message_media_released() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM media WHERE id IN (SELECT media_id FROM old_rows) ORDER BY id FOR UPDATE;
    UPDATE media SET expires_at = now() + interval '1 hour'
    WHERE id IN (SELECT media_id FROM old_rows) AND content_id IS NULL AND expires_at IS NULL
      AND NOT media_held(id);
    RETURN NULL;
END
$$;

-- An upload taken off its item, by an edit (which says when it expires) or by
-- the item's deletion (which doesn't: at once). The row is locked by then.
CREATE OR REPLACE FUNCTION media_orphaned() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF media_held(NEW.id) THEN
        NEW.expires_at := NULL;
    ELSIF NEW.expires_at IS NULL THEN
        NEW.expires_at := now();
    END IF;
    RETURN NEW;
END
$$;

CREATE OR REPLACE TRIGGER media_orphaned BEFORE UPDATE OF content_id ON media
    FOR EACH ROW
    WHEN (OLD.content_id IS NOT NULL AND NEW.content_id IS NULL)
    EXECUTE FUNCTION media_orphaned();

-- Those let go of in the last hour and not deleted yet are kept after all.
UPDATE media SET expires_at = NULL
WHERE content_id IS NULL AND expires_at IS NOT NULL AND media_held(id);
