-- Admins hold every permission by declaration, and their storage limits are
-- their row's in `roles`, as for every role: the checks no longer skip
-- them. Overrides and limits a site had for `admin` were never applied, so
-- they are cleared to keep what admins could do.
DELETE FROM role_permissions WHERE role = 'admin';
UPDATE roles SET storage_bytes = NULL, storage_files = NULL, max_file_bytes = NULL
WHERE key = 'admin';
