-- The end of the period whose coming charge the buyer was last reminded of
-- (docs/payments.md, "Mails"), so that each is told of once. Only the
-- module writes it, and the subscriptions the job looks for are found
-- through payment_subscriptions_due.
ALTER TABLE payment_subscriptions ADD COLUMN reminded_for timestamptz;
