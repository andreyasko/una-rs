-- Guests' resolved pages are kept in memory for a while (`layout`
-- settings, `guest_cache_seconds`), and a profile's page among them shows
-- what the profile lets a guest see. When a profile's `visible_to`
-- changes, every node drops the guests' pages it holds, so a profile that
-- went private isn't shown from memory. Only that column's changes fire
-- it: they are rare, and dropping every page is cheap next to finding
-- the ones a profile is on.
CREATE FUNCTION layout_guest_pages_stale() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:layout.guests');
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_visibility_guest_pages AFTER UPDATE OF visible_to ON profiles
    FOR EACH ROW WHEN (OLD.visible_to IS DISTINCT FROM NEW.visible_to)
    EXECUTE FUNCTION layout_guest_pages_stale();
