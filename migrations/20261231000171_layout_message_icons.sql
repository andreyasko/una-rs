-- Two bubbles told apart by their shape: Messages takes Lucide's square one,
-- `message-square`, and leaves the round one, `message-circle`, to Threads
-- (docs/web-frame.md). Only items still carrying the icon they were added
-- with change: a site's own choice stays.
UPDATE menu_items m SET icon = v.icon
FROM (VALUES
    (250, 'main',        'message-circle', 'message-square'),
    (251, 'application', 'message-circle', 'message-square'),
    (462, 'main',        'spool',          'message-circle'),
    (463, 'application', 'spool',          'message-circle')
) AS v (id, menu, was, icon)
WHERE m.id = v.id AND m.menu = v.menu AND m.icon = v.was;
