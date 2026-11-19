-- What the importer last wrote of the audience and picks of an item UNA
-- kept to specific friends or membership levels (its privacy groups 6 and
-- 9), and of one it wrote picks for before: a later run follows UNA while
-- the item is still as written, and leaves a member's change here alone.
CREATE TABLE import_picks (
    content_id bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    audience   audience NOT NULL,
    profiles   bigint[] NOT NULL,
    roles      text[] NOT NULL
);

-- A deleted role leaves what the importer remembers too, so the item it
-- took the role from still reads as written.
CREATE OR REPLACE FUNCTION content_role_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE content SET selected_roles = array_remove(selected_roles, OLD.key)
    WHERE selected_roles <> '{}' AND selected_roles @> ARRAY[OLD.key];
    UPDATE import_picks SET roles = array_remove(roles, OLD.key) WHERE roles @> ARRAY[OLD.key];
    RETURN NULL;
END $$;
