-- A profile whose person left its workspace, or was taken out of it. It acts
-- no more and nobody finds it; what it wrote stays under its name. Asked back,
-- the same person is the same profile.
ALTER TYPE profile_status ADD VALUE IF NOT EXISTS 'left';
