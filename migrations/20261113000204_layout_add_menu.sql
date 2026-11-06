-- The Plus menu, as UNA's `sys_add_content`: one item per kind of thing a
-- member can create, in UNA's order and with its short labels. The create
-- items the starting site had put in the account menu move here; a site
-- that changed one keeps its own.

INSERT INTO menus (name) VALUES ('add') ON CONFLICT DO NOTHING;

UPDATE menu_items AS m
SET menu = 'add', position = v.position, label = v.label, label_key = v.label_key, icon = v.icon
FROM (VALUES
    (10, 0, 'Post', 'menu.add.post', 'file-text', 'menu.new_post'),
    (12, 1, 'Group', 'menu.add.group', 'users', 'menu.new_group'),
    (11, 2, 'Discussion', 'menu.add.discussion', 'messages-square', 'menu.new_discussion'),
    (18, 4, 'Photo', 'menu.add.photo', 'camera', 'menu.new_photos'),
    (19, 5, 'Video', 'menu.add.video', 'film', 'menu.new_video'),
    (20, 6, 'File', 'menu.add.file', 'file', 'menu.new_file'),
    (21, 7, 'Album', 'menu.add.album', 'images', 'menu.new_album')
) AS v (id, position, label, label_key, icon, was)
WHERE m.id = v.id AND m.menu = 'account' AND m.label_key = v.was;

-- UNA's "Update": a post to the viewer's own timeline, from the home page's box.
INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (22, 'add', 3, 'Update', 'menu.add.update', 'clock', '{"type": "route", "path": "/"}', '{member}')
ON CONFLICT DO NOTHING;
