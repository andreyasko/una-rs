-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS profiles_by_workspace ON profiles (workspace_id, kind, id);
