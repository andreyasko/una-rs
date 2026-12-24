-- Deleting an account or a profile keeps its row (what it wrote names its
-- author, and groups name their maker), so no `ON DELETE` of the tables that
-- refer to it ever runs. What was only theirs, and the words about them, are
-- erased by the modules once they hear of it.

-- When a deleted account's or profile's erasure was started. The ones
-- deleted before this release have none: `identity.erase_earlier` finds them
-- by that and tells the modules of them, a batch at a time.
ALTER TABLE accounts ADD COLUMN erased_at timestamptz;
ALTER TABLE profiles ADD COLUMN erased_at timestamptz;

-- The handles of deleted profiles, which nobody may take: what others wrote
-- goes on saying `@handle`, and would name whoever took it. The handle itself
-- isn't kept, nor whose it was: only its hash, to refuse it by.
CREATE TABLE retired_handles (
    hash bytea PRIMARY KEY
);

CREATE FUNCTION identity_handle_hash(handle text) RETURNS bytea
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT sha256(convert_to(lower(handle), 'UTF8'))
$$;

-- Refused as a handle someone has is, by the same constraint's name, so
-- every way of taking one (sign-up, a profile, a group) answers
-- `handle_taken`. After the row is written, not before: one that waited on
-- the unique index for the deletion to commit sees what it committed.
CREATE FUNCTION identity_refuse_retired_handle() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM retired_handles WHERE hash = identity_handle_hash(NEW.handle::text)) THEN
        RAISE EXCEPTION 'the handle was a deleted profile''s'
            USING ERRCODE = 'unique_violation', CONSTRAINT = 'profiles_handle_key', TABLE = 'profiles';
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER profiles_handle_inserted
    AFTER INSERT ON profiles
    FOR EACH ROW WHEN (NEW.handle IS NOT NULL)
    EXECUTE FUNCTION identity_refuse_retired_handle();
CREATE TRIGGER profiles_handle_changed
    AFTER UPDATE OF handle ON profiles
    FOR EACH ROW WHEN (NEW.handle IS NOT NULL AND NEW.handle IS DISTINCT FROM OLD.handle)
    EXECUTE FUNCTION identity_refuse_retired_handle();

-- An account's address is overwritten as it is deleted, so the invitations
-- and the requests for one that name it are found then, whatever path deletes
-- it. Only an address the account confirmed: someone may sign up with
-- another's, and deleting that account mustn't take away what they asked for.
CREATE FUNCTION invites_forget_address() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    UPDATE invites SET email = NULL WHERE email = OLD.email;
    DELETE FROM invite_requests WHERE email = OLD.email;
    RETURN NULL;
END $$;

CREATE TRIGGER accounts_deleted_forget_invites
    AFTER UPDATE OF status, email ON accounts
    FOR EACH ROW
    WHEN (NEW.status = 'deleted' AND OLD.email_verified_at IS NOT NULL
          AND NEW.email IS DISTINCT FROM OLD.email)
    EXECUTE FUNCTION invites_forget_address();
