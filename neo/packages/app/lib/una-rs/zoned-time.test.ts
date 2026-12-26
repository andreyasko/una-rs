import test from 'node:test';
import assert from 'node:assert/strict';
import { isZone, isoToWall, wallToIso } from './zoned-time.ts';

// The device is far from every zone typed below, so a time read in its zone shows.
process.env.TZ = 'Australia/Sydney';

test('a wall time is read in its zone, whatever zone the device is in', () => {
    assert.equal(wallToIso('2027-03-05 18:00', 'America/New_York'), '2027-03-05T23:00:00.000Z');
    assert.equal(wallToIso('2027-07-05 18:00', 'America/New_York'), '2027-07-05T22:00:00.000Z');
    assert.equal(wallToIso('2027-03-05 18:00', 'Asia/Kolkata'), '2027-03-05T12:30:00.000Z');
    assert.equal(wallToIso('2027-03-05 00:00', 'Pacific/Kiritimati'), '2027-03-04T10:00:00.000Z');
});

test("the date picker's own Z is not UTC: it writes the wall time it shows", () => {
    assert.equal(wallToIso('2027-03-05 18:00:00Z', 'America/New_York'), '2027-03-05T23:00:00.000Z');
    // No zone: the device's.
    assert.equal(wallToIso('2027-03-05 18:00:00Z'), '2027-03-05T07:00:00.000Z');
    assert.equal(wallToIso('2027-03-05 18:00'), '2027-03-05T07:00:00.000Z');
});

test('an instant is shown in its zone, midnight as 00', () => {
    assert.equal(isoToWall('2027-03-05T23:00:00Z', 'America/New_York'), '2027-03-05 18:00');
    assert.equal(isoToWall('2027-03-06T05:00:00Z', 'America/New_York'), '2027-03-06 00:00');
    assert.equal(isoToWall('2027-03-05T07:00:00Z'), '2027-03-05 18:00');
    for (const zone of ['America/New_York', 'Europe/Berlin', 'Asia/Kolkata', 'Australia/Lord_Howe', undefined]) {
        for (const iso of ['2027-01-15T10:30:00.000Z', '2027-07-15T22:45:00.000Z']) assert.equal(wallToIso(isoToWall(iso, zone), zone), iso, String(zone));
    }
});

test('daylight saving: a skipped time moves on by the gap, a repeated one is its first', () => {
    // New York, 14 March 2027: 02:00 to 03:00 doesn't exist.
    assert.equal(wallToIso('2027-03-14 01:59', 'America/New_York'), '2027-03-14T06:59:00.000Z');
    assert.equal(wallToIso('2027-03-14 02:30', 'America/New_York'), '2027-03-14T07:30:00.000Z');
    assert.equal(wallToIso('2027-03-14 03:00', 'America/New_York'), '2027-03-14T07:00:00.000Z');
    // 7 November 2027: 01:00 to 02:00 comes twice.
    assert.equal(wallToIso('2027-11-07 01:30', 'America/New_York'), '2027-11-07T05:30:00.000Z');
    assert.equal(wallToIso('2027-11-07 02:00', 'America/New_York'), '2027-11-07T07:00:00.000Z');
    // East of Greenwich, and by half an hour.
    assert.equal(wallToIso('2027-03-28 02:30', 'Europe/Berlin'), '2027-03-28T01:30:00.000Z');
    assert.equal(wallToIso('2027-10-31 02:30', 'Europe/Berlin'), '2027-10-31T00:30:00.000Z');
    assert.equal(wallToIso('2027-10-03 02:15', 'Australia/Lord_Howe'), '2027-10-02T15:45:00.000Z');
});

test("a zone the device doesn't know is no zone, and what isn't a time is nothing", () => {
    assert.ok(isZone('Europe/Berlin'));
    assert.ok(!isZone('Europe/Be'));
    assert.ok(!isZone(''));
    assert.equal(wallToIso('2027-03-05 18:00', 'Europe/Be'), wallToIso('2027-03-05 18:00'));
    assert.equal(isoToWall('2027-03-05T07:00:00Z', 'Europe/Be'), '2027-03-05 18:00');
    assert.equal(wallToIso('soon'), undefined);
    assert.equal(isoToWall('soon', 'Europe/Berlin'), '');
    assert.equal(isoToWall(null), '');
});

test('a clock that counts to twelve all the same is read with its AM and PM', () => {
    const Real = Intl.DateTimeFormat;
    // An engine that doesn't take `hour12: false`.
    Intl.DateTimeFormat = function (locale: string, options: object) { return new Real(locale, { ...options, hour12: true }); } as unknown as typeof Real;
    try {
        assert.equal(isoToWall('2027-03-05T23:00:00Z', 'America/New_York'), '2027-03-05 18:00');
        assert.equal(isoToWall('2027-03-06T05:00:00Z', 'America/New_York'), '2027-03-06 00:00');
        assert.equal(isoToWall('2027-03-05T17:00:00Z', 'America/New_York'), '2027-03-05 12:00');
        assert.equal(wallToIso('2027-03-05 18:00', 'America/New_York'), '2027-03-05T23:00:00.000Z');
    } finally {
        Intl.DateTimeFormat = Real;
    }
});
