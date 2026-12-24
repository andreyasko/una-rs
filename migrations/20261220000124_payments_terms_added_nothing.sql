-- A paid period delivered over a hold for good was recorded as for good. It
-- added nothing, and is recorded so now: refunding it, or buying another
-- role, would otherwise take the hold.
UPDATE role_terms t
SET ends_at = t.starts_at
FROM payment_orders o
WHERE o.id = t.order_id AND t.ends_at IS NULL AND NOT t.queued AND t.ended_at IS NULL
  AND o.period_unit IS NOT NULL;
