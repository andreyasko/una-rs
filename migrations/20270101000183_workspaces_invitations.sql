-- Invitations into a workspace: to an address, whose owner alone may take it,
-- or a link for whoever has it, used once. Only the code's hash is kept.
CREATE TABLE workspace_invitations (
    id           bigint PRIMARY KEY,
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    inviter_id   bigint REFERENCES profiles (id) ON DELETE SET NULL,
    email        citext,
    role         workspace_role NOT NULL,
    -- The groups whoever takes it is put into: a guest sees nothing else.
    group_ids    bigint[] NOT NULL DEFAULT '{}' CHECK (cardinality(group_ids) <= 20),
    token_hash   bytea NOT NULL UNIQUE,
    created_at   timestamptz NOT NULL DEFAULT now(),
    expires_at   timestamptz NOT NULL,
    accepted_at  timestamptz,
    accepted_by  bigint REFERENCES profiles (id) ON DELETE SET NULL,
    revoked_at   timestamptz,
    CHECK (role <> 'guest' OR cardinality(group_ids) > 0)
);
CREATE INDEX workspace_invitations_workspace ON workspace_invitations (workspace_id, id DESC);
CREATE INDEX workspace_invitations_inviter ON workspace_invitations (inviter_id) WHERE inviter_id IS NOT NULL;
CREATE INDEX workspace_invitations_accepted_by ON workspace_invitations (accepted_by) WHERE accepted_by IS NOT NULL;
CREATE INDEX workspace_invitations_expiring ON workspace_invitations (expires_at);
CREATE INDEX workspace_invitations_email ON workspace_invitations (email) WHERE email IS NOT NULL;

-- A deleted account's address goes from invitations while it is still known.
-- One not taken goes whole: without its address anyone could take it.
CREATE FUNCTION workspace_invitations_forget_address() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM workspace_invitations WHERE email = OLD.email AND accepted_at IS NULL;
    UPDATE workspace_invitations SET email = NULL WHERE email = OLD.email;
    RETURN NULL;
END $$;
CREATE TRIGGER accounts_deleted_forget_workspace_invitations
    AFTER UPDATE OF status, email ON accounts
    FOR EACH ROW
    WHEN (NEW.status = 'deleted' AND OLD.email_verified_at IS NOT NULL
          AND lower(NEW.email::text) IS DISTINCT FROM lower(OLD.email::text))
    EXECUTE FUNCTION workspace_invitations_forget_address();
