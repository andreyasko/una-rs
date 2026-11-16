-- The account's email switches, UNA's `receive_updates` and `receive_news`:
-- notification emails (on by default) and the site's news (off). In a file
-- of its own so that it locks only `accounts`.
ALTER TABLE accounts
    ADD COLUMN email_notifications boolean NOT NULL DEFAULT true,
    ADD COLUMN email_news boolean NOT NULL DEFAULT false;
