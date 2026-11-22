-- Checks the flows that were there before the previous file's checks,
-- under a lock reads and writes go through. Every one passed the checks
-- these replace, which allowed less.
ALTER TABLE external_flows VALIDATE CONSTRAINT external_flows_purpose_check;
ALTER TABLE external_flows VALIDATE CONSTRAINT external_flows_session_check;
