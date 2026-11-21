-- What else changes guests' pages (docs/web-public.md, "Purging"), and a
-- switch so a site without a CDN queues nothing.

-- Whether a CDN is configured: `web.drain_purges` sets it from `[web.cdn]`
-- each time it runs. Off, the triggers return before they read a row.
CREATE TABLE web_cdn (
    one     boolean PRIMARY KEY DEFAULT true CHECK (one),
    enabled boolean NOT NULL DEFAULT false
);
INSERT INTO web_cdn DEFAULT VALUES;

CREATE FUNCTION web_cdn_on() RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT COALESCE((SELECT enabled FROM web_cdn), false)
$$;

CREATE OR REPLACE FUNCTION web_purge(tags text[]) RETURNS void LANGUAGE sql AS $$
    INSERT INTO web_purge_queue (tag)
    SELECT DISTINCT t FROM unnest(tags) t WHERE t IS NOT NULL AND web_cdn_on()
    ON CONFLICT (tag) DO NOTHING
$$;

-- An item's document got a new version, or the item is gone; a comment's
-- is its target's page too.
CREATE OR REPLACE FUNCTION web_purge_docs_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT' THEN
        PERFORM web_purge(ARRAY(
            SELECT 'content:' || COALESCE(cm.target_id, n.content_id)
            FROM new_rows n LEFT JOIN comments cm ON cm.id = n.content_id));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT 'content:' || content_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT 'content:' || COALESCE(cm.target_id, n.content_id)
            FROM new_rows n JOIN old_rows o USING (content_id)
            LEFT JOIN comments cm ON cm.id = n.content_id
            WHERE n.version IS DISTINCT FROM o.version));
    END IF;
    RETURN NULL;
END $$;

-- Who may see an item, or a comment: a comment hidden, deleted or held is
-- on its target's page.
CREATE OR REPLACE FUNCTION web_purge_content_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    PERFORM web_purge(ARRAY(
        SELECT 'content:' || COALESCE(cm.target_id, n.id)
        FROM new_rows n JOIN old_rows o USING (id)
        LEFT JOIN comments cm ON cm.id = n.id
        WHERE (n.audience, n.state, n.moderation, n.anonymous, n.context_id,
               n.allowed_roles, n.selected_roles, n.comments_enabled, n.published_at)
              IS DISTINCT FROM
              (o.audience, o.state, o.moderation, o.anonymous, o.context_id,
               o.allowed_roles, o.selected_roles, o.comments_enabled, o.published_at)));
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION web_purge_profiles_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT 'profile:' || id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT 'profile:' || n.id FROM new_rows n JOIN old_rows o USING (id)
            WHERE (n.display_name, n.handle, n.about, n.avatar_media_id, n.cover_media_id,
                   n.status, n.visible_to, n.kind)
                  IS DISTINCT FROM
                  (o.display_name, o.handle, o.about, o.avatar_media_id, o.cover_media_id,
                   o.status, o.visible_to, o.kind)));
    END IF;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION web_purge_groups_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    PERFORM web_purge(ARRAY(
        SELECT 'profile:' || n.id FROM new_rows n JOIN old_rows o USING (id)
        WHERE n.visibility IS DISTINCT FROM o.visibility));
    RETURN NULL;
END $$;

-- A comment written, edited, pinned or deleted: its target's page.
CREATE FUNCTION web_purge_comments_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT' THEN
        PERFORM web_purge(ARRAY(SELECT 'content:' || target_id FROM new_rows));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT 'content:' || target_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT 'content:' || n.target_id FROM new_rows n JOIN old_rows o USING (id)
            WHERE (n.body, n.pinned_at, n.target_id, n.parent_id)
                  IS DISTINCT FROM (o.body, o.pinned_at, o.target_id, o.parent_id)));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER comments_web_inserted AFTER INSERT ON comments
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_comments_changed();
CREATE TRIGGER comments_web_updated AFTER UPDATE ON comments
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_comments_changed();
CREATE TRIGGER comments_web_deleted AFTER DELETE ON comments
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_comments_changed();

-- A profile field's value or who may see it (`fields.profile_info`).
CREATE FUNCTION web_purge_field_values_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT web_cdn_on() THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT' THEN
        PERFORM web_purge(ARRAY(SELECT DISTINCT 'profile:' || profile_id FROM new_rows));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT DISTINCT 'profile:' || profile_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT DISTINCT 'profile:' || profile_id FROM new_rows
            UNION SELECT 'profile:' || profile_id FROM old_rows));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER profile_field_values_web_inserted AFTER INSERT ON profile_field_values
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_field_values_changed();
CREATE TRIGGER profile_field_values_web_updated AFTER UPDATE ON profile_field_values
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_field_values_changed();
CREATE TRIGGER profile_field_values_web_deleted AFTER DELETE ON profile_field_values
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_field_values_changed();

-- What every page may show: the layout (pages, their roles, blocks), the
-- roles' permissions (a guest's), field definitions, the branding's
-- images, the site's words and settings. `site` is on every page, so one
-- purge of it is everything; these are an admin's changes, and rare.
CREATE FUNCTION web_purge_site() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF web_cdn_on() THEN
        PERFORM web_purge(ARRAY['site']);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER pages_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON pages
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER page_blocks_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON page_blocks
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER role_permissions_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON role_permissions
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER field_defs_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON field_defs
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER site_images_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON site_images
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER i18n_messages_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON i18n_messages
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
CREATE TRIGGER settings_web_site AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON settings
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_site();
