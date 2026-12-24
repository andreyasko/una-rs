#!/usr/bin/env node
/**
 * Demo content for a development or preview site: people with pictures, discussion categories with icons, and
 * discussions with replies, votes, accepted answers, pins and locks, as a real community's forum would have them
 * (scripts/demo/*.json). Everything is written through the API as people would write it, so every hook, cache,
 * notification and search index sees it; one SQL step then dates it back over the last months, since the API
 * stamps what it writes with the present.
 *
 * For a site on this machine only: accounts are verified with `una admin`, and the SQL step (categories, dates,
 * and lifting the sign-up limit and quotas that a burst of writing runs into) goes through `psql`.
 *
 *   BASE=http://localhost:8097 \
 *   UNA_BIN=../target/debug/una UNA_CONFIG=/path/to/una.toml \
 *   PSQL="docker exec -i una-rs-postgres-1 psql -U una -d una_dev" \
 *   node scripts/demo-seed.mjs
 *
 * OWNER_EMAIL and OWNER_PASSWORD, when set, make the site's own account the demo's "ana" (it moderates and writes
 * as her); otherwise "ana" is a demo account too. Demo accounts are demo-<handle>@example.test with DEMO_PASSWORD
 * (default demo-password-1). A second run adds only what is missing: people by email, discussions by title.
 */
