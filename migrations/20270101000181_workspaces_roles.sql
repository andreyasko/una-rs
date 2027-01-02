-- A workspace other than the site's own has a name its address is made of,
-- and its people a role there: these are apart from the site's roles.
ALTER TABLE workspaces ADD COLUMN slug text UNIQUE
    CHECK (slug ~ '^[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])$');
ALTER TABLE workspaces ADD CONSTRAINT workspaces_have_an_address CHECK (id = 1 OR slug IS NOT NULL);

CREATE TYPE workspace_role AS ENUM ('owner', 'admin', 'member', 'guest');

-- The profile is the membership: nobody is in a workspace without one. In the
-- site's own everyone is a member, and the site's roles say the rest. A
-- constant default fills the column without rewriting the table.
ALTER TABLE profiles ADD COLUMN workspace_role workspace_role NOT NULL DEFAULT 'member';
-- What a profile's status was when it left, which it is again when asked back:
-- leaving doesn't lift a suspension.
ALTER TABLE profiles ADD COLUMN left_as profile_status;

-- Kept sessions carry the role, as they carry the profile's status.
CREATE OR REPLACE FUNCTION identity_profiles_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM identity_forget_accounts(ARRAY(
        SELECT DISTINCT n.account_id FROM new_rows n JOIN old_rows o ON o.id = n.id
        WHERE o.status IS DISTINCT FROM n.status
           OR o.workspace_role IS DISTINCT FROM n.workspace_role
           OR o.account_id <> n.account_id));
    RETURN NULL;
END $$;

-- Whether a workspace's guest may know of a profile there: itself, a group it
-- is in or asked into, and whoever shares a group or a conversation with it.
CREATE FUNCTION workspace_guest_sees(guest bigint, other bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT guest = other
        OR EXISTS (SELECT 1 FROM group_members m
                   WHERE m.group_id = other AND m.profile_id = guest AND m.status IN ('active', 'invited'))
        OR EXISTS (SELECT 1 FROM group_members mine
                   JOIN group_members theirs ON theirs.group_id = mine.group_id
                   WHERE mine.profile_id = guest AND mine.status = 'active'
                     AND theirs.profile_id = other AND theirs.status = 'active')
        OR EXISTS (SELECT 1 FROM conversation_members mine
                   JOIN conversation_members theirs ON theirs.conversation_id = mine.conversation_id
                   WHERE mine.profile_id = guest AND mine.left_at IS NULL AND theirs.profile_id = other)
$$;

-- What the two give follows from the profile, as `member` does, and is never
-- granted. A site that made a role of either key has to rename it first.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM roles WHERE key IN ('workspace_guest', 'workspace_admin')) THEN
        RAISE EXCEPTION 'this site has a role named workspace_guest or workspace_admin, which una-rs now gives by workspace: rename it (a new role holding what it holds, its holders given the new one) and run the migrations again';
    END IF;
END $$;
INSERT INTO roles (key, is_system, title, description, position)
SELECT v.key, true, v.title, v.description, v.n + (SELECT max(position) FROM roles)
FROM (VALUES
    (1, 'workspace_guest', 'Workspace guest',
     'In a workspace for the groups they were asked into, in place of Member.'),
    (2, 'workspace_admin', 'Workspace admin',
     'An owner or admin of a workspace, beside Member. It opens nothing private.')
) AS v (n, key, title, description);
