-- The home page's sign-in form, as UNA's home page has its Log in block:
-- guests see it on the page, and the splash shows it in place of its own.
-- Rounded on every screen, as UNA's App config sets that block
-- (`{"rounded": true}` in modules/system/install/sql/enable-app-pages.sql).

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key, visible_to, design)
SELECT 224, p.id, 'main', -1, 'layout.form', '{"name": "identity.login"}'::jsonb, 'block.sign_in', '{guest}',
    '{"rounded_on": ["phone", "tablet", "desktop"]}'::jsonb
FROM pages p
-- Only onto the home page added with the starting site, not a site's own page with that id.
WHERE p.id = 1 AND p.uri = '/'
ON CONFLICT DO NOTHING;
