import test from 'node:test';
import assert from 'node:assert/strict';
import { pickerDate, pickerTime, wallTime } from './picker-date.ts';

process.env.TZ = 'America/New_York';

test('a value is the time it says on the device, with seconds, without them, or a day alone', () => {
    const six = new Date(2027, 2, 5, 18, 5).getTime();
    assert.equal(pickerDate('2027-03-05 18:05:00Z').getTime(), six);
    assert.equal(pickerDate('2027-03-05 18:05:00').getTime(), six);
    assert.equal(pickerDate('2027-03-05 18:05').getTime(), six);
    assert.equal(pickerDate('2027-03-05').getTime(), new Date(2027, 2, 5).getTime());
    assert.ok(Number.isNaN(pickerDate('soon').getTime()));
});

test("a time the device's clock skips is shown and written as it is: it may be another zone's", () => {
    // New York has no 02:30 on 14 March 2027; Berlin does.
    const value = '2027-03-14 02:30';
    assert.equal(pickerDate(value).getHours(), 3);
    assert.deepEqual(pickerTime(value), ['02', '30']);
    assert.equal(wallTime(pickerDate(value), pickerTime(value)), value);
    assert.equal(wallTime(pickerDate(value), ['2', '45']), '2027-03-14 02:45');
    assert.equal(wallTime(new Date(2027, 2, 14), ['', '5']), '2027-03-14 00:05');
});

test('the time of a value with none is midnight', () => {
    assert.deepEqual(pickerTime('2027-03-05'), ['00', '00']);
    assert.deepEqual(pickerTime(''), ['00', '00']);
    assert.deepEqual(pickerTime('2027-03-05 18:05:00Z'), ['18', '05']);
});
