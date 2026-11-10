-- Whatever is written into a closed or secret group is for its members.
-- Handlers work this out before writing, but a group can change its
-- visibility in between; the share lock waits for such a change (whose
-- sweep then covers this row) or holds it off until this row is in.
CREATE FUNCTION groups_content_audience() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    seen group_visibility;
BEGIN
    SELECT visibility INTO seen FROM groups WHERE id = NEW.context_id FOR SHARE;
    IF seen IS NOT NULL AND seen <> 'public' THEN
        NEW.audience := 'context';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER content_group_audience
    BEFORE INSERT OR UPDATE OF audience, context_id ON content
    FOR EACH ROW
    WHEN (NEW.context_id IS NOT NULL AND NEW.audience <> 'context')
    EXECUTE FUNCTION groups_content_audience();
