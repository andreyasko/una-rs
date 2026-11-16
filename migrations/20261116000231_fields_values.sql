-- What profiles say in their fields: one row per value, typed, so numbers
-- and dates compare as numbers and dates. A multi-choice field has a row
-- per choice and a range two (`ord` 0 is the low end, 1 the high end).
-- Exactly one of the value columns is set, the one the field's type uses.
CREATE TABLE profile_field_values (
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    field_id   bigint NOT NULL REFERENCES field_defs (id) ON DELETE CASCADE,
    ord        smallint NOT NULL CHECK (ord BETWEEN 0 AND 199),
    -- Text, a list value, or sanitized HTML for rich text.
    t          text CHECK (char_length(t) <= 20000),
    n          double precision,
    d          date,
    ts         timestamptz,
    b          boolean,
    -- Who may see it; set by the owner where the field lets them choose.
    audience   audience NOT NULL CHECK (audience <> 'context'),
    -- The field is searchable and the audience lets anyone signed in see
    -- the value, so a search can't reveal a value its owner hid.
    searchable boolean NOT NULL,
    PRIMARY KEY (profile_id, field_id, ord),
    CHECK (num_nonnulls(t, n, d, ts, b) = 1)
);

-- Deleting a field's definition removes its values.
CREATE INDEX profile_field_values_field ON profile_field_values (field_id, profile_id);

-- The values of fields that no two profiles may share, as the SHA-256 of
-- the value normalized as it is compared: one length whatever the value's,
-- so a long one can't outgrow the key. The primary key is what refuses a
-- second one, so no index is made per field.
CREATE TABLE field_unique_values (
    field_id   bigint NOT NULL REFERENCES field_defs (id) ON DELETE CASCADE,
    digest     bytea NOT NULL CHECK (octet_length(digest) = 32),
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    PRIMARY KEY (field_id, digest)
);

CREATE INDEX field_unique_values_profile ON field_unique_values (profile_id);
