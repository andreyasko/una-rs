-- A site's overrides of `content.view_any`, which A5 splits: what it held
-- by default (pending, rejected and scheduled items) is
-- `content.view_unpublished`; seeing what an audience leaves out is the
-- sensitive `content.view_private`, which nobody holds until a site grants
-- it, and isn't carried over.
INSERT INTO role_permissions (role, permission, allowed, quota_count, quota_period_secs)
SELECT role, 'content.view_unpublished', allowed, quota_count, quota_period_secs
FROM role_permissions WHERE permission = 'content.view_any'
ON CONFLICT (role, permission) DO NOTHING;
DELETE FROM role_permissions WHERE permission = 'content.view_any';
