-- Checks the rows of `content` that were there before the previous file's
-- constraint. Validating takes a lock that reads and writes go through
-- (SHARE UPDATE EXCLUSIVE), so the table's one scan holds no one up. None of
-- them has a gate, so it finds nothing.
ALTER TABLE content VALIDATE CONSTRAINT content_gate_check;
