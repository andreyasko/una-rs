-- An address an account asked to change to, kept beside the one in use
-- until its owner opens the link mailed to it (docs/web-member-settings.md,
-- gap 6): sign-in, mail and the rules on which links vouch for the address
-- go on reading `email` until then, and the swap is one statement. A typo
-- in the new address no longer takes away the way back in by mail.
-- `pending_email_until` is when the link mailed to it expires; a change
-- asked again replaces both, and cancelling clears them. The check is
-- added unvalidated, so the table isn't read under the lock that changes
-- it; the next file validates it.
ALTER TABLE accounts
    ADD COLUMN pending_email citext,
    ADD COLUMN pending_email_until timestamptz,
    ADD CONSTRAINT accounts_pending_email_check
        CHECK ((pending_email IS NULL) = (pending_email_until IS NULL)) NOT VALID;
