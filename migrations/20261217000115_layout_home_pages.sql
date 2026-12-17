-- `/` is a page per audience (docs/web-frame.md, "The root page"): guests get
-- the landing at /home, members the page the `navigation` settings name
-- (`member_home`, /dashboard by default), as Vercel and Expo answer their
-- root. Opened at their own address, /home, /dashboard and /feed are the
-- pages they always are, so a member can see the landing too.

-- The members' home with the feed (the starting site's page 1) moves to
-- /feed. A site that made a page of its own at /feed keeps both as they are.
UPDATE pages SET uri = '/feed', title_key = 'page.feed'
WHERE id = 1 AND uri = '/' AND NOT EXISTS (SELECT 1 FROM pages WHERE uri = '/feed');

-- The landing, a page like any other in the Pages builder: the intro (the
-- splash's words and picture until now) beside the sign-in form, as UNA's
-- splash sets them.
INSERT INTO pages (id, uri, layout, title_key, design)
SELECT 120, '/home', 'sidebar_right', 'page.home', '{"width": "wide"}'::jsonb
WHERE NOT EXISTS (SELECT 1 FROM pages WHERE uri = '/home')
ON CONFLICT DO NOTHING;

-- The intro carries what the splash's settings said, or its defaults.
INSERT INTO page_blocks (id, page_id, cell, position, kind, params)
SELECT 390, p.id, 'main', 0, 'layout.intro', jsonb_build_object(
    'title', COALESCE(NULLIF(btrim(s.value->>'title'), ''), 'Connect. Share. Create.'),
    'slogan', COALESCE(s.value->>'slogan', '{site_title} is an online community where people share, discuss and stay in touch with others who care about the same things.'),
    'illustration', COALESCE((s.value->>'illustration')::boolean, true),
    'translations', CASE WHEN s.value ? 'translations' THEN s.value->'translations' ELSE jsonb_build_object('ru', jsonb_build_object(
        'title', 'Общайтесь. Делитесь. Создавайте.',
        'slogan', '{site_title} — онлайн-сообщество, где люди делятся, обсуждают и остаются на связи с теми, кому важно то же, что и им.'
    )) END
)
FROM pages p
LEFT JOIN settings s ON s.key = 'splash'
WHERE p.id = 120 AND p.uri = '/home'
ON CONFLICT DO NOTHING;

-- The home page's sign-in form goes with the landing, beside the intro.
UPDATE page_blocks SET page_id = 120, cell = 'side', position = 0
WHERE id = 224 AND page_id = 1 AND kind = 'layout.form'
    AND EXISTS (SELECT 1 FROM pages WHERE id = 120 AND uri = '/home');

-- Members' Home is now their dashboard: the feed gets an item of its own,
-- after Home, in the rail's and the phone bar's menus the starting site
-- made (its Home items are 1 and 240).
UPDATE menu_items m SET position = m.position + 1
FROM (VALUES ('main', 1), ('application', 240)) AS v (menu, home)
WHERE m.menu = v.menu AND m.position >= 1
    AND EXISTS (SELECT 1 FROM menu_items h WHERE h.id = v.home AND h.menu = v.menu AND h.position = 0)
    AND NOT EXISTS (SELECT 1 FROM menu_items f WHERE f.menu = v.menu AND f.target->>'path' = '/feed');

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, v.menu, 1, 'Feed', 'menu.feed', 'rss', '{"type": "route", "path": "/feed"}'::jsonb, ARRAY['member']
FROM (VALUES (392, 'main', 1), (393, 'application', 240)) AS v (id, menu, home)
WHERE EXISTS (SELECT 1 FROM menu_items h WHERE h.id = v.home AND h.menu = v.menu AND h.position = 0)
    AND NOT EXISTS (SELECT 1 FROM menu_items f WHERE f.menu = v.menu AND f.target->>'path' = '/feed')
ON CONFLICT DO NOTHING;

-- The splash is a stage before the home page now, off on the web unless a
-- site turns it on again; the iOS and Android apps keep theirs.
UPDATE settings SET value = jsonb_set(value, '{web}', 'false'::jsonb)
WHERE key = 'splash' AND value->>'web' = 'true';
