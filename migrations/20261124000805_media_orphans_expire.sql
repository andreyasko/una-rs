-- Uploads whose item is deleted for good (a group's content, what a
-- deleted profile wrote) lose it through the foreign key's SET NULL and
-- were kept with no expiry. They expire at once now, as an attachment taken
-- off an item does in an hour, so `media.prune_uploads` deletes them with
-- their stored files. An upload attached to nothing on purpose (a profile's
-- picture, a message's) never had an item, so this doesn't touch it.
CREATE FUNCTION media_orphaned() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.expires_at := now();
    RETURN NEW;
END
$$;

CREATE TRIGGER media_orphaned BEFORE UPDATE OF content_id ON media
    FOR EACH ROW
    WHEN (OLD.content_id IS NOT NULL AND NEW.content_id IS NULL AND NEW.expires_at IS NULL)
    EXECUTE FUNCTION media_orphaned();
