-- Roles that may see an item, on top of its audience: UNA's membership-level
-- privacy, and discussions in categories only some roles see. NULL: anyone
-- the audience allows.
ALTER TABLE content ADD COLUMN allowed_roles text[];
