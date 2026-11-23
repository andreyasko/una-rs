-- People a profile hid from its People with the row action Dismiss
-- (`identity.dismiss`), as UNA's Ignore hides a friend suggestion. People
-- leaves them out for that profile while `profile_row` offers Dismiss.
-- Dismissing again changes nothing; `DELETE /profiles/{id}/dismiss` brings
-- one back.
CREATE TABLE dismissed_profiles (
    profile_id   bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    dismissed_id bigint NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (profile_id, dismissed_id),
    CHECK (profile_id <> dismissed_id)
);
-- Deleting a profile finds the rows that hid it.
CREATE INDEX dismissed_profiles_dismissed ON dismissed_profiles (dismissed_id);
