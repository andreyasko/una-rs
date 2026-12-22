-- Photos, videos, files and albums search their own kind from their header, as discussions, posts, groups, people and
-- events do (docs/list-navigation.md). Only where the section's header has no search of its own yet.
UPDATE page_sections
SET design = jsonb_set(design, '{search_scope}', to_jsonb(name))
WHERE name IN ('photos', 'videos', 'files', 'albums') AND design->>'search_scope' IS NULL;
