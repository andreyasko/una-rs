// The address a page is asked for (src/app/page-at.ts), in Node.
//
//   node --no-warnings scripts/test-page-at.mjs
import assert from 'node:assert/strict';
import { registerHooks, stripTypeScriptTypes } from 'node:module';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

registerHooks({
    load: (url, context, next) => (url.endsWith('.ts') ? { format: 'module', source: stripTypeScriptTypes(readFileSync(fileURLToPath(url), 'utf8')), shortCircuit: true } : next(url, context)),
});
const { resolveAt, sameButWords } = await import(new URL('../src/app/page-at.ts', import.meta.url).href);

// A list's words, its category and its order go to the page; what the app reads itself and what only analytics do, not.
assert.equal(resolveAt('/discussions', '?category=2&q=kayak&pane=/posts/1&v=3&utm_source=x&ref=y'), '/discussions?category=2&q=kayak');
// The groups list's box asks its own endpoint.
for (const path of ['/groups', '/groups/featured']) assert.equal(resolveAt(path, '?q=run&show=mine'), `${path}?show=mine`);
assert.equal(resolveAt('/groupsome', '?q=run'), '/groupsome?q=run');
// The same page but for its words, in any of their places.
assert.ok(sameButWords('/communities', '/communities?q=run'));
assert.ok(sameButWords('/communities?a=1&q=run', '/communities?q=walk&a=1'));
assert.ok(!sameButWords('/communities?a=1', '/communities?a=2'));
assert.ok(!sameButWords('/communities', '/posts'));
console.log('page address tests passed');
