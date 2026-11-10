-- Deleting a group, an upload or an activity checks every foreign key that
-- points at it; without an index leading on the referencing column each
-- check reads the whole referencing table. The guardrail test
-- `foreign_keys_to_deleted_rows_are_indexed` keeps this true for new tables.
--
-- Where a partial index already led on the column, it is widened instead of
-- adding a second one, so hot tables don't gain an index to maintain.

-- content: by author and by group, whatever the state.
CREATE INDEX content_author_all ON content (author_id, id DESC);
DROP INDEX content_author;
CREATE INDEX content_context_all ON content (context_id, id DESC) WHERE context_id IS NOT NULL;
DROP INDEX content_context;

-- activities: by actor (hidden ones too) and by the item they are about.
CREATE INDEX activities_actor_all ON activities (actor_id, id DESC);
DROP INDEX activities_actor;
CREATE INDEX activities_object ON activities (object_id);

-- group_members: every membership of a profile, not only the active ones.
CREATE INDEX group_members_profile ON group_members (profile_id, group_id);
DROP INDEX group_members_by_profile;

-- To profiles.
CREATE INDEX reactions_profile ON reactions (profile_id);
CREATE INDEX votes_profile ON votes (profile_id);
CREATE INDEX reports_reporter ON reports (reporter_id);
CREATE INDEX mutes_muted ON mutes (muted_id);
CREATE INDEX media_owner ON media (owner_id);
CREATE INDEX notifications_actor ON notifications (actor_id) WHERE actor_id IS NOT NULL;
CREATE INDEX sessions_active_profile ON sessions (active_profile_id) WHERE active_profile_id IS NOT NULL;
CREATE INDEX post_revisions_editor ON post_revisions (editor_id) WHERE editor_id IS NOT NULL;
CREATE INDEX group_members_invited_by ON group_members (invited_by) WHERE invited_by IS NOT NULL;
CREATE INDEX group_invite_links_created_by ON group_invite_links (created_by) WHERE created_by IS NOT NULL;
CREATE INDEX discussions_last_reply_by ON discussions (last_reply_by) WHERE last_reply_by IS NOT NULL;
CREATE INDEX discussions_resolved_by ON discussions (resolved_by) WHERE resolved_by IS NOT NULL;
CREATE INDEX conversations_created_by ON conversations (created_by) WHERE created_by IS NOT NULL;
CREATE INDEX conversations_direct_high ON conversations (direct_high) WHERE direct_high IS NOT NULL;
CREATE INDEX messages_author ON messages (author_id) WHERE author_id IS NOT NULL;

-- To content and to what hangs off it.
CREATE INDEX favorites_content ON favorites (content_id);
CREATE INDEX spam_log_content ON spam_log (content_id) WHERE content_id IS NOT NULL;
CREATE INDEX discussion_reads_discussion ON discussion_reads (discussion_id);
CREATE INDEX discussions_answer ON discussions (answer_id) WHERE answer_id IS NOT NULL;
CREATE INDEX discussions_last_reply ON discussions (last_reply_id) WHERE last_reply_id IS NOT NULL;
CREATE INDEX poll_votes_option ON poll_votes (option_id);

-- To media.
CREATE INDEX posts_cover_media ON posts (cover_media_id) WHERE cover_media_id IS NOT NULL;
CREATE INDEX events_cover_media ON events (cover_media_id) WHERE cover_media_id IS NOT NULL;
CREATE INDEX file_items_media ON file_items (media_id) WHERE media_id IS NOT NULL;

-- To messages.
CREATE INDEX conversations_last_message ON conversations (last_message_id) WHERE last_message_id IS NOT NULL;
CREATE INDEX messages_reply_to ON messages (reply_to_id) WHERE reply_to_id IS NOT NULL;

-- Old notifications are pruned by when they were read.
CREATE INDEX notifications_read_at ON notifications (read_at) WHERE read_at IS NOT NULL;

-- Smaller tables whose parents are deleted too.
CREATE INDEX agent_runs_thread ON agent_runs (thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX invite_requests_invite ON invite_requests (invite_id) WHERE invite_id IS NOT NULL;
