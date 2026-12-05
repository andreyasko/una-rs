-- no-transaction
-- Index on studio_apps(category) so deleting a studio_categories row doesn't
-- scan studio_apps. Built concurrently, studio_apps holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS studio_apps_category
    ON studio_apps (category)
    WHERE category IS NOT NULL;
