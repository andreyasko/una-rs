-- Underline tabs are the page header's default again: the starter sections that were moved to capsules go back.
UPDATE page_sections
SET design = jsonb_set(design, '{tabs_variant}', '"underline"')
WHERE name IN ('discussions', 'explore', 'groups', 'people', 'posts') AND design->>'tabs_variant' = 'capsule';
