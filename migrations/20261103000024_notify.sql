-- In-app notifications, written when the event happens (fan-out on write).
-- Unread notifications about the same thing coalesce into one row:
-- "Ana and 4 others reacted to your post".

CREATE TABLE notifications (
    id           bigint PRIMARY KEY,
    recipient_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    kind         text NOT NULL,
    -- The latest actor; `actors` counts everyone coalesced into this row.
    actor_id     bigint REFERENCES profiles (id) ON DELETE CASCADE,
    actors       integer NOT NULL DEFAULT 1,
    object_id    bigint,
    data         jsonb NOT NULL DEFAULT '{}'::jsonb,
    group_key    text NOT NULL,
    -- The newest event merged in; events can be processed out of order.
    last_event   bigint NOT NULL,
    read_at      timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX notifications_unread_group ON notifications (recipient_id, group_key) WHERE read_at IS NULL;
CREATE INDEX notifications_recent ON notifications (recipient_id, updated_at DESC, id DESC);
CREATE INDEX notifications_unread ON notifications (recipient_id) WHERE read_at IS NULL;

-- Which event reached which recipient, so a retried delivery can't count twice.
CREATE TABLE notification_deliveries (
    event_id     bigint NOT NULL,
    recipient_id bigint NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (event_id, recipient_id)
);
CREATE INDEX notification_deliveries_age ON notification_deliveries (created_at);
