-- A block may let the page's address change its settings: on the
-- discussions tabs `/discussions/popular?sort=recent` reorders the tab's
-- list. Its own settings are then defaults that the query string replaces;
-- values taken from the path (a group page's `context`) never are.
ALTER TABLE page_blocks ADD COLUMN url_overrides boolean NOT NULL DEFAULT false;

-- The lists of the starting site's three discussions tabs, where an admin
-- hasn't moved or replaced them.
UPDATE page_blocks SET url_overrides = true
WHERE kind = 'discussions.list'
  AND (id, page_id) IN ((10, 5), (341, 80), (343, 81));

-- "Popular" is what people reacted to most this month, not ever: an old
-- thread's reactions would hold the tab for good.
UPDATE page_blocks SET params = '{"sort": "top", "period": "month"}'::jsonb
WHERE id = 341 AND page_id = 80 AND params = '{"sort": "top"}'::jsonb;
