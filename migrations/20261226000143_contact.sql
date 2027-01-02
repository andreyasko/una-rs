-- The contact form (`modules/contact`): what is written waits here only for
-- the email that carries it to be worded, so nothing lists it. It goes with
-- the account that wrote it, and all of it after 30 days.
CREATE TABLE contact_messages (
    id         bigint PRIMARY KEY,
    -- Who wrote it, when they were signed in.
    account_id bigint REFERENCES accounts (id) ON DELETE CASCADE,
    -- A digest of a guest's Idempotency-Key and words: the same message sent
    -- again because its answer was lost isn't taken twice.
    repeat_key bytea,
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 150),
    email      text NOT NULL CHECK (char_length(email) BETWEEN 3 AND 254),
    subject    text NOT NULL CHECK (char_length(subject) BETWEEN 5 AND 250),
    body       text NOT NULL CHECK (char_length(body) BETWEEN 10 AND 5000),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX contact_messages_account ON contact_messages (account_id) WHERE account_id IS NOT NULL;
CREATE UNIQUE INDEX contact_messages_repeat ON contact_messages (repeat_key) WHERE repeat_key IS NOT NULL;
-- The daily prune.
CREATE INDEX contact_messages_created ON contact_messages (created_at);

-- Its page, unless the site has one of its own at /contact, which then gets
-- neither the form nor the links below.
INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (44, '/contact', 'single', 'page.contact', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, 'layout.form', b.params::jsonb, NULL
FROM (VALUES
    (440, 44, '/contact', '{"name": "contact.send"}')
) AS b (id, page_id, uri, params)
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

-- Links to it where UNA's module adds them: in the footer after Privacy,
-- before the copyright line, and in the visitors' menu after About. Only a
-- menu that still has the item they stand after, as it was installed, gets
-- one; what follows it makes room.
CREATE TEMP TABLE contact_places ON COMMIT DROP AS
SELECT v.id, after.menu, after.position + 1 AS position
FROM (VALUES
    (460, 202, 'footer', '{"type": "route", "path": "/privacy"}'),
    (461, 331, 'visitor', '{"type": "route", "path": "/about"}')
) AS v (id, after_id, menu, target)
JOIN menu_items after ON after.id = v.after_id AND after.menu = v.menu
    AND after.target = v.target::jsonb AND after.parent_id IS NULL
WHERE EXISTS (SELECT 1 FROM pages WHERE id = 44 AND uri = '/contact')
    AND NOT EXISTS (SELECT 1 FROM menu_items m
                    WHERE m.menu = v.menu AND m.target->>'path' = '/contact');

UPDATE menu_items m SET position = m.position + 1
FROM contact_places c
WHERE m.menu = c.menu AND m.parent_id IS NULL AND m.position >= c.position
    -- Only as far as something stands in the way.
    AND EXISTS (SELECT 1 FROM menu_items n
                WHERE n.menu = c.menu AND n.parent_id IS NULL AND n.position = c.position);

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT c.id, c.menu, c.position, 'Contact', 'menu.contact', 'mail',
       '{"type": "route", "path": "/contact"}', NULL
FROM contact_places c
ON CONFLICT DO NOTHING;
