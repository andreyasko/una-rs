-- An item whose readers a module decides (`una_content::Gate`) names its
-- gate: a channel says who reads its messages, and changing that rewrites
-- none of them.
--
-- Whatever doesn't know of gates must not show such an item, so the check
-- holds it to what shows it to nobody but its author: the audience
-- `private`, in no context. It takes no comments, which would be judged by
-- the context of the item they are on.
--
-- This file touches `content` alone. A column without a default is added
-- without rewriting the table, and the check is added `NOT VALID`, so
-- nothing reads the table while it is locked: it binds every write from here
-- on, and the next file validates the rows already there.
ALTER TABLE content
    ADD COLUMN gate text,
    ADD CONSTRAINT content_gate_check
        CHECK (gate IS NULL OR (audience = 'private' AND context_id IS NULL AND NOT comments_enabled)) NOT VALID;
