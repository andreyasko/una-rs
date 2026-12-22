-- The menus on the rows of the other lists of content, as the discussions
-- list has one (`discussion_row`): posts (`post_row`), photos, videos and
-- files and an album's items (`media_row`), albums (`album_row`), events
-- (`event_row`) and the feeds (`feed_row`). Their items are the actions
-- every kind of content shares (`social.*`) and an event's own
-- (`events.rsvp`); each row shows those the viewer may do there, decided by
-- the rules the writes check, so the items show to everyone and Studio's
-- navigation builder narrows them by role if a site wants. Delete is last.
-- A site that already has a menu of one of these names keeps it as it is,
-- items and all: a menu of links stays one and its list offers no actions
-- until an admin saves it in Studio, which makes it an action menu.
INSERT INTO menus (name, kind, subject) VALUES
    ('post_row', 'actions', 'content'),
    ('media_row', 'actions', 'content'),
    ('album_row', 'actions', 'content'),
    ('event_row', 'actions', 'content'),
    ('feed_row', 'actions', 'content')
ON CONFLICT (name) DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'post_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (429, 0, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (430, 1, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (431, 2, 'Feature', 'row_action.social.feature', 'award', '{"type": "row_action", "action": "social.feature"}'),
    (432, 3, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (433, 4, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'post_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'post_row')
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'media_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (434, 0, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (435, 1, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (436, 2, 'Feature', 'row_action.social.feature', 'award', '{"type": "row_action", "action": "social.feature"}'),
    (437, 3, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (438, 4, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'media_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'media_row')
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'album_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (439, 0, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (440, 1, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (441, 2, 'Feature', 'row_action.social.feature', 'award', '{"type": "row_action", "action": "social.feature"}'),
    (442, 3, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (443, 4, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'album_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'album_row')
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'event_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (444, 0, 'Going', 'row_action.events.rsvp', 'calendar-check', '{"type": "row_action", "action": "events.rsvp"}'),
    (445, 1, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (446, 2, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (447, 3, 'Feature', 'row_action.social.feature', 'award', '{"type": "row_action", "action": "social.feature"}'),
    (448, 4, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (449, 5, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'event_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'event_row')
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'feed_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (450, 0, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (451, 1, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (452, 2, 'Feature', 'row_action.social.feature', 'award', '{"type": "row_action", "action": "social.feature"}'),
    (453, 3, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (454, 4, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'feed_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'feed_row')
ON CONFLICT DO NOTHING;
