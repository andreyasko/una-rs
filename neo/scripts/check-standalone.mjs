#!/usr/bin/env node
// Proves that NEO stands alone as a repository root, as a mirror of neo/ (or a
// client's fork of one) would hold it, using what is committed:
//
//   node scripts/check-standalone.mjs           # from neo/ in the una-rs repository
//   node scripts/check-standalone.mjs --keep    # leave the exports for a look
//   node scripts/check-standalone.mjs --overlay packages/app/x.ts,scripts/y.js
//
// 1. `git subtree split --prefix=neo` of HEAD into a throwaway local branch
//    (never pushed), whose tree must be HEAD's neo/ tree exactly.
// 2. Exports that branch to a temporary directory outside the repository (the
//    standalone root), and HEAD's whole tree next to it (the monorepo, for
//    comparison). Each export is a fresh git repository of its files, so `git
//    status` says what a command left behind.
// 3. Static checks of the standalone root: no code or configuration reaches a
//    path of the una-rs repository outside neo/ (docs that do are listed as
//    warnings), and every Dockerfile copies only from its own build context,
//    which a .dockerignore keeps free of node_modules, builds and .env files.
// 4. Runs in both exports: `yarn install --frozen-lockfile`, that the install
//    left the committed files as they were, the node:test files, `yarn
//    typecheck`, Studio's and the client's typecheck, the client's pack-check,
//    and `check-generated`. In the standalone root `check-generated` must stop
//    with a plain message (there is no ../../../openapi.json there), and pass
//    with UNA_RS_OPENAPI pointing at HEAD's openapi.json.
//
// It fails when a step that must pass fails, or when a step gives the
// standalone root a different result from the monorepo. A step that fails the
// same way in both is reported, not failed: that is NEO's state, not a
// standalone problem.
//
// --overlay copies the named files (paths under neo/, comma-separated) from the
// working tree over both exports, to check a fix before committing it; the
// result then describes HEAD plus those files, and says so.
//
// Afterwards it deletes the branch, git subtree's cache of this run and the
// temporary directory (unless --keep)
// and checks that the repository's branches and remotes are what they were.
// Nothing is pushed, and nothing in the working tree is written.

import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, posix, relative } from 'node:path';

const neoRoot = join(import.meta.dirname, '..');
const args = process.argv.slice(2);
const keep = args.includes('--keep');
const overlayArg = args.find((a) => a.startsWith('--overlay'));
const overlayValue = overlayArg?.includes('=') ? overlayArg.split('=')[1] : overlayArg ? args[args.indexOf(overlayArg) + 1] : '';
const overlay = (overlayValue ?? '').split(',').map((p) => p.trim()).filter(Boolean);

/** The first lines of a long output, for a failure. */
const tail = (text, lines = 40) => text.trim().split('\n').slice(-lines).join('\n');

function sh(command, argv, { cwd = neoRoot, env, input, allowFail = false } = {}) {
    const result = spawnSync(command, argv, {
        cwd,
        env: env ?? process.env,
        input,
        encoding: 'utf8',
        maxBuffer: 512 * 1024 * 1024,
    });
    const out = `${result.stdout ?? ''}${result.stderr ?? ''}`;
    if (result.error) throw new Error(`${command} ${argv.join(' ')}: ${result.error.message}`);
    if (result.status !== 0 && !allowFail) {
        throw new Error(`${command} ${argv.join(' ')} failed (exit ${result.status}) in ${cwd}:\n${tail(out)}`);
    }
    return { status: result.status, out, stdout: result.stdout ?? '' };
}
const git = (argv, opts) => sh('git', argv, opts).stdout.trim();

// ---- where we are

