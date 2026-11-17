-- What the importer last wrote of the row an imported id maps to, for rows
-- an admin may change afterwards (profile field definitions, lists, list
-- values, labels): a later run compares the row with it and leaves the
-- admin's change alone, rather than guessing from times. Null for entities
-- that don't need it.
ALTER TABLE import_ids ADD COLUMN written jsonb;
