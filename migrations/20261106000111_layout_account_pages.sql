-- Pages for the links una-rs emails (`/verify-email`, `/reset-password`) and
-- for asking for a reset link. Open to everyone: someone confirming an email
-- may not be signed in on that device.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (19, '/verify-email', 'single', 'page.verify_email', NULL),
    (20, '/forgot-password', 'single', 'page.forgot_password', NULL),
    (21, '/reset-password', 'single', 'page.reset_password', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, 'layout.form', b.params::jsonb, NULL
FROM (VALUES
    (28, 19, '/verify-email', '{"name": "identity.verify_email"}'),
    (29, 20, '/forgot-password', '{"name": "identity.forgot_password"}'),
    (30, 21, '/reset-password', '{"name": "identity.reset_password"}')
) AS b (id, page_id, uri, params)
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;
