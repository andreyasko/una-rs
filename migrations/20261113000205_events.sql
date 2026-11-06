-- Events: content with a time and a place that members say they're going
-- to. The shared row in `content` carries author, audience, group, state
-- and counters; this table carries what's specific. UNA's events were
-- profiles with their own feed, repeats, questionnaires, sessions and
-- tickets; none of that is here.

CREATE TABLE events (
    id             bigint PRIMARY KEY REFERENCES content (id) ON DELETE CASCADE,
    title          text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    summary        text NOT NULL DEFAULT '' CHECK (char_length(summary) <= 500),
    -- Sanitized on write; safe to render. May be empty.
    body_html      text NOT NULL DEFAULT '' CHECK (char_length(body_html) <= 200000),
    body_text      text NOT NULL DEFAULT '',
    cover_media_id bigint REFERENCES media (id) ON DELETE SET NULL,
    starts_at      timestamptz NOT NULL,
    ends_at        timestamptz CHECK (ends_at >= starts_at),
    all_day        boolean NOT NULL DEFAULT false,
    -- An IANA name, such as `Europe/Berlin`, for showing the times.
    timezone       text NOT NULL CHECK (timezone ~ '^[A-Za-z0-9_+/-]{1,64}$'),
    location       text CHECK (char_length(location) BETWEEN 1 AND 300),
    online_url     text CHECK (char_length(online_url) <= 500 AND online_url LIKE 'https://%'),
    capacity       integer CHECK (capacity BETWEEN 1 AND 1000000),
    -- Kept by `events_attendees_counted`, in the transaction that changes
    -- an attendee.
    going_count    integer NOT NULL DEFAULT 0 CHECK (going_count >= 0)
);

-- Upcoming events by start; past ones are read backwards.
CREATE INDEX events_starts ON events (starts_at, id);
CREATE INDEX events_ends ON events ((coalesce(ends_at, starts_at)));

CREATE TYPE event_rsvp AS ENUM ('going', 'maybe');

CREATE TABLE event_attendees (
    event_id   bigint NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    status     event_rsvp NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (event_id, profile_id)
);
-- An event's attendees in the order they answered.
CREATE INDEX event_attendees_listed ON event_attendees (event_id, created_at, profile_id);
-- A profile's events.
CREATE INDEX event_attendees_profile ON event_attendees (profile_id, created_at DESC);

-- `going_count` follows the rows, whichever path changes them (an answer,
-- a cancellation, a profile's deletion).
CREATE FUNCTION events_attendees_counted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.status = NEW.status AND OLD.event_id = NEW.event_id THEN
        RETURN NULL;
    END IF;
    IF TG_OP IN ('UPDATE', 'DELETE') AND OLD.status = 'going' THEN
        UPDATE events SET going_count = going_count - 1 WHERE id = OLD.event_id;
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') AND NEW.status = 'going' THEN
        UPDATE events SET going_count = going_count + 1 WHERE id = NEW.event_id;
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER event_attendees_counted AFTER INSERT OR UPDATE OR DELETE ON event_attendees
    FOR EACH ROW EXECUTE FUNCTION events_attendees_counted();

-- Cards and documents come from the event's own row, so its changes
-- (answers too, through `going_count`) and its deletion tell servers to
-- forget the card and give its document a new version.
CREATE TRIGGER events_card_updated AFTER UPDATE ON events
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER events_card_deleted AFTER DELETE ON events
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('content.cards', 'id');
CREATE TRIGGER events_doc_updated AFTER UPDATE ON events
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
CREATE TRIGGER events_doc_deleted AFTER DELETE ON events
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION content_docs_rows_changed('id');
