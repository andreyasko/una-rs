-- An item is in its author's workspace, kept on its own row: every list asks
-- for it, and reading the author of each item to tell would cost one.
ALTER TABLE content ADD COLUMN workspace_id bigint NOT NULL DEFAULT 1;

-- Written here and nowhere else, so an insert that doesn't name it, in this
-- release or an earlier one, is right. An author or a context that isn't there
-- is left to its foreign key.
CREATE FUNCTION content_take_workspace() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    its bigint;
BEGIN
    SELECT workspace_id INTO its FROM profiles WHERE id = NEW.author_id;
    NEW.workspace_id := COALESCE(its, NEW.workspace_id);
    IF NEW.context_id IS NOT NULL AND EXISTS (
        SELECT 1 FROM profiles WHERE id = NEW.context_id AND workspace_id <> NEW.workspace_id
    ) THEN
        RAISE EXCEPTION 'an item is in a context of another workspace'
            USING ERRCODE = 'integrity_constraint_violation', CONSTRAINT = 'one_workspace',
                  TABLE = 'content';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER content_workspace_made
    BEFORE INSERT ON content
    FOR EACH ROW EXECUTE FUNCTION content_take_workspace();
CREATE TRIGGER content_workspace_kept
    BEFORE UPDATE OF author_id, context_id, workspace_id ON content
    FOR EACH ROW
    WHEN (NEW.author_id IS DISTINCT FROM OLD.author_id
          OR NEW.context_id IS DISTINCT FROM OLD.context_id
          OR NEW.workspace_id IS DISTINCT FROM OLD.workspace_id)
    EXECUTE FUNCTION content_take_workspace();
