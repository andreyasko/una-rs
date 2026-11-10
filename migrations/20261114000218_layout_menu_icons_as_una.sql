-- Menu items take the icons UNA gives the same items. Only items still
-- carrying the icon they were added with change: a site's own choice stays.
UPDATE menu_items m SET icon = v.icon
FROM (VALUES
    (14,  'main',     'image',         'camera'),
    (15,  'main',     'video',         'film'),
    (17,  'main',     'images',        'image'),
    (21,  'add',      'images',        'image'),
    (31,  'add',      'calendar-plus', 'calendar'),
    (208, 'account',  'circle-gauge',  'gauge'),
    (218, 'explore',  'rss',           'flame'),
    (219, 'explore',  'trending-up',   'hash'),
    (204, 'settings', 'key-round',     'key'),
    (206, 'settings', 'trash-2',       'x')
) AS v (id, menu, was, icon)
WHERE m.id = v.id AND m.menu = v.menu AND m.icon = v.was;
