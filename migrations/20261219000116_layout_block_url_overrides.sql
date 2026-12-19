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
