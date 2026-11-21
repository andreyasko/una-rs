-- Pages una-rs renders for guests are cached by a CDN (`[web.cdn]`) under
-- tags: `content:<id>` for each item a page shows, `profile:<id>` for each
-- profile (docs/web-public.md). When what a page shows changes, its tags
-- go here, in the same transaction as the change, whichever path made it;
-- a job drains the queue into `web.pages_changed` events, whose subscriber
-- asks the CDN to purge them. A tag waiting here is waiting once.
CREATE TABLE web_purge_queue (
    tag       text PRIMARY KEY,
    queued_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX web_purge_queue_oldest ON web_purge_queue (queued_at);

-- The events the CDN was asked to purge, so a delivery that runs again
-- (delivery is at least once) doesn't ask twice. Pruned after a day.
CREATE TABLE web_purges_sent (
    event_id bigint PRIMARY KEY,
    sent_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX web_purges_sent_at ON web_purges_sent (sent_at);

CREATE FUNCTION web_purge(tags text[]) RETURNS void LANGUAGE sql AS $$
    INSERT INTO web_purge_queue (tag)
    SELECT DISTINCT t FROM unnest(tags) t WHERE t IS NOT NULL
    ON CONFLICT (tag) DO NOTHING
$$;

-- An item's document got a new version (its card, media, links or poll
-- changed, `content_docs_stale`), or the item is gone.
CREATE FUNCTION web_purge_docs_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        PERFORM web_purge(ARRAY(SELECT 'content:' || content_id FROM new_rows));
    ELSIF TG_OP = 'DELETE' THEN
        PERFORM web_purge(ARRAY(SELECT 'content:' || content_id FROM old_rows));
    ELSE
        PERFORM web_purge(ARRAY(
            SELECT 'content:' || n.content_id FROM new_rows n JOIN old_rows o USING (content_id)
            WHERE n.version IS DISTINCT FROM o.version));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER content_docs_web_inserted AFTER INSERT ON content_docs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_docs_changed();
CREATE TRIGGER content_docs_web_updated AFTER UPDATE ON content_docs
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_docs_changed();
CREATE TRIGGER content_docs_web_deleted AFTER DELETE ON content_docs
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_docs_changed();

-- Who may see an item is on its own row, not in its document: an item made
-- private, deleted or held for moderation leaves the pages that showed it.
CREATE FUNCTION web_purge_content_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM web_purge(ARRAY(
        SELECT 'content:' || n.id FROM new_rows n JOIN old_rows o USING (id)
        WHERE (n.audience, n.state, n.moderation, n.anonymous, n.context_id,
               n.allowed_roles, n.selected_roles, n.comments_enabled, n.published_at)
              IS DISTINCT FROM
              (o.audience, o.state, o.moderation, o.anonymous, o.context_id,
               o.allowed_roles, o.selected_roles, o.comments_enabled, o.published_at)));
    RETURN NULL;
END $$;

CREATE TRIGGER content_web_updated AFTER UPDATE ON content
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_content_changed();

-- A profile's name, handle, picture, words or privacy, on its own page and
-- beside everything it wrote.
CREATE FUNCTION web_purge_profiles_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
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

CREATE TRIGGER profiles_web_updated AFTER UPDATE ON profiles
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_profiles_changed();
CREATE TRIGGER profiles_web_deleted AFTER DELETE ON profiles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_profiles_changed();

-- A group's privacy: its page is its profile's.
CREATE FUNCTION web_purge_groups_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM web_purge(ARRAY(
        SELECT 'profile:' || n.id FROM new_rows n JOIN old_rows o USING (id)
        WHERE n.visibility IS DISTINCT FROM o.visibility));
    RETURN NULL;
END $$;

CREATE TRIGGER groups_web_updated AFTER UPDATE ON groups
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION web_purge_groups_changed();
