-- A handle is one profile's in its workspace, and free in the others. The
-- constraint keeps its name, by which a taken handle is told from other
-- conflicts.
ALTER TABLE profiles DROP CONSTRAINT profiles_handle_key;
ALTER TABLE profiles ADD CONSTRAINT profiles_handle_key UNIQUE USING INDEX profiles_handle_by_workspace;
