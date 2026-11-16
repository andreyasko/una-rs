-- The footer as UNA's (`sys_footer`): after About, Terms and Privacy, the
-- copyright line, the language switcher (shown while the site serves two
-- or more languages) and the UNA logo, last. Added to the footer the site
-- has, unless it already has an item of that kind.

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT i.id, 'footer', i.position, i.label, i.label_key, NULL, i.target::jsonb, NULL
FROM (VALUES
    (230, 3, 'Copyright', 'menu.copyright', '{"type": "copyright"}'),
    (231, 90, 'Language', 'menu.switch_language', '{"type": "action", "action": "switch_language"}'),
    (232, 99, 'Powered by UNA', 'menu.powered_by', '{"type": "powered_by"}')
) AS i (id, position, label, label_key, target)
WHERE EXISTS (SELECT 1 FROM menus WHERE name = 'footer')
    AND NOT EXISTS (
        SELECT 1 FROM menu_items m
        WHERE m.menu = 'footer' AND m.target @> i.target::jsonb
    )
ON CONFLICT DO NOTHING;
