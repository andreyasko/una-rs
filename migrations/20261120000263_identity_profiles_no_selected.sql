-- A profile has no picks: `selected` is content's audience and never a
-- profile's `visible_to` or `contactable_by`. Added `NOT VALID`, so the
-- table isn't read under the lock; the next file validates.
ALTER TABLE profiles
    ADD CONSTRAINT profiles_visible_to_selected_check CHECK (visible_to <> 'selected') NOT VALID,
    ADD CONSTRAINT profiles_contactable_by_selected_check CHECK (contactable_by <> 'selected') NOT VALID;
