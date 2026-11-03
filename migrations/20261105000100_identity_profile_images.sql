-- A profile's avatar and cover: uploads the media module claimed for it.
-- Deleting the upload clears the reference.
ALTER TABLE profiles
    ADD COLUMN avatar_media_id bigint REFERENCES media (id) ON DELETE SET NULL,
    ADD COLUMN cover_media_id  bigint REFERENCES media (id) ON DELETE SET NULL;
