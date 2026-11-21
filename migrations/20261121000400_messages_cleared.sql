-- Clearing a conversation for oneself: a member's history starts after
-- `cleared_message_id`, the conversation's newest message when they
-- cleared it. Only their own view changes; the others keep theirs. What
-- they read, search, save, react to and are notified of is after it. A
-- nullable column without a default changes no row, so
-- `conversation_members` is locked only for a moment.
ALTER TABLE conversation_members ADD COLUMN cleared_message_id bigint;
