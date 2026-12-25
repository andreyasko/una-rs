#!/usr/bin/env node
// What .github/workflows must hold for branch protection to rest on "CI Gate", read as text so that it needs no
// packages; scripts/test-ci-scripts.sh runs it.
//
//   node scripts/check-workflows.mjs [DIR]          every job has a timeout; runs on main share no concurrency
//                                                   group, where a second merge would cancel the waiting one; the
//                                                   gate always runs and waits for every other job of ci.yml; the
//                                                   jobs that run a test shard migrate template1 first, and the
//                                                   upgrade check's, whose databases start empty, doesn't
//   node scripts/check-workflows.mjs --gate-script  prints the gate's step, for its test

import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const GATE = 'ci-gate';
const arg = process.argv[2];
const dir = arg && !arg.startsWith('--') ? arg : fileURLToPath(new URL('../.github/workflows', import.meta.url));

/** The text of each job of a workflow, by its key. */
function jobsOf(text) {
    const body = text.split(/^jobs:\n/m)[1] ?? '';
    const parts = body.split(/^  ([\w-]+):\n/m).slice(1);
    return new Map(parts.filter((_, i) => i % 2 === 0).map((name, i) => [name, parts[i * 2 + 1]]));
}

const gate = jobsOf(readFileSync(join(dir, 'ci.yml'), 'utf8')).get(GATE) ?? '';
if (arg === '--gate-script') {
    process.stdout.write(gate.split(/^        run: \|\n/m)[1].replace(/^ {10}/gm, ''));
    process.exit(0);
}

const wrong = [];
for (const file of readdirSync(dir).filter((f) => /\.ya?ml$/.test(f)).sort()) {
    const text = readFileSync(join(dir, file), 'utf8');
    const jobs = jobsOf(text);
    if (!jobs.size) wrong.push(`${file}: no jobs found`);
    for (const [name, body] of jobs) if (!/^    timeout-minutes: \d+$/m.test(body)) wrong.push(`${file}: the job ${name} has no timeout`);
    const group = /^concurrency:\n(?:  .*\n)*?  group: (.*)$/m.exec(text)?.[1];
    if (group && !group.includes("github.ref == 'refs/heads/main' && github.run_id || github.ref")) wrong.push(`${file}: runs on main share a concurrency group, so a merge cancels the one waiting before it`);
    if (file !== 'ci.yml') continue;
    for (const [name, body] of jobs) {
        const [postgres, template, shard] = ['ci-postgres', 'ci-template', 'ci-shards'].map((s) => body.search(new RegExp(`^        run: scripts/${s}\\.sh `, 'm')));
        if (shard >= 0 && !(postgres >= 0 && postgres < template && template < shard)) wrong.push(`${file}: the job ${name} doesn't run ci-postgres.sh, then ci-template.sh, before its tests`);
        if (template >= 0 && /scripts\/ci-upgrade-check\.sh/.test(body)) wrong.push(`${file}: the job ${name} checks upgrades on a server whose template1 is migrated`);
    }
    if (!/^    name: CI Gate$/m.test(gate)) wrong.push(`${file}: no job is called CI Gate`);
    if (!/^    if: always\(\)$/m.test(gate)) wrong.push(`${file}: CI Gate doesn't always run, and a required check that is skipped passes`);
    const needs = [...(/^    needs:\n((?:      - .*\n)*)/m.exec(gate)?.[1] ?? '').matchAll(/- ([\w-]+)/g)].map((m) => m[1]);
    for (const name of jobs.keys()) if (name !== GATE && !needs.includes(name)) wrong.push(`${file}: CI Gate doesn't wait for ${name}`);
}
for (const w of wrong) console.error(`FAIL  ${w}`);
process.exit(wrong.length ? 1 : 0);
