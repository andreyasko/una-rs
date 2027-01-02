-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS activities_actor_elsewhere ON activities (actor_id, id DESC) WHERE NOT actor_hidden AND owner_id IS DISTINCT FROM actor_id;
