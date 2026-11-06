-- Studio in the account menu, for admins, as UNA's account menu has it.
-- Clients link the `studio` action to wherever their Studio runs.

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (23, 'account', 19, 'Studio', 'menu.studio', 'wrench', '{"type": "action", "action": "studio"}', '{admin}')
ON CONFLICT DO NOTHING;
