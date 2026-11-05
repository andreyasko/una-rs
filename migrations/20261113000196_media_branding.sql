-- Images that brand the site, as UNA's Designer sets them: the logo and
-- the mark (the short logo), each for light and dark schemes, the app
-- icon and the default cover. Each is an upload an admin claimed; the
-- stable image route serves them to everyone.
CREATE TABLE site_images (
    slot       text PRIMARY KEY CHECK (slot IN ('logo', 'logo_dark', 'mark', 'mark_dark', 'icon', 'cover')),
    media_id   bigint NOT NULL REFERENCES media (id) ON DELETE CASCADE,
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- Clients and caches are told when branding changes.
CREATE FUNCTION site_images_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:media.branding');
    RETURN NULL;
END $$;

CREATE TRIGGER site_images_changed AFTER INSERT OR UPDATE OR DELETE ON site_images
    FOR EACH STATEMENT EXECUTE FUNCTION site_images_changed();
