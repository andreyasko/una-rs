-- The web build the site's pages name (docs/web-public.md, "Purging"). A
-- page a CDN keeps names its build's hashed chunks, which the next build
-- doesn't have: a process that serves pages records its build's tag here
-- when it starts and queues `site` when the tag is new, and one stopping
-- with a build other than the recorded one queues it again, so the CDN
-- drops what it took from the old build during a rolling deploy.
ALTER TABLE web_cdn ADD COLUMN build text;
