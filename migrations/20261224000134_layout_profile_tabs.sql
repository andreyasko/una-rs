-- Tabs a profile's owner, or a group's admins, add to its page for everyone
-- who sees it (docs/list-navigation.md, "Tabs on a profile's page"): one kind
-- of its content, in an order and from a category. The page's own tabs aren't
-- here: they are the type's sections.
CREATE TABLE profile_tabs (
    id bigint PRIMARY KEY,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    -- The list it shows, as the layout's blocks name it: `discussions.list`.
    kind text NOT NULL,
    -- What the list is asked for besides whose it is: `sort`, `category`, `when`.
    params jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(params) = 'object'),
    position integer NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX profile_tabs_in_order ON profile_tabs (profile_id, position, id);

-- The page carries its tabs: a copy a client kept is changed when it asks
-- (its version, in the change stream).
CREATE TRIGGER profile_tabs_items_inserted AFTER INSERT ON profile_tabs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER profile_tabs_items_updated AFTER UPDATE ON profile_tabs
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER profile_tabs_items_deleted AFTER DELETE ON profile_tabs
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');

-- So are the pages kept for guests, in memory and at the CDN.
CREATE TRIGGER profile_tabs_guest_pages AFTER INSERT OR UPDATE OR DELETE ON profile_tabs
    FOR EACH STATEMENT EXECUTE FUNCTION layout_guest_pages_stale();

CREATE FUNCTION web_purge_profile_tabs_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT 'profile:' || profile_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(SELECT 'profile:' || profile_id FROM new_rows));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER profile_tabs_web_inserted AFTER INSERT ON profile_tabs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_profile_tabs_changed();
CREATE TRIGGER profile_tabs_web_updated AFTER UPDATE ON profile_tabs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_profile_tabs_changed();
CREATE TRIGGER profile_tabs_web_deleted AFTER DELETE ON profile_tabs
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_profile_tabs_changed();

-- A profile's, a group's and an event's page is the wide one (1280 px), as
-- the sections' lists are, so their headers are one width. Only where the
-- seeded value is still there.
UPDATE pages SET design = design || '{"width": "wide"}'::jsonb
WHERE coalesce(design->>'width', 'auto') = 'auto'
  AND uri IN ('/people/{id}', '/organizations/{id}', '/groups/{id}', '/events/{id}');
