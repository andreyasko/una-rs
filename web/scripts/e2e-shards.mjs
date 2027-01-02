// Which of the browser check's scenarios run where. scripts/e2e.mjs opens each scenario with `group('<name>')`;
// this says what checks a group makes, in which shard CI runs it, and which groups a short set holds.
//
//   E2E_SHARD=studio scripts/e2e-server.sh          one shard, as CI's web-e2e job runs it
//   E2E_ONLY=groups,forms scripts/e2e-server.sh     these groups, or a set of SETS (E2E_ONLY=smoke)
//   scripts/e2e-server.sh                           everything, in the order of GROUPS
//   node scripts/e2e-shards.mjs --check             every group in one shard, every check in one group
//
// The check reads the scripts and .github/workflows/ci.yml, needs no build and no packages, and is part of
// scripts/test-ci-scripts.sh and `npm test`. A new scenario is a line in GROUPS, a place in SHARDS and an
// `if (group('<name>')) { … }` in e2e.mjs; the check says which of them is missing.
//
// A group starts from any session, or none: one that goes on from an account's asks for it with `as(account)`.
// Shards are kept near 4 minutes of scenarios on GitHub's runners (the seconds below are from a run there);
// around that a shard spends half a minute on its accounts and as long on getting its server up.

import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** Each group and the scenario names its checks print (`PASS  [name] …`), in the whole run's order. */
export const GROUPS = {
    catalog: ['catalog'],
    guest: ['guest'],
    landing: ['landing'],
    'sign-up': ['sign-up'],
    account: ['member'],
    'studio-denied': ['studio-denied'],
    'two-tabs': ['two-tabs'],
    public: ['public'],
    'me-unknown': ['me-unknown'],
    admin: ['admin'],
    'studio-areas': ['studio-areas'],
    'studio-batch2': ['studio-batch2'],
    'studio-structure': ['studio-structure'],
    'studio-content': ['studio-content'],
    'studio-categories': ['studio-categories'],
    'studio-staff': ['studio-staff'],
    'studio-tools': ['studio-tools'],
    navigation: ['navigation'],
    palette: ['palette'],
    'chunk-failure': ['chunk-failure'],
    'stylesheet-gone': ['stylesheet-gone'],
    'new-build': ['new-build'],
    'stalled-boot': ['stalled-boot'],
    member: ['gate', 'feeds', 'item'],
    providers: ['providers'],
    compose: ['compose'],
    profiles: ['profiles'],
    notifications: ['notifications', 'links'],
    groups: ['groups'],
    forms: ['forms'],
    messages: ['messages', 'messages 4i'],
    threads: ['threads'],
    search: ['search'],
    layout: ['layout'],
    transitions: ['transitions'],
    hover: ['hover'],
    frames: ['frames'],
    columns: ['columns'],
    sections: ['sections'],
    reflow: ['reflow'],
    rtl: ['rtl'],
    russian: ['russian'],
    dark: ['dark'],
    motion: ['motion'],
    sync: ['sync'],
    offline: ['offline'],
    outbox: ['outbox'],
    store: ['store'],
    payments: ['payments'],
    settings: ['settings'],
};

/** What every run checks of itself as it ends, whichever scenarios it had: nothing refused by the CSP, nothing thrown. */
export const EVERY_RUN = ['page'];

/** CI's shards: each a job of its own, with its own server and database (`matrix.shard` of web-e2e). */
export const SHARDS = {
    // Studio, and the frame as its owner has it: 250 s.
    studio: ['studio-denied', 'admin', 'studio-areas', 'studio-batch2', 'studio-structure', 'studio-content', 'studio-categories', 'studio-staff', 'studio-tools', 'hover', 'frames', 'columns', 'sections', 'reflow', 'rtl', 'russian', 'dark', 'motion'],
    // Guests, signing in, the navigation and what a page does when the network fails it, and the account's settings: 265 s.
    site: ['catalog', 'guest', 'landing', 'sign-up', 'account', 'two-tabs', 'public', 'me-unknown', 'navigation', 'palette', 'chunk-failure', 'stylesheet-gone', 'new-build', 'stalled-boot', 'providers', 'settings'],
    // What members do, and how a page moves: 260 s.
    content: ['compose', 'profiles', 'notifications', 'groups', 'forms', 'layout', 'transitions'],
    // The member app, its tabs' one socket, opening offline, and payments' pages: 360 s.
    offline: ['member', 'sync', 'offline', 'payments'],
    // The messenger, a group's threads, search, writes made offline, and pages from the store: 280 s.
    store: ['messages', 'threads', 'search', 'outbox', 'store'],
};

