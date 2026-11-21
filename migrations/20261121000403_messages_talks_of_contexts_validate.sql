-- Checks the conversations that were there before the previous file's keys
-- and check, under a lock reads and writes go through. None has a group or
-- an event yet.
ALTER TABLE conversations VALIDATE CONSTRAINT conversations_group_id_fkey;
ALTER TABLE conversations VALIDATE CONSTRAINT conversations_event_id_fkey;
ALTER TABLE conversations VALIDATE CONSTRAINT conversations_context_check;
