-- Servers keep, in memory, where an old UNA address leads (docs/web-public.md,
-- "Redirects"): an `import_ids` row, or a profile found by its handle. Either
-- changing drops what every node holds. Imports change many rows in one
-- statement and handles change rarely, so a statement trigger that drops
-- everything is cheaper than finding the entries a change touches.
CREATE FUNCTION web_redirects_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:web.redirects');
    RETURN NULL;
END $$;

CREATE TRIGGER import_ids_web_redirects AFTER INSERT OR UPDATE OR DELETE ON import_ids
    FOR EACH STATEMENT EXECUTE FUNCTION web_redirects_changed();
CREATE TRIGGER profiles_web_redirects AFTER UPDATE OF handle ON profiles
    FOR EACH STATEMENT EXECUTE FUNCTION web_redirects_changed();
CREATE TRIGGER profiles_web_redirects_deleted AFTER DELETE ON profiles
    FOR EACH STATEMENT EXECUTE FUNCTION web_redirects_changed();
