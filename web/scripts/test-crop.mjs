// The arithmetic of placing a cover in its frame (src/compose/crop-model.ts): whatever the picture's shape, however it
// is moved and zoomed, the frame is filled and what is kept is 16:9, inside the picture and no larger than it; a drag
// follows the hand, a zoom keeps what is under the pointer there; and the name says what the picture was drawn as.
//
//   node scripts/test-crop.mjs

import assert from 'node:assert/strict';
import { along, centred, cut, drawnAs, held, MAX_WIDTH, MAX_ZOOM, moved, opaque, placed, RATIO, renamed, START, zoomed } from '../src/compose/crop-model.ts';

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
const near = (a, b, by = 1e-6) => Math.abs(a - b) < by;

const SHAPES = [
    [1600, 900],
    [900, 1200],
    [4000, 500],
    [37, 2000],
    [1, 1],
    [6000, 4000],
];
const sizes = SHAPES.map(([width, height]) => ({ width, height }));

/** The frame is filled: the picture starts at or before its edges and ends at or after them. */
const fills = (size, view) => {
    const p = placed(size, view);
    return p.left <= 1e-6 && p.top <= 1e-6 && p.left + p.width >= 100 - 1e-6 && p.top + p.height >= 100 - 1e-6;
};

test('wherever it is moved and however zoomed, the frame is filled and the part kept is 16:9 of the picture', () => {
    for (const size of sizes) {
        let view = START;
        const steps = [(v) => v, (v) => moved(size, v, { x: 3, y: -3 }), (v) => zoomed(size, v, 2.5, { x: 0, y: 1 }), (v) => moved(size, v, { x: -9, y: 9 }), (v) => zoomed(size, v, 99), (v) => centred(size, v, { x: 1, y: 0 }), (v) => zoomed(size, v, 0.1, { x: 1, y: 1 })];
        for (const step of steps) {
            view = step(view);
            const { from, to } = cut(size, view);
            assert.ok(fills(size, view), `${JSON.stringify(size)} ${JSON.stringify(view)}`);
            assert.ok(view.zoom >= 1 && view.zoom <= MAX_ZOOM);
            assert.ok(near(from.width / from.height, RATIO), 'the part is 16:9');
            assert.ok(from.x >= -1e-6 && from.y >= -1e-6 && from.x + from.width <= size.width + 1e-6 && from.y + from.height <= size.height + 1e-6, 'and inside the picture');
            assert.ok(to.width <= MAX_WIDTH && to.width <= Math.max(1, Math.round(from.width)) && to.height >= 1, 'never larger than it is');
        }
    }
});

test('a picture starts whole across its narrow side, its middle in the frame', () => {
    assert.deepEqual(cut({ width: 1600, height: 900 }, START), { from: { x: 0, y: 0, width: 1600, height: 900 }, to: { width: 1600, height: 900 } });
    const tall = cut({ width: 900, height: 1200 }, START);
    assert.deepEqual(tall.to, { width: 900, height: 506 });
    assert.ok(near(tall.from.x, 0) && near(tall.from.y, (1200 - 506.25) / 2));
    const wide = cut({ width: 6000, height: 1125 }, START);
    assert.deepEqual(wide.to, { width: 2000, height: 1125 });
});

test('a drag follows the hand: down shows more of the top, and stops at the edge', () => {
    const size = { width: 900, height: 1200 };
    const by = moved(size, START, { x: 0, y: 0.1 });
    assert.ok(near(placed(size, by).top - placed(size, START).top, 10), 'a tenth of the frame is a tenth of the frame');
    const top = moved(size, START, { x: 0, y: 5 });
    assert.ok(near(cut(size, top).from.y, 0));
    assert.ok(moved(size, top, { x: 0, y: -0.1 }).y > top.y, 'and comes back at once');
    assert.equal(moved(size, START, { x: 0.5, y: 0 }).x, 0.5, 'there is nowhere to go sideways');
});

test('a zoom keeps what is under the pointer there', () => {
    const size = { width: 1600, height: 900 };
    const at = { x: 0.25, y: 0.75 };
    const under = (view) => {
        const p = placed(size, view);
        return [(at.x * 100 - p.left) / p.width, (at.y * 100 - p.top) / p.height];
    };
    const before = under(START);
    const after = under(zoomed(size, START, 2, at));
    assert.ok(near(before[0], after[0]) && near(before[1], after[1]), `${before} ${after}`);
    assert.deepEqual(held(size, zoomed(size, zoomed(size, START, 2, at), 1)), START, 'and zoomed out it is whole again');
});

test('a press brings what was pressed to the middle', () => {
    const size = { width: 900, height: 1200 };
    const view = centred(size, START, { x: 0.5, y: 0.8 });
    assert.ok(near(placed(size, START).top - placed(size, view).top, 30));
});

test('where the frame is along the picture is said from edge to edge, and as the middle where there is nowhere to go', () => {
    const size = { width: 900, height: 1200 };
    assert.deepEqual(along(size, START), { x: 50, y: 50 });
    assert.deepEqual(along(size, moved(size, START, { x: 0, y: 9 })), { x: 50, y: 0 });
    assert.deepEqual(along(size, moved(size, START, { x: 0, y: -9 })), { x: 50, y: 100 });
    assert.deepEqual(along(size, moved(size, zoomed(size, START, 2), { x: -9, y: 9 })), { x: 100, y: 0 });
});

test('a picture with one see-through pixel is not opaque', () => {
    assert.ok(opaque(new Uint8ClampedArray([1, 2, 3, 255, 0, 0, 0, 255])));
    assert.ok(!opaque(new Uint8ClampedArray([1, 2, 3, 255, 0, 0, 0, 254])));
});

test('a kind that may be see-through is drawn as WebP, the rest as JPEG, and the name says which it became', () => {
    assert.deepEqual(['image/png', 'image/gif', 'image/webp', 'image/jpeg', 'image/heic', ''].map(drawnAs), ['image/webp', 'image/webp', 'image/webp', 'image/jpeg', 'image/jpeg', 'image/jpeg']);
    assert.equal(renamed('My cover.v2.png', 'image/webp'), 'My cover.v2.webp');
    assert.equal(renamed('photo.heic', 'image/jpeg'), 'photo.jpg');
    // Safari can't write WebP and answers PNG.
    assert.equal(renamed('logo.webp', 'image/png'), 'logo.png');
    assert.equal(renamed('.png', 'image/webp'), 'cover.webp');
});

console.log(`${passed} passed`);
