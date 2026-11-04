-- Roles get what UNA's membership levels had: a title, description, icon,
-- an order, whether they can be given now, and storage limits. Quotas may
-- be lifetime caps (period 0). Storage totals are kept per account.

ALTER TABLE roles
    ADD COLUMN title          text NOT NULL DEFAULT '' CHECK (char_length(title) <= 100),
    ADD COLUMN description    text NOT NULL DEFAULT '' CHECK (char_length(description) <= 1000),
    ADD COLUMN icon           text CHECK (icon ~ '^[a-z0-9-]{1,40}$'),
    -- Inactive roles can't be given; accounts holding one keep it.
    ADD COLUMN active         boolean NOT NULL DEFAULT true,
    ADD COLUMN position       integer NOT NULL DEFAULT 0,
    -- Storage limits for holders; NULL is no limit from this role.
    ADD COLUMN storage_bytes  bigint CHECK (storage_bytes >= 0),
    ADD COLUMN storage_files  integer CHECK (storage_files >= 0),
    ADD COLUMN max_file_bytes bigint CHECK (max_file_bytes > 0);

UPDATE roles SET title = initcap(roles.key), position = p.ord
FROM (VALUES ('guest', 0), ('unconfirmed', 1), ('pending', 2), ('suspended', 3),
             ('member', 4), ('premium', 5), ('moderator', 6), ('admin', 7)) AS p (role_key, ord)
WHERE roles.key = p.role_key;
UPDATE roles SET title = initcap(replace(key, '_', ' ')) WHERE title = '';

-- Zero is a lifetime cap: that many uses, ever.
ALTER TABLE role_permissions DROP CONSTRAINT role_permissions_quota_period_secs_check;
ALTER TABLE role_permissions ADD CONSTRAINT role_permissions_quota_period_secs_check
    CHECK (quota_period_secs >= 0);

-- When the holder was told the role is about to end.
ALTER TABLE account_roles ADD COLUMN reminded_at timestamptz;
CREATE INDEX account_roles_expiring ON account_roles (expires_at)
    WHERE expires_at IS NOT NULL AND reminded_at IS NULL;

CREATE TABLE account_storage (
    account_id bigint PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    bytes      bigint NOT NULL DEFAULT 0,
    files      integer NOT NULL DEFAULT 0
);

INSERT INTO account_storage (account_id, bytes, files)
SELECT account_id, sum(size), count(*) FROM media GROUP BY account_id;

-- Kept in the same transaction as every upload and deletion, whichever
-- module or job makes it.
CREATE FUNCTION account_storage_track() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP IN ('UPDATE', 'DELETE') THEN
        UPDATE account_storage SET bytes = greatest(bytes - OLD.size, 0), files = greatest(files - 1, 0)
        WHERE account_id = OLD.account_id;
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        INSERT INTO account_storage (account_id, bytes, files) VALUES (NEW.account_id, NEW.size, 1)
        ON CONFLICT (account_id) DO UPDATE
            SET bytes = account_storage.bytes + EXCLUDED.bytes, files = account_storage.files + 1;
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER media_account_storage
    AFTER INSERT OR DELETE OR UPDATE OF size, account_id ON media
    FOR EACH ROW EXECUTE FUNCTION account_storage_track();