const repo = git(['rev-parse', '--show-toplevel']);
const prefix = git(['rev-parse', '--show-prefix']).replace(/\/$/, '');
if (prefix === '') {
    console.error('check-standalone: this NEO is already a repository root; run it from neo/ in the una-rs repository.');
    process.exit(2);
}
const head = git(['rev-parse', 'HEAD'], { cwd: repo });
const refsBefore = git(['for-each-ref', '--format=%(refname) %(objectname)', 'refs/heads'], { cwd: repo });
const remotesBefore = git(['remote', '-v'], { cwd: repo });
const dirty = git(['status', '--porcelain', '--', prefix], { cwd: repo }).split('\n').filter(Boolean);

for (const path of overlay) {
    if (path.startsWith('/') || path.split('/').includes('..') || !existsSync(join(neoRoot, path))) {
        console.error(`check-standalone: --overlay ${path} isn't a file under ${prefix}/`);
        process.exit(2);
    }
}

console.log(`check-standalone: ${prefix}/ of ${head.slice(0, 12)} in ${repo}`);
if (dirty.length > 0) {
    console.log(`  ${dirty.length} uncommitted change(s) under ${prefix}/ are not checked: this checks HEAD${overlay.length ? ' plus --overlay' : ''}.`);
}
if (overlay.length > 0) console.log(`  overlay from the working tree: ${overlay.join(', ')}`);

// git subtree keeps its cache in .git/subtree-cache/<its pid> and leaves it there.
const subtreeCache = join(git(['rev-parse', '--absolute-git-dir'], { cwd: repo }), 'subtree-cache');
const cacheEntries = () => (existsSync(subtreeCache) ? readdirSync(subtreeCache) : []);
const cacheBefore = new Set(cacheEntries());

const branch = `neo-standalone-check-${process.pid}-${Date.now()}`;
let createdBranch = false;
let tmp;
const failures = [];
const warnings = [];
const notes = [];

function cleanup() {
    if (createdBranch) {
        sh('git', ['branch', '-q', '-D', branch], { cwd: repo, allowFail: true });
        createdBranch = false;
    }
    for (const entry of cacheEntries()) {
        if (!cacheBefore.has(entry)) rmSync(join(subtreeCache, entry), { recursive: true, force: true });
    }
    if (cacheBefore.size === 0 && existsSync(subtreeCache) && cacheEntries().length === 0) rmSync(subtreeCache, { recursive: true });
    if (tmp && !keep) {
        rmSync(tmp, { recursive: true, force: true });
    }
}
for (const signal of ['SIGINT', 'SIGTERM']) {
    process.on(signal, () => {
        cleanup();
        process.exit(130);
    });
}

function step(name, fn) {
    const start = Date.now();
    process.stdout.write(`- ${name} ... `);
    try {
        const detail = fn();
        console.log(`ok (${((Date.now() - start) / 1000).toFixed(1)}s)${detail ? `: ${detail}` : ''}`);
        return true;
    } catch (e) {
        console.log(`FAILED (${((Date.now() - start) / 1000).toFixed(1)}s)`);
        failures.push(`${name}: ${e.message}`);
        return false;
    }
}

// ---- static checks

