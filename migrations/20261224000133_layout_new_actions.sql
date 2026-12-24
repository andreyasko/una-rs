-- What a section's header makes something with ("New discussion") is one
-- quiet button in every module: the secondary look, a plus and the module's
-- own word. An action a site has changed keeps its words, icon and look.
UPDATE menu_items AS i SET label = n.label, icon = 'plus', emphasis = 'default'
FROM (VALUES
    (320, 'menu.new_discussion', 'message-square-plus', 'New discussion'),
    (321, 'menu.new_post', 'square-pen', 'New post'),
    (322, 'menu.new_group', 'users-round', 'New group'),
    (323, 'menu.new_event', 'calendar-plus', 'New event'),
    (324, 'menu.new_photos', 'image-plus', 'New photo'),
    (325, 'menu.new_video', 'video', 'New video'),
    (326, 'menu.new_file', 'file-plus', 'New file'),
    (327, 'menu.new_album', 'images', 'New album')
) AS n (id, label_key, icon, label)
WHERE i.id = n.id AND i.label_key = n.label_key AND i.icon = n.icon AND i.emphasis = 'primary';
