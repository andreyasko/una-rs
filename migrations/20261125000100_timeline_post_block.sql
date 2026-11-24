-- The composer is a block of its own (`timeline.post`), as UNA's "post to
-- timeline" block beside its timeline, rather than a part of the feed: on
-- the starting site's home, person's, organization's and group's pages it
-- goes right above the page's timeline, which moves down one with what
-- follows it in its cell (in two steps, since no two blocks of a cell may
-- share a position at any moment; their order stays). Only on pages still
-- as seeded: the page at its address with the timeline block it was given,
-- and no composer yet. The block answers only where the viewer may post
-- (`GET /feeds/composer`), so it shows on one's own profile and not on
-- others'.

CREATE TEMPORARY TABLE composer_places ON COMMIT DROP AS
SELECT b.page_id, b.cell, b.position
FROM page_blocks b
JOIN pages p ON p.id = b.page_id
WHERE b.cell = 'main'
    AND ((p.id = 1 AND p.uri = '/' AND b.id = 1 AND b.kind = 'timeline.for_you')
        OR (p.id = 8 AND p.uri = '/groups/{id}' AND b.id = 16 AND b.kind = 'timeline.profile')
        OR (p.id = 9 AND p.uri = '/people/{id}' AND b.id = 18 AND b.kind = 'timeline.profile')
        -- The organizations' page began as a copy of the people's (20261123000417), its blocks with ids of their own.
        OR (p.id = 79 AND p.uri = '/organizations/{id}' AND b.kind = 'timeline.profile' AND b.params = '{}'))
    AND NOT EXISTS (SELECT 1 FROM page_blocks t WHERE t.page_id = b.page_id AND t.kind = 'timeline.post');

-- Past every position a cell has, then back one further on (a negative position, the guest splash's sign-in
-- form on the home, stays where it is).
UPDATE page_blocks b SET position = b.position + 1000000
FROM composer_places c
WHERE b.page_id = c.page_id AND b.cell = c.cell AND b.position >= c.position;
UPDATE page_blocks b SET position = b.position - 1000000 + 1
FROM composer_places c
WHERE b.page_id = c.page_id AND b.cell = c.cell AND b.position >= 1000000;

-- Ids after the highest a block has, in the order of the pages: on the starting site, 241 to 244.
INSERT INTO page_blocks (id, page_id, cell, position, kind, params)
SELECT (SELECT max(id) FROM page_blocks) + row_number() OVER (ORDER BY c.page_id), c.page_id, c.cell, c.position,
       'timeline.post', '{}'
FROM composer_places c;
