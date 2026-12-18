-- The Plus menu's "Update" opened `/`, the page with the post box when it
-- was the feed. `/` is the members' home page now (the dashboard by
-- default, which has no box), so it opens the feed's box itself. A site
-- that pointed it elsewhere keeps its own.

UPDATE menu_items
SET target = '{"type": "route", "path": "/feed#compose"}'
WHERE id = 22 AND menu = 'add' AND target = '{"type": "route", "path": "/"}'::jsonb;
