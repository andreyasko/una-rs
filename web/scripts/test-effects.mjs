// The orb's geometry (src/ui/orb-frames.ts): every state, at every size, over a stretch of time, gives
// dots that are finite, inside the canvas, of a visible size and opacity, and painted far to near, with
// threads only between dots of the frame, each once; and it moves, so a frame later isn't the same picture.
//
//   node --experimental-transform-types --no-warnings scripts/test-effects.mjs

import assert from 'node:assert/strict';

const { frame, links } = await import('../src/ui/orb-frames.ts');

let passed = 0;
function test(name, run) {
    run();
    passed++;
    console.log(`PASS  ${name}`);
}

for (const state of ['working', 'composing']) {
    for (const size of [16, 20, 32]) {
        test(`${state} at ${size} px stays finite, visible and inside the canvas`, () => {
            for (let t = 0; t < 120; t += 0.37) {
                const dots = frame(state, size, t);
                assert.ok(dots.length >= 20, `${dots.length} dots at t=${t}`);
                let z = -Infinity;
                for (const d of dots) {
                    for (const k of ['x', 'y', 'z', 'r', 'a']) assert.ok(Number.isFinite(d[k]), `${k} at t=${t}`);
                    assert.ok(d.x - d.r >= 0 && d.x + d.r <= size && d.y - d.r >= 0 && d.y + d.r <= size, `(${d.x}, ${d.y}) r ${d.r} outside ${size} at t=${t}`);
                    assert.ok(d.r > 0.2 && d.a > 0 && d.a <= 1, `r ${d.r} a ${d.a}`);
                    assert.ok(d.z >= z, 'painted far to near');
                    z = d.z;
                }
                const seen = new Set();
                for (const l of links(state, size, dots)) {
                    assert.ok(l.i !== l.j && dots[l.i] && dots[l.j], `link ${l.i}-${l.j}`);
                    assert.ok(l.a >= 0 && l.a <= 1, `link a ${l.a}`);
                    const key = `${Math.min(l.i, l.j)}-${Math.max(l.i, l.j)}`;
                    assert.ok(!seen.has(key), `link ${key} twice`);
                    seen.add(key);
                }
            }
        });
    }
    test(`${state} moves`, () => {
        const a = frame(state, 20, 1);
        const b = frame(state, 20, 1.1);
        assert.ok(a.some((d, i) => Math.abs(d.x - b[i].x) + Math.abs(d.y - b[i].y) > 0.05));
    });
}

console.log(`\n${passed} passed`);
