// e2e-shards.mjs's check: each mistake it is for, made in a small table, is named; and the tables as they are, are fine.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GROUPS, SHARDS, found, problems, selected } from './e2e-shards.mjs';

const fine = {
    groups: { guest: ['guest'], member: ['gate', 'feeds'] },
    shards: { a: ['guest'], b: ['member'] },
    sets: { short: ['guest'] },
    run: ['guest', 'member'],
    labels: ['guest', 'gate', 'feeds', 'page'],
    matrix: ['a', 'b'],
};
const says = (change) => problems({ ...fine, ...change });

test('the tables, the scripts and the workflow agree', () => {
    assert.deepEqual(says({}), []);
    assert.deepEqual(problems(found()), []);
});

test('a scenario in no shard, or in two', () => {
    assert.deepEqual(says({ shards: { a: ['guest'], b: [] } }), ['the group member is in no shard']);
    assert.deepEqual(says({ shards: { a: ['guest', 'member'], b: ['member'] } }), ['the group member is in two shards']);
    assert.deepEqual(says({ shards: { a: ['guest', 'gone'], b: ['member'] } }), ['there is no group gone, which a shard or a set names']);
});

test('a scenario e2e.mjs has and the tables lack, and the other way round', () => {
    assert.deepEqual(says({ run: ['guest', 'member', 'new'] }), ['e2e.mjs opens the group new, which GROUPS lacks']);
    assert.deepEqual(says({ run: ['guest'] }), ["e2e.mjs doesn't run the group member"]);
    assert.deepEqual(says({ run: ['guest', 'member', 'member'] }), ['e2e.mjs opens the group member twice']);
});

test("checks under a name no group has, or two have", () => {
    assert.deepEqual(says({ labels: [...fine.labels, 'item'] }), ['the checks of [item] belong to no group']);
    assert.deepEqual(says({ groups: { guest: ['guest', 'feeds'], member: ['gate', 'feeds'] } }), ['[feeds] belongs to two groups']);
    assert.deepEqual(says({ labels: ['guest', 'gate', 'page'] }), ['no script has a check of [feeds]']);
});

test('a shard the workflow leaves out', () => {
    assert.deepEqual(says({ matrix: ['a'] }), ['ci.yml runs the shards a, not a, b']);
});

test('what a run has: everything, a shard, the groups named, or a set; never a name that means nothing', () => {
    assert.deepEqual([...selected({})], Object.keys(GROUPS));
    assert.deepEqual([...selected({ E2E_SHARD: 'offline' })], SHARDS.offline);
    assert.deepEqual([...selected({ E2E_ONLY: 'groups, forms' })], ['groups', 'forms']);
    assert.ok(selected({ E2E_ONLY: 'smoke' }).has('studio-tools'));
    assert.throws(() => selected({ E2E_SHARD: 'gone' }), /No shard "gone"/);
    assert.throws(() => selected({ E2E_ONLY: 'gone' }), /No group "gone"/);
    assert.throws(() => selected({ E2E_SHARD: 'offline', E2E_ONLY: 'groups' }), /not both/);
});
