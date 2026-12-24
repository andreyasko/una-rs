-- Every section's list as discussions and posts have theirs
-- (docs/list-navigation.md): the page is the wide one (1280 px), and the
-- header's Search narrows the list in place, which takes the address's words.
-- Each change is made only where the seeded value is still there.

UPDATE pages SET design = design || '{"width": "wide"}'::jsonb
WHERE layout = 'single' AND coalesce(design->>'width', 'auto') = 'auto'
  AND uri IN (
    '/photos', '/photos/popular', '/photos/updated',
    '/videos', '/videos/popular', '/videos/updated',
    '/files', '/files/popular', '/files/updated',
    '/albums', '/albums/popular', '/albums/updated',
    '/events', '/events/past',
    '/groups', '/groups/featured',
    '/people', '/people/featured'
  );

UPDATE page_blocks b SET url_overrides = true
FROM pages p
WHERE b.page_id = p.id AND b.cell = 'main' AND NOT b.url_overrides
  AND (p.uri, b.kind) IN (
    ('/events', 'events.list'), ('/events/past', 'events.list'),
    ('/groups', 'groups.list'), ('/groups/featured', 'groups.list'),
    ('/people', 'identity.people'), ('/people/featured', 'identity.people')
  );
