-- Custom Launcher categories, optional overrides of built-in category
-- ordering/visibility, and per-app category placement. Visibility shapes what
-- appears in Studio's Launcher and App Switcher for each Studio role; API
-- authorization stays on each route's `x-una-permission`.

CREATE TABLE studio_categories (
    key              text PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9_-]{0,47}$'),
    title            text CHECK (title IS NULL OR char_length(trim(title)) BETWEEN 1 AND 64),
    position         integer NOT NULL DEFAULT 0,
    visible_to_roles text[] NOT NULL DEFAULT '{}'
);

ALTER TABLE studio_apps
    ADD COLUMN category text REFERENCES studio_categories (key) ON DELETE SET NULL;
