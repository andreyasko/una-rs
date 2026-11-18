// Packs una-rs-client as it would be published, without publishing it and
// without writing outside dist/ and a temporary directory:
//
// 1. builds dist/;
// 2. copies the package to a temporary directory with the manifest it would
//    be published with: `private` lifted (it stays in package.json until the
//    package has a registry and a name there) and `publishConfig`'s `main`,
//    `types` and `exports` in place of the workspace's src/ entry points, as
//    pnpm and Yarn 2+ do when they publish;
// 3. runs `npm pack` there and fails if the tarball holds anything but the
//    manifest, the README, dist/ and src/;
// 4. installs the tarball into a scratch consumer, imports it with Node and
//    type-checks a use of it with `moduleResolution: nodenext`, the strictest
//    way a consumer reads it.
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { build } from './build.mjs';
import { readManifest, root, run, Stop } from './generated.mjs';

/** The fields of `publishConfig` that replace the manifest's when published. */
const PUBLISHED_FIELDS = ['main', 'types', 'exports'];

const ALLOWED = (path) => path === 'package.json' || path === 'README.md' || /^(dist|src)\//.test(path);
const REQUIRED = ['dist/index.js', 'dist/index.d.ts', 'dist/package.json', 'src/index.ts'];

function exec(command, args, cwd) {
    const result = spawnSync(command, args, { cwd, encoding: 'utf8' });
    if (result.status !== 0) {
        throw new Stop(`${command} ${args.join(' ')} failed in ${cwd}:\n${result.stdout}${result.stderr}`);
    }
    return result.stdout;
}

/** The manifest as it would be published. */
function publishedManifest() {
    const { private: _private, publishConfig = {}, ...manifest } = readManifest();
    const rest = { ...publishConfig };
    for (const field of PUBLISHED_FIELDS) {
        if (field in rest) {
            manifest[field] = rest[field];
            delete rest[field];
        }
    }
    if (Object.keys(rest).length > 0) manifest.publishConfig = rest;
    return manifest;
}

const CONSUMER = `import { API_PREFIX, BLOCK_ENDPOINTS, PAGED_BLOCKS, unaRsClient } from 'una-rs-client';
import type { BlockKind, Open, Schema, TypedBlock, UnaRsClient } from 'una-rs-client';

const api: UnaRsClient = unaRsClient('https://una.invalid');
const kind: BlockKind = PAGED_BLOCKS[0] ?? 'layout.text';
const block: TypedBlock<'layout.text'> | null = null;
const visibility: Open<Schema<'Visibility'>> = 'public';
export const used = [api, kind, block, visibility, API_PREFIX, BLOCK_ENDPOINTS];
`;

const SMOKE = `import * as client from 'una-rs-client';
if (typeof client.unaRsClient !== 'function') throw new Error('unaRsClient is not a function');
if (client.API_PREFIX !== '/api/v1') throw new Error('API_PREFIX is ' + client.API_PREFIX);
if (Object.keys(client.BLOCK_ENDPOINTS).length === 0) throw new Error('BLOCK_ENDPOINTS is empty');
if (typeof client.unaRsClient('https://una.invalid').GET !== 'function') throw new Error('no GET');
const counted = client.formatMessage('{n, plural, one {# item} other {# items}} for {who}', { n: 1, who: 'Ana' }, 'en');
if (counted !== '1 item for Ana') throw new Error('formatMessage gave ' + counted);
`;

run(async () => {
    build();
    const tmp = mkdtempSync(join(tmpdir(), 'una-rs-client-'));
    try {
        const stage = join(tmp, 'package');
        cpSync(root, stage, {
            recursive: true,
            filter: (src) => !relative(root, src).split(/[\\/]/).includes('node_modules'),
        });
        const manifest = publishedManifest();
        writeFileSync(join(stage, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);

        const [packed] = JSON.parse(exec('npm', ['pack', '--json', '--ignore-scripts', '--pack-destination', tmp], stage));
        const paths = packed.files.map((f) => f.path).sort();
        const unexpected = paths.filter((p) => !ALLOWED(p));
        const missing = REQUIRED.filter((p) => !paths.includes(p));
        if (unexpected.length > 0 || missing.length > 0) {
            throw new Stop(
                `the tarball isn't what a consumer needs:` +
                    (unexpected.length ? `\n  unexpected: ${unexpected.join(', ')}` : '') +
                    (missing.length ? `\n  missing: ${missing.join(', ')}` : ''),
            );
        }

        // A consumer with the tarball installed and openapi-fetch beside it.
        const consumer = join(tmp, 'consumer');
        const installed = join(consumer, 'node_modules', 'una-rs-client');
        mkdirSync(installed, { recursive: true });
        exec('tar', ['-xzf', join(tmp, packed.filename), '-C', installed, '--strip-components=1'], tmp);
        const require = createRequire(join(root, 'package.json'));
        symlinkSync(dirname(require.resolve('openapi-fetch/package.json')), join(consumer, 'node_modules', 'openapi-fetch'), 'dir');
        writeFileSync(join(consumer, 'package.json'), '{ "private": true, "type": "module" }\n');
        writeFileSync(join(consumer, 'smoke.mjs'), SMOKE);
        writeFileSync(join(consumer, 'index.ts'), CONSUMER);
        writeFileSync(
            join(consumer, 'tsconfig.json'),
            JSON.stringify({
                compilerOptions: {
                    target: 'ES2022',
                    lib: ['ES2022', 'DOM'],
                    module: 'nodenext',
                    moduleResolution: 'nodenext',
                    strict: true,
                    noEmit: true,
                    types: [],
                },
                files: ['index.ts'],
            }),
        );
        exec(process.execPath, ['smoke.mjs'], consumer);
        exec(process.execPath, [require.resolve('typescript/bin/tsc'), '-p', 'tsconfig.json'], consumer);

        const kB = (n) => `${(n / 1024).toFixed(1)} kB`;
        for (const f of packed.files.sort((a, b) => a.path.localeCompare(b.path))) {
            console.log(`  ${f.path.padEnd(24)} ${kB(f.size).padStart(10)}`);
        }
        console.log(
            `una-rs-client: ${packed.id} would publish ${packed.entryCount} files, ${kB(packed.size)} packed ` +
                `(${kB(packed.unpackedSize)} unpacked); a nodenext consumer imports and type-checks it. Nothing was published.`,
        );
    } finally {
        rmSync(tmp, { recursive: true, force: true });
    }
});
