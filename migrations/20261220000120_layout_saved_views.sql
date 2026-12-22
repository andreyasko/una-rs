-- A member's own views of a section's list (docs/list-navigation.md, "Views"):
-- a name, the section page whose list it changes, and what it sets of the
-- params that page's address may change. Each shows as a tab of that
-- section to the profile that saved it alone.

CREATE TABLE layout_saved_views (
    id         bigint PRIMARY KEY,
    profile_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    -- The section page's path, as its tab links to it: `/discussions`.
    path       text NOT NULL CHECK (path ~ '^/[^?#]{0,199}$'),
    name       text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 40),
    -- What the view sets: names the page's address may change, each a string
    -- (an empty one clears what the page sets).
    params     jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(params) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- A profile's views, in the order it saved them; and what deleting a
-- profile reads.
CREATE INDEX layout_saved_views_profile ON layout_saved_views (profile_id, id);
