import test from 'node:test';
import assert from 'node:assert/strict';
import { copyrightArgs } from './copyright.ts';

test("the full line drops the owner's trailing full stop, as UNA's does", () => {
    assert.deepEqual(copyrightArgs('Acme Inc.', 2026), { year: 2026, owner: 'Acme Inc' });
    assert.deepEqual(copyrightArgs(' Acme... ', 2026), { year: 2026, owner: 'Acme' });
    assert.deepEqual(copyrightArgs('UNA', 2026), { year: 2026, owner: 'UNA' });
});

test('the short line keeps the name as it is', () => {
    assert.deepEqual(copyrightArgs('Acme Inc.', 2026, true), { year: 2026, owner: 'Acme Inc.' });
});
