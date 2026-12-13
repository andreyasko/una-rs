-- Capsule tabs are the default: the starter sections that were seeded with underline tabs take capsules.
UPDATE page_sections
SET design = jsonb_set(design, '{tabs_variant}', '"capsule"')
WHERE name IN ('discussions', 'explore', 'groups', 'people') AND design->>'tabs_variant' = 'underline';
