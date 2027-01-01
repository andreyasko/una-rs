-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS profiles_handle_by_workspace ON profiles (handle, workspace_id);
