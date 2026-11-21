-- Talks of groups and events: a group conversation tied to a group (a
-- profile of kind `group`) or to an event (content), one each, whose
-- members follow the group's active members, or the event's organizer and
-- those who answered it, through the messages module's subscribers.
-- Deleting the group or the event deletes its talk (`messages.delete_talk`),
-- and the row's removal takes it too. The columns are new and empty; their
-- keys and check are added `NOT VALID`, so this file locks `conversations`,
-- `profiles` and `content` only for a moment, and the next one validates
-- the rows already there. Their indexes are built concurrently after it.
ALTER TABLE conversations
    ADD COLUMN group_id bigint,
    ADD COLUMN event_id bigint;

ALTER TABLE conversations
    ADD CONSTRAINT conversations_group_id_fkey
        FOREIGN KEY (group_id) REFERENCES profiles (id) ON DELETE CASCADE NOT VALID,
    ADD CONSTRAINT conversations_event_id_fkey
        FOREIGN KEY (event_id) REFERENCES content (id) ON DELETE CASCADE NOT VALID,
    ADD CONSTRAINT conversations_context_check
        CHECK ((group_id IS NULL AND event_id IS NULL)
               OR (kind = 'group' AND (group_id IS NULL OR event_id IS NULL))) NOT VALID;
