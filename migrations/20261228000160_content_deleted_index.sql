-- no-transaction
-- Deleted items in the order they are erased (`social.erase_deleted`); those
-- not stamped yet are the ones without a date.
CREATE INDEX CONCURRENTLY IF NOT EXISTS content_deleted ON content (deleted_at, id) WHERE state = 'deleted';
