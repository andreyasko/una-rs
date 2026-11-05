-- Realtime messages without NOTIFY (docs/sync-design.md, section 4).
--
-- NOTIFY takes a lock for the whole cluster when a transaction that sent
-- one commits, so busy sites serialize their commits on it, and every
-- reaction sends one. Servers configured with Valkey (`[realtime]
-- valkey_url`) open their connections with `una.realtime = 'outbox'`: their
-- messages go into this table instead, which servers drain in batches,
-- merging repeated item ids, and publish over Valkey. Connections without
-- the setting (psql, scripts, PgBouncer in transaction mode) still NOTIFY,
-- and servers keep listening, so every path is still heard.
--
-- Unlogged: a crash loses messages waiting here, which clients make up for
-- from their cursors when they reconnect.

CREATE UNLOGGED TABLE realtime_outbox (
    id      bigserial PRIMARY KEY,
    channel text NOT NULL,
    payload text NOT NULL
);

CREATE FUNCTION una_realtime_send(channel text, payload text) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('una.realtime', true) = 'outbox' THEN
        INSERT INTO realtime_outbox (channel, payload) VALUES (channel, payload);
    ELSE
        PERFORM pg_notify(channel, payload);
    END IF;
END $$;

CREATE OR REPLACE FUNCTION una_notify_items(ids bigint[]) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    unique_ids bigint[];
    i integer := 1;
BEGIN
    SELECT array_agg(DISTINCT x) INTO unique_ids FROM unnest(ids) x WHERE x IS NOT NULL;
    IF unique_ids IS NULL THEN
        RETURN;
    END IF;
    IF current_setting('una.realtime', true) = 'outbox' THEN
        INSERT INTO realtime_outbox (channel, payload) VALUES ('una_items', array_to_string(unique_ids, ','));
        RETURN;
    END IF;
    -- 300 ids of up to 20 digits fit a NOTIFY payload.
    WHILE i <= cardinality(unique_ids) LOOP
        PERFORM pg_notify('una_items', array_to_string(unique_ids[i:i + 299], ','));
        i := i + 300;
    END LOOP;
END $$;

CREATE OR REPLACE FUNCTION una_publish_topic(topic text, data jsonb) RETURNS void LANGUAGE sql AS $$
    SELECT una_realtime_send('una_realtime', jsonb_build_object('topic', topic, 'type', topic, 'data', data)::text)
$$;
