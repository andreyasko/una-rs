-- Standing notifications: a kind that words its own emails and pushes when
-- they're sent (a private conversation's new messages) keeps one row per
-- recipient and group while what it's about is unseen. The row isn't closed
-- when it's emailed, so it remembers how far it has gone out on each
-- channel: the mark it announced through (the newest message's id), so the
-- same one is never announced twice, and when, which the kind's quiet times
-- count from. All NULL for every other kind, and until a row first goes out.
ALTER TABLE notifications
    ADD COLUMN emailed_mark bigint,
    ADD COLUMN emailed_at   timestamptz,
    ADD COLUMN pushed_mark  bigint,
    ADD COLUMN pushed_at    timestamptz;
