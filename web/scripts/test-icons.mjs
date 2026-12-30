// The app's two sets of icons (scripts/icons.mjs): the navigation's own, which every first visit downloads, and the rest,
// which comes with what draws them:
//
// - every icon the seeded menus the navigation may show name in a migration, now or before one changed it, and every one
//   nav.tsx names itself, is in the navigation's own, so none of them is ever drawn late;
// - only the navigation takes `Icon` with its own set alone: anything else takes it with the whole set, from
//   frame/icon.tsx, and what opens over the page with the navigation's rows brings the whole set too;
// - the two together are the icons una-rs draws on the pages it renders (crates/una-web/src/public/icons.json).
//
//   node scripts/test-icons.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const { ALIASES, ICONS } = await import('../src/frame/icons.gen.ts');
const { MORE_ICONS } = await import('../src/frame/icons-more.gen.ts');
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const server = JSON.parse(read('../../crates/una-web/src/public/icons.json'));

/** The menus the navigation shows by default (una-layout's `NavigationSettings`), and the phone bar's before `application`. */
const MENUS = 'main|application|visitor|tabbar';
const known = (name) => name in server.icons || name in server.aliases;

test('the seeded menus of the navigation draw from its own set', () => {
    // A row of one of the menus, `(1, 'main', 0, 'Home', …)`; or `SELECT v.id, 'visitor', …` with its rows below it, or
    // `SELECT v.id, v.menu, …` with one of the menus among them.
    const row = new RegExp(`\\(\\s*\\d+\\s*,\\s*'(?:${MENUS})'(?:[^()']|'[^']*')*\\)`, 'g');
    const whole = new RegExp(`SELECT\\s+v\\.id\\s*,\\s*(?:'(?:${MENUS})'|v\\.menu\\b[^]*'(?:${MENUS})')`);
    const names = new Set();
    for (const file of readdirSync(new URL('../../migrations/', import.meta.url)).filter((f) => f.endsWith('.sql'))) {
        const sql = read(`../../migrations/${file}`).replace(/^\s*--.*$/gm, '');
        for (const statement of sql.split(/;\s*$/m).filter((s) => /\bmenu_items\b/.test(s))) {
            for (const text of whole.test(statement) ? [statement] : statement.match(row) ?? []) {
                for (const [, word] of text.matchAll(/'([a-z0-9-]+)'/g)) if (known(word)) names.add(word);
            }
        }
    }
    // What the pattern must find, or it reads nothing any more.
    for (const name of ['home', 'house', 'compass', 'camera', 'images', 'message-circle', 'bell', 'info', 'rss']) assert.ok(names.has(name), `the migrations' rows aren't read: no ${name}`);
    assert.deepEqual([...names].filter((n) => !((ALIASES[n] ?? n) in ICONS)), [], "add them to NAVIGATION in scripts/icons.mjs, and run it");
});

test('what nav.tsx draws itself is in its own set', () => {
    const source = read('../src/frame/nav.tsx');
    const names = [...source.matchAll(/<Icon name="([^"]+)"|\bicon: '([^']+)'/g)].map((m) => m[1] ?? m[2]);
    assert.ok(names.includes('ellipsis') && names.includes('wrench'), names.join());
    assert.deepEqual(names.filter((n) => !(n in ICONS)), []);
});

test('only the navigation draws with its own set alone', () => {
    const files = readdirSync(new URL('../src/', import.meta.url), { recursive: true }).filter((f) => /\.tsx?$/.test(f));
    const from = files.filter((f) => /(?:from\s+|import\(?\s*)['"][./]*(?:frame\/)?nav-icon['"]/.test(read(`../src/${f}`)));
    assert.deepEqual(from.sort(), ['frame/icon.tsx', 'frame/nav.tsx']);
    for (const f of files.filter((f) => /import \{[^}]*\bItem\b[^}]*\} from '[./]*nav'/.test(read(`../src/${f}`)))) assert.match(read(`../src/${f}`), /import '\.\/icon';/, `${f} draws the navigation's rows without the whole set`);
});

test('the two sets are the icons una-rs draws', () => {
    assert.deepEqual(Object.keys(ICONS).filter((n) => n in MORE_ICONS), []);
    assert.deepEqual({ ...ICONS, ...MORE_ICONS }, server.icons);
    assert.deepEqual(ALIASES, server.aliases);
});
