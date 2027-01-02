-- No tie crosses workspaces (`workspace_refuse_ties`). It is enough to look
-- at new rows: none is moved from one profile to another, save a notification's
-- actor, replaced by somebody else who acted on the same thing.
CREATE TRIGGER follows_one_workspace
    AFTER INSERT ON follows REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('follower_id', 'followee_id');
CREATE TRIGGER friendships_one_workspace
    AFTER INSERT ON friendships REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('a_id', 'b_id');
CREATE TRIGGER friend_requests_one_workspace
    AFTER INSERT ON friend_requests REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('from_id', 'to_id');
CREATE TRIGGER blocks_one_workspace
    AFTER INSERT ON blocks REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('blocker_id', 'blocked_id');
CREATE TRIGGER mutes_one_workspace
    AFTER INSERT ON mutes REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('muter_id', 'muted_id');
CREATE TRIGGER dismissed_profiles_one_workspace
    AFTER INSERT ON dismissed_profiles REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('profile_id', 'dismissed_id');
CREATE TRIGGER group_members_one_workspace
    AFTER INSERT ON group_members REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('group_id', 'profile_id');
CREATE TRIGGER notifications_one_workspace
    AFTER INSERT ON notifications REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_ties('recipient_id', 'actor_id');
CREATE TRIGGER conversation_members_one_workspace
    AFTER INSERT ON conversation_members REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION workspace_refuse_members();
