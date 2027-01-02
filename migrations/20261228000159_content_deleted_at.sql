-- When an item was deleted: a deleted item is kept for a while and then
-- erased with its files (`social.erase_deleted`, the setting
-- `social.deleted_items_days`), counted from here. `updated_at` won't do, as
-- other changes move it.
--
-- Items deleted before have none: the job gives them the moment it first
-- finds them, so they are kept as long from the upgrade as others are from
-- their deletion, and none goes before a site had the time to change the
-- setting.
ALTER TABLE content ADD COLUMN deleted_at timestamptz;

-- A trigger, as many statements in several modules delete items: whichever
-- does, the item says when, and one brought back no longer does.
CREATE FUNCTION content_deleted_at() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.state <> 'deleted' THEN
        NEW.deleted_at := NULL;
    ELSIF TG_OP = 'INSERT' OR OLD.state <> 'deleted' THEN
        NEW.deleted_at := now();
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER content_deleted_at BEFORE INSERT OR UPDATE OF state ON content
    FOR EACH ROW EXECUTE FUNCTION content_deleted_at();
