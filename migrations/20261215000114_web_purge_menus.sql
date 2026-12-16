-- Guests' pages show menus: a page's tabs and actions, and the footer
-- under every page (`GET /layout/navigation`'s `footer`). A change to a
-- menu or its items purges `site`, as the layout's other tables do
-- (`web_purge_site`, 20261121000392); these are an admin's changes, and
-- rare.
CREATE TRIGGER menus_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON menus
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER menu_items_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON menu_items
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
