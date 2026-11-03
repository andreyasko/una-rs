-- Pages for invitations: inviting people, and asking for an invitation on
-- invite-only sites. Studio edits them like the starting pages.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (22, '/invite', 'single', 'page.invite', '{member}'),
    (23, '/request-invite', 'single', 'page.request_invite', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', b.position, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (31, 22, '/invite', 0, 'layout.form', '{"name": "invites.invite"}', NULL),
    (32, 22, '/invite', 1, 'invites.mine', '{}', 'block.invites.mine'),
    (33, 23, '/request-invite', 0, 'layout.form', '{"name": "invites.request"}', NULL)
) AS b (id, page_id, uri, position, kind, params, title_key)
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (13, 'account', 7, 'Invite friends', 'menu.account.invite', 'user-plus', '{"type": "route", "path": "/invite"}', '{member}')
ON CONFLICT DO NOTHING;
