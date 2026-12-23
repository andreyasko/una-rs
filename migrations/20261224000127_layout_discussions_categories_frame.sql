-- The categories beside the discussions are a padded card with no title: the list they filter says what they are.
-- On every tab of the section, and only where the block is as it came: nothing about its look chosen in Studio, for
-- all screens or some, and its title not the operator's own.
UPDATE page_blocks b
SET design = b.design || '{"frame": {"title": false, "bg": true, "padding": true}}'::jsonb
FROM pages p
WHERE p.id = b.page_id
  AND (p.section = 'discussions' OR p.uri IN ('/discussions', '/discussions/popular', '/discussions/unanswered'))
  AND b.kind = 'discussions.categories'
  AND b.title = '' AND b.title_key = 'block.categories'
  AND coalesce(b.design->'frame', 'null'::jsonb) = 'null'::jsonb
  AND NOT b.design ?| ARRAY['title_hidden_on', 'bg_hidden_on', 'padding_hidden_on'];
