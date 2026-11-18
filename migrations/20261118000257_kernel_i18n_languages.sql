-- The site's languages. A language is served when a catalog built into the
-- binary has it or a row here adds it, unless its row says `enabled =
-- false`: a row switches a built-in language off, renames it, or adds one
-- no catalog ships, whose messages are then rows of `i18n_messages`
-- (UNA's sys_localization_languages). At most 50 rows; the API keeps the
-- count.
CREATE TABLE i18n_languages (
    -- Normalized as `i18n_messages.locale` is: lower case, `-` between
    -- subtags (`pt-br`).
    locale     text PRIMARY KEY CHECK (locale ~ '^[a-z]{2,3}(-[a-z0-9]{1,8}){0,4}$'),
    -- The language's own name, as its speakers write it: `Русский`.
    title      text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 60),
    direction  text NOT NULL DEFAULT 'ltr' CHECK (direction IN ('ltr', 'rtl')),
    enabled    boolean NOT NULL DEFAULT true,
    -- Languages are listed by this, then English, then by locale; a
    -- built-in language without a row has 0.
    position   integer NOT NULL DEFAULT 0 CHECK (position BETWEEN 0 AND 10000),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- Servers keep the languages in memory beside the catalogs. Whatever path
-- changes a row tells every server to read them again: there are few.
CREATE FUNCTION i18n_languages_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'languages');
    RETURN NULL;
END $$;

CREATE TRIGGER i18n_languages_changed AFTER INSERT OR UPDATE OR DELETE ON i18n_languages
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_languages_changed();
CREATE TRIGGER i18n_languages_truncated AFTER TRUNCATE ON i18n_languages
    FOR EACH STATEMENT EXECUTE FUNCTION i18n_languages_changed();
