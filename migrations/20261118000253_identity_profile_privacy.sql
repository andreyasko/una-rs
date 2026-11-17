-- Who may see a person's or organization's profile, and who may start a
-- conversation with it: UNA's `allow_view_to` and `allow_contact_to`.
-- `context` is content's audience (a group's members) and never applies
-- to a profile; groups keep their own `groups.visibility` and leave both
-- at `public`.
--
-- The constant defaults add the columns without rewriting the table, and
-- the checks are added `NOT VALID`, so nothing reads the table while it
-- is locked: they bind every write from here on, and the next file
-- validates the rows already there under a lock that blocks no one. (A
-- check written with the column would scan the table under the exclusive
-- lock: seconds on a few million profiles.)
--
-- What holds a profile in memory already learns of a change:
-- `profiles_card_updated` fires on every update of a row, whatever the
-- column, and forgets the `identity.profiles` copy.
ALTER TABLE profiles
    ADD COLUMN visible_to audience NOT NULL DEFAULT 'public',
    ADD COLUMN contactable_by audience NOT NULL DEFAULT 'public',
    ADD CONSTRAINT profiles_visible_to_check CHECK (visible_to <> 'context') NOT VALID,
    ADD CONSTRAINT profiles_contactable_by_check CHECK (contactable_by <> 'context') NOT VALID;
