-- Checks the rows that were there before the two constraints of the
-- previous file. Validating takes a lock that reads and writes go
-- through (SHARE UPDATE EXCLUSIVE), so the table's one scan holds no one
-- up. Every row has the columns' default, `public`, so it finds nothing.
ALTER TABLE profiles VALIDATE CONSTRAINT profiles_visible_to_check;
ALTER TABLE profiles VALIDATE CONSTRAINT profiles_contactable_by_check;
