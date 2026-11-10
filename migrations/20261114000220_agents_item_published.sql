-- Posts and discussions now announce themselves with the event every kind
-- uses, `content.item_published`, which carries the item's kind. Agents set
-- off by the old events keep listening for the same thing.
UPDATE agents SET event_type = 'content.item_published.post' WHERE event_type = 'posts.published';
UPDATE agents SET event_type = 'content.item_published.discussion' WHERE event_type = 'discussions.started';
