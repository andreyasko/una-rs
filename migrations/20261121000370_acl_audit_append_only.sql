-- The audit log (docs/access-model.md, "The audit log"): who acted (the
-- account and the profile it acted as), whom a row is about (the subject:
-- an account, a profile, an item) and, for a read of private data, the
-- elevation it was made under. Rows are append-only: only retention
-- removes them, once they are older than `audit.retention_days`.

-- An audit row outlives its actor: accounts aren't deleted today, and when
-- erasure comes the record of what they did stays (an opaque id), so the
-- key that would rewrite rows on a delete goes.
ALTER TABLE admin_audit DROP CONSTRAINT IF EXISTS admin_audit_account_id_fkey;

ALTER TABLE admin_audit
    ADD COLUMN profile_id         bigint,
    ADD COLUMN subject_account_id bigint,
    ADD COLUMN subject_profile_id bigint,
    ADD COLUMN subject_item_id    bigint,
    ADD COLUMN elevation_id       bigint;

-- Role changes so far name the account they are about as their target.
UPDATE admin_audit SET subject_account_id = target::bigint
WHERE (action LIKE 'role.%' OR action LIKE 'studio_role.%')
  AND target ~ '^[0-9]{1,18}$';

-- How long the log keeps a row, in days: the `audit` settings group's
-- `retention_days`, 400 by default and never less than 30, as the server
-- reads it (`una_acl::AuditSettings`).
CREATE FUNCTION audit_retention_days() RETURNS integer
    LANGUAGE sql STABLE
    SET search_path FROM CURRENT
AS $$
    SELECT GREATEST(30, LEAST(3650, COALESCE(
        (SELECT CASE WHEN jsonb_typeof(value -> 'retention_days') = 'number'
                     THEN (value ->> 'retention_days')::numeric END
         FROM settings WHERE key = 'audit'),
        400)))::integer
$$;

-- Refuses every change of a row, and the removal of one retention doesn't
-- allow yet, whoever asks: the application's code, SQL typed by hand, an
-- old server. TRUNCATE is refused too.
CREATE FUNCTION audit_append_only() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path FROM CURRENT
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

-- Retention: removes up to `batch` of the oldest rows past
-- `audit.retention_days` and answers how many went (`acl.prune_audit`).
-- It runs as the role that owns it (the migrations' role), so a site can
-- give the application's role INSERT and SELECT on admin_audit and EXECUTE
-- on this, and no UPDATE or DELETE at all (docs/upgrade.md).
CREATE FUNCTION audit_prune(batch integer) RETURNS bigint
    LANGUAGE plpgsql
    SECURITY DEFINER
    SET search_path FROM CURRENT
AS $$
DECLARE
    removed bigint;
BEGIN
    WITH old AS (
        SELECT id FROM admin_audit
        WHERE created_at < now() - make_interval(days => audit_retention_days())
        ORDER BY id
        LIMIT GREATEST(batch, 0)
    )
    DELETE FROM admin_audit a USING old WHERE a.id = old.id;
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END
$$;

-- Elevations: a holder of a sensitive permission opening it for a while,
-- with a reason, on one session (`POST /me/elevations`). Reads under one
-- are audited with its id.
CREATE TABLE elevations (
    id            bigint PRIMARY KEY,
    account_id    bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    session_id    bigint NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    profile_id    bigint,
    permission    text NOT NULL,
    reason        text NOT NULL,
    reason_choice text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    ended_at      timestamptz
);
-- A session's open elevations, read once per request by its holders; also
-- the key to sessions.
CREATE INDEX elevations_session ON elevations (session_id, permission) WHERE ended_at IS NULL;
CREATE INDEX elevations_session_all ON elevations (session_id);
CREATE INDEX elevations_account ON elevations (account_id);

-- A site's overrides of `content.view_any`, which A5 splits: what it held
-- by default (pending, rejected and scheduled items) is
-- `content.view_unpublished`; seeing what an audience leaves out is the
-- sensitive `content.view_private`, which nobody holds until a site grants
-- it, and isn't carried over.
INSERT INTO role_permissions (role, permission, allowed, quota_count, quota_period_secs)
SELECT role, 'content.view_unpublished', allowed, quota_count, quota_period_secs
FROM role_permissions WHERE permission = 'content.view_any'
ON CONFLICT (role, permission) DO NOTHING;
DELETE FROM role_permissions WHERE permission = 'content.view_any';
