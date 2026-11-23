-- What a profile's new items start from when their write names nothing:
-- the audience, one for every kind (`GET /me/content-defaults`). A profile
-- with no row has the old default, `public`.
CREATE TABLE content_defaults (
    profile_id bigint PRIMARY KEY REFERENCES profiles (id) ON DELETE CASCADE,
    audience   audience NOT NULL
        CHECK (audience IN ('public', 'members', 'followers', 'friends', 'private')),
    updated_at timestamptz NOT NULL DEFAULT now()
);
