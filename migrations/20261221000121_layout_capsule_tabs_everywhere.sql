-- Capsule tabs across the board: every section's and page's header that chose underline tabs takes capsules, as a
-- header that chooses none now has (`TabVariant`'s default). Their chosen tab's fill crossfades in place.
UPDATE page_sections
SET design = jsonb_set(design, '{tabs_variant}', '"capsule"')
WHERE design->>'tabs_variant' = 'underline';

UPDATE pages
SET design = jsonb_set(design, '{header,tabs_variant}', '"capsule"')
WHERE design->'header'->>'tabs_variant' = 'underline';
