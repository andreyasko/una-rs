-- Pages and menu entries for events. Like the starting site, Studio edits
-- them; a site that already has a page at one of these paths keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (65, '/events', 'single', 'page.events', NULL),
    (66, '/events/new', 'single', 'page.new_event', '{member}'),
    (67, '/events/{id}', 'single', 'page.event', NULL),
    (68, '/events/{id}/edit', 'single', 'page.edit_event', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', b.position, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (213, 65, '/events', 0, 'events.list', '{}', NULL),
    (214, 66, '/events/new', 0, 'layout.form', '{"name": "events.new"}', NULL),
    (215, 67, '/events/{id}', 0, 'events.view', '{}', NULL),
    (216, 67, '/events/{id}', 1, 'social.comments', '{}', 'block.comments'),
    (217, 67, '/events/{id}', 2, 'events.attendees', '{}', 'block.event_attendees'),
    (218, 68, '/events/{id}/edit', 0, 'layout.form', '{"name": "events.edit"}', NULL)
) AS b (id, page_id, uri, position, kind, params, title_key)
-- Only onto the pages added above, not onto a site's own page with that id.
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (30, 'main', 9, 'Events', 'menu.events', 'calendar', '{"type": "route", "path": "/events"}', NULL),
    (31, 'add', 8, 'Event', 'menu.add.event', 'calendar-plus', '{"type": "route", "path": "/events/new"}', '{member}')
ON CONFLICT DO NOTHING;
