-- Menus of actions on the rows of lists, as UNA's snippet menus
-- (`bx_persons_snippet_meta`: Befriend, Subscribe, Ignore): a menu's
-- `kind` is `links` (the site's navigation, as before) or `actions`, whose
-- items are actions modules declare (`{"type": "row_action", "action":
-- "graph.follow"}`), on rows of what `subject` names: profiles or groups.
-- Studio's navigation builder edits both kinds.
ALTER TABLE menus
    ADD COLUMN kind text NOT NULL DEFAULT 'links' CHECK (kind IN ('links', 'actions')),
    ADD COLUMN subject text CHECK (subject ~ '^[a-z_]{1,32}$'),
    ADD CONSTRAINT menus_actions_have_a_subject CHECK ((kind = 'actions') = (subject IS NOT NULL));

-- The two menus lists use (`una_identity::row_actions`): People, a
-- profile's connections, a group's members and search results show
-- `profile_row` on each person, and the groups list `group_row` on each
-- group. Each starts with what the lists' rows had nothing of and UNA's
-- snippets had first: Follow on a person, Join on a group. A site that
-- already has a menu of either name keeps it, made an action menu.
INSERT INTO menus (name, kind, subject) VALUES
    ('profile_row', 'actions', 'profile'),
    ('group_row', 'actions', 'group')
ON CONFLICT (name) DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, v.menu, 0, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (250, 'profile_row', 'Follow', 'row_action.graph.follow', 'user-plus', '{"type": "row_action", "action": "graph.follow"}'),
    (251, 'group_row', 'Join', 'row_action.groups.join', 'users', '{"type": "row_action", "action": "groups.join"}')
) AS v (id, menu, label, label_key, icon, target)
WHERE EXISTS (SELECT 1 FROM menus m WHERE m.name = v.menu AND m.kind = 'actions')
  AND NOT EXISTS (SELECT 1 FROM menu_items i WHERE i.menu = v.menu)
ON CONFLICT DO NOTHING;
