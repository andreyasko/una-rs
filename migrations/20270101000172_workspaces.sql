-- Workspaces: who and what is kept apart on one server. A profile belongs to
-- one for good, and everything it writes is in it; nobody sees, finds or is
-- tied to what is in another. An account may have a profile in several.
--
-- Every site has the first, its own. A community is a site with no other.
CREATE TABLE workspaces (
    id         bigint PRIMARY KEY,
    -- Empty for the site's own, which goes by the site's name.
    name       text NOT NULL DEFAULT '' CHECK (char_length(name) <= 100),
    created_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO workspaces (id) VALUES (1);

-- The only workspace there is; null once there are more. What makes a profile
-- without saying where is then refused, not put in somebody's workspace.
CREATE FUNCTION workspace_only() RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN count(*) = 1 THEN min(id) END
    FROM (SELECT id FROM workspaces LIMIT 2) first_two
$$;

-- Everyone there is now is in the first. A constant default fills the column
-- without rewriting the table.
ALTER TABLE profiles ADD COLUMN workspace_id bigint NOT NULL DEFAULT 1;
ALTER TABLE profiles ALTER COLUMN workspace_id SET DEFAULT workspace_only();
-- Checked by a later migration, which doesn't hold up writes meanwhile.
ALTER TABLE profiles ADD CONSTRAINT profiles_workspace_id_fkey
    FOREIGN KEY (workspace_id) REFERENCES workspaces (id) NOT VALID;

CREATE FUNCTION profiles_keep_workspace() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'a profile stays in its workspace'
        USING ERRCODE = 'integrity_constraint_violation', CONSTRAINT = 'one_workspace';
END $$;

CREATE TRIGGER profiles_workspace_changed
    BEFORE UPDATE OF workspace_id ON profiles
    FOR EACH ROW WHEN (NEW.workspace_id IS DISTINCT FROM OLD.workspace_id)
    EXECUTE FUNCTION profiles_keep_workspace();

-- Refuses rows that tie two profiles of different workspaces, whichever way
-- they were written. The arguments name the two columns. A site with one
-- workspace has nothing to check, and pays a look at `workspaces`.
CREATE FUNCTION workspace_refuse_ties() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    apart boolean;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    EXECUTE format(
        'SELECT EXISTS (SELECT 1 FROM new_rows n
                        JOIN profiles a ON a.id = n.%I JOIN profiles b ON b.id = n.%I
                        WHERE a.workspace_id <> b.workspace_id)',
        TG_ARGV[0], TG_ARGV[1])
    INTO apart;
    IF apart THEN
        RAISE EXCEPTION '% ties profiles of two workspaces', TG_TABLE_NAME
            USING ERRCODE = 'integrity_constraint_violation', CONSTRAINT = 'one_workspace',
                  TABLE = TG_TABLE_NAME;
    END IF;
    RETURN NULL;
END $$;

-- The same of a conversation's members: each against another of them.
CREATE FUNCTION workspace_refuse_members() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    IF EXISTS (
        SELECT 1 FROM new_rows n
        JOIN profiles a ON a.id = n.profile_id
        CROSS JOIN LATERAL (
            SELECT m.profile_id FROM conversation_members m
            WHERE m.conversation_id = n.conversation_id AND m.profile_id <> n.profile_id
            LIMIT 1
        ) other
        JOIN profiles b ON b.id = other.profile_id
        WHERE a.workspace_id <> b.workspace_id
    ) THEN
        RAISE EXCEPTION 'a conversation ties profiles of two workspaces'
            USING ERRCODE = 'integrity_constraint_violation', CONSTRAINT = 'one_workspace',
                  TABLE = TG_TABLE_NAME;
    END IF;
    RETURN NULL;
END $$;
