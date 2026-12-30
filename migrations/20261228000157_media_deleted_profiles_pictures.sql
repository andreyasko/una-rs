-- Until now deleting a profile, alone or with its account, left its avatar
-- and cover named on its row and their uploads with no expiry, so the files
-- of people who had left stayed in storage for good. `media.forget_profile`
-- lets them go for deletions from here on; this does the same, once, for
-- those before.
--
-- A migration, not a job: the event that would have done it is long
-- delivered, the rows are found by what they say (so it runs the same however
-- often), and there are at most two uploads to each profile that was deleted.
-- It deletes nothing itself: the uploads expire in an hour, as any that is
-- let go, and `media.prune_uploads` deletes them with their stored files.
--
-- Gone is a person or an organization that is `deleted`, or whose account is
-- (its profiles are `suspended` then). A profile that is only suspended may
-- come back, and a group outlives the account that made it: neither counts.
--
-- First the uploads, while the rows still say which they are: each that only
-- profiles that are gone still show, by what `una_media::release_pictures`
-- asks.
WITH gone AS (
    SELECT p.id, p.avatar_media_id, p.cover_media_id
    FROM profiles p JOIN accounts a ON a.id = p.account_id
    WHERE p.kind <> 'group' AND (p.status = 'deleted' OR a.status = 'deleted')
      AND (p.avatar_media_id IS NOT NULL OR p.cover_media_id IS NOT NULL)
)
UPDATE media m SET expires_at = now() + interval '1 hour'
WHERE m.id IN (SELECT avatar_media_id FROM gone UNION SELECT cover_media_id FROM gone)
  AND m.content_id IS NULL AND m.expires_at IS NULL
  AND NOT EXISTS (SELECT 1 FROM profiles p WHERE p.avatar_media_id = m.id AND p.id NOT IN (SELECT id FROM gone))
  AND NOT EXISTS (SELECT 1 FROM profiles p WHERE p.cover_media_id = m.id AND p.id NOT IN (SELECT id FROM gone))
  AND NOT EXISTS (SELECT 1 FROM site_images WHERE media_id = m.id)
  AND NOT EXISTS (SELECT 1 FROM pages WHERE cover_media_id = m.id)
  AND NOT EXISTS (SELECT 1 FROM page_sections WHERE cover_media_id = m.id)
  AND NOT EXISTS (SELECT 1 FROM message_media WHERE media_id = m.id);

-- Then the rows, or a picture a living profile shares with one that is gone
-- would be held by the latter when the living one lets it go.
UPDATE profiles p SET avatar_media_id = NULL, cover_media_id = NULL
FROM accounts a
WHERE a.id = p.account_id
  AND p.kind <> 'group' AND (p.status = 'deleted' OR a.status = 'deleted')
  AND (p.avatar_media_id IS NOT NULL OR p.cover_media_id IS NOT NULL);
