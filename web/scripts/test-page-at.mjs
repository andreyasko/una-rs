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
const { resolveAt } = await import(new URL('../src/app/page-at.ts', import.meta.url).href);

// A list's words, its category and its order go to the page; what the app reads itself and what only analytics do, not.
assert.equal(resolveAt('/discussions', '?category=2&q=kayak&pane=/posts/1&v=3&utm_source=x&ref=y'), '/discussions?category=2&q=kayak');
// Every list's words are its page's, the groups' too.
assert.equal(resolveAt('/groups', '?q=run&show=mine'), '/groups?q=run&show=mine');
console.log('page address tests passed');
