// Compiles src/ to dist/ for consumers outside this workspace: ES modules
// with declarations and maps back to src/. Workspace apps don't need it; they
// read src/ (the manifest's `main`), and pack.mjs points a published copy at
// dist/.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { root, run, Stop } from './generated.mjs';

const dist = join(root, 'dist');

// `from './blocks'` → `from './blocks.js'`: Node's ESM loader and TypeScript's
// node16/nodenext resolution want the extension, and src/ leaves it out for
// the bundlers that read it in the workspace.
const RELATIVE = /(\bfrom\s*|\bimport\s*\(?\s*)(['"])(\.\.?\/[^'"\n]*)\2/g;

function addExtensions(file) {
    const dir = dirname(file);
    const declaration = file.endsWith('.d.ts');
    const text = readFileSync(file, 'utf8');
    const out = text.replace(RELATIVE, (match, lead, quote, spec) => {
        if (/\.(c|m)?js$|\.json$/.test(spec)) return match;
        const ext = declaration ? '.d.ts' : '.js';
        if (existsSync(join(dir, spec + ext))) return `${lead}${quote}${spec}.js${quote}`;
        if (existsSync(join(dir, spec, `index${ext}`))) return `${lead}${quote}${spec}/index.js${quote}`;
        return match;
    });
    if (out !== text) writeFileSync(file, out);
}

export function build() {
    rmSync(dist, { recursive: true, force: true });
    const tsc = createRequire(import.meta.url).resolve('typescript/bin/tsc');
    const result = spawnSync(process.execPath, [tsc, '-p', join(root, 'tsconfig.json')], { stdio: 'inherit' });
    if (result.status !== 0) throw new Stop('tsc failed');

    const files = readdirSync(dist, { recursive: true }).map((f) => join(dist, f));
    for (const file of files) if (file.endsWith('.js') || file.endsWith('.d.ts')) addExtensions(file);
    // dist/ holds ES modules; the package root stays untyped (CommonJS by
    // default) so nothing changes for the workspace bundlers that read src/.
    writeFileSync(join(dist, 'package.json'), '{\n  "type": "module"\n}\n');
}

if (process.argv[1] === import.meta.filename) {
    run(async () => {
        build();
        console.log('una-rs-client: built dist/');
    });
}
