-- A deleted profile's handle stays taken where its texts are, not elsewhere.
ALTER TABLE retired_handles ADD COLUMN workspace_id bigint NOT NULL DEFAULT 1;
ALTER TABLE retired_handles DROP CONSTRAINT retired_handles_pkey;
ALTER TABLE retired_handles ADD PRIMARY KEY (hash, workspace_id);

CREATE OR REPLACE FUNCTION identity_refuse_retired_handle() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM retired_handles
               WHERE hash = identity_handle_hash(NEW.handle::text) AND workspace_id = NEW.workspace_id) THEN
        RAISE EXCEPTION 'the handle was a deleted profile''s'
            USING ERRCODE = 'unique_violation', CONSTRAINT = 'profiles_handle_key', TABLE = 'profiles';
    END IF;
    RETURN NULL;
END $$;
