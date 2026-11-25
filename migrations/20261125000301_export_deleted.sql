-- An export deleted early (`DELETE /me/export`) takes its row, but not
-- the day it counts toward: this keeps when the newest deleted one that
-- counted (one that didn't fail) was asked for, which the once-a-day check
-- and `next_request_at` read beside `exports`. One row per account, written
-- in the deletion's transaction; it goes with the account.
CREATE TABLE export_deleted (
    account_id   bigint PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    requested_at timestamptz NOT NULL
);
