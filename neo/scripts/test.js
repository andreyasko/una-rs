#!/usr/bin/env node
// Runs every node:test file of the workspace in one `node --test` run.
//
//   node scripts/test.js                    # all of them
//   node scripts/test.js packages/app/lib   # only those under a path
//
// The files are found here rather than by a glob handed to `node --test`, so that a
// run which finds none fails instead of passing with nothing checked.

const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');

const root = path.resolve(__dirname, '..');
const ROOTS = ['apps', 'packages', 'scripts'];
const SKIP_DIRS = new Set(['node_modules', '.next', '.expo', 'out', 'dist', 'build', 'ios', 'android', 'Pods']);
const TEST_FILE = /\.test\.(ts|mts|js|mjs)$/;

function walk(dir, found) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            if (!SKIP_DIRS.has(entry.name)) walk(full, found);
        } else if (TEST_FILE.test(entry.name)) {
            found.push(path.relative(root, full));
        }
    }
    return found;
}

const only = process.argv.slice(2).map((arg) => path.relative(root, path.resolve(arg)));
const files = ROOTS.filter((dir) => fs.existsSync(path.join(root, dir)))
    .flatMap((dir) => walk(path.join(root, dir), []))
    .filter((file) => only.length === 0 || only.some((prefix) => file === prefix || file.startsWith(prefix + path.sep)))
    .sort();

if (files.length === 0) {
    console.error('No test files found.');
    process.exit(1);
}

console.log(`Running ${files.length} test files`);
const run = spawnSync(process.execPath, ['--test', ...files], { cwd: root, stdio: 'inherit' });
process.exit(run.status ?? 1);
