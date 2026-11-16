-- A site's own wording: messages that replace the catalogs built into the
-- binary, per locale and key, as UNA's Polyglot edits language strings.
-- Admins write them through the API; the importer will bring UNA's.
CREATE TABLE i18n_messages (
    -- Normalized as servers look locales up: lower case, `-` between
    -- subtags (`pt-br`).
    locale     text NOT NULL CHECK (locale ~ '^[a-z]{2,3}(-[a-z0-9]{1,8}){0,4}$'),
    -- No `:`, so a change can name its locale and key in one notification.
    key        text NOT NULL CHECK (key ~ '^[A-Za-z0-9_.-]{1,200}$'),
    message    text NOT NULL CHECK (char_length(message) BETWEEN 1 AND 10000),
    -- Who wrote it: an admin, or the importer.
    source     text NOT NULL CHECK (source IN ('admin', 'import')),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (locale, key)
);

-- Servers keep the overrides in memory, merged over the built-in catalogs.
-- Whatever path changes a row tells every server which message to read
-- again; a statement changing many rows, or a TRUNCATE, tells them to
-- read them all.
CREATE FUNCTION i18n_messages_announce(changed text[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    one text;
BEGIN
    IF changed IS NULL OR cardinality(changed) = 0 THEN
        RETURN;
    END IF;
    IF cardinality(changed) > 100 THEN
        PERFORM pg_notify('una_changes', 'i18n');
        RETURN;
    END IF;
    FOREACH one IN ARRAY changed LOOP
        PERFORM pg_notify('una_changes', 'i18n:' || one);
    END LOOP;
END $$;

CREATE FUNCTION i18n_messages_inserted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM i18n_messages_announce(ARRAY(
        SELECT DISTINCT locale || ':' || key FROM new_rows));
    RETURN NULL;
END $$;

-- An update may move a row to another locale or key: both are announced.
CREATE FUNCTION i18n_messages_updated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM i18n_messages_announce(ARRAY(
        SELECT locale || ':' || key FROM old_rows
        UNION
        SELECT locale || ':' || key FROM new_rows));
    RETURN NULL;
END $$;

CREATE FUNCTION i18n_messages_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM i18n_messages_announce(ARRAY(
        SELECT DISTINCT locale || ':' || key FROM old_rows));
    RETURN NULL;
END $$;

CREATE FUNCTION i18n_messages_truncated() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'i18n');
    RETURN NULL;
END $$;

CREATE TRIGGER i18n_messages_inserted AFTER INSERT ON i18n_messages
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_messages_inserted();
CREATE TRIGGER i18n_messages_updated AFTER UPDATE ON i18n_messages
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_messages_updated();
CREATE TRIGGER i18n_messages_deleted AFTER DELETE ON i18n_messages
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_messages_deleted();
CREATE TRIGGER i18n_messages_truncated AFTER TRUNCATE ON i18n_messages
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_messages_truncated();
