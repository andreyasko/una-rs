-- The role of whoever placed a ban; lifting it takes at least that role.
-- Bans placed before this have none, and any moderator may lift them.
ALTER TABLE group_members ADD COLUMN banned_by_role group_role;
