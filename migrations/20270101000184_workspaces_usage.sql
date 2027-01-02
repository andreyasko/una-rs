-- What each workspace used, by day (UTC). The site's own isn't counted.
CREATE TABLE workspace_usage (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    day          date NOT NULL,
    metric       text NOT NULL,
    amount       bigint NOT NULL,
    PRIMARY KEY (workspace_id, day, metric)
);

-- Counted with the write itself, so it can't drift from it, as a row of its
-- own: writers of one workspace would wait for each other at a shared total.
-- `workspaces.count_usage` adds these to the day's.
CREATE TABLE workspace_usage_pending (
    id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    at           timestamptz NOT NULL DEFAULT now(),
    metric       text NOT NULL,
    amount       bigint NOT NULL
);
CREATE INDEX workspace_usage_pending_workspace ON workspace_usage_pending (workspace_id);

-- Who acted in a workspace in a month (UTC), and as what they did last.
CREATE TABLE workspace_active (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    month        date NOT NULL,
    profile_id   bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    role         workspace_role NOT NULL,
    PRIMARY KEY (workspace_id, month, profile_id)
);
CREATE INDEX workspace_active_profile ON workspace_active (profile_id);

CREATE FUNCTION workspace_count_content() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    INSERT INTO workspace_usage_pending (workspace_id, metric, amount)
    SELECT workspace_id, CASE WHEN kind = 'comment' THEN 'comments' ELSE 'items' END, count(*)
    FROM new_rows WHERE workspace_id <> 1 GROUP BY 1, 2;
    RETURN NULL;
END $$;
CREATE TRIGGER content_workspace_usage AFTER INSERT ON content
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_count_content();

CREATE FUNCTION workspace_count_messages() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    INSERT INTO workspace_usage_pending (workspace_id, metric, amount)
    SELECT p.workspace_id, 'messages', count(*)
    FROM new_rows n JOIN profiles p ON p.id = n.author_id
    WHERE p.workspace_id <> 1 GROUP BY 1;
    RETURN NULL;
END $$;
CREATE TRIGGER messages_workspace_usage AFTER INSERT ON messages
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_count_messages();

CREATE FUNCTION workspace_count_agent_runs() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    INSERT INTO workspace_usage_pending (workspace_id, metric, amount)
    SELECT p.workspace_id, 'agent_runs', count(*)
    FROM new_rows n JOIN agents a ON a.id = n.agent_id JOIN profiles p ON p.id = a.profile_id
    WHERE p.workspace_id <> 1 GROUP BY 1;
    RETURN NULL;
END $$;
CREATE TRIGGER agent_runs_workspace_usage AFTER INSERT ON agent_runs
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_count_agent_runs();

-- Bytes stored, and given back when a file goes or is made smaller: their sum
-- is what is held.
CREATE FUNCTION workspace_count_media() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM workspaces OFFSET 1) THEN
        RETURN NULL;
    END IF;
    INSERT INTO workspace_usage_pending (workspace_id, metric, amount)
    SELECT p.workspace_id, 'bytes', c.bytes
    FROM (SELECT CASE WHEN TG_OP = 'DELETE' THEN OLD.owner_id ELSE NEW.owner_id END AS owner,
                 CASE TG_OP WHEN 'INSERT' THEN NEW.size
                            WHEN 'DELETE' THEN -OLD.size
                            ELSE NEW.size - OLD.size END AS bytes) c
    JOIN profiles p ON p.id = c.owner
    WHERE p.workspace_id <> 1 AND c.bytes <> 0;
    RETURN NULL;
END $$;
CREATE TRIGGER media_workspace_usage AFTER INSERT OR DELETE OR UPDATE OF size ON media
    FOR EACH ROW EXECUTE FUNCTION workspace_count_media();
