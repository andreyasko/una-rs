// Shows that scripts/check-build.mjs fails when it should:
//
// - over the fixtures in scripts/fixtures/: a clean build passes; a build
//   whose first load has a Studio module, or UI SDK, fails; sources where a
//   page imports @ui-sdk fail;
// - over a real build of this app whose entry imports Studio statically
//   (src/main.tsx with `import './studio/studio'` added, in memory, through
//   Vite's API), which must fail, while the same build without that line
//   passes.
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
expect('a page importing @ui-sdk fails', run([join(fixtures, 'clean'), '--src', join(fixtures, 'src-leak')]), 1, /pages\/home\.ts imports @ui-sdk\/solid\/menu: only src\/ui\/ may/);

// A real build, with and without a static import of Studio in the entry.
const { build } = await import('vite');
const root = here('../');
async function buildWith(extra) {
    const outDir = mkdtempSync(join(tmpdir(), 'una-web-check-'));
    await build({
        root,
        logLevel: 'silent',
        build: { outDir, emptyOutDir: true },
        plugins: [
            {
                name: 'entry-imports-studio',
                enforce: 'pre',
                transform(code, id) {
                    if (extra && id.endsWith('/src/main.tsx')) return `${extra}\n${code}`;
                },
            },
        ],
    });
    return outDir;
}
for (const [name, extra, code] of [
    ['the app as it is passes', null, 0],
    ["the app with `import './studio/studio'` in its entry fails", "import './studio/studio';", 1],
]) {
    const outDir = await buildWith(extra);
    try {
        expect(name, run([outDir]), code, code ? /Studio modules in the first load.*src\/studio\/studio\.tsx/ : null);
    } finally {
        rmSync(outDir, { recursive: true, force: true });
    }
}

if (failed > 0) {
    console.error(`${failed} check(s) of the checks failed`);
    process.exit(1);
}
