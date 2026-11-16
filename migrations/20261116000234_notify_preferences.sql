-- Who gets which notification where, as UNA's notification settings: each
-- kind declares its channels (in the app, email, push) and whether each is
-- on by default (`Registrar::notification`). Admins override those
-- defaults here, and may switch a kind's channel off for everyone
-- (`allowed`, UNA's `active`); a profile overrides them for itself. What
-- goes out is: allowed AND coalesce(profile, admin, code), and for email
-- the account's switch, a confirmed address and an active account.

-- The admin's overrides of the defaults in code; no row: the code's.
CREATE TABLE notification_defaults (
    kind       text NOT NULL,
    channel    text NOT NULL CHECK (channel IN ('in_app', 'email', 'push')),
    enabled    boolean NOT NULL,
    allowed    boolean NOT NULL DEFAULT true,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (kind, channel)
);

-- A profile's own choices, only where it made one (most have none).
CREATE TABLE notification_prefs (
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    kind       text NOT NULL,
    channel    text NOT NULL CHECK (channel IN ('in_app', 'email', 'push')),
    enabled    boolean NOT NULL,
    PRIMARY KEY (profile_id, kind, channel)
);

-- Every server keeps the admin's defaults in memory. Whatever path changes
-- them (the API, the importer, SQL by hand) tells every server to read
-- them again.
CREATE FUNCTION notify_defaults_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:notify.defaults');
    RETURN NULL;
END $$;

CREATE TRIGGER notification_defaults_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON notification_defaults
    FOR EACH STATEMENT EXECUTE FUNCTION notify_defaults_changed();
