-- Featured profiles (people, organizations and groups), as content has
-- `featured_at`: staff feature them, showcases list them, most recently
-- featured first.
ALTER TABLE profiles ADD COLUMN featured_at timestamptz;

CREATE INDEX profiles_featured ON profiles (kind, featured_at DESC, id DESC)
    WHERE featured_at IS NOT NULL;
