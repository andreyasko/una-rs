-- Topics: Studio's queues tell their subscribers when they change, whichever
-- path changed them (`crates/una-realtime/src/topics.rs`). Studio refetches
-- the queue it shows; the hint carries no rows.

CREATE FUNCTION una_publish_topic(topic text, data jsonb) RETURNS void LANGUAGE sql AS $$
    SELECT pg_notify('una_realtime', jsonb_build_object('topic', topic, 'type', topic, 'data', data)::text)
$$;

-- `queue.<TG_ARGV[0]>`, once per statement (NOTIFY folds repeats in a transaction).
CREATE FUNCTION una_queue_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_publish_topic('queue.' || TG_ARGV[0], jsonb_build_object('queue', TG_ARGV[0]));
    RETURN NULL;
END $$;

CREATE TRIGGER reports_queue AFTER INSERT OR UPDATE OR DELETE ON reports
    FOR EACH STATEMENT EXECUTE FUNCTION una_queue_changed('moderation');
CREATE TRIGGER content_pending_inserted AFTER INSERT ON content
    FOR EACH ROW WHEN (NEW.moderation = 'pending')
    EXECUTE FUNCTION una_queue_changed('moderation');
CREATE TRIGGER content_pending_changed AFTER UPDATE OF moderation ON content
    FOR EACH ROW WHEN (OLD.moderation IS DISTINCT FROM NEW.moderation)
    EXECUTE FUNCTION una_queue_changed('moderation');
CREATE TRIGGER invite_requests_queue AFTER INSERT OR UPDATE OR DELETE ON invite_requests
    FOR EACH STATEMENT EXECUTE FUNCTION una_queue_changed('invites');
CREATE TRIGGER agent_runs_queue AFTER INSERT OR UPDATE OR DELETE ON agent_runs
    FOR EACH STATEMENT EXECUTE FUNCTION una_queue_changed('agent_runs');
