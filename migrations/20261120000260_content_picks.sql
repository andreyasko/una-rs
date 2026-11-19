-- Who an item with audience `selected` is for, as its author picked them:
-- profiles (UNA's `sys_privacy_groups_custom_members`) and roles (its
-- `sys_privacy_groups_custom_memberships`, levels being roles here).
-- Picks are the item's own, as UNA's are. A picked profile sees the item
-- while it is still the author's friend; a holder of a picked role sees
-- it without being one.
--
-- This file touches `content` alone. The constant default adds the column
-- without rewriting the table, and the checks are added `NOT VALID`, so
-- nothing reads it while it is locked: they bind every write from here on,
-- and the next file validates the rows already there under a lock that
-- blocks no one. No row can hold a pick yet, so they find nothing.
--
-- Roles the platform gives by standing (guests, `member`, and the
-- restricted `unconfirmed`, `pending` and `suspended`) can't be picked.
ALTER TABLE content
    ADD COLUMN selected_roles text[] NOT NULL DEFAULT '{}',
    ADD CONSTRAINT content_selected_roles_check
        CHECK (audience = 'selected' OR selected_roles = '{}') NOT VALID,
    ADD CONSTRAINT content_selected_roles_pickable_check
        CHECK (NOT selected_roles && ARRAY['guest', 'member', 'unconfirmed', 'pending', 'suspended']) NOT VALID;

-- The visibility predicate asks `EXISTS (... WHERE content_id = item AND
-- profile_id = viewer)`, which the primary key answers. The second index
-- serves deleting a profile and a profile's picks.
CREATE TABLE content_picks (
    content_id bigint NOT NULL REFERENCES content (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    PRIMARY KEY (content_id, profile_id)
);
CREATE INDEX content_picks_profile ON content_picks (profile_id);

-- A pick added or taken away changes who may see the item: connections
-- holding it re-render it, and one that may no longer see it gets a
-- tombstone. An album's preview shows items picked as the album is, so
-- its card changes with them.
CREATE FUNCTION content_picks_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ids bigint[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        ids := ARRAY(SELECT DISTINCT content_id FROM new_rows);
    ELSE
        ids := ARRAY(SELECT DISTINCT content_id FROM old_rows);
    END IF;
    PERFORM una_notify_items(ids);
    PERFORM albums_changed(ARRAY(
        SELECT c.id FROM content c WHERE c.id = ANY(ids) AND c.kind = 'album'
        UNION
        SELECT i.album_id FROM file_items i WHERE i.id = ANY(ids) AND i.album_id IS NOT NULL));
    RETURN NULL;
END $$;

CREATE TRIGGER content_picks_inserted AFTER INSERT ON content_picks
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_picks_changed();
CREATE TRIGGER content_picks_deleted AFTER DELETE ON content_picks
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_picks_changed();

-- The album preview compares the picked roles too.
CREATE OR REPLACE FUNCTION albums_content_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM albums_changed(ARRAY(
        WITH changed AS (
            SELECT n.id, n.kind FROM old_rows o JOIN new_rows n ON n.id = o.id
            WHERE (o.state, o.moderation, o.audience, o.context_id, o.author_id, o.allowed_roles, o.selected_roles)
                  IS DISTINCT FROM (n.state, n.moderation, n.audience, n.context_id, n.author_id, n.allowed_roles,
                                    n.selected_roles)
        )
        SELECT id FROM changed WHERE kind = 'album'
        UNION
        SELECT i.album_id FROM file_items i JOIN changed ch ON ch.id = i.id
        WHERE i.album_id IS NOT NULL));
    RETURN NULL;
END $$;

-- An item picked for some of a group's members stays theirs: only the
-- other audiences of a closed or secret group become its members'.
DROP TRIGGER content_group_audience ON content;
CREATE TRIGGER content_group_audience
    BEFORE INSERT OR UPDATE OF audience, context_id ON content
    FOR EACH ROW
    WHEN (NEW.context_id IS NOT NULL AND NEW.audience NOT IN ('context', 'selected'))
    EXECUTE FUNCTION groups_content_audience();

-- A role deleted is no longer picked: taken out of the items that pick it
-- in the statement that deletes it, whatever deletes it. The partial index
-- of the next file but one finds them; an item left with no pick is seen
-- by its picked profiles, or by its author and staff alone.
CREATE FUNCTION content_role_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE content SET selected_roles = array_remove(selected_roles, OLD.key)
    WHERE selected_roles <> '{}' AND selected_roles @> ARRAY[OLD.key];
    RETURN NULL;
END $$;

CREATE TRIGGER roles_unpicked AFTER DELETE ON roles
    FOR EACH ROW EXECUTE FUNCTION content_role_deleted();