const TEXT_SKIP = /(^|\/)yarn\.lock$|\.(png|jpe?g|gif|webp|ico|ttf|otf|woff2?|wav|mp3|mp4|zip|gz|jar|keystore)$/i;
const CODE_PATH = /(?<![\w.\/-])((?:\.\.\/)+[\w@.\-\/]*)/g;
const DOC_PATH = /(?:\]\(|`|href=["'])((?:\.\.\/)+[^)`"'\s#]*)/g;

/** Paths of the repository outside the prefix, with their directories. */
function monorepoPaths() {
    const set = new Set();
    for (const file of git(['ls-tree', '-r', '--name-only', head], { cwd: repo }).split('\n')) {
        if (!file || file === prefix || file.startsWith(`${prefix}/`)) continue;
        const parts = file.split('/');
        for (let i = 1; i <= parts.length; i++) set.add(parts.slice(0, i).join('/'));
    }
    return set;
}

/**
 * References that only work because NEO sits in una-rs: a `../` path that,
 * taken from the file's folder (or, in code, any folder above it inside the
 * root, as `join(root, '../..')` does), leaves
 * the root and names something the una-rs repository has outside neo/; and a
 * symbolic link that leaves the root.
 */
function escapes(root, files) {
    const outside = monorepoPaths();
    const found = [];
    for (const file of files) {
        if (TEXT_SKIP.test(file)) continue;
        const full = join(root, file);
        const stat = lstatSync(full);
        if (stat.isSymbolicLink()) {
            const target = posix.normalize(posix.join(posix.dirname(file), readlinkSync(full)));
            if (target === '..' || target.startsWith('../') || target.startsWith('/')) {
                found.push({ file, line: 0, ref: readlinkSync(full), target: `${target} (a symbolic link)`, doc: false });
            }
            continue;
        }
        if (!stat.isFile() || stat.size > 4 * 1024 * 1024) continue;
        const buffer = readFileSync(full);
        if (buffer.subarray(0, 8000).includes(0)) continue;
        const text = buffer.toString('utf8');
        const doc = /\.mdx?$/i.test(file);
        const pattern = doc ? DOC_PATH : CODE_PATH;
        const lines = text.split('\n');
        lines.forEach((line, n) => {
            for (const match of line.matchAll(pattern)) {
                const ref = match[1];
                let base = posix.dirname(file);
                for (;;) {
                    const resolved = posix.normalize(posix.join(prefix, base === '.' ? '' : base, ref)).replace(/\/$/, '');
                    if (!resolved.startsWith(`${prefix}/`) && resolved !== prefix && outside.has(resolved)) {
                        found.push({ file, line: n + 1, ref, target: resolved, doc });
                        break;
                    }
                    // A doc's link is relative to the doc; code may join a path to a folder above it.
                    if (base === '.' || doc) break;
                    base = posix.dirname(base);
                }
            }
        });
    }
    return found;
}

/**
 * The monorepo default of the client's generator. It is allowed because
 * outside una-rs it stops with a message naming UNA_RS_OPENAPI, which the
 * check-generated step below proves.
 */
const ALLOWED_ESCAPES = [{ file: 'packages/una-rs-client/scripts/generated.mjs', target: 'openapi.json' }];

function dockerfiles(root, files) {
    const problems = [];
    const checked = [];
    for (const file of files.filter((f) => /(^|\/)(Dockerfile(\.[\w-]+)?|[\w-]+\.Dockerfile)$/.test(f))) {
        checked.push(file);
        const text = readFileSync(join(root, file), 'utf8').replace(/\\\n/g, ' ');
        for (const [n, line] of text.split('\n').entries()) {
            const m = line.trim().match(/^(COPY|ADD)\s+(.*)$/i);
            if (!m) continue;
            const tokens = m[2].split(/\s+/).filter(Boolean);
            if (tokens.some((t) => /^--from=/i.test(t))) continue;
            const sources = tokens.filter((t) => !t.startsWith('--')).slice(0, -1);
            for (const source of sources) {
                const normal = posix.normalize(source);
                if (source.startsWith('/') || normal === '..' || normal.startsWith('../')) {
                    problems.push(`${file}: ${m[1]} ${source} reaches outside the build context`);
                }
            }
        }
    }
    const copiesAll = checked.some((f) => /^\s*(COPY|ADD)\s+(--\S+\s+)*\.\s/im.test(readFileSync(join(root, f), 'utf8')));
    if (copiesAll) {
        const ignore = existsSync(join(root, '.dockerignore')) ? readFileSync(join(root, '.dockerignore'), 'utf8') : '';
        const rules = ignore.split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith('#'));
        for (const needed of ['**/node_modules', '**/.next', '**/.env*.local']) {
            if (!rules.includes(needed)) problems.push(`.dockerignore: a Dockerfile copies the whole context, and ${needed} isn't left out`);
        }
    }
    return { problems, checked };
}

// ---- running commands in an export

