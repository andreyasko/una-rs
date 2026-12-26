// The app's message renderer (src/app/message.ts) over the cases the server
// and una-rs-client both pass (neo/packages/una-rs-client/test/message-cases.json,
// read by path), and its first-load part (src/app/message-simple.ts), which
// must answer every case it takes as the whole renderer does, and leave
// every plural to it. Node runs the TypeScript files as they are (type
// stripping). And every catalog key the sources name is in a catalog: a
// missing one is shown, and read out, as the key itself.
//
//   node scripts/test-message.mjs

import { existsSync, readdirSync, readFileSync } from 'node:fs';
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

// The keys the sources name: what `t()` is given as written, and every other `web.` name, which may also be the start
// of the keys put together from it (`words('web.lists.period', …)`).
const root = fileURLToPath(new URL('../../', import.meta.url));
const words = new Set();
for (const dir of ['crates', 'modules']) {
    for (const crate of readdirSync(`${root}${dir}`)) {
        const catalogs = `${root}${dir}/${crate}/i18n`;
        // One crate may hold several modules' catalogs (`photos.en.json`).
        const english = existsSync(catalogs) ? readdirSync(catalogs).filter((name) => /(^|\.)en\.json$/.test(name)) : [];
        for (const name of english) for (const key of Object.keys(JSON.parse(readFileSync(`${catalogs}/${name}`, 'utf8')))) words.add(key);
    }
}
const starts = new Set([...words].flatMap((key) => [...key.matchAll(/\./g)].map((dot) => key.slice(0, dot.index))));
let named = 0;
for (const file of readdirSync(`${root}web/src`, { recursive: true }).filter((f) => /\.tsx?$/.test(f))) {
    const source = readFileSync(`${root}web/src/${file}`, 'utf8');
    const given = [...source.matchAll(/(?<![\w.$])t\(\s*'([^']+)'/g)].map((m) => m[1]).filter((key) => !words.has(key));
    const written = [...source.matchAll(/'(web\.[a-z0-9_.]*[a-z0-9_])'/g)].map((m) => m[1]);
    named += written.length;
    for (const key of new Set([...given, ...written.filter((k) => !words.has(k) && !starts.has(k))])) {
        failed += 1;
        console.error(`FAIL web/src/${file} names ${key}, which no catalog has`);
    }
}
console.log(`${named} catalog keys named in the sources`);
if (failed > 0) process.exit(1);
