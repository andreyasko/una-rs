-- no-transaction
-- Notifications that aren't shown in the app are never read there, so they
-- are pruned by age (`notify.prune_deliveries`).
CREATE INDEX CONCURRENTLY IF NOT EXISTS notifications_outside_app ON notifications (updated_at) WHERE channels & 1 = 0;
