// The app's message renderer (src/app/message.ts) over the cases the server
// and una-rs-client both pass (neo/packages/una-rs-client/test/message-cases.json,
// read by path), and its first-load part (src/app/message-simple.ts), which
// must answer every case it takes as the whole renderer does, and leave
// every plural to it. Node runs the TypeScript files as they are (type
// stripping).
//
//   node scripts/test-message.mjs

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const { formatMessage } = await import('../src/app/message.ts');
const { formatSimple } = await import('../src/app/message-simple.ts');
const cases = JSON.parse(
    readFileSync(fileURLToPath(new URL('../../neo/packages/una-rs-client/test/message-cases.json', import.meta.url)), 'utf8'),
);

let failed = 0;
let simple = 0;
for (const c of cases.render) {
    const got = formatMessage(c.message, c.args, c.language ?? undefined);
    if (got !== c.text) {
        failed += 1;
        console.error(`FAIL ${JSON.stringify(c.message)} ${JSON.stringify(c.args)} in ${c.language}: got ${JSON.stringify(got)}, want ${JSON.stringify(c.text)}`);
    }
    const quick = formatSimple(c.message, c.args);
    if (quick === null) continue;
    simple += 1;
    if (quick !== c.text) {
        failed += 1;
        console.error(`FAIL (first-load part) ${JSON.stringify(c.message)} ${JSON.stringify(c.args)}: got ${JSON.stringify(quick)}, want ${JSON.stringify(c.text)}`);
    }
}
// More messages without plurals, against the whole renderer.
for (const [message, args] of [['Hello {name}', { name: 'Ada' }], ['a {{b} c', {}], ['{missing} stays', {}], ['unclosed {x', { x: 1 }], ['{a}{b}', { a: 1, b: 2 }], ['} alone, {n}', { n: 0 }], ['{a b}', { 'a b': 'x' }], ['{{{n}', { n: 3 }]]) {
    simple += 1;
    if (formatSimple(message, args) !== formatMessage(message, args, 'en')) {
        failed += 1;
        console.error(`FAIL (first-load part) ${JSON.stringify(message)}: got ${JSON.stringify(formatSimple(message, args))}, the renderer ${JSON.stringify(formatMessage(message, args, 'en'))}`);
    }
}
// Every plural is the whole renderer's.
for (const message of ['{count, plural, one {# item} other {# items}}', 'You have { n ,plural, other {#}}', '{{ {count, plural, other {x}}']) {
    if (formatSimple(message, { count: 1, n: 1 }) !== null) {
        failed += 1;
        console.error(`FAIL the first-load part took a plural: ${JSON.stringify(message)}`);
    }
}
console.log(`${cases.render.length - failed} of ${cases.render.length} render cases pass; the first-load part answers ${simple} of them and of its own cases as the renderer does`);
if (failed > 0) process.exit(1);
