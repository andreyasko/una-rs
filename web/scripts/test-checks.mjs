// Shows that scripts/check-build.mjs fails when it should:
//
// - over the fixtures in scripts/fixtures/: a clean build passes; a build
//   whose first load has a Studio module, or UI SDK, fails; one where a lazy
//   member chunk has a Studio module, or imports a chunk of Studio's, fails;
//   an index.html with an inline style fails; sources where a page imports
//   @ui-sdk fail; sources with a raw button, a nameless icon button, a raw
//   field, a trigger without `button` and a stylesheet rounding a button
//   fail, and the same drawn by the primitives pass;
// - over real builds of this app (in memory, through Vite's API): as it is,
//   which passes; with `import './studio/studio'` in its entry; and with a
//   Studio module imported by the member home, a lazy page, which only the
//   chunk-graph check sees; and with Studio's palette commands imported
//   lazily by the member home rather than the palette. All must fail.
//
//   node scripts/test-checks.mjs

import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const check = here('./check-build.mjs');
const fixtures = here('./fixtures/');

function run(args) {
    try {
        const out = execFileSync(process.execPath, [check, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
        return { code: 0, out };
    } catch (e) {
        return { code: e.status, out: String(e.stderr) + String(e.stdout) };
    }
}

let failed = 0;
function expect(name, result, code, pattern) {
    const ok = result.code === code && (!pattern || pattern.test(result.out));
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}: exit ${result.code}${ok ? '' : `, wanted ${code}\n${result.out}`}`);
}

expect('a clean build passes', run([join(fixtures, 'clean'), '--src', join(fixtures, 'src')]), 0);
expect('a Studio module in the first load fails', run([join(fixtures, 'studio-leak'), '--src', join(fixtures, 'src')]), 1, /Studio modules in the first load.*src\/studio\/studio\.tsx/);
expect('UI SDK in the first load fails', run([join(fixtures, 'sdk-leak'), '--src', join(fixtures, 'src')]), 1, /UI SDK in the first load/);
expect('a lazy member page importing a chunk of Studio\'s fails', run([join(fixtures, 'studio-lazy-leak'), '--src', join(fixtures, 'src')]), 1, /Studio modules members can load.*src\/studio\/areas\.ts \(in assets\/areas-Ij90\.js\)/);
expect('a Studio module inside a lazy member chunk fails', run([join(fixtures, 'studio-in-member-chunk'), '--src', join(fixtures, 'src')]), 1, /Studio modules members can load.*src\/studio\/accounts\.tsx \(in assets\/member-home-Cd34\.js\)/);
expect('an inline <style> and a style= attribute in index.html fail', run([join(fixtures, 'style-leak'), '--src', join(fixtures, 'src')]), 1, /1 <style> element[\s\S]*1 style= attribute/);
expect('a page importing @ui-sdk fails', run([join(fixtures, 'clean'), '--src', join(fixtures, 'src-leak')]), 1, /pages\/home\.ts imports @ui-sdk\/solid\/menu: only src\/ui\/ may/);
expect('controls drawn outside the primitives fail', run([join(fixtures, 'clean'), '--src', join(fixtures, 'src-controls')]), 1, /home\.tsx:3: <button> without the button class[\s\S]*home\.tsx:4: an icon button without a name[\s\S]*home\.tsx:7: <input> without the ui-input class[\s\S]*home\.tsx:8: a trigger without the button class[\s\S]*home\.css:1: \.toolbar \.button sets border-radius, padding[\s\S]*home\.css:2: \.menu-row > svg sets inline-size: 18px, block-size: 18px[\s\S]*home\.css:3: \.profile-avatar sets width: 32px[\s\S]*glyph\.tsx:1: draws icons itself/);
expect('controls drawn by the primitives, and a stated exception, pass', run([join(fixtures, 'clean'), '--src', join(fixtures, 'src-controls-ok')]), 0);

// Real builds: as it is, with a static import of Studio in the entry, and with a Studio module in a lazy member page.
const { build } = await import('vite');
const root = here('../');
async function buildWith(file, extra) {
    const outDir = mkdtempSync(join(tmpdir(), 'una-web-check-'));
    await build({
        root,
        logLevel: 'silent',
        build: { outDir, emptyOutDir: true },
        plugins: [
            {
                name: 'inject-studio-import',
                enforce: 'pre',
                transform(code, id) {
                    if (extra && id.endsWith(file)) return `${extra}\n${code}`;
                },
            },
        ],
    });
    return outDir;
}
for (const [name, file, extra, pattern] of [
    ['the app as it is passes', null, null, null],
    ["the app with `import './studio/studio'` in its entry fails", '/src/main.tsx', "import './studio/studio';", /Studio modules in the first load.*src\/studio\/studio\.tsx/],
    [
        "the app with Studio's areas imported by the member home, a lazy page, fails",
        '/src/pages/member-home.tsx',
        // Used, so the bundler keeps it.
        "import { AREAS as __areas } from '../studio/areas'; (globalThis as { __areas?: unknown }).__areas = __areas;",
        /Studio modules members can load.*src\/studio\/areas\.ts/,
    ],
    [
        // The palette's lazy import of Studio's commands is a gate only from the palette.
        "the app with Studio's commands imported lazily by the member home fails",
        '/src/pages/member-home.tsx',
        "(globalThis as { __commands?: unknown }).__commands = () => import('../studio/commands');",
        /Studio modules members can load.*src\/studio\/commands\.ts/,
    ],
]) {
    const outDir = await buildWith(file, extra);
    try {
        expect(name, run([outDir]), pattern ? 1 : 0, pattern);
    } finally {
        rmSync(outDir, { recursive: true, force: true });
    }
}

if (failed > 0) {
    console.error(`${failed} check(s) of the checks failed`);
    process.exit(1);
}
