-- Sign-up asks what identifies a member and what the law needs: the name,
-- the username and the birthday (for the age check). A person's gender is
-- no longer asked there by default, as an account may be a business's and
-- the gender changes nothing at sign-up; it stays on the profile's edit
-- form and its info. Only where the field is still as the platform set it
-- (20261116000230), so a site that chose otherwise keeps its choice.
-- `updated_at` stays: this is the platform's default, not an admin's
-- change, so `una import` still gives the field UNA's displays.
UPDATE field_defs
SET displays = '{edit,info}'
WHERE id = 1 AND form = 'person' AND name = 'gender' AND module = 'identity'
  AND displays = '{signup,edit,info}';