function exportEnv(extra = {}) {
    const env = { ...process.env, CI: '1', NEXT_TELEMETRY_DISABLED: '1', ...extra };
    for (const key of Object.keys(env)) {
        if (key === 'UNA_RS_OPENAPI' && !('UNA_RS_OPENAPI' in extra)) delete env[key];
        if (key.startsWith('npm_') || key === 'INIT_CWD') delete env[key];
    }
    return env;
}

/** Turns an export's path into a placeholder, so two exports' outputs compare. */
function normalize(text, root) {
    return text
        .replace(/\x1b\[[0-9;]*m/g, '')
        .split(realpathSync(root)).join('<root>')
        .split(root).join('<root>')
        .replace(/\b\d+(\.\d+)?\s?(ms|s)\b/g, '<t>');
}

/** `error TS` lines, sorted: what a typecheck found, without its order or timings. */
const tsErrors = (text) => text.split('\n').filter((l) => /error TS\d+/.test(l)).map((l) => l.trim()).sort();

function makeRepository(dir) {
    const env = { ...process.env, GIT_AUTHOR_NAME: 'check', GIT_AUTHOR_EMAIL: 'check@invalid', GIT_COMMITTER_NAME: 'check', GIT_COMMITTER_EMAIL: 'check@invalid' };
    sh('git', ['init', '-q', '-b', 'main'], { cwd: dir, env });
    // -f: the export holds exactly the tracked files, some of which match an ignore rule.
    sh('git', ['add', '-A', '-f'], { cwd: dir, env });
    sh('git', ['commit', '-q', '--no-verify', '--no-gpg-sign', '-m', 'export'], { cwd: dir, env });
}

/** What a command left in the committed files, and untracked files it left that .gitignore doesn't cover. */
function leftovers(dir) {
    return git(['status', '--porcelain', '--untracked-files=all'], { cwd: dir }).split('\n').filter(Boolean);
}

/** Every step, run in one export; returns results by step name. */
function runAll(label, root, { standalone, document }) {
    console.log(`\n${label}: ${root}`);
    const results = {};
    const run = (name, command, argv, env) => {
        const start = Date.now();
        process.stdout.write(`  ${name} ... `);
        const r = sh(command, argv, { cwd: root, env: exportEnv(env), allowFail: true });
        const out = normalize(r.out, root);
        console.log(`${r.status === 0 ? 'ok' : `exit ${r.status}`} (${((Date.now() - start) / 1000).toFixed(1)}s)`);
        results[name] = { status: r.status, out };
        return results[name];
    };

    const install = run('install', 'yarn', ['install', '--frozen-lockfile', '--non-interactive', '--prefer-offline', '--network-timeout', '600000']);
    if (install.status !== 0) return results;
    results['tree after install'] = { status: 0, out: leftovers(root).join('\n') };
    console.log(`  tree after install ... ${results['tree after install'].out ? 'changed' : 'clean'}`);

    run('tests', 'node', ['scripts/test.js']);
    run('typecheck', 'yarn', ['typecheck']);
    run('studio typecheck', 'yarn', ['workspace', 'studio', 'typecheck']);
    run('client typecheck', 'yarn', ['workspace', 'una-rs-client', 'typecheck']);
    run('client pack-check', 'yarn', ['workspace', 'una-rs-client', 'pack-check']);
    run('client check-generated', 'yarn', ['workspace', 'una-rs-client', 'check-generated']);
    if (standalone) {
        run('client check-generated (UNA_RS_OPENAPI)', 'yarn', ['workspace', 'una-rs-client', 'check-generated'], { UNA_RS_OPENAPI: document });
    }
    results['tree after checks'] = { status: 0, out: leftovers(root).join('\n') };
    console.log(`  tree after checks ... ${results['tree after checks'].out ? 'changed' : 'clean'}`);
    return results;
}

// ---- main

let split;
try {
    step('subtree split into a throwaway branch', () => {
        sh('git', ['subtree', 'split', '-q', `--prefix=${prefix}`, '-b', branch, head], { cwd: repo });
        createdBranch = true;
        split = git(['rev-parse', branch], { cwd: repo });
        const commits = git(['rev-list', '--count', branch], { cwd: repo });
        return `${split} (${commits} commits)`;
    });
    if (!split) throw new Error('no split');

    step(`split tree is ${prefix}/ of HEAD`, () => {
        const a = git(['rev-parse', `${split}^{tree}`], { cwd: repo });
        const b = git(['rev-parse', `${head}:${prefix}`], { cwd: repo });
        if (a !== b) throw new Error(`split tree ${a} differs from ${head}:${prefix} ${b}`);
        return a;
    });

    tmp = realpathSync(mkdtempSync(join(tmpdir(), 'neo-standalone-')));
    if (!relative(repo, tmp).startsWith('..')) throw new Error(`temporary directory ${tmp} is inside the repository`);
    // The standalone root's parent holds nothing, so a path that leaves the root finds nothing.
    const standalone = join(tmp, 'standalone', 'una-rs-neo');
    const monorepo = join(tmp, 'monorepo');
    const document = join(tmp, 'openapi.json');

    step('export both to a temporary directory', () => {
        for (const [ref, dir] of [[branch, standalone], [head, monorepo]]) {
            mkdirSync(dir, { recursive: true });
            const tar = join(tmp, 'export.tar');
            sh('git', ['archive', '--format=tar', '-o', tar, ref], { cwd: repo });
            sh('tar', ['-xf', tar, '-C', dir]);
            rmSync(tar);
            for (const path of overlay) {
                const target = dir === monorepo ? join(dir, prefix, path) : join(dir, path);
                mkdirSync(dirname(target), { recursive: true });
                cpSync(join(neoRoot, path), target);
            }
            makeRepository(dir);
        }
        writeFileSync(document, git(['show', `${head}:openapi.json`], { cwd: repo }) + '\n');
        return tmp;
    });

    const files = git(['ls-files'], { cwd: standalone }).split('\n').filter(Boolean);

    step('no code reaches the una-rs repository outside neo/', () => {
        const found = escapes(standalone, files);
        const allowed = (f) => ALLOWED_ESCAPES.some((a) => a.file === f.file && a.target === f.target);
        const code = found.filter((f) => !f.doc && !allowed(f));
        for (const f of found.filter((f) => f.doc)) warnings.push(`${f.file}:${f.line} links ${f.ref} (una-rs ${f.target}), which a mirror doesn't have`);
        for (const f of found.filter(allowed)) notes.push(`${f.file}:${f.line} defaults to ${f.ref} (una-rs ${f.target}); outside una-rs it stops and names UNA_RS_OPENAPI`);
        if (code.length > 0) throw new Error(code.map((f) => `${f.file}:${f.line} ${f.ref} -> una-rs ${f.target}`).join('\n  '));
        return `${files.length} files`;
    });

    step('Dockerfiles copy only from their context', () => {
        const { problems, checked } = dockerfiles(standalone, files);
        if (problems.length > 0) throw new Error(problems.join('\n  '));
        return checked.join(', ');
    });

    const mono = runAll('monorepo (HEAD, neo/ inside una-rs)', join(monorepo, prefix), { standalone: false });
    const alone = runAll('standalone (the split branch as a repository root)', standalone, { standalone: true, document });

    console.log('');
    const must = ['install', 'tests', 'client typecheck', 'client pack-check'];
    for (const name of must) {
        step(`${name} passes standalone`, () => {
            const r = alone[name];
            if (!r) throw new Error('not run (the install failed)');
            if (r.status !== 0) throw new Error(tail(r.out));
        });
    }
    for (const name of ['tree after install', 'tree after checks']) {
        step(`${name}: committed files unchanged, nothing unignored left`, () => {
            const r = alone[name];
            if (!r) throw new Error('not run');
            if (r.out) throw new Error(`standalone:\n  ${r.out.split('\n').join('\n  ')}${mono[name]?.out ? `\n monorepo too:\n  ${mono[name].out.split('\n').join('\n  ')}` : ''}`);
        });
    }
    step('check-generated stops cleanly without a document', () => {
        const r = alone['client check-generated'];
        if (!r) throw new Error('not run');
        if (r.status === 0) throw new Error('passed, so it found a document outside the root');
        if (!/una-rs-client: no OpenAPI document at .*UNA_RS_OPENAPI/s.test(r.out)) throw new Error(`unexpected output:\n${tail(r.out)}`);
        if (/^\s+at /m.test(r.out)) throw new Error(`printed a stack:\n${tail(r.out)}`);
        return 'names UNA_RS_OPENAPI';
    });
    step('check-generated passes with UNA_RS_OPENAPI', () => {
        const r = alone['client check-generated (UNA_RS_OPENAPI)'];
        if (!r) throw new Error('not run');
        if (r.status !== 0) throw new Error(tail(r.out));
        return 'HEAD:openapi.json';
    });
    step('check-generated passes in the monorepo', () => {
        const r = mono['client check-generated'];
        if (!r || r.status !== 0) throw new Error(tail(r?.out ?? 'not run'));
    });
    for (const name of ['typecheck', 'studio typecheck']) {
        step(`${name} gives the same result standalone`, () => {
            const a = mono[name];
            const b = alone[name];
            if (!a || !b) throw new Error('not run');
            const ea = tsErrors(a.out);
            const eb = tsErrors(b.out);
            const same = a.status === b.status && ea.join('\n') === eb.join('\n');
            if (!same) {
                const only = (x, y) => x.filter((l) => !y.includes(l));
                throw new Error(
                    `monorepo exit ${a.status}, ${ea.length} errors; standalone exit ${b.status}, ${eb.length} errors` +
                        `\n  only standalone:\n    ${only(eb, ea).join('\n    ') || '-'}\n  only monorepo:\n    ${only(ea, eb).join('\n    ') || '-'}`,
                );
            }
            if (a.status !== 0) notes.push(`${name} fails the same way in both: exit ${a.status}, ${ea.length} errors${ea.length ? `, first: ${ea[0]}` : `\n    ${tail(a.out, 6).split('\n').join('\n    ')}`}`);
            return a.status === 0 ? 'passes in both' : `exit ${a.status} in both, ${ea.length} errors`;
        });
    }
    for (const name of [...must, 'client check-generated']) {
        const a = mono[name];
        if (a && a.status !== 0 && name !== 'client check-generated') notes.push(`${name} fails in the monorepo too`);
    }
} catch (e) {
    if (e.message !== 'no split') failures.push(e.message);
} finally {
    cleanup();
}

const refsAfter = git(['for-each-ref', '--format=%(refname) %(objectname)', 'refs/heads'], { cwd: repo });
const remotesAfter = git(['remote', '-v'], { cwd: repo });
step('branches and remotes as they were', () => {
    if (refsAfter !== refsBefore) throw new Error('local branches changed');
    if (remotesAfter !== remotesBefore) throw new Error('remotes changed');
    const leftCache = cacheEntries().filter((e) => !cacheBefore.has(e));
    if (leftCache.length > 0) throw new Error(`left ${subtreeCache}/${leftCache.join(', ')}`);
    return keep && tmp ? `kept ${tmp}` : 'branch and temporary directory deleted';
});

if (notes.length) console.log(`\nNotes:\n  ${notes.join('\n  ')}`);
if (warnings.length) console.log(`\nWarnings:\n  ${warnings.join('\n  ')}`);
if (failures.length) {
    console.log(`\nFailed:\n  ${failures.join('\n\n  ')}`);
    process.exit(1);
}
console.log(`\nneo/ stands alone: split ${split} of ${head}${overlay.length ? ' (with --overlay)' : ''}.`);
