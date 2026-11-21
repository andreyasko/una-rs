-- Rows are append-only: only retention removes them, once they are older
-- than the retention in force (docs/access-model.md, "The audit log").

-- Every value `audit.retention_days` has had, and since when, written by
-- a trigger on `settings` (below) as the migrations' role. A shortened
-- retention takes effect only once every row the longer one promised to
-- keep has had its time: lowering 400 days to 30 removes nothing for 400
-- days, so an owner (or SQL with the application's credential) can't
-- shorten the log to erase what was recorded last month. A longer one
-- takes effect at once.
CREATE TABLE audit_retention_log (
    set_at timestamptz PRIMARY KEY,
    days   integer NOT NULL CHECK (days BETWEEN 30 AND 3650)
);

-- `retention_days` of a settings value as the server reads it
-- (`una_acl::AuditSettings`): 400 by default, held to 30 to 3650.
CREATE FUNCTION audit_retention_of(value jsonb) RETURNS integer
    LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT GREATEST(30, LEAST(3650, COALESCE(
        CASE WHEN jsonb_typeof(value -> 'retention_days') = 'number'
             THEN (value ->> 'retention_days')::numeric END,
        400)))::integer
$$;

-- What the site has now is where the log starts.
INSERT INTO audit_retention_log (set_at, days)
SELECT '-infinity', audit_retention_of((SELECT value FROM settings WHERE key = 'audit'));

-- Records a change of `audit.retention_days`. SECURITY DEFINER: it runs as
-- the migrations' role, so the log is written even where the application's
-- role may only read it (docs/upgrade.md).
CREATE FUNCTION audit_retention_changed() RETURNS trigger
    LANGUAGE plpgsql
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    new_days integer;
BEGIN
    IF (CASE WHEN TG_OP = 'DELETE' THEN OLD.key ELSE NEW.key END) <> 'audit' THEN
        RETURN NULL;
    END IF;
    new_days := audit_retention_of(CASE WHEN TG_OP = 'DELETE' THEN NULL ELSE NEW.value END);
    IF new_days IS DISTINCT FROM (SELECT l.days FROM audit_retention_log l ORDER BY l.set_at DESC LIMIT 1) THEN
        INSERT INTO audit_retention_log AS l (set_at, days)
        VALUES (clock_timestamp(), new_days)
        ON CONFLICT (set_at) DO UPDATE SET days = EXCLUDED.days;
    END IF;
    RETURN NULL;
END
$$;

-- Settings change rarely; the function looks at the `audit` row alone.
CREATE TRIGGER settings_audit_retention
    AFTER INSERT OR UPDATE OR DELETE ON settings
    FOR EACH ROW EXECUTE FUNCTION audit_retention_changed();

-- How long the log keeps a row now, in days: the longest retention in
-- force at any time within its own number of days. The one set last always
-- counts; one it replaced counts until that many days after it was
-- replaced.
CREATE FUNCTION audit_retention_days() RETURNS integer
    LANGUAGE sql STABLE
    SET search_path = pg_catalog, public
AS $$
    SELECT COALESCE(max(l.days), 400) FROM (
        SELECT days, lead(set_at) OVER (ORDER BY set_at) AS replaced_at
        FROM audit_retention_log
    ) l
    WHERE l.replaced_at IS NULL OR l.replaced_at > now() - make_interval(days => l.days)
$$;

-- Refuses every change of a row, and the removal of one retention doesn't
-- allow yet, whoever asks but the table's owner (who can drop the
-- trigger): the application's code, SQL typed by hand, an old server.
-- TRUNCATE is refused too.
CREATE FUNCTION audit_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, public
AS $$
BEGIN
    IF TG_OP = 'DELETE' AND OLD.created_at < now() - make_interval(days => audit_retention_days()) THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'admin_audit is append-only: % refused', TG_OP
        USING ERRCODE = 'insufficient_privilege',
              HINT = 'Only rows older than audit.retention_days are removed, by audit_prune().';
END
$$;

CREATE TRIGGER admin_audit_append_only
    BEFORE UPDATE OR DELETE ON admin_audit
    FOR EACH ROW EXECUTE FUNCTION audit_append_only();

CREATE TRIGGER admin_audit_no_truncate
    BEFORE TRUNCATE ON admin_audit
    FOR EACH STATEMENT EXECUTE FUNCTION audit_append_only();

-- Retention: removes up to `batch` of the oldest rows past the retention
-- and answers how many went (`acl.prune_audit`). Ids are time-ordered
-- (`una_core::Id`: milliseconds since 2000-01-01 above 21 bits), so the
-- cutoff is also an id bound and the primary key's range stops at it: a
-- run with nothing to remove reads nothing. `created_at` is checked as
-- well, for a row whose id and clock disagree.
--
-- It runs as the role that owns it (the migrations' role), so a site can
-- give the application's role INSERT and SELECT on admin_audit and EXECUTE
-- on this, and no UPDATE or DELETE at all (docs/upgrade.md).
CREATE FUNCTION audit_prune(batch integer) RETURNS bigint
    LANGUAGE plpgsql
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    cutoff timestamptz := now() - make_interval(days => audit_retention_days());
    bound bigint := (floor(extract(epoch FROM cutoff) * 1000)::bigint - 946684800000) << 21;
    removed bigint;
BEGIN
    WITH old AS (
        SELECT id FROM admin_audit
        WHERE id < bound AND created_at < cutoff
        ORDER BY id
        LIMIT GREATEST(batch, 0)
    )
    DELETE FROM admin_audit a USING old WHERE a.id = old.id;
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END
$$;
