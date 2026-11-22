-- Linking a provider from a signed-in session (docs/sign-in-providers.md,
-- O4): a flow of purpose `link` holds the account and the session that
-- started it, as a confirmation's does, and only that session's callback
-- finishes it. The checks are added unvalidated, so the table isn't read
-- under the lock that changes it; the next file validates them. New and
-- changed rows are held to them from here on.
ALTER TABLE external_flows
    DROP CONSTRAINT external_flows_purpose_check,
    DROP CONSTRAINT external_flows_check,
    ADD CONSTRAINT external_flows_purpose_check
        CHECK (purpose IN ('sign_in', 'confirm', 'link')) NOT VALID,
    ADD CONSTRAINT external_flows_session_check
        CHECK ((purpose IN ('confirm', 'link')) = (account_id IS NOT NULL AND session_id IS NOT NULL)) NOT VALID;
