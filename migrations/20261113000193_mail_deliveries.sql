-- Emails sent, by the key each was queued with, so a delivery job that
-- runs again after succeeding (delivery is at least once) doesn't send its
-- email twice. Pruned after a week.
CREATE TABLE mail_deliveries (
    key     bigint PRIMARY KEY,
    sent_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX mail_deliveries_sent_at ON mail_deliveries (sent_at);
