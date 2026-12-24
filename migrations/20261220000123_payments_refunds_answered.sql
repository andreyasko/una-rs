-- When whoever asked for a refund in Studio was told how it stands; NULL
-- while they never were (the provider's answer was lost), so that asking
-- again answers the refund its event has settled since, not a second one.
ALTER TABLE payment_refunds ADD COLUMN answered_at timestamptz;
