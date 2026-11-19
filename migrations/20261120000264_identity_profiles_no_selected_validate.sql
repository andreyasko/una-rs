-- Checks the profiles that were there before the previous file, under a
-- lock reads and writes go through. None can say `selected`.
ALTER TABLE profiles VALIDATE CONSTRAINT profiles_visible_to_selected_check;
ALTER TABLE profiles VALIDATE CONSTRAINT profiles_contactable_by_selected_check;
