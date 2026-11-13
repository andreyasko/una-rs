-- Who may stamp which node id into the ids it makes, and up to which
-- millisecond. A process takes a row by writing its own holder token and
-- learns, from the same statement, the reservation the row held: it never
-- stamps a millisecond at or below that one, nor one above a reservation of
-- its own that the database has shown it again. Ranges of successive holders
-- of a node therefore never overlap, whatever any clock says
-- (docs/operations.md, "Node ids").
--
-- An ordinary table on purpose: an unlogged one is emptied by crash
-- recovery, and the reservations are what keeps ids unique across it.
CREATE TABLE node_claims (
    -- 480 and up are for imported and seeded rows, which nothing claims.
    node        smallint PRIMARY KEY CHECK (node BETWEEN 0 AND 479),
    -- Random and new for every claim; NULL once the holder gave the id back.
    holder      text,
    -- The holder's statements, counted, so it can tell which of them the
    -- row it reads back carries.
    round       integer     NOT NULL DEFAULT 0,
    -- reserved_ms as the holder found it: its release never goes below.
    floor_ms    bigint      NOT NULL DEFAULT 0,
    -- Unix milliseconds: no id with this node has a later one.
    reserved_ms bigint      NOT NULL,
    -- The database's clock. Read only to guess which holders are gone, so a
    -- wrong guess costs a live holder its id and never a duplicate.
    renewed_at  timestamptz NOT NULL DEFAULT '-infinity',
    -- For operators: which process.
    owner       text        NOT NULL DEFAULT ''
) WITH (fillfactor = 50);

-- Every row exists, so taking an id is always one UPDATE.
--
-- A row nobody has claimed starts no lower than any millisecond that was
-- stamped under its node id before claims existed. Up to 0.5 a process
-- stamped the node_id it was configured with, on its own clock, and
-- recorded none of it.
--
-- A database no process ever started on has no such ids: in every release
-- a process writes its modules into `modules` before it makes its first id,
-- so an empty `modules` says nothing was ever stamped. There the rows start
-- at zero, and a first start waits for nobody's clock.
--
-- Anywhere else they start at the database's present. That keeps a first
-- holder off the milliseconds that processes with hand-set node ids stamped
-- before this ran, as far as their clocks weren't ahead of the database's;
-- a process on a host whose clock is behind the database's waits for it to
-- catch up, and says so. It says nothing of what such a process stamps
-- afterwards, while it still runs beside this table: docs/upgrade.md has
-- the order that hands its id over safely.
INSERT INTO node_claims (node, reserved_ms)
SELECT n,
       CASE WHEN EXISTS (SELECT FROM modules)
            THEN (extract(epoch FROM clock_timestamp()) * 1000)::bigint
            ELSE 0
       END
FROM generate_series(0, 479) AS n;
