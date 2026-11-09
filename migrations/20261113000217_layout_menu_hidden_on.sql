-- Menu items can be hidden on some screens, as UNA's (`hidden_on`, Studio's
-- "Hidden on"). UNA's install hides the site menu's Home on phones, where
-- the logo and the tab bar lead home; a site that changed the item keeps it.
ALTER TABLE menu_items ADD COLUMN hidden_on text[] NOT NULL DEFAULT '{}'
    CHECK (hidden_on <@ ARRAY['phone', 'tablet', 'desktop', 'mobile-app']::text[]);

UPDATE menu_items SET hidden_on = '{phone}'
WHERE menu = 'main' AND id = 1 AND target->>'path' = '/' AND hidden_on = '{}';
