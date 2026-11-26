// The sync worker's rules for many tabs on one socket (src/sync/hub.ts, docs/web-offline.md, "The worker"): what
// the socket is told as tabs hold, let go, join again and go, and which heads it is told. Also reads the sources
// for what a review would ask: the worker's script imports nothing of the app but the socket and the hub, and the
// worker never starts for a guest (realtime.ts, which starts it, loads for members alone).
//
//   node scripts/test-sync.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Hub, newer } from '../src/sync/hub.ts';

let passed = 0;
function test(name, run) {
    try {
        run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}

const a = (id, version = 'v1') => ({ type: 'activity', id, version });
const c = (id, version = 'v1') => ({ type: 'conversation', id, version });
const ids = (list) => list.map((h) => `${h.type}:${h.id}@${h.version}`).sort();

test('ids are compared as the server orders them', () => {
    assert.ok(newer('10', '9'));
    assert.ok(newer('21', '20'));
    assert.ok(!newer('20', '20'));
    assert.ok(!newer('9', '10'));
});

test('an entity two tabs hold is told once, and let go when the last one does', () => {
    const hub = new Hub();
    assert.deepEqual(ids(hub.join('A', [a('1'), c('5')], {}).hold), ['activity:1@v1', 'conversation:5@v1']);
    const b = hub.join('B', [a('1'), a('2')], {});
    assert.deepEqual(ids(b.hold), ['activity:2@v1'], 'only what is new to the socket');
    assert.deepEqual(hub.change('A', [], [a('1')]).release, [], 'B still holds 1');
    assert.deepEqual(ids(hub.change('B', [], [a('1')]).release), ['activity:1@v1']);
    assert.deepEqual(ids(hub.holds()), ['activity:2@v1', 'conversation:5@v1']);
});

test('a tab holding at another version tells the socket that one', () => {
    const hub = new Hub();
    hub.join('A', [a('1', 'old')], {});
    assert.deepEqual(ids(hub.join('B', [a('1', 'new')], {}).hold), ['activity:1@new']);
    assert.deepEqual(hub.join('C', [a('1', 'new')], {}).hold, [], 'the same version again: nothing');
    assert.deepEqual(ids(hub.holds()), ['activity:1@new']);
});

test('a tab joining again says its whole state: what it dropped meanwhile is let go', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('2')], {});
    const again = hub.join('A', [a('2'), a('3')], {});
    assert.deepEqual(ids(again.release), ['activity:1@v1']);
    assert.deepEqual(ids(again.hold), ['activity:3@v1']);
});

test('a tab that goes lets go of what only it held', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('2')], {});
    assert.deepEqual(ids(hub.leave('A').release), ['activity:1@v1']);
    assert.equal(hub.size, 1);
    assert.deepEqual(hub.leave('A').release, [], 'twice: nothing');
    assert.deepEqual(hub.change('A', [a('9')], []).hold, [], 'a tab that never joined is ignored until it does');
});

test('a held entity changes version everywhere, and one gone is let go by every tab without a release', () => {
    const hub = new Hub();
    hub.join('A', [a('1'), a('2')], {});
    hub.join('B', [a('1')], {});
    hub.changed([{ type: 'activity', id: '1', version: 'v2' }, { type: 'activity', id: '2', gone: true }, { type: 'activity', id: '7', version: 'x' }]);
    assert.deepEqual(ids(hub.holds()), ['activity:1@v2']);
    assert.deepEqual(hub.leave('A').release, [], 'B holds 1; 2 the server dropped');
    assert.deepEqual(ids(hub.leave('B').release), ['activity:1@v2']);
});

test("a list's head is the oldest a tab shows, told when a tab shows it from further down", () => {
    const hub = new Hub();
    assert.deepEqual(hub.join('A', [], { home: '30' }).heads, { home: '30' });
    assert.equal(hub.join('B', [], { home: '40' }).heads, null, 'a newer head: the socket already answers above 30');
    assert.deepEqual(hub.join('C', [], { home: '20' }).heads, { home: '20' }, 'an older one: the server answers what C lacks');
    assert.deepEqual(hub.hello().heads, { home: '20' });
    assert.equal(hub.change('B', [], [], { home: '45' }).heads, null);
});

test('list entries move the heads of the tabs that show the list, and what the socket was told', () => {
    const hub = new Hub();
    hub.join('A', [], { home: '30' });
    hub.join('B', [], {});
    hub.listed({ home: { entries: [{ id: '50' }, { id: '45' }] }, notifications: { entries: [] } });
    assert.deepEqual(hub.heads(), { home: '50' }, 'B shows no home');
    assert.equal(hub.join('C', [], { home: '50' }).heads, null, 'told already');
    assert.deepEqual(hub.join('D', [], { home: '42' }).heads, { home: '42' });
});

// ---------- What a review would ask ----------
const source = (path) => readFileSync(fileURLToPath(new URL(`../src/${path}`, import.meta.url)), 'utf8');
test("the worker's script imports only the socket, the hub and the protocol", () => {
    const imports = [...source('sync/worker.ts').matchAll(/^import .* from '([^']+)';$/gm)].map((m) => m[1]);
    assert.deepEqual(imports.sort(), ['../app/socket', './hub', './protocol']);
    for (const file of ['app/socket.ts', 'sync/hub.ts', 'sync/protocol.ts']) {
        const own = [...source(file).matchAll(/^import (?!type).* from '([^']+)';$/gm)].map((m) => m[1]);
        assert.deepEqual(own, [], `${file} imports ${own.join(', ')}`);
    }
});
test('only realtime.ts starts the shared stream, and the frame loads it for a profile alone', () => {
    const frame = source('frame/frame.tsx');
    assert.match(frame, /if \(!profile && !realtime\) return;\s*realtime \?\?= patient\(\(\) => import\('\.\.\/app\/realtime'\)\)\(\);/);
    assert.match(source('app/realtime.ts'), /joinShared\(/);
    const importers = readdirSync(fileURLToPath(new URL('../src/', import.meta.url)), { recursive: true })
        .filter((f) => /\.tsx?$/.test(f) && /from '\.{1,2}\/(app\/)?shared'/.test(source(f)))
        .map((f) => f.replace(/\\/g, '/'));
    assert.deepEqual(importers, ['app/realtime.ts']);
});

console.log(`${passed} sync tests passed`);
