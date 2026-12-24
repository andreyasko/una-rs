-- An answer to an event given, changed or taken back: its page names who
-- answered (`/events/{id}/attendees`, docs/web-public.md, "Purging"). Those
-- going are counted on the event's row, whose document purges it already; a
-- "maybe" changes no count.
CREATE FUNCTION web_purge_event_attendees_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT' THEN
        PERFORM web_purge(ARRAY(SELECT DISTINCT 'content:' || event_id FROM new_rows));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT DISTINCT 'content:' || event_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT DISTINCT 'content:' || n.event_id
            FROM new_rows n JOIN old_rows o USING (event_id, profile_id)
            WHERE (n.status, n.created_at) IS DISTINCT FROM (o.status, o.created_at)));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER event_attendees_web_inserted AFTER INSERT ON event_attendees
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_event_attendees_changed();
CREATE TRIGGER event_attendees_web_updated AFTER UPDATE ON event_attendees
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_event_attendees_changed();
CREATE TRIGGER event_attendees_web_deleted AFTER DELETE ON event_attendees
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_event_attendees_changed();
