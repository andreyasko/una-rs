-- The audit log (docs/access-model.md, "The audit log"): who acted (the
-- account and the profile it acted as), whom a row is about (the subject:
-- an account, a profile, an item) and, for a read of private data, the
-- elevation it was made under. Columns without defaults: a catalog change.
ALTER TABLE admin_audit
    ADD COLUMN profile_id         bigint,
    ADD COLUMN subject_account_id bigint,
    ADD COLUMN subject_profile_id bigint,
    ADD COLUMN subject_item_id    bigint,
    ADD COLUMN elevation_id       bigint;