/** Short names for a few groups, for work on a machine of one's own (scripts/verify.sh runs `smoke`). */
export const SETS = {
    smoke: ['catalog', 'guest', 'public', 'member', 'studio-tools', 'hover', 'frames', 'columns'],
};

/** The groups this run has, by its environment: a shard's, those named, or all. */
export function selected({ E2E_SHARD: shard, E2E_ONLY: only } = process.env) {
    if (shard && only) throw new Error('Set E2E_SHARD or E2E_ONLY, not both');
    if (shard) {
        if (!SHARDS[shard]) throw new Error(`No shard "${shard}": ${Object.keys(SHARDS).join(', ')}`);
        return new Set(SHARDS[shard]);
    }
    if (!only) return new Set(Object.keys(GROUPS));
    const names = only.split(',').flatMap((name) => SETS[name.trim()] ?? [name.trim()]);
    for (const name of names) if (!GROUPS[name]) throw new Error(`No group "${name}": ${[...Object.keys(SETS), ...Object.keys(GROUPS)].join(', ')}`);
    return new Set(names);
}

/**
 * What is wrong with the tables, each a sentence: a group in no shard or in two, a check's name in no group or in
 * two, a scenario e2e.mjs opens that has no line here, and the other way round, and shards the workflow doesn't run.
 */
export function problems({ groups = GROUPS, shards = SHARDS, sets = SETS, run, labels, matrix }) {
    const out = [];
    const twice = (names) => [...new Set(names.filter((n, i) => names.indexOf(n) !== i))];
    const placed = Object.values(shards).flat();
    for (const g of Object.keys(groups)) if (!placed.includes(g)) out.push(`the group ${g} is in no shard`);
    for (const g of twice(placed)) out.push(`the group ${g} is in two shards`);
    for (const g of [...placed, ...Object.values(sets).flat()]) if (!groups[g]) out.push(`there is no group ${g}, which a shard or a set names`);
    for (const g of Object.keys(sets)) if (groups[g]) out.push(`${g} is a set and a group`);
    for (const g of Object.keys(groups)) if (!run.includes(g)) out.push(`e2e.mjs doesn't run the group ${g}`);
    for (const g of twice(run)) out.push(`e2e.mjs opens the group ${g} twice`);
    for (const g of run) if (!groups[g]) out.push(`e2e.mjs opens the group ${g}, which GROUPS lacks`);
    const owned = [...Object.values(groups).flat(), ...EVERY_RUN];
    for (const l of twice(owned)) out.push(`[${l}] belongs to two groups`);
    for (const l of labels) if (!owned.includes(l)) out.push(`the checks of [${l}] belong to no group`);
    for (const l of owned) if (!labels.includes(l)) out.push(`no script has a check of [${l}]`);
    const want = Object.keys(shards);
    if ([...matrix].sort().join() !== [...want].sort().join()) out.push(`ci.yml runs the shards ${matrix.join(', ') || '(none)'}, not ${want.join(', ')}`);
    return out;
}

/** What the scripts and the workflow say: the groups e2e.mjs opens, the names checks are made under, and CI's matrix. */
export function found() {
    const dir = fileURLToPath(new URL('.', import.meta.url));
    const sources = readdirSync(dir).filter((f) => /^e2e.*\.mjs$/.test(f) && f !== 'e2e-shards.mjs').map((f) => readFileSync(dir + f, 'utf8'));
    const all = (text, re) => [...text.matchAll(re)].map((m) => m[1]);
    // A scenario names itself once (`const s = 'groups'`, or S, G, I or s4) and gives that to `check`, or gives a word.
    const labels = [...new Set(sources.flatMap((t) => [...all(t, /^ *const (?:[sSGI]|s4) = '([^']+)';/gm), ...all(t, /\bcheck\(\s*'([^']+)'/g)]))];
    const run = all(readFileSync(dir + 'e2e.mjs', 'utf8'), /\bgroup\('([^']+)'\)/g);
    const job = /\n  web-e2e:\n[\s\S]*?\n        shard: \[([^\]]*)\]/.exec(readFileSync(dir + '../../.github/workflows/ci.yml', 'utf8'));
    return { run, labels, matrix: job ? job[1].split(',').map((x) => x.trim()) : [] };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const wrong = problems(found());
    for (const p of wrong) console.error(`FAIL  ${p}`);
    if (wrong.length) process.exit(1);
    console.log(`${Object.keys(GROUPS).length} groups, each in one of ${Object.keys(SHARDS).length} shards: ${Object.keys(SHARDS).join(', ')}`);
}
