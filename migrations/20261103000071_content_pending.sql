-- The moderation queue: items waiting for review, oldest first.
CREATE INDEX content_pending ON content (id) WHERE moderation = 'pending' AND state <> 'deleted';
