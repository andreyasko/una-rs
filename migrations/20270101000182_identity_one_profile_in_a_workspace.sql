-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS profiles_one_in_a_workspace ON profiles (account_id, workspace_id) WHERE workspace_id <> 1 AND kind <> 'group' AND status <> 'deleted';
