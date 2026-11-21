-- A message's uploads are let go (to expire, as an upload never used
-- does) however its row in `message_media` goes: a deletion by its author,
-- the importer's, a talk deleted with its group or event a batch at a time,
-- or a cascade from a removed conversation or profile, which no handler
-- sees. Statement-level, so a batch or a cascade is one update.
CREATE FUNCTION message_media_released() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE media SET expires_at = now() + interval '1 hour'
    WHERE id IN (SELECT media_id FROM old_rows) AND content_id IS NULL AND expires_at IS NULL;
    RETURN NULL;
END
$$;

CREATE TRIGGER message_media_released AFTER DELETE ON message_media
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION message_media_released();
