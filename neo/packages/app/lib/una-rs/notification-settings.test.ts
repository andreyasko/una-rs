import test from 'node:test';
import assert from 'node:assert/strict';
import { SwitchSaves, cellKey, cellOf, mergeFresh, withCell } from './notification-settings.ts';

type Cell = { channel: 'in_app' | 'email' | 'push'; enabled: boolean; site_default: boolean; chosen: boolean; reachable: boolean; delivered: boolean };

const cell = (channel: Cell['channel'], enabled: boolean): Cell => ({ channel, enabled, site_default: true, chosen: false, reachable: true, delivered: enabled });

const list = () => [
    { kind: 'graph.followed', group: 'personal' as const, channels: [cell('in_app', true), cell('email', true)] },
    { kind: 'social.comment', group: 'personal' as const, channels: [cell('in_app', true), cell('email', true)] },
];

test('an answer changes only the switch that was saved', () => {
    const before = list();
    const after = withCell(before, 'graph.followed', 'email', { ...cell('email', false), chosen: true });
    assert.equal(cellOf(after, 'graph.followed', 'email')?.enabled, false);
    assert.equal(after[1], before[1]);
    assert.equal(after[0]?.channels[0], before[0]?.channels[0]);
    // A kind without the channel is left as it is.
    assert.deepEqual(withCell(before, 'graph.followed', 'push', cell('push', false)), before);
});

test('a fresh list keeps the switches still being saved', () => {
    const shown = withCell(list(), 'social.comment', 'in_app', { ...cell('in_app', false), chosen: true });
    const fresh = list().map((s) => ({ ...s, channels: s.channels.map((c) => ({ ...c, delivered: false })) }));
    const merged = mergeFresh(shown, fresh, (key) => key === cellKey('social.comment', 'in_app'));
    assert.equal(cellOf(merged, 'social.comment', 'in_app')?.enabled, false);
    assert.equal(cellOf(merged, 'graph.followed', 'email')?.delivered, false);
});

test('a failed save puts back only its own switch, as the server has it', () => {
    const saves = new SwitchSaves<boolean>();
    const a = saves.begin('a', true);
    const b = saves.begin('b', true);
    assert.deepEqual(saves.end('b', b, false), { value: false });
    // A's failure leaves B alone and shows A as it was.
    assert.deepEqual(saves.end('a', a, undefined), { value: true });
    assert.equal(saves.pending('a'), false);
});

test('an older answer never overwrites a newer one', () => {
    const saves = new SwitchSaves<boolean>();
    const off = saves.begin('a', true);
    const on = saves.begin('a', false);
    assert.deepEqual(saves.end('a', on, true), { value: true });
    assert.deepEqual(saves.end('a', off, false), { value: true });
});

test('an overtaken save decides nothing until the last one ends', () => {
    const saves = new SwitchSaves<boolean>();
    const off = saves.begin('a', true);
    const on = saves.begin('a', false);
    assert.equal(saves.end('a', off, false), null);
    assert.equal(saves.pending('a'), true);
    // The newer one fails: the switch shows what the server saved last.
    assert.deepEqual(saves.end('a', on, undefined), { value: false });
});

test('when the newest fails first, the switch follows the older one that is still out', () => {
    const saves = new SwitchSaves<boolean>();
    const off = saves.begin('a', true);
    const on = saves.begin('a', false);
    assert.deepEqual(saves.end('a', on, undefined), { value: true });
    assert.deepEqual(saves.end('a', off, false), { value: false });
});
