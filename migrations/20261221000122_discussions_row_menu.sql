-- The menu on each discussion of the discussions list (`discussion_row`):
-- what a right-click on a row (a long press, Shift+F10) offers, as UNA's
-- forum offers it from a topic's menu. Its items are the actions every
-- kind of content shares (`social.*`) and a discussion's own
-- (`discussions.*`); each row shows those the viewer may do there, decided
-- by the rules the writes check, so the items show to everyone and Studio's
-- navigation builder narrows them by role if a site wants. A site that
-- already has a menu of this name keeps it, made an action menu.
INSERT INTO menus (name, kind, subject) VALUES ('discussion_row', 'actions', 'content')
ON CONFLICT (name) DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'discussion_row', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (420, 0, 'Favorite', 'row_action.social.favorite', 'star', '{"type": "row_action", "action": "social.favorite"}'),
    (421, 1, 'Subscribe', 'row_action.discussions.subscribe', 'bell', '{"type": "row_action", "action": "discussions.subscribe"}'),
    (422, 2, 'Mark as read', 'row_action.discussions.mark_read', 'check-check', '{"type": "row_action", "action": "discussions.mark_read"}'),
    (423, 3, 'Edit', 'row_action.social.edit', 'pencil', '{"type": "row_action", "action": "social.edit"}'),
    (424, 4, 'Resolved', 'row_action.discussions.resolve', 'circle-check', '{"type": "row_action", "action": "discussions.resolve"}'),
    (425, 5, 'Pin', 'row_action.discussions.pin', 'pin', '{"type": "row_action", "action": "discussions.pin"}'),
    (426, 6, 'Lock', 'row_action.discussions.lock', 'lock', '{"type": "row_action", "action": "discussions.lock"}'),
    (427, 7, 'Report', 'row_action.social.report', 'flag', '{"type": "row_action", "action": "social.report"}'),
    (428, 8, 'Delete', 'row_action.social.delete', 'trash-2', '{"type": "row_action", "action": "social.delete"}')
) AS v (id, position, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = 'discussion_row' AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = 'discussion_row')
ON CONFLICT DO NOTHING;
