-- The items that pick a deleted role are taken in the order every change to
-- many items takes them: an album before what is in it, and then by id. Found
-- as the table has them, one could be held while another was waited for that
-- something else held, which waited for the first.
CREATE OR REPLACE FUNCTION content_role_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM content
    WHERE selected_roles <> '{}' AND selected_roles @> ARRAY[OLD.key]
    ORDER BY kind <> 'album', id FOR NO KEY UPDATE;
    UPDATE content SET selected_roles = array_remove(selected_roles, OLD.key)
    WHERE selected_roles <> '{}' AND selected_roles @> ARRAY[OLD.key];
    UPDATE import_picks SET roles = array_remove(roles, OLD.key) WHERE roles @> ARRAY[OLD.key];
    RETURN NULL;
END $$;
