-- The public image route looks profiles up by their pictures.
CREATE INDEX profiles_avatar_media ON profiles (avatar_media_id) WHERE avatar_media_id IS NOT NULL;
CREATE INDEX profiles_cover_media ON profiles (cover_media_id) WHERE cover_media_id IS NOT NULL;
