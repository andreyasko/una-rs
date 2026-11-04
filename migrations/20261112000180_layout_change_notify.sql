-- Servers keep pages, blocks and menus in memory; any change to them tells
-- every server to reload, whichever path made it.
CREATE FUNCTION layout_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:layout');
    RETURN NULL;
END $$;

CREATE TRIGGER pages_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON pages
    FOR EACH STATEMENT EXECUTE FUNCTION layout_changed();
CREATE TRIGGER page_blocks_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON page_blocks
    FOR EACH STATEMENT EXECUTE FUNCTION layout_changed();
CREATE TRIGGER menus_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON menus
    FOR EACH STATEMENT EXECUTE FUNCTION layout_changed();
CREATE TRIGGER menu_items_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON menu_items
    FOR EACH STATEMENT EXECUTE FUNCTION layout_changed();
