-- Devices that take push notifications: a provider's token, registered by
-- a signed-in session (`POST /me/push-devices`). A token is one device, so
-- registering it again moves it to the session and account that did. The
-- device belongs to its session: deleting the session removes it, and so
-- does signing it out or revoking it (the trigger below), so a device whose
-- session has ended is never sent to. `failures` counts pushes in a row the
-- provider refused for it; enough of them remove it.
CREATE TABLE push_devices (
    id           bigint PRIMARY KEY,
    account_id   bigint NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    session_id   bigint NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    provider     text NOT NULL,
    token        text NOT NULL,
    app          text,
    locale       text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz NOT NULL DEFAULT now(),
    failures     integer NOT NULL DEFAULT 0,
    UNIQUE (provider, token)
);

CREATE INDEX push_devices_account ON push_devices (account_id);
CREATE INDEX push_devices_session ON push_devices (session_id);

CREATE FUNCTION notify_session_revoked() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM push_devices WHERE session_id = NEW.id;
    RETURN NULL;
END $$;

CREATE TRIGGER sessions_revoked_push_devices AFTER UPDATE OF revoked_at ON sessions
    FOR EACH ROW WHEN (NEW.revoked_at IS NOT NULL AND OLD.revoked_at IS NULL)
    EXECUTE FUNCTION notify_session_revoked();

-- Pushes sent, by a key made from the notification, its latest event, the
-- device and the attempt, so a push job that runs again after it finished
-- (delivery is at least once) doesn't send twice. Pruned after a week.
CREATE TABLE push_deliveries (
    key     bigint PRIMARY KEY,
    sent_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX push_deliveries_sent_at ON push_deliveries (sent_at);
