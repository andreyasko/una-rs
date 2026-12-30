-- pg_dump writes `a IS DISTINCT FROM b` without naming the operator, and a
-- restore reads it back with an empty search path, where two citext values
-- are compared as text. A restored site then told `Ann` from `ann` in these
-- two conditions, which the site it came from didn't. Folding the case in
-- text says the same before a dump and after it.
CREATE OR REPLACE TRIGGER profiles_handle_changed
    AFTER UPDATE OF handle ON profiles
    FOR EACH ROW WHEN (NEW.handle IS NOT NULL
                       AND lower(NEW.handle::text) IS DISTINCT FROM lower(OLD.handle::text))
    EXECUTE FUNCTION identity_refuse_retired_handle();

CREATE OR REPLACE TRIGGER accounts_deleted_forget_invites
    AFTER UPDATE OF status, email ON accounts
    FOR EACH ROW
    WHEN (NEW.status = 'deleted' AND OLD.email_verified_at IS NOT NULL
          AND lower(NEW.email::text) IS DISTINCT FROM lower(OLD.email::text))
    EXECUTE FUNCTION invites_forget_address();
