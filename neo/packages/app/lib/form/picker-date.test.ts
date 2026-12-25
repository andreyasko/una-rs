import test from 'node:test';
import assert from 'node:assert/strict';
import { pickerDate } from './picker-date.ts';

test('a value is the time it says on the device, with seconds, without them, or a day alone', () => {
    const six = new Date(2027, 2, 5, 18, 5).getTime();
    assert.equal(pickerDate('2027-03-05 18:05:00Z').getTime(), six);
    assert.equal(pickerDate('2027-03-05 18:05:00').getTime(), six);
    assert.equal(pickerDate('2027-03-05 18:05').getTime(), six);
    assert.equal(pickerDate('2027-03-05').getTime(), new Date(2027, 2, 5).getTime());
    assert.ok(Number.isNaN(pickerDate('soon').getTime()));
});