import { execFileSync, execSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { crc32, deflateSync } from 'node:zlib';

const BASE = (process.env.BASE ?? 'http://localhost:8097').replace(/\/$/, '');
const API = `${BASE}/api/v1`;
const UNA_BIN = process.env.UNA_BIN ?? '../target/debug/una';
const UNA_ARGS = process.env.UNA_CONFIG ? ['--config', process.env.UNA_CONFIG] : [];
const PSQL = process.env.PSQL;
const PASSWORD = process.env.DEMO_PASSWORD ?? 'demo-password-1';
const OWNER_EMAIL = process.env.OWNER_EMAIL;
if (!PSQL) {
    console.error('Set PSQL to a psql command for the site\'s database, e.g. PSQL="docker exec -i una-rs-postgres-1 psql -U una -d una_dev".');
    process.exit(2);
}

const read = (name) => JSON.parse(readFileSync(new URL(`./demo/${name}`, import.meta.url), 'utf8'));
const people = read('people.json');
const categories = read('categories.json');
const discussions = ['discussions-a.json', 'discussions-b.json', 'discussions-c.json'].flatMap(read);

/** A number from text, the same every run: what varies the pictures, voters and times. */
const hash = (text) => createHash('sha256').update(text).digest().readUInt32BE(0);
const sql = (text) => execSync(`${PSQL} -At -v ON_ERROR_STOP=1`, { input: text, encoding: 'utf8' }).trim();
const quote = (text) => `'${String(text).replaceAll("'", "''")}'`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function call(method, path, body, token, key) {
    const headers = { 'content-type': 'application/json' };
    if (token) headers.authorization = `Bearer ${token}`;
    if (key) headers['idempotency-key'] = key;
    for (let attempt = 0; ; attempt++) {
        const res = await fetch(API + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
        const text = await res.text();
        const json = text ? JSON.parse(text) : null;
        if (res.ok) return json;
        // A burst of writing runs into the hourly quotas and the sign-up limit: lift the demo accounts' (this site is ours) and go on.
        if (res.status === 429 && attempt < 3) {
            sql(`DELETE FROM rate_limits WHERE key LIKE 'register:%';
DELETE FROM permission_usage WHERE account_id IN (SELECT id FROM accounts WHERE email LIKE 'demo-%@example.test'${OWNER_EMAIL ? ` OR email = ${quote(OWNER_EMAIL)}` : ''});`);
            await sleep(200);
            continue;
        }
        const error = new Error(`${method} ${path}: ${res.status} ${json?.code ?? ''}`);
        error.status = res.status;
        error.code = json?.code;
        throw error;
    }
}

// ---------- People ----------

/** A PNG of `w` by `h` from a function of the pixel, as RGB. */
function png(w, h, at) {
    const chunk = (type, data) => {
        const len = Buffer.alloc(4);
        len.writeUInt32BE(data.length);
        const body = Buffer.concat([Buffer.from(type), data]);
        const crc = Buffer.alloc(4);
        crc.writeUInt32BE(crc32(body) >>> 0);
        return Buffer.concat([len, body, crc]);
    };
    const head = Buffer.alloc(13);
    head.writeUInt32BE(w, 0);
    head.writeUInt32BE(h, 4);
    head[8] = 8;
    head[9] = 2;
    const raw = Buffer.alloc(h * (1 + w * 3));
    for (let y = 0; y < h; y++) {
        raw[y * (1 + w * 3)] = 0;
        for (let x = 0; x < w; x++) raw.set(at(x, y), y * (1 + w * 3) + 1 + x * 3);
    }
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

const BACKGROUNDS = [[219, 234, 254], [220, 252, 231], [254, 243, 199], [252, 231, 243], [237, 233, 254], [204, 251, 241], [255, 237, 213], [226, 232, 240]];
const SKIN = [[255, 219, 172], [241, 194, 125], [224, 172, 105], [198, 134, 66], [141, 85, 36], [255, 224, 189]];
const HAIR = [[40, 30, 25], [90, 56, 37], [165, 107, 70], [230, 190, 120], [120, 120, 125], [178, 34, 34], [20, 20, 22]];
const SHIRT = [[37, 99, 235], [22, 163, 74], [217, 119, 6], [219, 39, 119], [124, 58, 237], [13, 148, 136], [71, 85, 105], [220, 38, 38]];

/**
 * A person's picture, drawn from their handle: a head and shoulders on a soft colour, with one of a few kinds of hair.
 * Generated, so the demo needs no photos of anyone.
 */
function portrait(handle) {
    const n = hash(handle);
    const pick = (list, shift) => list[(n >>> shift) % list.length];
    const bg = pick(BACKGROUNDS, 0);
    const skin = pick(SKIN, 3);
    const hair = pick(HAIR, 7);
    const shirt = pick(SHIRT, 11);
    const style = (n >>> 15) % 4; // short, long, bun, none
    const S = 256;
    const inEllipse = (x, y, cx, cy, rx, ry) => ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2 <= 1;
    const colourAt = (x, y) => {
        // Shoulders, then the neck, the head, hair over the head's top, and two eyes.
        if (style === 2 && inEllipse(x, y, 128, 52, 26, 24)) return hair;
        // Long hair falls behind the head to the shoulders, at its sides only.
        if (style === 1 && inEllipse(x, y, 128, 118, 64, 80) && y > 70 && (y < 140 || Math.abs(x - 128) > 34) && !inEllipse(x, y, 128, 108, 50, 58)) return hair;
        const head = inEllipse(x, y, 128, 108, 50, 58);
        if (head) {
            const top = style !== 3 && inEllipse(x, y, 128, 96, 54, 50) && y < 92 - Math.abs(x - 128) * 0.12;
            if (top) return hair;
            if (inEllipse(x, y, 110, 112, 5, 6) || inEllipse(x, y, 146, 112, 5, 6)) return [40, 40, 48];
            const smile = Math.hypot(x - 128, y - 120);
            if (smile > 15 && smile < 18.5 && y > 129 && Math.abs(x - 128) < 13) return [150, 70, 70];
            return skin;
        }
        if (x > 114 && x < 142 && y > 150 && y < 180) return skin;
        if (inEllipse(x, y, 128, 250, 92, 78)) return shirt;
        return bg;
    };
    // Three by three samples a pixel, so edges are smooth.
    return png(S, S, (x, y) => {
        const sum = [0, 0, 0];
        for (let i = 0; i < 3; i++)
            for (let j = 0; j < 3; j++) {
                const c = colourAt(x + (i + 0.5) / 3, y + (j + 0.5) / 3);
                sum[0] += c[0];
                sum[1] += c[1];
                sum[2] += c[2];
            }
        return sum.map((v) => Math.round(v / 9));
    });
}

const una = (...args) => execFileSync(UNA_BIN, [...UNA_ARGS, ...args], { stdio: 'ignore' });

/** Signs a person in, making their account first if there is none. */
async function account(person) {
    const owner = person.handle === 'ana' && process.env.OWNER_EMAIL;
    const email = owner ? process.env.OWNER_EMAIL : `demo-${person.handle}@example.test`;
    const password = owner ? process.env.OWNER_PASSWORD : PASSWORD;
    const login = () => call('POST', '/auth/login', { email, password, client: 'native' });
    let session;
    try {
        session = await login();
    } catch (e) {
        if (owner || (e.status !== 401 && e.status !== 404 && e.status !== 422 && e.status !== 400)) throw e;
        let handle = person.handle;
        for (let i = 0; ; i++) {
            try {
                session = await call('POST', '/auth/register', { email, password, display_name: person.name, handle, client: 'native' });
                break;
            } catch (r) {
                if (r.code !== 'handle_taken' || i > 3) throw r;
                handle = `${person.handle}_${i + 2}`;
            }
        }
        // Verified, so the account is a member: `member` follows from the account's state, so a role that can be
        // given is given with --verify-email and taken back.
        una('admin', 'grant-role', email, 'premium', '--verify-email');
        una('admin', 'revoke-role', email, 'premium');
        session = await login();
    }
    const token = (session.session ?? session).token;
    if (person.moderator && !owner) {
        try {
            una('admin', 'grant-role', email, 'moderator');
        } catch {
            // Held already.
        }
    }
    const me = await call('GET', '/me', undefined, token);
    const profile = me.active_profile_id;
    const shown = await call('GET', `/profiles/${profile}`, undefined, token);
    if (!owner && !shown.avatar) {
        const form = new FormData();
        form.append('file', new Blob([portrait(person.handle)], { type: 'image/png' }), `${person.handle}.png`);
        const res = await fetch(`${API}/uploads`, { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: form });
        if (!res.ok) throw new Error(`upload for ${person.handle}: ${res.status}`);
        const media = await res.json();
        await call('PUT', `/profiles/${profile}/avatar`, { media_id: media.id }, token);
    }
    if (!owner && shown.about !== person.about) await call('PATCH', `/profiles/${profile}`, { about: person.about }, token);
    return { ...person, email, token, profile };
}

// ---------- Content ----------

const escapeHtml = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
/** A paragraph's text as HTML, with its web address a link. */
const paragraph = (text) => `<p>${escapeHtml(text).replace(/https?:\/\/[^\s<]+[^\s<.,;:!?)]/g, (url) => `<a href="${url}">${url}</a>`)}</p>`;

async function main() {
    console.log(`Demo content for ${BASE}`);
    // Categories by slug, with their icons: kept as they are when a site already has them, named and drawn as the demo's.
    const values = categories
        .map((c, i) => `(${9200 + i}, ${quote(c.slug)}, ${quote(c.name)}, ${quote(c.description)}, ${quote(c.icon)}, ${i + 1})`)
        .join(',\n');
    sql(`INSERT INTO discussion_categories (id, slug, name, description, icon, position) VALUES\n${values}\nON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name, description = EXCLUDED.description, icon = EXCLUDED.icon, position = EXCLUDED.position;`);
    const categoryIds = Object.fromEntries(sql(`SELECT slug || '=' || id FROM discussion_categories`).split('\n').map((l) => l.split('=')));

    const accounts = {};
    for (const person of people) {
        accounts[person.handle] = await account(person);
        console.log(`  ${person.name}`);
    }
    const moderator = accounts.mira;

    const existing = new Set(JSON.parse(sql(`SELECT coalesce(json_agg(title), '[]') FROM discussions`)));
    const dates = [];
    let made = 0;
    let replies = 0;
    for (const d of discussions) {
        if (existing.has(d.title)) continue;
        const author = accounts[d.author] ?? accounts.mira;
        const key = (what) => `demo-${hash(d.title + what).toString(16)}`;
        const created = await call(
            'POST',
            '/discussions',
            { title: d.title, body_html: d.body.map(paragraph).join(''), category_id: categoryIds[d.category] ?? null, resolvable: !!d.resolvable },
            author.token,
            key('create'),
        );
        const id = created.id;
        const replyIds = [];
        for (const [i, r] of d.replies.entries()) {
            const by = accounts[r.author] ?? accounts.mira;
            const parent = r.parent != null ? replyIds[r.parent] : null;
            let comment;
            try {
                comment = await call('POST', `/content/${id}/comments`, { body: r.body, parent_id: parent ?? undefined }, by.token, key(`reply-${i}`));
            } catch (e) {
                // Deeper than the site lets replies go: answer the discussion instead.
                if (parent == null) throw e;
                comment = await call('POST', `/content/${id}/comments`, { body: r.body }, by.token, key(`reply-${i}-flat`));
            }
            replyIds.push(comment.id);
            replies++;
        }
        // Votes from people other than the author, as many as the score says (up to everyone).
        const voters = Object.values(accounts)
            .filter((a) => a.handle !== author.handle)
            .sort((a, b) => hash(d.title + a.handle) - hash(d.title + b.handle));
        const value = d.votes >= 0 ? 1 : -1;
        for (const v of voters.slice(0, Math.min(Math.abs(d.votes), voters.length))) await call('PUT', `/content/${id}/vote`, { value }, v.token);
        if (d.resolvable && d.resolved_by_reply != null && replyIds[d.resolved_by_reply])
            await call('POST', `/discussions/${id}/resolution`, { answer_id: replyIds[d.resolved_by_reply] }, author.token);
        if (d.pinned) await call('POST', `/discussions/${id}/pin`, undefined, moderator.token);
        if (d.locked) await call('POST', `/discussions/${id}/lock`, undefined, moderator.token);
        dates.push({ id, age: d.age_days, jitter: hash(d.title) % 720, replies: d.replies.map((r, i) => [replyIds[i], r.minutes_after]) });
        made++;
        process.stdout.write(`\r  ${made} discussions, ${replies} replies`);
    }
    console.log();

    // The API stamps everything now: date each discussion back by its age, its replies after it in order, and its
    // last activity at its last reply. Nothing lands in the future.
    if (dates.length) {
        const rows = dates.flatMap((x) => {
            const last = Math.max(0, ...x.replies.map(([, m]) => m));
            const startMinutes = Math.max(x.age * 1440 + x.jitter, last + 5);
            return [`(${x.id}, ${startMinutes}, true)`, ...x.replies.map(([id, m]) => `(${id}, ${startMinutes - m}, false)`)];
        });
        sql(`
BEGIN;
CREATE TEMP TABLE demo_dates (id bigint PRIMARY KEY, ago_minutes int, is_discussion boolean);
INSERT INTO demo_dates VALUES ${rows.join(',')};
UPDATE content c SET created_at = now() - make_interval(mins => d.ago_minutes),
                     published_at = now() - make_interval(mins => d.ago_minutes),
                     updated_at = now() - make_interval(mins => d.ago_minutes)
  FROM demo_dates d WHERE c.id = d.id;
UPDATE discussions x SET last_activity_at = coalesce(
        (SELECT max(c.created_at) FROM comments m JOIN content c ON c.id = m.id WHERE m.target_id = x.id),
        (SELECT c.created_at FROM content c WHERE c.id = x.id)),
    pinned_at = CASE WHEN x.pinned_at IS NULL THEN NULL ELSE (SELECT c.created_at FROM content c WHERE c.id = x.id) + interval '1 hour' END,
    resolved_at = CASE WHEN x.resolved_at IS NULL THEN NULL ELSE (SELECT max(c.created_at) FROM comments m JOIN content c ON c.id = m.id WHERE m.target_id = x.id) + interval '20 minutes' END,
    locked_at = CASE WHEN x.locked_at IS NULL THEN NULL ELSE (SELECT max(c.created_at) FROM comments m JOIN content c ON c.id = m.id WHERE m.target_id = x.id) + interval '30 minutes' END
  FROM demo_dates d WHERE x.id = d.id AND d.is_discussion;
UPDATE discussions SET resolved_at = CASE WHEN resolved_at > now() THEN now() ELSE resolved_at END,
                       locked_at = CASE WHEN locked_at > now() THEN now() ELSE locked_at END
  WHERE id IN (SELECT id FROM demo_dates);
COMMIT;
`);
    }
    // What a viewer who is none of them sees: anything held for review would be missing here.
    const listed = await call('GET', '/discussions?limit=100', undefined, accounts.nora.token);
    console.log(`Done: ${made} discussions with ${replies} replies written; the list shows ${listed.items.length}${listed.next_cursor ? '+' : ''}.`);
}

await main();
