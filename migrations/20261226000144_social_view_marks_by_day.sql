-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS view_marks_by_day ON view_marks (day, content_id, viewer);
