// The app in a real browser against a real una serve: headless Chrome over
// the DevTools protocol (no driver library), with trusted
// key and mouse events, so Tab moves focus as it does for a person. It
// prints each check as PASS or FAIL with what it saw, and exits 1 if any
// failed.
//
//   BASE=http://localhost:8160 UNA_BIN=../target/debug/una node scripts/e2e.mjs [--json out.json] [--shots dir]
//
// Each scenario is a group (`if (group(…)) { … }`), listed with its checks and its shard in
// scripts/e2e-shards.mjs. E2E_SHARD=<shard> runs one of the shards CI's web-e2e job is made of, E2E_ONLY=<group>[,…]
// the groups named, for work on them, or a set (`smoke`); neither runs everything, one group after the other. A group
// may run alone or after any others, so it takes no session for granted: `as(account)` signs the browser in unless it
// is that account's already. The stages' scenarios are in files of their own, scripts/e2e-<group>.mjs: `member` the
// member app's gate, feeds and item view; `compose` the composer's, the thread's and the bar's; `profiles` a
// profile's page and People; `notifications` theirs, and links, polls and who reacted (e2e-links.mjs); `sync`,
// `offline`, `outbox` and `store` stages 5.1 to 5.4's; `settings` comes last in the whole run, as it ends sessions
// and changes how accounts sign in, and makes the provider scenario's two accounts where that didn't run.
//
// Accounts are few on purpose. una-rs takes ten sign-ups an hour from one address (`register:ip`) and ten
// sign-ins in fifteen minutes for one email, counted in the run's own database, so shards side by side share neither.
// Every run makes seven accounts through the API (the member, the
// other member, the owner, the editor, the staff member, the page editor, and the writer of stage 4's scenarios,
// who is also the one notified) and the provider scenario two more and one refused attempt: ten. A scenario that
// needs someone uses one of these, and goes back to an earlier session by its cookies where it can: `--shots`' three
// sign-ins more bring the owner to that limit in the whole run.
//
// scripts/e2e-server.sh starts that server on a fresh, seeded database and
// runs this. The script makes its own accounts through the API on BASE (a
// member; an owner, given the Studio role `owner` with `una admin
// grant-studio-role`, who turns on two-factor as una-rs asks of Studio's
// users; an editor whose only Studio role holds `studio.content`; a page
// editor whose only one holds `studio.structure`; and a staff member with no Studio role whose member role holds
// `admin.assign_roles`, which Accounts' routes accept).
// Their passwords are random and never printed. It finds parts by role and by the `data-ui` attributes the
// app and its wrappers set, never by UI SDK's own attributes; chunks by
// dist/.vite/manifest.json.
//
// A sign-in provider stands in on IDP_PORT when scripts/e2e-server.sh set one up (the provider `e2e` in the
// server's configuration): an OpenID Connect issuer in this process, with a discovery document, its keys, an
// authorization endpoint that approves at once as whoever the check says is at the provider (or refuses), and a
// token endpoint that holds the code to its PKCE challenge. Without it the checks that go to a provider are left out.
//
// Chrome: CHROME, else the usual install paths; it is started here with its
// own profile on CDP_PORT (default 8164), which must be free, and stopped
// at the end (Browser.close, then SIGKILL), or killed if the run throws.

import { spawn, execFileSync } from 'node:child_process';
import { createHash, createHmac, generateKeyPairSync, randomBytes, sign as signWith } from 'node:crypto';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { composeChecks } from './e2e-compose.mjs';
import { groupChecks } from './e2e-groups.mjs';
import { formChecks } from './e2e-forms.mjs';
import { layoutChecks } from './e2e-layout.mjs';
import { linksChecks } from './e2e-links.mjs';
import { memberApp, png } from './e2e-member.mjs';
import { messagesChecks } from './e2e-messages.mjs';
import { profileChecks } from './e2e-profiles.mjs';
import { searchChecks } from './e2e-search.mjs';
import { settingsChecks } from './e2e-settings.mjs';
import { entryChecks } from './e2e-entry.mjs';
import { signUpChecks } from './e2e-sign-up.mjs';
import { syncChecks } from './e2e-sync.mjs';
import { threadChecks } from './e2e-threads.mjs';
import { offlineChecks } from './e2e-offline.mjs';
import { outboxChecks } from './e2e-outbox.mjs';
import { paymentChecks } from './e2e-payments.mjs';
import { storeChecks } from './e2e-store.mjs';
import { EVERY_RUN, GROUPS, selected } from './e2e-shards.mjs';
import { frameChecks } from './e2e-frames.mjs';
import { columnChecks } from './e2e-columns.mjs';
import { sectionChecks } from './e2e-sections.mjs';
import { hoverChecks } from './e2e-hover.mjs';
import { transitionChecks } from './e2e-transitions.mjs';
import { categoryChecks } from './e2e-studio-categories.mjs';
import { forgetSelectedChecks, oversightListChecks } from './e2e-studio-lists.mjs';

const BASE = process.env.BASE ?? 'http://localhost:8160';
const API = BASE + '/api/v1';
const UNA_BIN = process.env.UNA_BIN ?? fileURLToPath(new URL('../../target/debug/una', import.meta.url));
const CDP_PORT = Number(process.env.CDP_PORT ?? 8164);
const args = process.argv.slice(2);
const opt = (name) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : null;
};
const JSON_OUT = opt('--json');
const SHOTS = opt('--shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- The build's chunks, by source ----------
const manifest = JSON.parse(readFileSync(fileURLToPath(new URL('../dist/.vite/manifest.json', import.meta.url)), 'utf8'));
/** The file of a source's chunk; one that several chunks share is in the manifest under its name, not its source. */
const chunkOf = (src) => (manifest[src] ?? Object.values(manifest).find((c) => c.name === src.split('/').pop().replace(/\.tsx?$/, '') && !c.src))?.file?.split('/').pop();
const STUDIO_CHUNK = chunkOf('src/studio/studio.tsx');
/** The sync worker's script, if scripts/build-sync-core.sh put one in this build (docs/web-offline.md). */
const SYNC_WORKER = (() => {
    try {
        return JSON.parse(readFileSync(fileURLToPath(new URL('../dist/.vite/sync-core.json', import.meta.url)), 'utf8')).worker ?? null;
    } catch {
        return null;
    }
})();
const UI_CHUNKS = Object.entries(manifest)
    .filter(([src]) => src.startsWith('src/ui/') || src.includes('node_modules/@ui-sdk/'))
    .map(([, c]) => c.file.split('/').pop());

// ---------- Accounts, through the API ----------
const password = () => randomBytes(18).toString('base64url');
const tag = randomBytes(4).toString('hex');
async function api(method, path, body, token, more = {}) {
    const headers = { accept: 'application/json', ...more };
    if (body !== undefined) headers['content-type'] = 'application/json';
    if (token) headers.authorization = `Bearer ${token}`;
    const res = await fetch(API + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
    const text = await res.text();
    const json = text ? JSON.parse(text) : null;
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${json?.code ?? ''}`);
    return json;
}
/** A new account; `from` an address of its own where the run's ten sign-ups an hour from one are spoken for. */
async function register(name, handle, from) {
    const account = { email: `web-e2e-${handle}-${tag}@example.test`, password: password(), name };
    const r = await api('POST', '/auth/register', { email: account.email, password: account.password, display_name: name, handle: `${handle}${tag}`, client: 'native' }, undefined, from ? { 'x-forwarded-for': from } : {});
    account.token = r.session.token;
    return account;
}

// RFC 6238, as una-rs checks it: 30 s steps, one step of drift, each step once.
function base32(s) {
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
    let bits = '';
    for (const c of s.replace(/=+$/, '').toUpperCase()) bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
    return Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
}
function totpAt(secret, step) {
    const counter = Buffer.alloc(8);
    counter.writeBigInt64BE(BigInt(step));
    const d = createHmac('sha1', secret).update(counter).digest();
    const o = d[d.length - 1] & 0x0f;
    return String((d.readUInt32BE(o) & 0x7fffffff) % 1_000_000).padStart(6, '0');
}
/** The next code una-rs accepts: a step after the last one used, at most one ahead of now. */
async function nextCode(account) {
    for (;;) {
        const now = Math.floor(Date.now() / 1000 / 30);
        const step = Math.max(now, (account.lastStep ?? -1) + 1);
        if (step <= now + 1) {
            account.lastStep = step;
            return totpAt(account.secret, step);
        }
        await sleep(1000);
    }
}

/**
 * Confirms it's the account's owner on its Node session (`POST /me/confirm`), or keeps the confirmation it has while a
 * minute of it is left. una-rs counts ten password checks an account in fifteen minutes (the confirmation's among
 * them), and the run makes Studio changes as the owner far more often than that: asking each time ran out of tries
 * and refused the owner's change late in the run. The server's limit is as production has it.
 */
async function confirmed(account) {
    if (account.confirmedUntil && account.confirmedUntil - Date.now() > 60_000) return;
    if (!account.password && account.person) {
        // An account without a password confirms through its provider, the stand-in, which says when the person
        // signed in (`auth_time`).
        idp.person = account.person;
        const started = await api('POST', `/auth/external/${PROVIDER}/start`, { purpose: 'confirm' }, account.token);
        const back = new URL((await fetch(started.authorize_url, { redirect: 'manual' })).headers.get('location'));
        const done = await api('POST', `/auth/external/${PROVIDER}/callback`, { code: back.searchParams.get('code'), state: back.searchParams.get('state'), flow: started.flow }, account.token);
        if (done.status !== 'confirmed') throw new Error(`confirming through the provider: ${JSON.stringify(done)}`);
        account.confirmedUntil = Date.now() + 9 * 60_000;
        return;
    }
    const body = { password: account.password, ...(account.secret ? { code: await nextCode(account) } : {}) };
    const { until } = await api('POST', '/me/confirm', body, account.token);
    account.confirmedUntil = Date.parse(until);
}

/**
 * Confirms an account's email from the command line, so it holds `member`: `member` follows from the account's
 * state and can't be given (A4), so a role that can is given with --verify-email and taken back.
 */
function verifyEmail(email) {
    execFileSync(UNA_BIN, ['admin', 'grant-role', email, 'premium', '--verify-email'], { stdio: 'ignore' });
    execFileSync(UNA_BIN, ['admin', 'revoke-role', email, 'premium'], { stdio: 'ignore' });
}

/** Suspends an account of the run or lifts it, as a moderator's decision on a report does; its open pages are told. */
function stand(account, status) {
    const email = account.email.replaceAll("'", "''");
    execFileSync('bash', ['-c', process.env.E2E_SQL], { input: `UPDATE accounts SET status = '${status}' WHERE email = '${email}';`, stdio: ['pipe', 'ignore', 'inherit'] });
}

/** The same for one profile of an account, by its id: its other profiles stand as they did. */
function standProfile(id, status) {
    execFileSync('bash', ['-c', process.env.E2E_SQL], { input: `UPDATE profiles SET status = '${status}' WHERE id = ${BigInt(id)};`, stdio: ['pipe', 'ignore', 'inherit'] });
}

console.log(`Setting up accounts on ${BASE}`);
const member = await register('Mira Member', 'mira');
// Signed up and confirmed: una-rs's members may make more profiles.
verifyEmail(member.email);
let memberProfiles = 1;
try {
    await api('POST', '/profiles', { kind: 'organization', display_name: 'Mira Studio Co' }, member.token);
    memberProfiles = 2;
} catch (e) {
    console.log(`(no second profile for the member: ${e.message})`);
}
const other = await register('Yuri Other', 'yuri');
// Stage 4's writer (scripts/e2e-compose.mjs), who has posted nothing when those checks start, and whom the
// notifications scenario then has others tell things: one account for both, since the run is at the limit.
const writer = await register('Wanda Writer', 'wanda');
verifyEmail(writer.email);
const admin = await register('Ada Admin', 'ada');
execFileSync(UNA_BIN, ['admin', 'grant-role', admin.email, 'admin', '--verify-email'], { stdio: 'ignore' });
// Studio is the owner's: the member role admin opens none of it (docs/access-model.md, A3).
execFileSync(UNA_BIN, ['admin', 'grant-studio-role', admin.email, 'owner'], { stdio: 'ignore' });
async function twoFactor(account) {
    // Turning two-factor on asks the session to have confirmed it's the owner.
    await confirmed(account);
    const setup = await api('POST', '/me/2fa/totp', undefined, account.token);
    account.secret = base32(setup.secret);
    await api('POST', '/me/2fa/totp/confirm', { code: await nextCode(account) }, account.token);
}
await twoFactor(admin);
await confirmed(admin);
// An editor: a Studio role of their own holding studio.content alone.
const editor = await register('Eda Editor', 'eda');
verifyEmail(editor.email);
const contentRole = `e2e_content_${tag}`;
await api('POST', '/admin/studio/roles', { key: contentRole, title: 'Content editor', permissions: ['studio.content'] }, admin.token);
const editorAccount = (await api('GET', `/admin/accounts?q=${encodeURIComponent(editor.email)}`, undefined, admin.token)).items[0];
await api('PUT', `/admin/accounts/${editorAccount.id}/studio-roles/${contentRole}`, {}, admin.token);
await twoFactor(editor);
// Staff: no Studio role, a member role holding admin.assign_roles, which opens Accounts (and the launcher).
const staff = await register('Sol Staff', 'sol');
verifyEmail(staff.email);
const staffRole = `e2e_staff_${tag}`;
await api('POST', '/admin/roles', { key: staffRole, title: 'Staff', copy_from: 'member' }, admin.token);
await api('PUT', `/admin/roles/${staffRole}/permissions/admin.assign_roles`, { allowed: true, quota: null }, admin.token);
const staffAccount = (await api('GET', `/admin/accounts?q=${encodeURIComponent(staff.email)}`, undefined, admin.token)).items[0];
await api('PUT', `/admin/accounts/${staffAccount.id}/roles/${staffRole}`, {}, admin.token);
await twoFactor(staff);
// A page editor: a Studio role holding studio.structure alone, which opens Pages and menus (and Profile fields).
const pager = await register('Pia Pages', 'pia');
verifyEmail(pager.email);
const structureRole = `e2e_structure_${tag}`;
await api('POST', '/admin/studio/roles', { key: structureRole, title: 'Page editor', permissions: ['studio.structure'] }, admin.token);
const pagerAccount = (await api('GET', `/admin/accounts?q=${encodeURIComponent(pager.email)}`, undefined, admin.token)).items[0];
await api('PUT', `/admin/accounts/${pagerAccount.id}/studio-roles/${structureRole}`, {}, admin.token);
await twoFactor(pager);
await api('PATCH', '/admin/i18n/languages/ru', { enabled: true }, admin.token);
// The phone bar's menu (UNA's sys_application), as a site's Studio would set it: an item only members see
// (visible_to), with the unread count its target carries, and more items than the bar holds, for More.
await api(
    'PUT',
    '/admin/layout/menus/application',
    {
        items: [
            { label: 'Home', label_key: 'menu.home', icon: 'house', target: { type: 'route', path: '/' } },
            { label: 'Activity', label_key: 'menu.activity', icon: 'bell', target: { type: 'route', path: '/notifications' }, visible_to: ['member'] },
            { label: 'Posts', label_key: 'menu.posts', icon: 'file-text', target: { type: 'route', path: '/posts' } },
            { label: 'Groups', label_key: 'menu.groups', icon: 'users', target: { type: 'route', path: '/groups' } },
            { label: 'Events', label_key: 'menu.events', icon: 'calendar', target: { type: 'route', path: '/events' } },
            { label: 'About', label_key: 'menu.about', icon: 'info', target: { type: 'route', path: '/about' } },
        ],
    },
    admin.token,
);
// Yuri, confirmed as Mira is, follows her: one unread notification, the count on her Activity item.
execFileSync(UNA_BIN, ['admin', 'grant-role', other.email, 'premium', '--verify-email'], { stdio: 'ignore' });
const miraProfile = (await api('GET', '/me', undefined, member.token)).active_profile_id;
await api('POST', `/profiles/${miraProfile}/follow`, {}, other.token);
const originalName = (await api('GET', '/branding')).name;
const words = (await api('GET', '/i18n/en')).messages;
const fill = (key, args) => words[key].replace(/\{(\w+)\}/g, (_, k) => args[k]);

/** A browser session for `account` (client "web"), as the cookies una-rs sets: what another tab's sign-in leaves. */
async function webCookies(account) {
    const res = await fetch(API + '/auth/login', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: account.email, password: account.password, client: 'web' }) });
    if (!res.ok) throw new Error(`web sign-in: ${res.status}`);
    return res.headers.getSetCookie().map((c) => {
        const [pair, ...attrs] = c.split(';').map((x) => x.trim());
        const at = pair.indexOf('=');
        return { name: pair.slice(0, at), value: pair.slice(at + 1), httpOnly: attrs.some((a) => /^httponly$/i.test(a)) };
    });
}

// ---------- A sign-in provider standing in ----------
const IDP_PORT = Number(process.env.IDP_PORT ?? 0);
// Payments' stand-in provider (scripts/e2e-stripe.mjs), which their scenario starts on this port.
const STRIPE_PORT = Number(process.env.STRIPE_PORT ?? 0);
const PROVIDER = 'e2e';
const IDP = `http://127.0.0.1:${IDP_PORT}`;
const idp = {
    /** Who is at the provider: the id token's claims besides the protocol's own. */
    person: { sub: 'nobody' },
    /** The person refuses there: sent back with `error=access_denied`. */
    deny: false,
    /** What the token endpoint answers with; anything but 200 is the provider failing. */
    tokenStatus: 200,
    grants: new Map(),
    keys: generateKeyPairSync('ec', { namedCurve: 'P-256' }),
};
const b64url = (v) => Buffer.from(typeof v === 'string' ? v : JSON.stringify(v)).toString('base64url');
function idToken(claims) {
    const input = `${b64url({ alg: 'ES256', kid: 'k1', typ: 'JWT' })}.${b64url(claims)}`;
    return `${input}.${signWith('sha256', Buffer.from(input), { key: idp.keys.privateKey, dsaEncoding: 'ieee-p1363' }).toString('base64url')}`;
}
if (IDP_PORT) {
    const answer = (res, status, body, headers = {}) => {
        res.writeHead(status, { 'content-type': 'application/json', ...headers });
        res.end(body === undefined ? '' : JSON.stringify(body));
    };
    const server = createServer(async (req, res) => {
        const url = new URL(req.url, IDP);
        if (url.pathname === '/.well-known/openid-configuration') {
            return answer(res, 200, {
                issuer: IDP,
                authorization_endpoint: `${IDP}/authorize`,
                token_endpoint: `${IDP}/token`,
                jwks_uri: `${IDP}/jwks`,
                userinfo_endpoint: `${IDP}/userinfo`,
                id_token_signing_alg_values_supported: ['ES256'],
                code_challenge_methods_supported: ['S256'],
            });
        }
        if (url.pathname === '/jwks') return answer(res, 200, { keys: [{ ...idp.keys.publicKey.export({ format: 'jwk' }), kid: 'k1', use: 'sig', alg: 'ES256' }] });
        if (url.pathname === '/authorize') {
            const q = url.searchParams;
            const back = new URL(q.get('redirect_uri'));
            back.searchParams.set('state', q.get('state'));
            if (idp.deny) back.searchParams.set('error', 'access_denied');
            else {
                const code = randomBytes(12).toString('base64url');
                idp.grants.set(code, { challenge: q.get('code_challenge'), redirect: q.get('redirect_uri'), nonce: q.get('nonce'), client: q.get('client_id'), person: idp.person });
                back.searchParams.set('code', code);
            }
            res.writeHead(302, { location: back.href });
            return res.end();
        }
        if (url.pathname === '/token' && req.method === 'POST') {
            let body = '';
            for await (const chunk of req) body += chunk;
            if (idp.tokenStatus !== 200) return answer(res, idp.tokenStatus, { error: 'server_error' });
            const form = new URLSearchParams(body);
            const grant = idp.grants.get(form.get('code'));
            idp.grants.delete(form.get('code'));
            const verifier = form.get('code_verifier') ?? '';
            if (!grant || createHash('sha256').update(verifier).digest('base64url') !== grant.challenge || form.get('redirect_uri') !== grant.redirect) {
                return answer(res, 400, { error: 'invalid_grant' });
            }
            const now = Math.floor(Date.now() / 1000);
            const id_token = idToken({ iss: IDP, aud: grant.client, nonce: grant.nonce, iat: now, exp: now + 300, auth_time: now, ...grant.person });
            const access_token = randomBytes(12).toString('base64url');
            idp.grants.set(access_token, grant.person);
            return answer(res, 200, { id_token, access_token, token_type: 'Bearer' });
        }
        // What the server asks when the token has no email: the same person, and no more than the token said.
        if (url.pathname === '/userinfo') {
            const person = idp.grants.get((req.headers.authorization ?? '').replace(/^Bearer /, ''));
            return person ? answer(res, 200, { sub: person.sub }) : answer(res, 401, {});
        }
        return answer(res, 404, {});
    });
    await new Promise((resolve, reject) => server.once('error', reject).listen(IDP_PORT, '127.0.0.1', resolve));
    server.unref();
}
/** A session for whoever is at the provider, made as an app makes one: start, the provider's approval, the callback. */
async function providerSession(person) {
    idp.person = person;
    const started = await api('POST', `/auth/external/${PROVIDER}/start`, { client: 'native' });
    const back = new URL((await fetch(started.authorize_url, { redirect: 'manual' })).headers.get('location'));
    return api('POST', `/auth/external/${PROVIDER}/callback`, { code: back.searchParams.get('code'), state: back.searchParams.get('state'), flow: started.flow });
}

// ---------- Chrome ----------
function chromeBinary() {
    const candidates = [
        process.env.CHROME,
        '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
        '/usr/bin/google-chrome',
        '/usr/bin/google-chrome-stable',
        '/usr/bin/chromium',
        '/usr/bin/chromium-browser',
    ].filter(Boolean);
    const found = candidates.find((c) => existsSync(c));
    if (!found) throw new Error('No Chrome: set CHROME');
    return found;
}
// A Chrome already listening on CDP_PORT isn't this run's: driving it would test whatever it has open.
if (await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then(() => true, () => false)) {
    throw new Error(`Something already answers CDP on port ${CDP_PORT}: stop it, or set CDP_PORT to a free port`);
}
const profileDir = mkdtempSync(join(tmpdir(), 'una-e2e-chrome-'));
const chrome = spawn(
    chromeBinary(),
    [
        '--headless=new',
        // A desktop's mouse, which the checks drive: on a CI machine with none, headless Chrome says nothing can hover
        // (`hover: none`), and hover styles and the highlight that follows the pointer never show.
        '--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4',
        `--remote-debugging-port=${CDP_PORT}`,
        `--user-data-dir=${profileDir}`,
        '--no-first-run',
        '--no-default-browser-check',
        '--disable-renderer-backgrounding',
        '--disable-background-timer-throttling',
        '--disable-backgrounding-occluded-windows',
        '--disable-features=PasswordLeakDetection,AutofillServerCommunication',
        '--lang=en-US',
        'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
);
// The end of what Chrome says on stderr, read so the pipe never fills, and shown if it doesn't start.
let chromeSaid = '';
chrome.stderr.on('data', (chunk) => (chromeSaid = (chromeSaid + chunk).slice(-4000)));
let chromeExited = false;
let chromeExit = null;
chrome.on('exit', (code, signal) => {
    chromeExited = true;
    chromeExit = signal ?? code;
});
const removeProfile = () => {
    try {
        rmSync(profileDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {
        // Chrome may still be writing its profile as it exits; it's in the temp directory.
    }
};
/** Asks Chrome to close (Browser.close), then kills it if it hasn't gone in three seconds. */
async function stopChrome() {
    if (!chromeExited) {
        try {
            const v = await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then((r) => r.json());
            const browser = new WebSocket(v.webSocketDebuggerUrl);
            await new Promise((resolve, reject) => {
                browser.onopen = resolve;
                browser.onerror = reject;
            });
            browser.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
        } catch {
            // Not answering: killed below.
        }
        for (let i = 0; i < 30 && !chromeExited; i++) await sleep(100);
        if (!chromeExited) chrome.kill('SIGKILL');
    }
    removeProfile();
}
// However the run ends (a check that throws, an exception): never leave its Chrome running.
process.on('exit', () => {
    if (!chromeExited) chrome.kill('SIGKILL');
    removeProfile();
});
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => process.exit(130));
// A cold Chrome on a busy CI runner can take well over ten seconds to answer.
let version;
for (let i = 0; i < 300 && !version && !chromeExited; i++) {
    await sleep(100);
    version = await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`).then((r) => r.json()).catch(() => null);
}
if (!version) {
    const how = chromeExited ? `exited (${chromeExit})` : 'did not answer in 30 s';
    throw new Error(`Chrome did not start: it ${how}\n${chromeSaid.trim()}`);
}
const target = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let seq = 0;
const waits = new Map();
const handlers = new Map();
ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waits.has(msg.id)) {
        waits.get(msg.id)(msg);
        waits.delete(msg.id);
        return;
    }
    // A worker's events (its session's) go to the handlers that count for every page alone, not to a scenario's,
    // but for the requests it pauses: the outbox's writes are the sync worker's now (docs/web-offline.md, "The
    // outbox"), and a scenario that holds or drops a write holds or drops the worker's. Each paused request is
    // answered in the session it paused in (`send` looks it up).
    if (msg.sessionId) {
        if (msg.method === 'Fetch.requestPaused' && workerSessions.has(msg.sessionId)) {
            pausedIn.set(msg.params.requestId, msg.sessionId);
            for (const h of handlers.get(msg.method) ?? []) h(msg.params);
            return;
        }
        for (const h of workerHandlers.get(msg.method) ?? []) h(msg.params);
        return;
    }
    for (const h of handlers.get(msg.method) ?? []) h(msg.params);
};
/** What a page's workers report that counts as the page's: their sockets, errors and CSP refusals (below). */
const workerHandlers = new Map();
/** The page's workers' sessions, the interception a scenario asked for (enabled in each), and where each paused request is. */
const workerSessions = new Set();
let fetchPatterns = null;
const pausedIn = new Map();
/**
 * A DevTools call that hasn't answered in a minute answers an error instead, so a stuck page fails the check
 * that asked and the run goes on (one call once hung a run for fourteen hours).
 */
const CALL_TIMEOUT_MS = 60_000;
/** When the page crashed or was loaded, for what is said of a call without an answer: either takes the answer with it. */
const loads = [];
/** A DevTools call: to the page, or to `sessionId`. The page's interception is its workers' too (above). */
function send(method, params = {}, sessionId) {
    if (!sessionId && method.startsWith('Fetch.')) {
        if (method === 'Fetch.enable' || method === 'Fetch.disable') {
            fetchPatterns = method === 'Fetch.enable' ? params : null;
            for (const w of workerSessions) ws.send(JSON.stringify({ id: ++seq, method, params, sessionId: w }));
        } else if (params.requestId && pausedIn.has(params.requestId)) {
            const w = pausedIn.get(params.requestId);
            pausedIn.delete(params.requestId);
            return call(method, params, w);
        }
    }
    return call(method, params, sessionId);
}
const call = (method, params = {}, sessionId) =>
    new Promise((r) => {
        const i = ++seq;
        const asked = Date.now();
        const timer = setTimeout(() => {
            if (!waits.has(i)) return;
            waits.delete(i);
            const since = loads.filter((l) => l.at >= asked).map((l) => l.what);
            console.error(`DevTools call ${method} gave no answer in ${CALL_TIMEOUT_MS / 1000} s: ${String(params.expression ?? '').slice(0, 200)}; since then ${since.join(', ') || 'the page neither crashed nor loaded again'}`);
            r({ id: i, error: { code: -1, message: `timeout: ${method}` } });
        }, CALL_TIMEOUT_MS);
        waits.set(i, (msg) => {
            clearTimeout(timer);
            r(msg);
        });
        ws.send(JSON.stringify({ id: i, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
const on = (method, h) => handlers.set(method, [...(handlers.get(method) ?? []), h]);
const off = (method, h) => handlers.set(method, (handlers.get(method) ?? []).filter((x) => x !== h));
/** Makes `h` the only handler of `method` until the returned function is called: a scenario's own interception, whatever earlier ones left listening. */
const alone = (method, h) => {
    const before = handlers.get(method) ?? [];
    handlers.set(method, [h]);
    return () => handlers.set(method, before);
};
/**
 * Holds the next `method` request to a URL matching `urlPattern` (Fetch's pattern) until `release()`: `paused`
 * settles true once one is held, or false after `ms`. Anything else the pattern matches goes on, or with `every`
 * is held too.
 */
async function hold(method, urlPattern, ms = 8000, { every = false } = {}) {
    const held = [];
    let found;
    const paused = new Promise((r) => {
        found = r;
        setTimeout(() => r(false), ms);
    });
    const h = (p) => {
        if (p.request.method === method && (every || !held.length)) {
            held.push(p.requestId);
            found(true);
        } else void send('Fetch.continueRequest', { requestId: p.requestId });
    };
    on('Fetch.requestPaused', h);
    await send('Fetch.enable', { patterns: [{ urlPattern }] });
    return {
        paused,
        release: async () => {
            for (const requestId of held) await send('Fetch.continueRequest', { requestId });
            await send('Fetch.disable');
            off('Fetch.requestPaused', h);
        },
    };
}
async function js(expr) {
    const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result?.exceptionDetails) throw new Error(expr.slice(0, 200) + ': ' + JSON.stringify(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text));
    return r.result?.result?.value;
}
/**
 * The page at `path` as the stream would answer it with other blocks, less those of the kind `less` (null for the page as
 * it is): on the sync worker's channel, as its frames come. `drawnAnew` then says whether the page was drawn anew for it.
 */
async function pushPage(path, less) {
    await js(`window.__page = document.querySelector('[data-ui="member-page"]')`);
    return js(`(async () => {
        const bus = new BroadcastChannel('una-sync-v1');
        const k = await new Promise((r) => { bus.onmessage = (e) => e.data.k && r(e.data.k); document.dispatchEvent(new Event('visibilitychange')); setTimeout(() => r(null), 3000); });
        // What the worker's own round answers comes first.
        await new Promise((r) => setTimeout(r, 800));
        const page = await (await fetch('/api/v1/layout/resolve?platform=web&path=${path}')).json();
        for (const cell of page.cells) cell.blocks = cell.blocks.filter((b) => b.kind !== ${JSON.stringify(less)});
        bus.postMessage({ t: 'frame', k, text: JSON.stringify({ type: 'sync', data: { changes: [{ type: 'page', id: page.params.id, version: 'another', data: page }] } }) });
        setTimeout(() => bus.close(), 500);
        return !!k;
    })()`);
}
const drawnAnew = (ms) => until(`document.querySelector('[data-ui="member-page"]') && document.querySelector('[data-ui="member-page"]') !== window.__page`, ms);
async function until(expr, ms = 5000) {
    for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(25)) if (await js(`!!(${expr})`).catch(() => false)) return true;
    return false;
}

const KEYS = { Backspace: 8, Tab: 9, Enter: 13, Escape: 27, ' ': 32, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46, F6: 117, F10: 121 };
const CODES = { ' ': 'Space' };
async function key(k, { shift = false } = {}) {
    const base = { key: k, code: CODES[k] ?? k, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k], modifiers: shift ? 8 : 0 };
    const text = k === 'Enter' ? '\r' : k === ' ' ? ' ' : undefined;
    await send('Input.dispatchKeyEvent', { type: text ? 'keyDown' : 'rawKeyDown', ...base, ...(text ? { text, unmodifiedText: text } : {}) });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    await sleep(40);
}
/** Types into the focused field, as a paste of text: what's typed isn't printed. */
const typeText = (text) => send('Input.insertText', { text });
async function clickOn(selector) {
    // While a view transition runs, what is under the pointer is its picture of the page, and a press there is lost: on a
    // busy machine the transition into a page can last until the first button pressed on it.
    await until(`!document.documentElement.matches(':active-view-transition')`, 5000);
    // What is in a header stuck to the top is on screen already. Scrolling it to the middle only moves the page under
    // it, further each time it is measured, and on a phone brings the top bar back and the header down.
    const point = `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; if (!e.closest('.page-head[data-compact]')) e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); const x = r.x + r.width / 2, y = r.y + r.height / 2; return [x, y, !!document.elementFromPoint(x, y)?.closest('[data-ui="toast"], .ui-toasts')]; })()`;
    let r = await js(point);
    // Pressed once it stands still: something drawn above it a moment later (an editor's toolbar, a picture) moves it from
    // under the press.
    for (let i = 0; r && i < 40; i++) {
        await sleep(30);
        const now = await js(point);
        if (JSON.stringify(now) === JSON.stringify(r)) break;
        r = now;
    }
    if (!r) throw new Error('nothing to click: ' + selector);
    // A toast a step before left (bottom-right), or its region around it, can sit over a target at the page's
    // end, which can't be scrolled to the middle: close the toasts and wait until the target is clear, as a person would.
    if (r[2]) {
        await js(`document.querySelectorAll('[data-ui="toast"] button').forEach((b) => b.click())`);
        await until(`!document.elementFromPoint(${r[0]}, ${r[1]})?.closest('[data-ui="toast"], .ui-toasts')`, 3000);
        r = await js(point);
        if (!r) throw new Error('nothing to click: ' + selector);
    }
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: r[0], y: r[1] });
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: r[0], y: r[1], button: 'left', clickCount: 1, buttons: 1, force: 0.5 });
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: r[0], y: r[1], button: 'left', clickCount: 1 });
    await sleep(60);
}
/**
 * Picks `value` in the UI SDK select inside `field` (a selector: the field's `data-ui`, or a row holding it), as a
 * person does: its trigger opens the app's popup and the option is clicked (ui/form-controls.tsx). `opened`: its popup is open
 * already.
 */
async function pick(field, value, { opened = false } = {}) {
    const open = `document.querySelector('[data-ui="select-popup"]:popover-open')`;
    if (!opened) await clickOn(`${field} [data-ui="select-trigger"]`);
    if (!(await until(open, 5000))) throw new Error('no popup opened: ' + field);
    await clickOn(`[data-ui="select-popup"]:popover-open [role=option][data-value=${JSON.stringify(value)}]`);
    await until(`!${open}`, 3000);
}
/** What the UI SDK select inside `field` shows; after a pick, once it shows `want`, which it does a moment after its popup went. */
async function picked(field, want) {
    const shown = `document.querySelector(${JSON.stringify(`${field} .ui-select-value`)})?.textContent.trim()`;
    if (want) await until(`${shown} === ${JSON.stringify(want)}`, 5000);
    return js(`${shown} ?? null`);
}
const FOCUSED = `(() => { const e = document.activeElement; if (!e || e === document.body) return 'body';
    const name = e.getAttribute('aria-label') || e.getAttribute('name') || e.labels?.[0]?.textContent.trim() || e.textContent.trim().slice(0, 30) || e.id;
    return (e.getAttribute('role') || e.tagName.toLowerCase()) + ':' + name; })()`;
const focused = () => js(FOCUSED);
const ui = (name) => `document.querySelector('[data-ui="${name}"]')`;

/** The scenarios this run has (scripts/e2e-shards.mjs), and those it has opened. */
const SELECTED = selected();
const WHOLE = SELECTED.size === Object.keys(GROUPS).length;
const opened = new Set();
let current = null;
/** Opens the scenario group `name`: whether this run has it. The checks after it are that group's, until the next. */
function group(name) {
    if (!GROUPS[name] || opened.has(name)) throw new Error(`The group ${name} is opened twice, or scripts/e2e-shards.mjs lacks it`);
    opened.add(name);
    current = name;
    return SELECTED.has(name);
}

const results = [];
function check(scenario, name, pass, observed) {
    // A check outside its group would run in every shard, or in none.
    if (!EVERY_RUN.includes(scenario) && !(SELECTED.has(current) && GROUPS[current].includes(scenario))) throw new Error(`A check of [${scenario}] in the group ${current}: scripts/e2e-shards.mjs has it elsewhere`);
    const o = typeof observed === 'string' ? observed : JSON.stringify(observed);
    results.push({ scenario, check: name, pass: !!pass, observed: o });
    console.log(`${pass ? 'PASS' : 'FAIL'}  [${scenario}] ${name}: ${o}`);
}

await send('Page.enable');
await send('Network.enable');
// The run's page goes past the service worker a member's page registers (stage 5.2, docs/web-offline.md): what the
// scenarios hold, fail or count (chunks held back, a cold cache, the requests a page makes) is the network's, as it
// was before there was one. The offline scenario's tabs (scripts/e2e-offline.mjs) and sync's are under it.
await send('Network.setBypassServiceWorker', { bypass: true });
await send('Runtime.enable');
await send('Page.bringToFront');
await send('Emulation.setFocusEmulationEnabled', { enabled: true });
// What the page refused or threw: CSP violations and uncaught errors.
await send('Page.addScriptToEvaluateOnNewDocument', {
    source: `window.__csp = []; document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(e.violatedDirective + ' ' + (e.blockedURI || e.sample || '')));`,
});
// Every layout shift no input caused, with what moved (scripts/e2e-layout.mjs reads them).
await send('Page.addScriptToEvaluateOnNewDocument', {
    source: `window.__shifts = []; try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__shifts.push({ value: e.value, at: Math.round(e.startTime), moved: (e.sources || []).map((s) => { const n = s.node; const r = (q) => [q.x, q.y, q.width, q.height].map(Math.round).join(','); return (n && n.nodeType === 1 ? n.tagName.toLowerCase() + (n.dataset.ui ? '[' + n.dataset.ui + ']' : '') + (n.className && typeof n.className === 'string' ? '.' + n.className.trim().split(/\\s+/).join('.') : '') : n ? '#text' : '?') + '(' + r(s.previousRect) + '→' + r(s.currentRect) + ')'; }) }); }).observe({ type: 'layout-shift', buffered: true }); } catch {}`,
});
const errors = [];
// The browser logs every CSP refusal, on every page the run visits.
const refusals = [];
// And everything it logs (scripts/e2e-transitions.mjs looks for what a view transition said).
const logs = [];
on('Log.entryAdded', (p) => logs.push(`${p.entry.level}: ${p.entry.text.slice(0, 300)}`));
on('Runtime.consoleAPICalled', (p) => p.type === 'warning' && logs.push(`warning: ${p.args.map((a) => a.value ?? a.description).join(' ').slice(0, 300)}`));
on('Log.entryAdded', (p) => {
    if (/Content Security Policy/i.test(p.entry.text)) refusals.push(p.entry.text.slice(0, 200));
});
await send('Log.enable');
on('Runtime.exceptionThrown', (p) => errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text));
on('Runtime.consoleAPICalled', (p) => {
    if (p.type === 'error') errors.push(p.args.map((a) => a.value ?? a.description).join(' '));
});
const requests = [];
// And every request with its method (and body, where the browser gives it), for checks of what was sent.
const sent = [];
on('Network.requestWillBeSent', (p) => {
    requests.push(p.request.url);
    sent.push({ method: p.request.method, url: p.request.url, headers: p.request.headers, body: p.request.postData });
});
const sockets = [];
on('Network.webSocketCreated', (p) => sockets.push(p.url));
// The page's workers too: the sync worker keeps the realtime socket where it runs (docs/web-offline.md), and the
// sockets it opens, what it throws or logs as an error and what its policy refuses count as the page's. Their events
// come with their session and reach these alone: a scenario's own handlers (requests, responses, paused fetches)
// are the page's.
workerHandlers.set('Network.webSocketCreated', [(p) => sockets.push(p.url)]);
workerHandlers.set('Log.entryAdded', [(p) => /Content Security Policy/i.test(p.entry.text) && refusals.push(p.entry.text.slice(0, 200))]);
workerHandlers.set('Runtime.exceptionThrown', [(p) => errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text)]);
workerHandlers.set('Runtime.consoleAPICalled', [(p) => p.type === 'error' && errors.push(p.args.map((a) => a.value ?? a.description).join(' '))]);
// Targets aren't held at their start (a page waiting on one that is would stop answering): the worker opens its
// socket only once it loaded the core and opened its store, well after these are on.
on('Target.attachedToTarget', (p) => {
    // Sent without waiting for the answer: a worker may be gone before it gives one (its page left at once).
    if (p.targetInfo.type !== 'worker') return;
    workerSessions.add(p.sessionId);
    for (const method of ['Network.enable', 'Runtime.enable', 'Log.enable']) ws.send(JSON.stringify({ id: ++seq, method, params: {}, sessionId: p.sessionId }));
    if (fetchPatterns) ws.send(JSON.stringify({ id: ++seq, method: 'Fetch.enable', params: fetchPatterns, sessionId: p.sessionId }));
});
on('Target.detachedFromTarget', (p) => workerSessions.delete(p.sessionId));
// The writes a worker sends (the outbox's) count as the page's, for checks that count what was sent and with which key.
workerHandlers.set('Network.requestWillBeSent', [
    (p) => {
        if (p.request.method === 'GET' || !p.request.url.includes('/api/v1/') || p.request.url.endsWith('/api/v1/sync')) return;
        requests.push(p.request.url);
        sent.push({ method: p.request.method, url: p.request.url, headers: p.request.headers, body: p.request.postData });
    },
]);
await send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
on('Inspector.targetCrashed', () => loads.push({ at: Date.now(), what: 'the page crashed' }));
on('Page.frameNavigated', (p) => p.frame.parentId || loads.push({ at: Date.now(), what: `${p.frame.url} was loaded` }));
// A page leaving unsaved changes asks before it unloads (Studio's editors): accepted, and counted, so a navigation
// the script makes never waits on a dialog nobody answers.
const unloadDialogs = [];
on('Page.javascriptDialogOpening', (p) => {
    unloadDialogs.push(p.type);
    void send('Page.handleJavaScriptDialog', { accept: true });
});

async function viewport(width, height, mobile = width < 600) {
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
}
async function media({ dark = false, reduce = false } = {}) {
    await send('Emulation.setEmulatedMedia', {
        features: [
            { name: 'prefers-color-scheme', value: dark ? 'dark' : 'light' },
            { name: 'prefers-reduced-motion', value: reduce ? 'reduce' : 'no-preference' },
        ],
    });
    // The page hears of it with its next frame (index.html's inline script), unless motion was chosen there.
    await until(`!document.documentElement.dataset.motion || localStorage.getItem('una.motion') || (document.documentElement.dataset.motion === 'reduce') === ${reduce}`, 2000);
}
/** Loads `path` and waits until the app has rendered. */
async function go(path) {
    await js('window.__old = true').catch(() => {});
    requests.length = 0;
    // A pointer left where the last press was would rest on whatever the new page draws there, and a link under it has
    // its page asked for early (member/ahead.ts).
    await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 1, y: 1 });
    await send('Page.navigate', { url: BASE + path });
    if (!(await until(`!window.__old && document.documentElement.dataset.ready !== undefined`, 10000))) throw new Error(`${path} did not load: ${errors.join(' | ')}`);
    await sleep(150);
}
const loadedChunks = () => js(`performance.getEntriesByType('resource').map((r) => r.name.split('/').pop())`);
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    await sleep(350);
    const { result } = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
    writeFileSync(join(SHOTS, name + '.png'), Buffer.from(result.data, 'base64'));
}
async function signInAs(account, { code = false } = {}) {
    await go('/sign-in');
    await until(`document.querySelector('input[name=email]')`);
    await js(`document.querySelector('input[name=email]').focus()`);
    await typeText(account.email);
    await js(`document.querySelector('input[name=password]').focus()`);
    await typeText(account.password);
    await key('Enter');
    if (code) {
        if (!(await until(`document.querySelector('input[name=code]')`, 10000))) throw new Error('no code field: ' + (await js(`document.body.innerText.slice(0, 300)`)));
        await js(`document.querySelector('input[name=code]').focus()`);
        await typeText(await nextCode(account));
        await key('Enter');
    }
    if (!(await until(`${ui('member-home')}`, 8000))) throw new Error('sign-in did not reach the member home: ' + (await js(`document.body.innerText.slice(0, 300)`)));
}
async function clearSession() {
    await send('Network.clearBrowserCookies');
}
/**
 * The browser's session as `account`'s, for a scenario that goes on in one: kept when it is already, so that a whole
 * run signs in no more often than it must, and signed in when a shard starts here or the scenario before was another's.
 */
async function as(account) {
    account.id ??= (await api('GET', '/me', undefined, account.token)).account.id;
    await go('/');
    const now = await js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => (r.ok ? r.json() : null)).then((m) => m?.account?.id ?? null)`);
    if (now === account.id) return;
    await clearSession();
    await signInAs(account, { code: !!account.secret });
}

await viewport(1280, 800);
await media();

/**
 * The member app's scenarios, with what scripts/e2e-member.mjs drives the browser with. Earlier scenarios' handlers
 * for paused requests are set aside meanwhile (some are never removed, and one letting a request go on would let
 * through the request this holds). It ends signed out.
 */
let unbuiltPages;
/** Three addresses the site has a page at and the app doesn't answer (`[web] member_routes` lacks them), made once a run. */
async function unbuilt() {
    if (unbuiltPages) return unbuiltPages;
    const tag = Date.now().toString(36);
    const uris = ['one', 'two', 'three'].map((n) => `/unbuilt-${n}-${tag}`);
    await confirmed(admin);
    for (const uri of uris) await api('POST', '/admin/layout/pages', { uri, layout: 'single', title: 'Unbuilt', blocks: [{ cell: 'main', kind: 'layout.text', params: { body_html: '<p>Not in the app.</p>' } }] }, admin.token);
    return (unbuiltPages = uris);
}
async function memberScenarios() {
    const others = handlers.get('Fetch.requestPaused') ?? [];
    handlers.set('Fetch.requestPaused', []);
    await memberApp(memberCtx);
    handlers.set('Fetch.requestPaused', [...others, ...(handlers.get('Fetch.requestPaused') ?? [])]);
    await clearSession();
}
const memberCtx = { API, api, reader: other, author: member, js, until, go, key, clickOn, check, signInAs, clearSession, viewport, hold, shot, sent, sleep, ui, words, unbuilt };
/** Stage 4c's scenarios (scripts/e2e-compose.mjs). They start from no session and end with none. */
const composeScenarios = () => composeChecks({ api, verifyEmail, go, js, until, key, typeText, clickOn, check, ui, send, alone, sleep, signInAs, clearSession, viewport, sent, words, focused, shot, BASE, other, writer, admin, confirmed });
/** Stage 4e's scenarios (scripts/e2e-groups.mjs). They end in the session they started in. */
const groupScenarios = () => groupChecks({ API, api, alone, go, js, until, key, typeText, clickOn, check, ui, send, sleep, signInAs, clearSession, viewport, sent, words, focused, shot, tag, hold, pushPage, drawnAnew, other, writer, member, stand, standProfile });

// The app's own words are compiled into the server (crates/una-web/i18n). Every check compares what a page says
// with the catalog the server serves, so a binary built before the tree's keys would fail them one by one, or
// pass them with the keys shown as they are: this says so once, and nothing is stood in for what it lacks.
if (group('catalog')) {
    const tree = JSON.parse(readFileSync(new URL('../../crates/una-web/i18n/en.json', import.meta.url), 'utf8'));
    const lacking = Object.keys(tree).filter((k) => words[k] === undefined);
    check('catalog', "the server's catalog has every word of the tree's (crates/una-web/i18n): 0 keys stood in", lacking.length === 0, lacking.length ? `the binary lacks ${lacking.length} keys (${lacking.slice(0, 5).join(', ')}…): build it from this tree` : '0 keys stood in');
}

/** The member pages' forms (scripts/e2e-forms.mjs). They end in the session they started in. */
const formScenarios = () => formChecks({ API, api, go, js, until, typeText, clickOn, key, sleep, check, ui, send, signInAs, clearSession, viewport, sent, tag, writer, words });
/** Stage 4h's scenarios (scripts/e2e-messages.mjs), as whoever the browser's session is (`me`); they stay in it. */
const messageScenarios = (me) => messagesChecks({ api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, sent, words, focused, shot, tag, alone, errors, me, other, writer, admin, confirmed, stand });
/** A group's threads (scripts/e2e-threads.mjs), as whoever the browser's session is (`me`); they stay in it. */
const threadScenarios = (me) => threadChecks({ api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, words, shot, tag, errors, me, other });
/** Stage 4j's scenarios (scripts/e2e-search.mjs), as whoever the browser's session is (`me`); they stay in it. */
const searchScenarios = (me) => searchChecks({ api, go, js, until, key, typeText, clickOn, check, ui, send, sleep, viewport, sent, words, focused, tag, alone, BASE, me, other, writer });
/** Layout shift on a member's pages (scripts/e2e-layout.mjs), as whoever the browser's session is (`me`); they stay in it. */
const layoutScenarios = (me) => layoutChecks({ api, go, js, until, check, ui, send, sleep, viewport, clickOn, key, sent, me, other: me === other ? member : other });
/** View transitions on a member's pages (scripts/e2e-transitions.mjs), as whoever the browser's session is (`me`); they stay in it. */
const transitionScenarios = (me) => transitionChecks({ API, api, go, js, until, check, ui, send, sleep, viewport, clickOn, hold, key, typeText, nextCode, media, errors, logs, alone, me, other: me === other ? member : other, transitionChunk: chunkOf('src/app/transition.ts'), unbuilt });
/** The hover highlight (scripts/e2e-hover.mjs), in the owner's session, whose tabs have menus of their own; they stay in it. */
const hoverScenarios = () => hoverChecks({ js, until, go, check, send, sleep, key, clickOn, staff: true });
/** A list's rows in every frame its block may have (scripts/e2e-frames.mjs), in the owner's session; they stay in it. */
const frameScenarios = () => frameChecks({ api, admin, confirmed, js, until, go, check, send, sleep, clickOn, viewport, base: BASE });
/** A page's columns, the gap between them and the edges that resize them (scripts/e2e-columns.mjs), in the owner's session; they stay in it. */
const columnScenarios = () => columnChecks({ api, admin, confirmed, js, until, go, check, send, sleep, key, viewport });
/** The sections' one header and width (scripts/e2e-sections.mjs), in the owner's session; they stay in it. */
const sectionScenarios = () => sectionChecks({ api, admin, js, until, go, check, send, sleep, viewport, words });
/** Stage 4d's scenarios (scripts/e2e-profiles.mjs): a profile's page and People. They start from no session and end with none. */
const profileScenarios = () => profileChecks({ api, go, js, until, key, typeText, clickOn, check, ui, sleep, signInAs, clearSession, viewport, sent, send, words, focused, shot, pushPage, drawnAnew, member, other, admin, confirmed });
/** Stage 5.1's scenarios (scripts/e2e-sync.mjs): the sync worker's one socket for a browser's tabs, as the member, signed in by them; they end signed out. */
// Not as the other member: offline's and the outbox's sign-ins are most of the ten one email may have in fifteen minutes.
const syncScenarios = () => syncChecks({ api, go, js, until, key, check, ui, send, sleep, signInAs, clearSession, me: member, counterpart: other, writer, tag, BASE, CDP_PORT });
/** Stage 5.2's scenarios (scripts/e2e-offline.mjs): opening offline from the store, and its wipe. They end signed out. */
const offlineScenarios = () => offlineChecks({ api, check, send, signInAs, clearSession, words, admin, confirmed, me: other, counterpart: member, second: writer, tag, BASE, CDP_PORT });
/** Stage 5.3's scenarios (scripts/e2e-outbox.mjs): writes made offline, kept and sent once. They end signed out. */
const outboxScenarios = () => outboxChecks({ api, check, send, signInAs, clearSession, words, me: other, counterpart: member, second: writer, tag, BASE, CDP_PORT });
/** Stage 5.4's scenarios (scripts/e2e-store.mjs): pages drawn from the store, Back with no request, offline with writes in place. They end signed out. */
// As the writer, whose sign-ins the whole run spends fewest of (one email signs in ten times in fifteen minutes).
const storeScenarios = () => storeChecks({ api, check, send, signInAs, clearSession, words, me: writer, counterpart: member, tag, BASE, CDP_PORT });
/**
 * Stage 4k's scenarios (scripts/e2e-settings.mjs), last in the whole run: they end sessions and change how accounts
 * sign in. `people` are the provider scenario's accounts (Ana, with two-factor; Bea, whose address isn't confirmed),
 * which it leaves here; where that scenario didn't run, they are made here as it makes them.
 */
const people = {};
const paymentScenarios = () => paymentChecks({ send, alone, api, as, go, js, until, key, typeText, clickOn, pick, check, ui, sleep, viewport, media, words, fill, shot, clearSession, nextCode, confirmed, sent, BASE, STRIPE_PORT, admin, member, writer, editor, tag });
const settingsScenarios = () => settingsChecks({ API, api, go, js, until, key, typeText, clickOn, pick, check, ui, send, sleep, viewport, media, sent, words, focused, shot, signInAs, clearSession, nextCode, base32, verifyEmail, idp, PROVIDER: IDP_PORT ? PROVIDER : null, alone, BASE, member, pager, editor, people, tag, other, admin, confirmed });

/** Sign-up, the address confirmed, a password reset (scripts/e2e-sign-up.mjs), and a guest's way into a workspace (scripts/e2e-entry.mjs). They start from no session and end with none. */
const signUpScenarios = async () => {
    const tools = { media, viewport, register, verifyEmail, go, js, until, key, typeText, clickOn, check, ui, send, sleep, clearSession, words, fill, focused, BASE, CDP_PORT, member, admin, confirmed, api, tag, siteName: originalName };
    await signUpChecks(tools);
    await entryChecks(tools);
};

// ---------- Guest ----------
async function guestScenarios() {
    const s = 'guest';
    await clearSession();
    await go('/');
    const home = await js(`!!${ui('landing-intro')} && !!${ui('sign-in-form')} && ${ui('sign-in-link')}?.textContent.trim()`);
    check(s, "a guest sees the landing (its intro and sign-in form) at / and the header's sign-in link", home === words['menu.sign_in'], home);
    const me = requests.filter((u) => u.endsWith('/api/v1/me'));
    check(s, 'a guest asks for no /me: there is no session cookie', me.length === 0, `${me.length} requests`);
    const chunks = await loadedChunks();
    check(s, 'the first load has no Studio chunk and no UI SDK chunk', !chunks.includes(STUDIO_CHUNK) && !chunks.some((c) => UI_CHUNKS.includes(c)), chunks.filter((c) => c.endsWith('.js')).join(', '));
    const lang = await js(`[document.documentElement.lang, document.documentElement.dir]`);
    check(s, 'lang and dir come from the catalog', lang[0] === 'en' && lang[1] === 'ltr', lang);
    await shot('guest-home-1280-light');
    const homeTitle = await js('document.title');
    check(s, "the guest home's title welcomes to the site, as UNA's", homeTitle === words['page.home.welcome'].replace('{site}', originalName), homeTitle);

    // The skip link: the first Tab, and Enter moves focus to the page, so the next Tab is inside it.
    await key('Tab');
    const skip = await focused();
    await key('Enter');
    const onMain = await js(`document.activeElement?.id ?? null`);
    await key('Tab');
    const inside = await js(`!!document.activeElement?.closest('main')`);
    check(s, 'the skip link is the first Tab; Enter focuses the page, and the next Tab lands inside it', skip.includes(words['web.skip']) && onMain === 'main' && inside, { skip, onMain, next: await focused() });

    // A section's list for a guest: Display, and no way to save a view, which needs an account (layout.save_views).
    await go('/discussions');
    const listed = await until(`${ui('list-display-trigger')}`, 10000);
    await clickOn('[data-ui="list-display-trigger"]');
    await until(`document.querySelector('[data-name="sort"] [data-value="recent"]')`, 8000);
    await clickOn('[data-name="sort"] [data-value="recent"]');
    await until(ui('list-views-reset'), 8000);
    const offers = await js(`[...document.querySelectorAll('[data-ui="list-views-foot"] button')].map((b) => b.dataset.ui).join()`);
    await clickOn('[data-ui="list-views-reset"]');
    const whole = await until(`location.search === '' && !${ui('list-display')}`, 8000);
    check(s, "a guest changes what a section's list shows and resets it, and isn't offered to save a view", !!listed && offers === 'list-views-reset' && !!whole, { listed, offers, whole });
    // Search in place is a guest's too (lists/search.tsx); an answer that comes after it was cleared is dropped.
    const listRows = () => js(`document.querySelectorAll('.block-discussion_list [data-id]').length + (document.querySelector('[data-ui="list-empty"][data-searched]') ? ' searched' : ' whole')`);
    const allRows = await listRows();
    await clickOn('[data-ui="page-header-search"]');
    await until(`document.activeElement === ${ui('list-search-field')}`, 4000);
    const answer = await hold('GET', '*/layout/resolve*');
    await send('Input.insertText', { text: 'zzqx' });
    const searchedFor = await until(`new URLSearchParams(location.search).get('q') === 'zzqx'`, 4000);
    await sleep(200);
    await key('Escape');
    const cleared = await until(`location.search === '' && !${ui('list-search-field')}`, 4000);
    const wasHeld = await answer.paused;
    await answer.release();
    await sleep(700);
    const keptRows = await listRows();
    check(s, 'a guest searches a list in place, and an answer that comes after the search was cleared changes nothing', allRows.endsWith('whole') && searchedFor && wasHeld && cleared && keptRows === allRows, { allRows, searchedFor, wasHeld, cleared, keptRows });

    // The site's footer (frame/footer.tsx): the full one for guests, from the footer menu, in una-rs's HTML and the
    // app's alike, the one contentinfo landmark, last in the page and at the window's bottom when the page is shorter.
    const served = await (await fetch(BASE + '/about')).text();
    await go('/about');
    const footer = await until(`${ui('site-footer')}?.dataset.style === 'full' && ${ui('site-footer')}.querySelectorAll('nav a').length > 0`, 10000);
    const drawn = await js(`(() => { const f = ${ui('site-footer')}; return { links: [...f.querySelectorAll('nav a')].map((a) => a.getAttribute('href')), copyright: f.querySelector('.site-footer-copyright')?.textContent ?? '', powered: !!f.querySelector('.site-footer-powered'), bottom: Math.round(f.getBoundingClientRect().bottom + scrollY), end: Math.max(document.documentElement.scrollHeight, innerHeight), landmarks: [...document.querySelectorAll('footer')].filter((e) => !e.closest('article, aside, main, nav, section')).length }; })()`);
    check(
        s,
        "a guest's page ends with the full footer: the footer menu's links, the copyright line and Powered by UNA, at the end of the page or the window's bottom, in the server's HTML too",
        footer &&
            ['/about', '/terms', '/privacy', '/contact'].every((h) => drawn.links.includes(h)) &&
            drawn.copyright.includes(String(new Date().getFullYear())) &&
            drawn.powered &&
            Math.abs(drawn.end - drawn.bottom) <= 1 &&
            drawn.landmarks === 1 &&
            served.includes('<footer class="site-footer" data-style="full"') &&
            served.includes('data-ui="footer-theme"') &&
            served.includes('data-ui="footer-access"'),
        drawn,
    );

    // The header, a wide page and the footer are one column (`--site-width`), wider than it and narrower.
    const edges = [];
    for (const width of [1600, 1100]) {
        await viewport(width, 800);
        await go('/posts');
        await until(`document.querySelector('.layout-page[data-width="wide"]') && document.querySelector('.site-footer-inner')?.offsetWidth`, 10000);
        edges.push(await js(`['header.bar', '.layout-page', '.site-footer-inner'].map((q) => { const e = document.querySelector(q), r = e.getBoundingClientRect(), c = getComputedStyle(e); return [Math.round(r.left + parseFloat(c.paddingLeft)), Math.round(r.right - parseFloat(c.paddingRight))]; })`));
    }
    check(s, "a visitor's header, page and footer have the same edges", edges.every(([bar, ...rest]) => rest.every((e) => e.join() === bar.join())), edges);
    await viewport(1280, 800);
    await go('/about');

    // The footer's display tools (frame/display-tools.tsx), by keyboard: Enter opens the theme's menu above its button
    // with focus inside, choosing Dark sets it and closes the menu, and focus goes back to the button.
    await until(`(${ui('footer-theme')}?.getAttribute('aria-label') ?? '').includes(':')`, 10000);
    await js(`${ui('footer-theme')}.focus()`);
    await key('Enter');
    const themeMenu = await until(`document.activeElement?.closest('[role=menu]')`, 5000);
    const above = await js(`document.querySelector('[role=menu]').getBoundingClientRect().bottom <= document.querySelector('.site-footer-tools').getBoundingClientRect().top + 1`);
    await clickOn('[role=menu] [data-value="dark"]');
    const darkened = await until(`document.documentElement.dataset.theme === 'dark' && !document.querySelector('[role=menu]')`, 3000);
    const back = await js(`!!document.activeElement?.closest('.site-footer-tools')`);
    check(s, "the footer's theme menu opens above its button by keyboard, chooses Dark, closes and gives focus back", themeMenu && above && darkened && back, { above, darkened, back: await focused() });
    await key('Enter');
    await until(`document.activeElement?.closest('[role=menu]')`, 5000);
    const themes = await js(`[...document.querySelectorAll('[role=menu] [role=menuitemradio]')].map((e) => ({ value: e.dataset.value, checked: e.getAttribute('aria-checked'), current: 'current' in e.dataset, icon: !!e.querySelector('.u-menu-row-chip > svg') }))`);
    check(s, 'the theme menu lists Light, Dark and System, each with its icon, the one chosen marked', themes.map((r) => r.value).join() === 'light,dark,system' && themes.every((r) => r.icon && r.current === (r.value === 'dark') && r.checked === String(r.value === 'dark')), themes);
    // On a phone the footer centres its words, and the popup in it doesn't take that on.
    await viewport(390, 844);
    const aligned = await js(`['.site-footer-inner', '[role=menu]'].map((q) => getComputedStyle(document.querySelector(q)).textAlign)`);
    check(s, "on a phone the footer is centred and its menu's words start at the edge", aligned.join() === 'center,start', aligned);
    await viewport(1280, 800);
    await key('Escape');
    await until(`!document.querySelector('[role=menu]')`, 3000);
    await js(`localStorage.removeItem('una.theme'); delete document.documentElement.dataset.theme`);

    // The accessibility menu: three switches, each showing what applies now (the choice, else the device's) and keeping
    // the opposite when turned, so Off wins over a device that reduces motion (app/access.ts).
    await media({ reduce: true });
    const followed = await until(`document.documentElement.dataset.motion === 'reduce'`, 3000);
    await clickOn('[data-ui="footer-access"]');
    await until(`document.activeElement?.closest('[role=menu]')`, 5000);
    const switches = () => js(`Object.fromEntries([...document.querySelectorAll('[role=menu] [role=menuitemcheckbox]')].map((e) => [e.dataset.value, e.getAttribute('aria-checked') === 'true' && 'checked' in e.querySelector('.ui-switch').dataset]))`);
    const root = () => js(`({ motion: document.documentElement.dataset.motion, contrast: document.documentElement.dataset.contrast ?? null, density: document.documentElement.dataset.density ?? null, dur: getComputedStyle(document.documentElement).getPropertyValue('--dur').trim(), keptMotion: localStorage.getItem('una.motion'), keptContrast: localStorage.getItem('una.contrast') })`);
    const before = { ...(await switches()), ...(await root()) };
    check(s, 'the accessibility menu has three switches, Reduce motion on because the device asks for it', followed && Object.keys(await switches()).join() === 'contrast,motion,density' && before.motion === 'reduce' && before.keptMotion === null && (await switches()).motion && !(await switches()).contrast && /^0m?s$/.test(before.dur), before);
    await clickOn('[role=menu] [data-value="motion"]');
    await until(`localStorage.getItem('una.motion') === 'full'`, 2000);
    const moving = { on: await switches(), ...(await root()), open: await js(`!!document.querySelector('[role=menu]')`) };
    check(s, 'turning Reduce motion off wins over the device, and the menu stays open', moving.motion === 'full' && moving.keptMotion === 'full' && !moving.on.motion && !/^0m?s$/.test(moving.dur) && moving.open, moving);
    await clickOn('[role=menu] [data-value="contrast"]');
    await until(`localStorage.getItem('una.contrast') === 'more'`, 2000);
    const strong = { on: await switches(), ...(await root()) };
    await clickOn('[role=menu] [data-value="contrast"]');
    await until(`localStorage.getItem('una.contrast') === 'less'`, 2000);
    const soft = { on: await switches(), ...(await root()) };
    check(s, 'Increase contrast turns on and off, each kept', strong.on.contrast && strong.contrast === 'more' && !soft.on.contrast && soft.contrast === 'less', { strong, soft });
    // Another tab's choice, as the browser tells this one.
    await js(`localStorage.setItem('una.motion', 'reduce'); dispatchEvent(new StorageEvent('storage', { key: 'una.motion' }))`);
    const told = await until(`document.documentElement.dataset.motion === 'reduce' && document.querySelector('[role=menu] [data-value="motion"]').getAttribute('aria-checked') === 'true'`, 2000);
    // Without a choice it follows the device as it changes.
    await js(`localStorage.removeItem('una.motion'); localStorage.removeItem('una.contrast'); dispatchEvent(new StorageEvent('storage', { key: null }))`);
    await media();
    const follows = await until(`document.documentElement.dataset.motion === 'full' && !('contrast' in document.documentElement.dataset) && document.querySelector('[role=menu] [data-value="motion"]').getAttribute('aria-checked') === 'false'`, 2000);
    check(s, "another tab's choice applies at once, and with no choice the switches follow the device", told && follows, { told, follows, now: await root() });
    await key('Escape');
    await until(`!document.querySelector('[role=menu]')`, 3000);

    // The footer stays as the app draws the next pages: a guest's first page came whole from una-rs, so it never waits
    // for it to settle, and the pages after it mustn't wait for a settling that never comes.
    const shown = `(${ui('site-footer')} && !${ui('site-footer')}.hasAttribute('data-settling') && getComputedStyle(${ui('site-footer')}).display !== 'none')`;
    await clickOn('[data-ui="site-footer"] a[href="/terms"]');
    const onTerms = await until(`location.pathname === '/terms' && ${shown}`, 5000);
    await clickOn(`header.bar a[href="/"]`);
    const onHome = await until(`location.pathname === '/' && ${shown}`, 5000);
    check(s, "a guest's footer stays on the pages the app draws after the server's first one", onTerms && onHome, { path: await js('location.pathname'), settling: await js(`${ui('site-footer')}?.hasAttribute('data-settling') ?? null`) });

    await go('/studio');
    await until(ui('studio-sign-in'));
    const gate = await js(`${ui('studio-sign-in')}?.getAttribute('href')`);
    check(s, '/studio asks a guest to sign in, and comes back after', gate === '/sign-in?next=%2Fstudio', gate);
    const after = await loadedChunks();
    check(s, '/studio loads no Studio chunk for a guest', !after.includes(STUDIO_CHUNK), after.filter((c) => c.startsWith('studio')).join(', ') || 'none');

    await go('/no-such-page');
    const nf = await until(ui('not-found'));
    check(s, 'an unknown path shows the not-found page', nf, await js(`document.querySelector('h1')?.textContent`));
    const nfTitle = await js('document.title');
    check(s, 'and names it in the title', nfTitle === `${words['web.not_found.title']} · ${originalName}`, nfTitle);
    const answered = `fetch(location.href).then((r) => r.status + ' ' + r.headers.get('x-robots-tag'))`;
    check(s, 'una-rs answers it 404, for no search engine to keep', (await js(answered)) === '404 noindex', await js(answered));
    check(s, 'with the frame around it, and a way home', await js(`!!document.querySelector('header.bar') && !!${ui('not-found')}.querySelector('a[href="/"]')`), await js(`${ui('not-found')}?.innerHTML`));

    // Wrong password: the problem is worded from the catalog by its code.
    await go('/sign-in');
    // The form waits for what discovery says the site signs people in with.
    await until(`document.querySelector('input[name=email]')`);
    const signInTitle = await js('document.title');
    check(s, 'the sign-in page names itself in the title', signInTitle === `${words['page.sign_in']} · ${originalName}`, signInTitle);
    await js(`document.querySelector('input[name=email]').focus()`);
    await typeText(member.email);
    await js(`document.querySelector('input[name=password]').focus()`);
    await typeText('not the password');
    await key('Enter');
    await until(ui('form-error'));
    const wrong = await js(`${ui('form-error')}?.textContent.trim()`);
    check(s, 'a wrong password shows problem.invalid_credentials from the catalog', wrong === words['problem.invalid_credentials'], wrong);
}

if (group('guest')) await guestScenarios();
if (group('landing')) await landingScenarios();

/**
 * `/` is a page per audience (docs/web-frame.md, "The root page"): guests the landing at /home, members the page Studio
 * names (their dashboard by default; this run's site gives them the feed). Signing in on the landing's own form leads to
 * the member's `/`; a member opening /home sees the landing with a way to their dashboard. Ends signed out.
 */
async function landingScenarios() {
    const s = 'landing';
    await clearSession();
    const served = await (await fetch(BASE + '/')).text();
    check(s, "una-rs renders the landing at / with the sign-in form posting, so a password never goes into a URL", served.includes('data-ui="landing-intro"') && /<form[^>]*method="post"[^>]*data-ui="sign-in-form"/.test(served), served.match(/<form[^>]*>/)?.[0] ?? null);
    await go('/');
    await until(`${ui('sign-in-form')}?.querySelector('input[name=email]')`, 5000);
    await js(`${ui('sign-in-form')}.querySelector('input[name=email]').focus()`);
    await typeText(member.email);
    await js(`${ui('sign-in-form')}.querySelector('input[name=password]').focus()`);
    await typeText(member.password);
    await key('Enter');
    const signedIn = await until(`location.pathname === '/' && !!${ui('member-home')}`, 8000);
    check(s, "signing in on the landing's form leads to the member's /", signedIn, await js(`[location.pathname, document.body.innerText.slice(0, 200)]`));
    await go('/home');
    const landing = await until(`!!${ui('landing-dashboard')} && !${ui('sign-in-form')}`, 8000);
    check(s, 'a member opening /home sees the landing, with a way to their dashboard in place of the sign-in form', landing, await js(`document.querySelector('main')?.innerHTML.slice(0, 900) ?? null`));
    await confirmed(admin);
    await api('PUT', '/admin/settings/navigation', { member_home: '/dashboard' }, admin.token);
    await go('/');
    const tiles = await until(`${ui('dashboard-tiles')}?.querySelectorAll('a.dashboard-tile').length > 0 && !!${ui('member-home')}`, 8000);
    check(s, "a site's default gives members their dashboard at /, its tiles leading to their pages", tiles, await js(`document.body.innerText.slice(0, 200)`));
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed' }, admin.token);
    await clearSession();
}

// ---------- Sign-up, and the pages its mail and a forgotten password lead to ----------
if (group('sign-up')) await signUpScenarios();

// ---------- Member: sign in, home, the menu, the profile switcher, sign out ----------
if (group('account')) {
    const s = 'member';
    await clearSession();
    await signInAs(member);
    const who = await js(`document.querySelector('.account-name')?.textContent`);
    check(s, 'signing in reaches the member home, which says who you are', who === 'Mira Member', who);
    const cookies = await js(`document.cookie.split('; ').map((c) => c.split('=')[0])`);
    check(s, 'the session cookie is HttpOnly: script sees only una_csrf', cookies.includes('una_csrf') && !cookies.includes('una_session'), cookies);
    const live = await until(`${ui('live')}?.textContent === 'Connected'`, 8000);
    check(s, 'the realtime socket says hello and gets a sync frame', live, { text: await js(`${ui('live')}?.textContent`), sockets });
    check(s, 'it is the API socket on the same origin', sockets.some((u) => u === BASE.replace('http', 'ws') + '/api/v1/realtime'), sockets);
    // The shell names the worker only when the build has one; without it no page asks for its script.
    const named = await js(`document.querySelector('meta[name="una-sync-worker"]')?.content ?? null`);
    const started = await js(`performance.getEntriesByType('mark').filter((m) => m.name.startsWith('una-sync-')).map((m) => m.name)`);
    check(
        s,
        SYNC_WORKER ? 'the shell names the sync worker, and the page leads it' : 'a build without the sync worker names none, and no page asks for its script',
        SYNC_WORKER ? named === '/' + SYNC_WORKER && started.includes('una-sync-leader') : named === null && started.length === 0,
        { named, started },
    );
    const studioLink = await js(`!!${ui('nav-studio')}`);
    check(s, 'a member without Studio permissions sees no Studio link', !studioLink, studioLink);

    // The account menu, by keyboard.
    await js(`${ui('menu-trigger')}.focus()`);
    await key('Enter');
    const opened = await until(`document.querySelector('[role=menu]') && document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
    const items = await js(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].map((e) => e.getAttribute('role') + ':' + e.textContent.trim())`);
    check(s, 'Enter on the account button loads and opens the menu, focus on its first item', opened, { focus: await focused(), items });
    const trig = await js(`(() => { const t = ${ui('menu-trigger')}; return [t.getAttribute('aria-haspopup'), t.getAttribute('aria-expanded')]; })()`);
    check(s, 'the button says it opens a menu, and that it is open', trig[0] === 'menu' && trig[1] === 'true', trig);
    const first = await focused();
    await key('ArrowDown');
    const second = await focused();
    await key('End');
    const last = await focused();
    await key('Home');
    const home = await focused();
    // The menu ends with its foot's display tools (frame/display-tools.tsx), Accessibility last, as UNA's popup ends with its footer.
    const lastTool = words['web.display.accessibility'];
    check(s, 'ArrowDown, End and Home move through the items, the foot last', second !== first && last.includes(lastTool) && home === first, [first, second, last, home]);
    await key('ArrowUp');
    const wrapped = await focused();
    check(s, 'ArrowUp from the first item wraps to the last', wrapped.includes(lastTool), wrapped);
    await key('Escape');
    await until(`!document.querySelector('[role=menu]')`);
    const back = await js(`document.activeElement === ${ui('menu-trigger')}`);
    check(s, 'Escape closes the menu and gives focus back to its button', back, await focused());

    if (memberProfiles > 1) {
        const switches = items.filter((i) => i.startsWith('menuitem:'));
        check(s, 'the menu lists the other profiles to switch to as clickable rows', switches.length >= 1, items);
        await key('Enter');
        await until(`document.querySelector('[role=menu]')`);
        const other = await js(`document.querySelector('[data-ui="menu-item"][data-value^="switch:"]')?.dataset.value ?? null`);
        await clickOn(`[data-ui="menu-item"][data-value="${other}"]`);
        const switched = await until(`document.querySelector('.account-name')?.textContent === 'Mira Studio Co'`, 5000);
        check(s, 'choosing the other profile switches the session to it', switched, { other, who: await js(`document.querySelector('.account-name')?.textContent`) });
        await key('Escape');
        const list = await js(`[...document.querySelectorAll('[data-ui="profiles"] li')].length`);
        check(s, 'the home lists both profiles', list === 2, list);
    }

    // The home's own switch: focus ends on the profiles' heading, above the row now marked Active, not on the body.
    if (memberProfiles > 1) {
        await js(`document.querySelector('[data-ui="profiles"] button').focus()`);
        await key('Enter');
        const back = await until(`document.querySelector('.account-name')?.textContent === 'Mira Member'`, 5000);
        const at = await js(`document.activeElement === ${ui('profiles-title')}`);
        check(s, "the home's switch button switches back, and focus moves to the list's heading", back && at, await focused());
    }

    // Before the menu's chunk has loaded, ArrowDown and ArrowUp on its button open it, focus on the first item or the last.
    for (const [arrow, want] of [
        ['ArrowDown', (f, list) => f === list[0]],
        ['ArrowUp', (f) => f.includes(words['web.display.accessibility'])],
    ]) {
        await go('/');
        await js(`${ui('menu-trigger')}.focus()`);
        await key(arrow);
        const opened = await until(`document.querySelector('[role=menu]') && document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
        const f = await focused();
        const list = await js(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].map((e) => e.getAttribute('role') + ':' + e.textContent.trim())`);
        check(s, `${arrow} on the account button, before its chunk loads, opens the menu at the ${arrow === 'ArrowDown' ? 'first' : 'last'} item`, opened && want(f, list), { focus: f, menu: await js(`!!document.querySelector('[role=menu]')`) });
        await key('Escape');
        await until(`!document.querySelector('[role=menu]')`);
    }

    // A count that changes while the menu is open (the stream's badges, which can land just as it opens) leaves
    // focus where it was: the menu's entries are built again, and its items stay.
    {
        await js(`${ui('menu-trigger')}.focus()`);
        await key('ArrowDown');
        await until(`document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
        const was = await focused();
        const counts = `[...document.querySelectorAll('[role=menu] .badge')].map((b) => b.textContent).join()`;
        // The stream's count first (Yuri's follow), which can land after the menu opened, so the one raised is the request's.
        await until(`${counts} !== ''`, 15000);
        const before = await js(counts);
        await api('POST', `/profiles/${miraProfile}/friend`, {}, other.token);
        const changed = await until(`${counts} !== ${JSON.stringify(before)}`, 15000);
        const now = await focused();
        check(s, 'a count that changes while the menu is open leaves focus on its item', changed && now === was, { was, now, counts: [before, await js(counts)] });
        await key('Escape');
        await until(`!document.querySelector('[role=menu]')`);
        // As it was: no request, and its notification read, so Yuri's follow is her one unread notification again.
        await api('DELETE', `/profiles/${miraProfile}/friend`, undefined, other.token);
        let requested = [];
        for (let i = 0; i < 50 && !requested.length; i++, await sleep(200))
            requested = (await api('GET', '/notifications?limit=20', undefined, member.token)).items.filter((n) => n.kind === 'graph.friend_requested' && !n.read);
        if (requested.length) await api('POST', '/notifications/read', { ids: requested.map((n) => n.id) }, member.token);
    }

    // Sign out from the menu.
    await js(`${ui('menu-trigger')}.focus()`);
    await key('ArrowUp');
    // Up from the foot's tools to Sign out, just above them.
    await until(`document.activeElement?.getAttribute('role')?.startsWith('menuitem')`, 5000);
    for (let i = 0; i < 5 && !(await focused()).includes('Sign out'); i++) await key('ArrowUp');
    await until(`document.activeElement?.textContent.includes('Sign out')`);
    await key('Enter');
    const out = await until(`${ui('guest-home')}`, 5000);
    const gone = await js(`document.cookie.includes('una_csrf=')`);
    check(s, 'Sign out ends the session: the guest home, no CSRF cookie', out && !gone, { cookie: gone });
    const toast = await until(`${ui('toast')}?.textContent.includes('Signed out')`, 4000);
    check(s, 'a toast says so', toast, await js(`${ui('toast')}?.textContent ?? null`));
    // UI SDK's announcer: a polite and an assertive live region of the page's, which a toast's words go into.
    const said = await until(`[...document.querySelectorAll('body > [aria-live=polite]')].some((e) => e.textContent.includes('Signed out'))`, 2000);
    const regions = await js(`[...document.querySelectorAll('body > [aria-live]')].map((e) => e.getAttribute('aria-live') + ':' + e.textContent)`);
    check(s, 'the toast is announced through a polite live region, and an assertive one is there for errors', said && regions.some((r) => r.startsWith('assertive:')), regions);
    await js(`document.querySelector('[data-ui="guest-home"] a').focus()`);
    const from = await focused();
    await key('F6');
    const intoRegion = await until(`document.activeElement?.closest('.ui-toasts')`, 2000);
    const regionFocus = await focused();
    await key('F6');
    const backTo = await focused();
    check(s, 'F6 moves focus into the toast region, and F6 again back where it was', intoRegion && backTo === from, { from, inside: regionFocus, back: backTo });
    await js(`document.querySelector('a[href="/studio"]') === null`);
}

// ---------- A member without Studio permissions at /studio ----------
if (group('studio-denied')) {
    const s = 'studio-denied';
    await clearSession();
    await signInAs(member);
    await go('/studio');
    await until(ui('not-found'));
    const text = await js(`document.querySelector('h1')?.textContent`);
    const chunks = await loadedChunks();
    check(s, 'a member without access is told so, and loads no Studio code', text === "Studio isn't open to you" && !chunks.includes(STUDIO_CHUNK), text);
    await clearSession();
}

// ---------- Another tab signs in as someone else: this one finds out on its next write ----------
if (group('two-tabs')) {
    const s = 'two-tabs';
    await clearSession();
    await signInAs(member);
    for (const c of await webCookies(other)) await send('Network.setCookie', { name: c.name, value: c.value, url: BASE, path: '/', httpOnly: c.httpOnly, sameSite: 'Lax' });
    // A write with the token this tab holds, the old session's: refused, and the page asks who is signed in now.
    await js(`document.querySelector('[data-ui="profiles"] button')?.focus()`);
    await key('Enter');
    // The name can change (the hook reloads /me, or the worker sees the other account) before the toast is drawn: wait for both.
    const now = await until(`document.querySelector('.account-name')?.textContent === 'Yuri Other'`, 6000);
    await until(`${ui('toast')}?.textContent.includes(${JSON.stringify(words['problem.csrf_failed'])})`, 6000);
    const said = await js(`${ui('toast')}?.textContent ?? null`);
    check(s, 'a write refused csrf_failed shows who is signed in now, and says why the write failed', now && said?.includes(words['problem.csrf_failed']), { who: await js(`document.querySelector('.account-name')?.textContent`), toast: said });
    await clearSession();
}

// ---------- Pages una-rs renders for guests (docs/web-public.md) ----------
if (group('public')) {
    const s = 'public';
    await clearSession();
    const served = await fetch(BASE + '/updates');
    const html = await served.text();
    check(
        s,
        'una-rs renders /updates for guests: the feed in HTML and its data, cacheable by a CDN',
        served.status === 200 && html.includes('data-public') && html.includes('class="block block-feed"') && html.includes('id="una-page"') && served.headers.get('cache-control')?.includes('s-maxage=60'),
        { status: served.status, cache: served.headers.get('cache-control'), tags: served.headers.get('cache-tag') },
    );
    const before = errors.length;
    await go('/updates');
    const took = await js(`[!document.querySelector('[data-public]'), document.querySelectorAll('.block-feed .activity').length]`);
    const asked = requests.filter((u) => u.includes('/api/v1/layout/resolve'));
    check(s, "the app takes the page over from its data: the server's markup replaced by the same blocks, the page not asked for again", took[0] && took[1] > 0 && asked.length === 0, { took, asked: asked.length });
    check(s, 'no script error while taking the page over', errors.length === before, errors.slice(before));
    await shot('public-updates-1280-light');
    requests.length = 0;
    await clickOn('.block-feed a.author');
    const profile = await until(`document.querySelector('.page-head[data-subject="profile"] h1')`, 6000);
    const next = requests.filter((u) => u.includes('/api/v1/layout/resolve'));
    check(s, 'a link followed in the app asks for the next page, which its components show', profile && next.length === 1, { profile, asked: next.length, path: await js('location.pathname') });

    // Loaded at its address, a page about someone keeps the server's title once taken over: a crawler that
    // runs the script indexes the same one.
    const at = await js('location.pathname');
    const titles = async (path) => {
        const head = /<title>([^<]*)<\/title>/.exec(await (await fetch(BASE + path)).text())?.[1] ?? '';
        const served = head.replace(/&#39;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
        await go(path);
        await until(`!document.querySelector('[data-public]') && document.querySelector('.page-head[data-subject="profile"] h1')`, 6000);
        return { served, now: await js('document.title') };
    };
    const own = await titles(at);
    check(s, "a profile's page keeps the server's title after the takeover", own.served !== '' && own.now === own.served, own);

    // So does one with a group an admin chose beside the person, first in the page, whether or not the group is there.
    const club = await api('POST', '/groups', { display_name: 'Beside the person' }, admin.token);
    await confirmed(admin);
    for (const [how, id] of [['there', club.id], ['gone', '1']]) {
        const uri = `/beside-${how}-${tag}/{id}`;
        const blocks = [{ cell: 'side', kind: 'groups.view', params: { id } }, { cell: 'main', kind: 'identity.profile', params: {} }];
        const page = await api('POST', '/admin/layout/pages', { uri, layout: 'sidebar_left', title: 'Beside', blocks }, admin.token);
        const named = await titles(uri.replace('{id}', at.split('/').pop()));
        check(s, `a person's page is named by the person, by the server and once taken over, with a group beside them that is ${how}`, named.served === own.served && named.now === named.served, named);
        await api('DELETE', `/admin/layout/pages/${page.id}`, undefined, admin.token);
    }
    await api('DELETE', `/groups/${club.id}`, undefined, admin.token);

    // UNA's old links, which imported posts keep as they were, lead where una-rs redirects them when clicked
    // in the page, as on a full load: a .php address is left to the browser, and a friendly link the layout
    // doesn't know (a module's home) is loaded from the server once, not shown as not found. With a #fragment
    // too (a comment's anchor): the same address but for the fragment is no load to `location.replace`.
    for (const href of ['/page.php?i=persons-home', '/persons-home', '/persons-home#top']) {
        await js(`(() => { const a = document.createElement('a'); a.href = ${JSON.stringify(href)}; a.id = 'old-una-link'; a.textContent = 'old'; (document.querySelector('main') ?? document.body).prepend(a); })()`);
        await js('window.__old = true');
        await clickOn('#old-una-link');
        const landed = await until(`!window.__old && location.pathname === '/people' && document.documentElement.dataset.ready !== undefined && !${ui('not-found')}`, 10000);
        check(s, `an old UNA link clicked in the page (${href}) lands on the page una-rs redirects it to`, landed, {
            path: await js('location.pathname'),
            reloaded: !(await js('window.__old === true')),
            notFound: await js(`!!${ui('not-found')}`),
        });
        await go(at);
    }
    // A link to nothing, clicked in the page, is loaded once and then shows the not-found page: no loop, and no
    // empty page for one with a #fragment.
    for (const href of ['/no-such-page-in-the-page', '/no-such-page-in-the-page#x']) {
        await js(`(() => { const a = document.createElement('a'); a.href = ${JSON.stringify(href)}; a.id = 'old-una-link'; a.textContent = 'none'; (document.querySelector('main') ?? document.body).prepend(a); })()`);
        await js('window.__old = true');
        await clickOn('#old-una-link');
        const missing = await until(`!window.__old && document.documentElement.dataset.ready !== undefined && ${ui('not-found')}`, 10000);
        await js('window.__loaded = true');
        await sleep(500);
        check(s, `a link to nothing clicked in the page (${href}) is loaded once and shows the not-found page`, missing && (await js('window.__loaded === true')), {
            at: await js('location.pathname + location.hash'),
            reloaded: !(await js('window.__old === true')),
            main: await js(`document.querySelector('main')?.innerText.trim().slice(0, 80) ?? null`),
        });
        await go(at);
    }
    // Back and Forward to such an entry (one the page made, which the server never answered) load it the same way.
    for (const [href, lands] of [['/persons-home#top', `location.pathname === '/people' && !${ui('not-found')}`], ['/no-such-page-in-the-page#x', `!!${ui('not-found')}`]]) {
        await js(`(() => { history.pushState(history.state, '', ${JSON.stringify(href)}); history.pushState(history.state, '', ${JSON.stringify(at)}); window.__old = true; history.back(); })()`);
        const landed = await until(`!window.__old && document.documentElement.dataset.ready !== undefined && ${lands}`, 10000);
        check(s, `Back to an entry of the page's own at ${href} loads it from the server`, landed, {
            at: await js('location.pathname + location.hash'),
            reloaded: !(await js('window.__old === true')),
            notFound: await js(`!!${ui('not-found')}`),
        });
        await go(at);
    }

    // A member's shell carries who they are and the page as they see it: no /me, no resolve after the script.
    await signInAs(member);
    await go('/settings');
    const me = requests.filter((u) => u.endsWith('/api/v1/me'));
    const page = requests.filter((u) => u.includes('/api/v1/layout/resolve'));
    check(s, "a member's first page asks for neither /me nor the page: the shell carried both", me.length === 0 && page.length === 0, { me: me.length, page: page.length });
    await clearSession();
}

// ---------- /me failing at boot (a restart): not taken for a guest ----------
if (group('me-unknown')) {
    const s = 'me-unknown';
    await clearSession();
    await signInAs(admin, { code: true });
    let failing = true;
    const failMe = async (p) => {
        if (p.responseStatusCode !== undefined) {
            // The page itself: una-rs's shell for a signed-in browser carries /me (una-first), which
            // would spare the app the request that fails here. Without it, as when una-rs's own /me
            // failed, the app asks.
            const r = await send('Fetch.getResponseBody', { requestId: p.requestId });
            let body = r.result.base64Encoded ? Buffer.from(r.result.body, 'base64').toString() : r.result.body;
            if (failing) body = body.replace(/<script type="application\/json" id="una-first">[\s\S]*?<\/script>/, '');
            void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: p.responseStatusCode, responseHeaders: p.responseHeaders, body: Buffer.from(body).toString('base64') });
        } else if (failing && p.request.url.endsWith('/api/v1/me')) {
            void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 503, responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }], body: Buffer.from('{"code":"overloaded"}').toString('base64') });
        } else void send('Fetch.continueRequest', { requestId: p.requestId });
    };
    on('Fetch.requestPaused', failMe);
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/me' }, { urlPattern: '*/studio', resourceType: 'Document', requestStage: 'Response' }] });
    await go('/studio');
    const shown = await until(ui('me-unknown'), 5000);
    const page = await js(`[document.querySelector('h1')?.textContent, !!${ui('me-retry')}, !!${ui('sign-in-link')}]`);
    check(s, "/me answering 503 at boot: Studio says it couldn't check, not that an admin has no access; the bar offers to try again, not to sign in", shown && page[0] === words['web.session.unknown.title'] && page[1] && !page[2], page);
    failing = false;
    await clickOn(`[data-ui="me-unknown"] button`);
    const studio = await until(ui('studio'), 8000);
    check(s, 'Try again asks /me again, and Studio opens', studio, await js(`document.querySelector('h1')?.textContent`));
    await send('Fetch.disable');
    off('Fetch.requestPaused', failMe);
    await clearSession();
}

// ---------- Admin: two-factor sign-in, Studio, tabs, the confirm dialog ----------
if (group('admin')) {
    const s = 'admin';
    await clearSession();
    await go('/sign-in');
    await shot('sign-in-1280-light');
    await signInAs(admin, { code: true });
    check(s, 'an admin signs in with the authenticator code', true, await js(`document.querySelector('.account-name')?.textContent`));
    await shot('home-1280-light');
    const link = await js(`!!${ui('nav-studio')}`);
    check(s, 'Studio shows in the bar for an admin', link, link);
    await clickOn('[data-ui="nav-studio"]');
    await until(`${ui('studio')} && ${ui('launcher')}`, 8000);
    const areas = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area)`);
    const detached = await js(`!!${ui('studio-bar')} && !document.querySelector('[data-ui="rail"]')`);
    const chunks = await loadedChunks();
    check(s, "Studio loads as its own OS shell chunk and lists the owner's fourteen apps", chunks.includes(STUDIO_CHUNK) && detached && areas.length === 14, { chunk: STUDIO_CHUNK, detached, areas });
    await shot('studio-1280-light');
    await clickOn('[data-ui="studio-app"][href="/studio/accounts"]');
    await until(`document.querySelector('main h1')?.textContent === ${JSON.stringify(words['web.studio.area.accounts'])}`, 5000);
    await until(`document.activeElement?.tagName === 'H1'`, 2000);
    const moved = await js(`[document.activeElement?.tagName, document.activeElement?.textContent, document.title]`);
    check(s, "a launcher app link moves focus to the new page's heading and names it in the title", moved[0] === 'H1' && moved[1] === words['web.studio.area.accounts'] && moved[2] === `${words['web.studio.area.accounts']} · ${originalName}`, moved);

    // The people search: two characters at least (GET /search/profiles takes 2 to 200), arrows, Enter, Escape.
    const search = () => requests.filter((u) => u.includes('/api/v1/search/profiles')).length;
    await until(ui('combobox-input'), 8000);
    await js(`${ui('combobox-input')}.focus()`);
    requests.length = 0;
    await typeText('a');
    await sleep(450);
    const one = await js(`[${ui('combobox-empty')}?.textContent ?? null, ${ui('combobox-status')}?.textContent ?? null]`);
    check(s, 'combobox: one character sends no search and says what to type', search() === 0 && one[0] === words['web.search.prompt'] && one[1] !== words['web.search.failed'], { requests: search(), empty: one[0], status: one[1] });
    await typeText('da');
    const listed = await until(`document.querySelectorAll('[data-ui="combobox-list"] [role=option]').length > 0`, 6000);
    const options = await js(`[...document.querySelectorAll('[data-ui="combobox-list"] [role=option]')].map((o) => o.textContent)`);
    check(s, 'combobox: "ada" lists people, and says how many', listed && search() >= 1 && (await js(`${ui('combobox-status')}?.textContent`)) !== words['web.search.failed'], { options, status: await js(`${ui('combobox-status')}?.textContent`) });
    // An option's label is its first span; its hint (the handle) follows in a <small>.
    const first = await js(`(() => { const i = ${ui('combobox-input')}; const id = i.getAttribute('aria-activedescendant'); const o = id && document.getElementById(id); return [i.getAttribute('aria-expanded'), o?.getAttribute('role'), o?.querySelector('span')?.textContent ?? null]; })()`);
    await key('ArrowDown');
    const second = await js(`(() => { const i = ${ui('combobox-input')}; const o = document.getElementById(i.getAttribute('aria-activedescendant') ?? ''); return o?.querySelector('span')?.textContent ?? null; })()`);
    check(s, 'combobox: focus stays in the input, aria-activedescendant names the highlighted option and ArrowDown moves it', first[0] === 'true' && first[1] === 'option' && (options.length < 2 || second !== first[2]) && (await js(`document.activeElement === ${ui('combobox-input')}`)), { first, second });
    await key('Enter');
    // The person's handle becomes the accounts search, which finds their account.
    const chose = await until(`${ui('accounts-q')}.value.startsWith('@') && document.querySelectorAll('[data-ui="account"]').length === 1`, 5000);
    const value = await js(`[${ui('combobox-input')}.value, ${ui('combobox-input')}.getAttribute('aria-expanded'), ${ui('accounts-q')}.value]`);
    check(s, "combobox: Enter chooses the highlighted person, puts their name in the field, closes the list, and lists the person's account", chose && value[0] === second && value[1] === 'false', value);
    await js(`${ui('combobox-input')}.select()`);
    await typeText('zzqqxxnobody');
    const none = await until(`${ui('combobox-empty')}?.textContent === ${JSON.stringify(fill('web.search.empty', { query: 'zzqqxxnobody' }))}`, 6000);
    check(s, 'combobox: a query nobody matches says so, with the query', none, await js(`${ui('combobox-empty')}?.textContent ?? null`));
    await key('Escape');
    await until(`${ui('combobox-input')}.getAttribute('aria-expanded') === 'false'`, 2000);
    const restored = await js(`${ui('combobox-input')}.value`);
    check(s, 'combobox: Escape closes the list and puts back the chosen name', restored === second, restored);

    // Tabs: the two kinds of roles, and the prices of the first.
    await go('/studio/roles');
    await until(`document.querySelector('[role=tab]') && ${ui('roles-table')}`, 8000);
    const tabs = await js(`[...document.querySelectorAll('[role=tab]')].map((t) => t.textContent + ':' + t.getAttribute('aria-selected'))`);
    const list = await js(`document.querySelector('[role=tablist]')?.getAttribute('aria-label')`);
    check(s, 'the roles tabs are a named tablist with the first selected', tabs.length === 3 && tabs[0].endsWith(':true') && list === words['web.studio.area.roles'], { list, tabs });
    await js(`document.querySelector('[role=tab][aria-selected=true]').focus()`);
    await key('ArrowRight');
    const right = await js(`[document.activeElement.textContent, document.activeElement.getAttribute('aria-selected')]`);
    await key('End');
    const end = await js(`document.activeElement.textContent`);
    await key('Home');
    const home = await js(`document.activeElement.textContent`);
    await key('ArrowLeft');
    const wrap = await js(`document.activeElement.textContent`);
    const [memberTab, studioTab, pricesTab] = [words['web.studio.roles.member'], words['web.studio.roles.studio'], words['web.studio.prices.tab']];
    check(s, 'tabs: ArrowRight selects the next, End the last, Home the first, ArrowLeft wraps', right[0] === studioTab && right[1] === 'true' && end === pricesTab && home === memberTab && wrap === pricesTab, { right, end, home, wrap });
    await key('Home');
    await until(`${ui('roles-table')}`, 5000);
    await key('Tab');
    const into = await focused();
    const inPanel = await js(`(() => { const p = document.activeElement?.closest('[role=tabpanel]'); return !!p && !p.hidden; })()`);
    check(s, 'Tab from the selected tab goes into its panel', inPanel, into);
    const panels = await js(`[...document.querySelectorAll('[role=tabpanel]')].filter((p) => !p.hidden).length`);
    check(s, 'one panel shows', panels === 1, panels);

    // An admin change: the confirm dialog, then the write again.
    await go('/studio/settings/site');
    await until(`${ui('settings-form')}?.dataset.group === 'site'`, 8000);
    const NAME = `[data-ui="settings-form"] [data-path="name"] input`;
    const newName = `Frame test ${tag}`;
    await js(`(() => { const i = document.querySelector('${NAME}'); i.focus(); i.select(); })()`);
    await typeText(newName);
    // Save is enabled once the form has the edit.
    await until(`!document.querySelector('[data-ui="settings-save"]').hasAttribute('aria-disabled')`, 3000);
    await js(`document.querySelector('[data-ui="settings-save"]').focus()`);
    await key('Enter');
    const asked = await until(`${ui('prompt')} && document.querySelector('[role=dialog]')`, 10000);
    if (!asked) throw new Error(`no confirm dialog: ${JSON.stringify(await js(`[document.querySelector('${NAME}')?.value, document.querySelector('[data-ui="settings-save"]')?.getAttribute('aria-disabled'), document.querySelector('[data-ui="settings-error"]')?.textContent ?? null, document.activeElement?.outerHTML.slice(0, 120)]`))}`);
    // UI SDK makes the page behind inert a moment after the dialog shows: wait for it, then say what was found.
    // Inert: the bar and every control of the page. UI SDK leaves a live region's ancestors out (here the form's
    // "not saved yet" status), so it marks their other children instead: the controls are what to check.
    const BEHIND = `[...document.querySelectorAll('main input, main button, main a, main select, main textarea')]`;
    const inert = await until(`document.querySelector('header.studio-bar')?.closest('[inert]') && ${BEHIND}.every((e) => e.closest('[inert]')) && !document.querySelector('[role=dialog]').closest('[inert]')`, 3000);
    const dialog = await js(`(() => { const d = document.querySelector('[role=dialog]'); return { modal: d.getAttribute('aria-modal'), title: document.getElementById(d.getAttribute('aria-labelledby'))?.textContent, barInert: !!document.querySelector('header.studio-bar')?.closest('[inert]'), mainInert: ${BEHIND}.every((e) => e.closest('[inert]')), live: [...document.querySelectorAll('main [role=status]')].map((e) => e.textContent), dialogInert: !!d.closest('[inert]') }; })()`);
    await until(`document.activeElement?.getAttribute('name') === 'password'`);
    check(s, 'an admin write that needs confirming opens the confirm dialog, focus on the password', asked && dialog.modal === 'true' && (await focused()).includes('password'), { dialog, focus: await focused() });
    check(s, "the page behind the dialog is inert (the bar and every control in main), and the dialog is not", inert && dialog.barInert && dialog.mainInert && !dialog.dialogInert, dialog);
    await shot('confirm-1280-light');
    const order = [await focused()];
    for (let i = 0; i < 5; i++) {
        await key('Tab');
        order.push(await focused());
    }
    check(s, 'Tab stays inside the dialog and wraps', order.every((f) => !f.includes('Studio')) && order.slice(1).includes(order[0]), order.join(' → '));
    await clickOn('header.studio-bar');
    const stillOpen = await js(`!!document.querySelector('[role=dialog]')`);
    check(s, 'a press outside does not dismiss it (what was typed stays)', stillOpen, stillOpen);
    await js(`document.querySelector('[role=dialog] input[name=password]').focus()`);
    await key('Escape');
    await until(`!document.querySelector('[role=dialog]')`);
    const after = await js(`[document.activeElement?.dataset.ui, document.querySelector('[data-ui="settings-form"] .form-error')?.textContent ?? null, document.querySelector('${NAME}').value]`);
    check(s, 'Escape gives up: focus back on Save, nothing shown as an error, the form as it was', after[0] === 'settings-save' && after[1] === null && after[2] === newName, after);
    const unchanged = (await api('GET', '/branding')).name;
    check(s, 'nothing was saved', unchanged === originalName, unchanged);

    await key('Enter');
    await until(`document.activeElement?.getAttribute('name') === 'password'`, 6000);
    await typeText('wrong password');
    await js(`document.querySelector('[role=dialog] input[name=code]').focus()`);
    await typeText('000000');
    await key('Enter');
    await until(`document.querySelector('[role=dialog] .form-error')`);
    const refused = await js(`document.querySelector('[role=dialog] .form-error')?.textContent ?? null`);
    check(s, 'a wrong password is refused inside the dialog, in the catalog\'s words, and it stays open', refused === words['problem.invalid_credentials'] && (await js(`!!document.querySelector('[role=dialog]')`)), refused);
    await js(`(() => { const i = document.querySelector('[role=dialog] input[name=password]'); i.focus(); i.select(); })()`);
    await typeText(admin.password);
    await js(`(() => { const i = document.querySelector('[role=dialog] input[name=code]'); i.focus(); i.select(); })()`);
    await typeText(await nextCode(admin));
    await key('Enter');
    const saved = await until(`!document.querySelector('[role=dialog]') && ${ui('toast')}?.textContent.includes('Saved')`, 8000);
    const name = (await api('GET', '/branding')).name;
    check(s, 'confirmed, the write is sent again and saved', saved && name === newName, { name, toast: await js(`${ui('toast')}?.textContent ?? null`) });
    await clickOn('[data-ui="studio-site-link"]');
    await until(`document.querySelector('.brand-name')?.textContent === ${JSON.stringify(newName)}`, 5000);
    const bar = await js(`document.querySelector('.brand-name')?.textContent`);
    check(s, 'the bar shows the new name', bar === newName, bar);
    await confirmed(admin);
    await api('PUT', '/admin/settings/site', { ...(await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'site').value, name: originalName }, admin.token);
}

// ---------- Studio's areas, as the owner: each opened, a change in each ----------
if (group('studio-areas')) {
    const s = 'studio-areas';
    // A fresh session: the first admin write asks to confirm.
    await clearSession();
    await signInAs(admin, { code: true });
    const kept = () => api('GET', '/admin/settings', undefined, admin.token);
    const confirmApi = () => confirmed(admin);

    // Home: what waits, the categorized apps with pinned first, the dock, and the dashboard.
    await go('/studio');
    const home = await until(`${ui('launcher')} && ${ui('dashboard')} && ${ui('notices')}`, 8000);
    const tiles = await js(`[...document.querySelectorAll('[data-ui="tile"]')].map((t) => t.dataset.area)`);
    check(s, 'home: what waits, a tile for each app, and the dashboard', home && tiles.length === 14, { tiles, people: await js(`${ui('dashboard-people')}?.textContent ?? null`) });
    await shot('studio-home-1280-light');
    await js(`document.querySelector('[data-ui="tile"][data-area="audit"] [data-ui="pin"]').focus()`);
    await key('Enter');
    const pinned = await until(`document.querySelector('[data-ui="pinned"] [data-area="audit"]') && document.querySelector('[data-ui="studio-dock"] [data-area="audit"]')`, 5000);
    const bookmarks = (await api('GET', '/admin/studio/launcher', undefined, admin.token)).bookmarks;
    check(s, 'home: pinning an app puts it first, adds it to the dock, and saves the launcher bookmark', pinned && bookmarks.includes('audit'), bookmarks);
    await clickOn('[data-ui="pinned"] [data-area="audit"] [data-ui="pin"]');
    const unpinned = await until(`!document.querySelector('[data-ui="pinned"]') && document.querySelector('[data-ui="unpinned"] [data-area="audit"]')`, 5000);
    check(s, 'home: unpinning puts it back', unpinned && !(await api('GET', '/admin/studio/launcher', undefined, admin.token)).bookmarks.includes('audit'), unpinned);

    // Configuration: a search over every field's words, a field error by its field, a save after the confirm dialog.
    await go('/studio/settings');
    await until(`${ui('settings-form')} && document.querySelectorAll('[data-ui="settings-group"]').length > 10`, 8000);
    const groups = await js(`document.querySelectorAll('[data-ui="settings-group"]').length`);
    // The list of groups is taller than its card: the card has the thin bar round its corners (ui/scrollbar.tsx).
    const navBar = () => js(`(() => { const nav = document.querySelector('.settings-nav'); const bar = nav.querySelector(':scope > .ui-scrollbar'); return { hidden: bar.hidden, turns: (bar.querySelector('path').getAttribute('d')?.match(/A/g) ?? []).length, browsers: getComputedStyle(nav).scrollbarWidth, spare: nav.scrollHeight - nav.clientHeight }; })()`);
    const navLong = await navBar();
    await js(`${ui('settings-search')}.focus()`);
    await typeText('password');
    await until(`document.querySelector('[data-ui="settings-match"]')`, 3000);
    const found = await js(`[...document.querySelectorAll('[data-ui="settings-match"]')].map((a) => a.textContent)`);
    const navShort = await navBar();
    check(s, "configuration: the card of groups has the thin bar round its corners in place of the browser's, and none once a search leaves what fits", !navLong.hidden && navLong.turns === 2 && navLong.browsers === 'none' && navShort.hidden === navShort.spare <= 1, { navLong, navShort });
    check(s, 'configuration: every group listed, and "password" finds the fields that say it, across groups', groups > 10 && found.some((f) => f.startsWith(words['form.identity.min_password_length'])), { groups, found });
    await js(`[...document.querySelectorAll('[data-ui="settings-match"]')].find((a) => a.textContent.startsWith(${JSON.stringify(words['form.identity.min_password_length'])})).focus()`);
    await key('Enter');
    const MIN = `[data-ui="settings-form"] [data-path="min_password_length"] input`;
    const there = await until(`${ui('settings-form')}?.dataset.group === 'identity' && document.activeElement === document.querySelector('${MIN}')`, 5000);
    const label = await js(`document.querySelector('[data-ui="settings-form"] [data-path="min_password_length"] label')?.textContent`);
    check(s, "configuration: a match opens its group with focus in the field, worded by the catalog's form.identity.*", there && label === words['form.identity.min_password_length'], { label, focus: await focused() });
    const before = (await kept()).find((g) => g.key === 'identity').value.min_password_length;
    await js(`document.querySelector('${MIN}').select()`);
    await typeText('3');
    await js(`${ui('settings-save')}.focus()`);
    await key('Enter');
    const asked = await until(`${ui('prompt')} && document.activeElement?.getAttribute('name') === 'password'`, 6000);
    check(s, 'configuration: saving asks to confirm first', asked, await focused());
    await typeText(admin.password);
    await js(`document.querySelector('[role=dialog] input[name=code]').focus()`);
    await typeText(await nextCode(admin));
    await key('Enter');
    const fieldError = await until(`!document.querySelector('[role=dialog]') && document.querySelector('[data-ui="settings-form"] [data-path="min_password_length"] [data-ui="field-error"]')`, 8000);
    // Focus goes to the field once the dialog has given it back to Save.
    await until(`document.activeElement === document.querySelector('${MIN}')`, 3000);
    const error = await js(`[document.querySelector('[data-ui="settings-form"] [data-path="min_password_length"] [data-ui="field-error"]')?.textContent, document.querySelector('${MIN}').getAttribute('aria-invalid'), document.activeElement === document.querySelector('${MIN}')]`);
    check(s, "configuration: una-rs's field error shows at its field, in the catalog's words, with focus there", fieldError && error[0] === words['problem.out_of_range'] && error[1] === 'true' && error[2], error);
    await js(`document.querySelector('${MIN}').select()`);
    await typeText('12');
    await js(`${ui('settings-save')}.focus()`);
    await key('Enter');
    const saved = await until(`${ui('toast')}?.textContent.includes('Saved') && !${ui('settings-unsaved')}`, 8000);
    const now = (await kept()).find((g) => g.key === 'identity').value.min_password_length;
    check(s, 'configuration: confirmed, the change saves and the form shows nothing unsaved', saved && now === 12, { before, now });
    await shot('studio-settings-1280-light');
    // A list of objects: typing into a client's id keeps the focus and every character.
    await go('/studio/settings/oauth');
    await until(`${ui('settings-form')}?.dataset.group === 'oauth' && ${ui('setting-add')}`, 8000);
    await clickOn('[data-ui="settings-form"] [data-path="clients"] [data-ui="setting-add"]');
    const ID = `[data-ui="settings-form"] [data-path="clients[0].id"] input`;
    await until(`document.querySelector('${ID}')`, 3000);
    await js(`document.querySelector('${ID}').focus()`);
    await typeText('a');
    await sleep(80);
    await typeText('b');
    await sleep(80);
    const typed = await js(`[document.activeElement === document.querySelector('${ID}'), document.querySelector('${ID}')?.value]`);
    const URIS = `[data-ui="settings-form"] [data-path="clients[0].redirect_uris"] textarea`;
    await js(`document.querySelector('${URIS}').focus()`);
    await typeText('x');
    await sleep(80);
    await typeText('y');
    const lines = await js(`[document.activeElement === document.querySelector('${URIS}'), document.querySelector('${URIS}')?.value]`);
    check(s, "configuration: a list's rows keep focus and every character typed (a client's id, its addresses)", typed[0] && typed[1] === 'ab' && lines[0] && lines[1] === 'xy', { typed, lines });
    // una-rs's error about one address of the list shows at the list, in the catalog's words.
    await js(`${ui('settings-save')}.focus()`);
    await key('Enter');
    const listError = await until(`document.querySelector('[data-ui="settings-form"] [data-path="clients[0].redirect_uris"] [data-ui="field-error"]')`, 8000);
    const listWords = await js(`[document.querySelector('[data-ui="settings-form"] [data-path="clients[0].redirect_uris"] [data-ui="field-error"]')?.textContent, document.querySelector('[data-ui="settings-form"] [data-path="clients[0].name"] [data-ui="field-error"]')?.textContent]`);
    check(s, "configuration: an error about a list's item (clients[0].redirect_uris[0]) shows at the list, worded by the catalog", listError && listWords[0] === words['problem.invalid_redirect_uri'] && listWords[1] === words['problem.invalid_length'], listWords);
    await clickOn('[data-ui="settings-undo"]');
    await confirmApi();
    await api('PUT', '/admin/settings/identity', { ...(await kept()).find((g) => g.key === 'identity').value, min_password_length: before }, admin.token);

    // Permissions: a grid of roles by permissions, by keyboard; a cell's press is an override, Delete takes it back.
    await go('/studio/permissions');
    await until(`${ui('permission-grid')} && document.querySelector('[data-ui="permission-cell"]')`, 8000);
    const grid = await js(`(() => { const g = ${ui('permission-grid')}; return { role: g.getAttribute('role'), label: g.getAttribute('aria-label'), roles: [...g.querySelectorAll('thead th[data-role]')].map((t) => t.dataset.role), modules: g.querySelectorAll('tbody[data-module]').length, tabbable: g.querySelectorAll('[data-r][tabindex="0"]').length }; })()`);
    check(s, 'permissions: a named grid, roles as columns, permissions grouped by module, one cell in the Tab order', grid.role === 'grid' && grid.roles.includes('member') && grid.roles.includes('suspended') && grid.modules > 3 && grid.tabbable === 1, grid);
    // Of what a suspended account may do, only what a module declares for it is the site's to change.
    const cells = await js(`[...document.querySelectorAll('[data-ui="permission-cell"][data-role="suspended"]')].map((c) => [c.closest('tr').dataset.permission, c.dataset.state, c.getAttribute('aria-disabled')])`);
    const open = cells.filter(([, state]) => state !== 'fixed');
    await clickOn('tr[data-permission="posts.create"] [data-role="suspended"]');
    const unmoved = await js(`document.querySelector('tr[data-permission="posts.create"] [data-role="suspended"]').dataset.state`);
    check(s, 'permissions: a suspended account holds the contact form alone, and no other cell of it can be pressed', open.length === 1 && open[0][0] === 'contact.send' && open[0][1] === 'allowed' && cells.every(([, state, off]) => (state === 'fixed') === (off === 'true')) && unmoved === 'fixed', { open, unmoved });
    await js(`document.querySelector('[data-ui="permission-grid"] [data-r="0"][data-c="0"]').focus()`);
    await key('ArrowRight');
    const right = await js(`[document.activeElement?.dataset.r, document.activeElement?.dataset.c]`);
    await key('ArrowDown');
    const down = await js(`[document.activeElement?.dataset.r, document.activeElement?.dataset.c]`);
    await key('End');
    const end = await js(`[document.activeElement?.dataset.r, document.activeElement?.dataset.c, String(${grid.roles.length})]`);
    await key('Home');
    const start = await js(`[document.activeElement?.dataset.r, document.activeElement?.dataset.c]`);
    check(s, 'permissions: arrows move between cells, End and Home to the row ends', right.join() === '0,1' && down.join() === '1,1' && end[1] === end[2] && start.join() === '1,0', { right, down, end, start });
    // A permission the member role holds by default: pressing its cell for member stops it, as an override.
    const target = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.default_roles.includes('member') && !p.overrides.member);
    const CELL = `tr[data-permission="${target.key}"] [data-ui="permission-cell"][data-role="member"]`;
    await js(`document.querySelector('${CELL}').focus()`);
    const was = await js(`[document.querySelector('${CELL}').dataset.state, document.querySelector('${CELL}').dataset.source]`);
    await key(' ');
    const flipped = await until(`document.querySelector('${CELL}')?.dataset.source === 'override' && document.activeElement === document.querySelector('${CELL}')`, 6000);
    const override = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.key === target.key).overrides.member;
    const name = await js(`document.querySelector('${CELL}').getAttribute('aria-label')`);
    check(s, 'permissions: Space on a cell flips it, an override that looks different and says so, focus kept', was.join() === 'allowed,default' && flipped && override?.allowed === false && name.includes(words['web.studio.permissions.set_here']), { was, override, name });
    await shot('studio-permissions-1280-light');
    await key('Delete');
    const back = await until(`document.querySelector('${CELL}')?.dataset.source === 'default'`, 6000);
    const gone = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.key === target.key).overrides.member;
    check(s, 'permissions: Delete puts the cell back to the default', back && !gone, gone ?? 'no override');
    // Quotas: a permission with a default quota, opened from its name.
    const quoted = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.default_quota && p.default_roles.includes('member'));
    if (quoted) {
        await clickOn(`tr[data-permission="${quoted.key}"] [data-ui="permission-name"]`);
        await until(`${ui('quotas')} && document.querySelector('[data-ui="quota-row"][data-role="member"]')`, 5000);
        const shown = await until(`document.activeElement?.id === 'quota-title' && document.activeElement.getBoundingClientRect().top >= 0 && document.activeElement.getBoundingClientRect().top < innerHeight`, 3000);
        check(s, "permissions: a permission's name moves focus (and the view) to its quotas", shown, await focused());
        const puts = () => sent.filter((r) => r.method === 'PUT' && r.url.includes(`/permissions/${quoted.key}`)).length;
        const putsBefore = puts();
        await js(`(() => { const i = document.querySelector('[data-ui="quota-row"][data-role="member"] [data-ui="quota-count"]'); i.focus(); i.select(); })()`);
        await typeText('abc');
        await clickOn('[data-ui="quota-row"][data-role="member"] [data-ui="quota-save"]');
        const refusedHere = await until(`document.querySelector('[data-ui="quota-row"][data-role="member"] [data-ui="field-error"]')`, 3000);
        const quotaWords = await js(`[document.querySelector('[data-ui="quota-row"][data-role="member"] [data-ui="field-error"]')?.textContent, document.activeElement?.dataset.ui]`);
        check(s, 'permissions: a count that is no number is said at its field, with focus there, and nothing is sent', refusedHere && quotaWords[0] === words['web.studio.settings.whole_number'] && quotaWords[1] === 'quota-count' && puts() === putsBefore, { quotaWords, sent: puts() - putsBefore });
        await js(`(() => { const i = document.querySelector('[data-ui="quota-row"][data-role="member"] [data-ui="quota-count"]'); i.focus(); i.select(); })()`);
        await typeText('7');
        await clickOn('[data-ui="quota-row"][data-role="member"] [data-ui="quota-save"]');
        // Saved once the row says the site set it (a fixed wait missed it on a loaded machine).
        await until(`document.querySelector('[data-ui="quota-row"][data-role="member"]')?.textContent.includes(${JSON.stringify(words['web.studio.permissions.set_here'])})`, 6000);
        const q = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.key === quoted.key).overrides.member;
        check(s, "permissions: a permission's name opens its quotas, and a role's quota saves as its override", q?.allowed === true && q?.quota?.count === 7, q);
        await api('DELETE', `/admin/roles/member/permissions/${quoted.key}`, undefined, admin.token);
    }

    // Member roles: create one in a dialog, then delete it after the question.
    const roleKey = `gold${tag}`;
    await go('/studio/roles');
    await until(ui('roles-table'), 8000);
    await clickOn('[data-ui="role-new"]');
    await until(`${ui('role-form')} && document.activeElement?.getAttribute('name') === 'key'`, 5000);
    await typeText(roleKey);
    await js(`document.querySelector('[data-ui="role-form"] input[name=title]').focus()`);
    await typeText('Gold');
    // Copy from starts at Member, and its popup works inside the dialog: a pick there is the role's.
    const memberTitle = (await api('GET', '/admin/roles', undefined, admin.token)).find((r) => r.key === 'member')?.title;
    const copyStart = await picked('[data-ui="role-copy-from"]', memberTitle);
    await pick('[data-ui="role-copy-from"]', '');
    const copyNothing = await picked('[data-ui="role-copy-from"]', words['web.studio.roles.copy_nothing']);
    await pick('[data-ui="role-copy-from"]', 'member');
    const copyBack = await picked('[data-ui="role-copy-from"]', memberTitle);
    const dialogKept = await js(`!!document.querySelector('[role=dialog] [data-ui="role-form"]')`);
    check(s, 'member roles: Copy from starts at Member, and its popup picks inside the dialog without closing it', copyStart === memberTitle && copyNothing === words['web.studio.roles.copy_nothing'] && copyBack === memberTitle && dialogKept, { memberTitle, copyStart, copyNothing, copyBack, dialogKept });
    // Storage that isn't a number is said at its field, and nothing is sent: NaN would go out as "no limit".
    const posts = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/admin/roles')).length;
    const postsBefore = posts();
    await js(`document.querySelector('[data-ui="role-form"] input[name=bytes]').focus()`);
    await typeText('abc');
    await key('Enter');
    const badStorage = await until(`document.querySelector('[data-ui="role-form"] [data-field="bytes"] [data-ui="field-error"]') && document.activeElement?.getAttribute('name') === 'bytes'`, 3000);
    check(s, 'member roles: storage that is no number is said at its field, focus there, and nothing is sent', badStorage && posts() === postsBefore && (await js(`document.querySelector('[data-ui="role-form"] [data-field="bytes"] [data-ui="field-error"]').textContent`)) === words['web.studio.settings.number'], { sent: posts() - postsBefore, focus: await focused() });
    // A decimal comma is a decimal: 1,5 MB.
    await js(`document.querySelector('[data-ui="role-form"] input[name=bytes]').select()`);
    await typeText('1,5');
    await key('Enter');
    const made = await until(`!document.querySelector('[role=dialog]') && document.querySelector('[data-ui="roles-table"] tr[data-role="${roleKey}"]')`, 6000);
    const madeRole = (await api('GET', '/admin/roles', undefined, admin.token)).find((r) => r.key === roleKey);
    const madeApi = !!madeRole;
    check(s, 'member roles: New role makes one in a dialog, and the table shows it', made && madeApi, { made, madeApi, dialog: made ? null : await js(`document.querySelector('[role=dialog]')?.innerText ?? null`), sent: posts() - postsBefore });
    check(s, 'member roles: 1,5 in Total MB is 1.5 MB', madeRole?.storage?.bytes === Math.round(1.5 * 1024 * 1024), madeRole?.storage);
    await shot('studio-roles-1280-light');
    await clickOn(`[data-ui="roles-table"] tr[data-role="${roleKey}"] [data-ui="role-delete"]`);
    await until(ui('role-delete-form'), 5000);
    await clickOn('[data-ui="role-delete-form-submit"]');
    const deleted = await until(`!document.querySelector('[role=dialog]') && !document.querySelector('[data-ui="roles-table"] tr[data-role="${roleKey}"]')`, 6000);
    check(s, 'member roles: Delete asks, then deletes it', deleted && !(await api('GET', '/admin/roles', undefined, admin.token)).some((r) => r.key === roleKey), deleted);

    // Studio roles: the same grid, parts by roles; owner read only.
    const studioKey = `desk${tag}`;
    await js(`[...document.querySelectorAll('[role=tab]')].find((t) => t.textContent === ${JSON.stringify(words['web.studio.roles.studio'])}).click()`);
    await until(ui('studio-grid'), 6000);
    const owner = await js(`[...document.querySelectorAll('[data-ui="studio-cell"][data-role="owner"]')].map((c) => c.getAttribute('aria-pressed') + c.getAttribute('aria-disabled'))`);
    check(s, 'studio roles: a grid of parts by roles, where owner holds every part and can\'t be changed', owner.length === 9 && owner.every((x) => x === 'truetrue'), owner);
    await clickOn('[data-ui="studio-role-new"]');
    await until(`${ui('studio-role-form')} && document.activeElement?.getAttribute('name') === 'key'`, 5000);
    await typeText(studioKey);
    await js(`document.querySelector('[data-ui="studio-role-form"] input[name=title]').focus()`);
    await typeText('Front desk');
    await clickOn('[data-ui="studio-role-form"] input[name="part:studio.content"]');
    await clickOn('[data-ui="studio-role-form-submit"]');
    const desk = await until(`!document.querySelector('[role=dialog]') && document.querySelector('[data-ui="studio-cell"][data-role="${studioKey}"][data-part="studio.content"]')?.getAttribute('aria-pressed') === 'true'`, 6000);
    await js(`document.querySelector('[data-ui="studio-cell"][data-role="${studioKey}"][data-part="studio.users"]').focus()`);
    await key('Enter');
    const gave = await until(`document.querySelector('[data-ui="studio-cell"][data-role="${studioKey}"][data-part="studio.users"]')?.getAttribute('aria-pressed') === 'true'`, 6000);
    const parts = (await api('GET', '/admin/studio/roles', undefined, admin.token)).find((r) => r.key === studioKey)?.permissions ?? [];
    check(s, 'studio roles: a new Studio role with the parts chosen, and a cell gives it another', desk && gave && parts.includes('studio.content') && parts.includes('studio.users'), parts);
    await shot('studio-roles-studio-1280-light');
    await clickOn(`[data-ui="studio-grid"] th[data-role="${studioKey}"] [data-ui="studio-role-edit"]`);
    await until(`${ui('studio-role-form')} && document.querySelector('[data-ui="studio-role-form"] input[name=title]')`, 5000);
    await js(`(() => { const i = document.querySelector('[data-ui="studio-role-form"] input[name=title]'); i.focus(); i.select(); })()`);
    await typeText('Reception');
    await clickOn('[data-ui="studio-role-form-submit"]');
    const renamed = await until(`!document.querySelector('[role=dialog]') && document.querySelector('[data-ui="studio-grid"] th[data-role="${studioKey}"]')?.textContent.includes('Reception')`, 6000);
    const after = (await api('GET', '/admin/studio/roles', undefined, admin.token)).find((r) => r.key === studioKey);
    check(s, "studio roles: Edit renames a Studio role and keeps its parts", renamed && after?.title === 'Reception' && after.permissions.includes('studio.users'), after);
    await clickOn(`[data-ui="studio-grid"] th[data-role="${studioKey}"] [data-ui="studio-role-delete"]`);
    await until(ui('studio-role-delete-form'), 5000);
    await clickOn('[data-ui="studio-role-delete-form-submit"]');
    const deskGone = await until(`!document.querySelector('[role=dialog]') && !document.querySelector('[data-ui="studio-grid"] th[data-role="${studioKey}"]')`, 6000);
    check(s, 'studio roles: Delete asks, then deletes it', deskGone && !(await api('GET', '/admin/studio/roles', undefined, admin.token)).some((r) => r.key === studioKey), deskGone);

    // Accounts: give and take a member role and a Studio role; the owner rules as una-rs answers them.
    await go('/studio/accounts');
    await until(`${ui('accounts-q')} && document.querySelector('[data-ui="account"]')`, 8000);
    await js(`${ui('accounts-q')}.focus()`);
    await typeText(member.email);
    await key('Enter');
    const one = await until(`document.querySelectorAll('[data-ui="account"]').length === 1 && document.querySelector('[data-ui="account"]').dataset.email === ${JSON.stringify(member.email)}`, 6000);
    check(s, 'accounts: an email finds that account', one, await js(`${ui('accounts-count')}?.textContent`));
    const card = `[data-ui="account"][data-email="${member.email}"]`;
    await pick(`${card} [data-ui="grant-role"]`, 'premium');
    await clickOn(`${card} [data-ui="grant-role"] [data-ui="grant"]`);
    const premium = await until(`document.querySelector('${card} [data-ui="role-chip"][data-role="premium"]')`, 6000);
    const held = async () => (await api('GET', `/admin/accounts?q=${encodeURIComponent(member.email)}`, undefined, admin.token)).items[0];
    check(s, 'accounts: Give adds a member role, shown as a chip', premium && (await held()).roles.some((r) => r.role === 'premium'), (await held()).roles.map((r) => r.role));
    const grantShows = await picked(`${card} [data-ui="grant-role"]`, words['web.studio.accounts.choose']);
    check(s, 'accounts: once given, the role select is back on Choose', grantShows === words['web.studio.accounts.choose'], grantShows);
    await clickOn(`${card} [data-ui="role-chip"][data-role="premium"] [data-ui="revoke"]`);
    const noPremium = await until(`!document.querySelector('${card} [data-ui="role-chip"][data-role="premium"]')`, 6000);
    check(s, "accounts: a chip's × takes the role away", noPremium && !(await held()).roles.some((r) => r.role === 'premium'), noPremium);
    await pick(`${card} [data-ui="grant-studio-role"]`, 'operator');
    await clickOn(`${card} [data-ui="grant-studio-role"] [data-ui="grant"]`);
    const operator = await until(`document.querySelector('${card} [data-ui="studio-role-chip"][data-role="operator"]')`, 6000);
    check(s, 'accounts: a Studio role is given the same way', operator && (await held()).studio_roles.some((r) => r.role === 'operator'), (await held()).studio_roles);
    await shot('studio-accounts-1280-light');
    await clickOn(`${card} [data-ui="studio-role-chip"][data-role="operator"] [data-ui="revoke"]`);
    const noOperator = await until(`!document.querySelector('${card} [data-ui="studio-role-chip"][data-role="operator"]')`, 6000);
    check(s, 'accounts: and taken away', noOperator && !(await held()).studio_roles.some((r) => r.role === 'operator'), noOperator);
    // Reached by @handle the address is masked; a change still reloads the card (by its id).
    await js(`${ui('accounts-q')}.select()`);
    await typeText(`@mira${tag}`);
    await key('Enter');
    const masked = await until(`document.querySelectorAll('[data-ui="account"]').length === 1 && document.querySelector('[data-ui="account"]').dataset.email.includes('***')`, 6000);
    check(s, 'accounts: an @handle finds the account, its address masked', masked, await js(`document.querySelector('[data-ui="account"]')?.dataset.email ?? null`));
    const byHandle = '[data-ui="account"]';
    await pick(`${byHandle} [data-ui="grant-role"]`, 'premium');
    await clickOn(`${byHandle} [data-ui="grant-role"] [data-ui="grant"]`);
    const premiumByHandle = await until(`document.querySelector('${byHandle} [data-ui="role-chip"][data-role="premium"]')`, 6000);
    check(s, 'accounts: Give on a card with a masked address shows the new chip', premiumByHandle && (await held()).roles.some((r) => r.role === 'premium'), (await held()).roles.map((r) => r.role));
    await clickOn(`${byHandle} [data-ui="role-chip"][data-role="premium"] [data-ui="revoke"]`);
    const goneByHandle = await until(`!document.querySelector('${byHandle} [data-ui="role-chip"][data-role="premium"]')`, 6000);
    check(s, "accounts: and its chip's × takes it away", goneByHandle && !(await held()).roles.some((r) => r.role === 'premium'), goneByHandle);
    // The owner's own owner role: only another owner takes it, and una-rs says so beside the account.
    await js(`${ui('accounts-q')}.select()`);
    await typeText(admin.email);
    await key('Enter');
    const self = `[data-ui="account"][data-email="${admin.email}"]`;
    await until(`document.querySelector('${self} [data-ui="studio-role-chip"][data-role="owner"]')`, 6000);
    await clickOn(`${self} [data-ui="studio-role-chip"][data-role="owner"] [data-ui="revoke"]`);
    const askedOwn = await until(ui('revoke-own'), 5000);
    check(s, "accounts: taking a role from one's own account asks first", askedOwn, await js(`document.querySelector('[role=dialog]')?.textContent ?? null`));
    await clickOn('[data-ui="revoke-own-submit"]');
    await until(`document.querySelector('${self} [data-ui="account-problem"]')`, 6000);
    const refusal = await js(`document.querySelector('${self} [data-ui="account-problem"]')?.textContent`);
    check(s, "accounts: taking an owner's own owner role is refused in una-rs's words (owners_only), beside the account", refusal === words['problem.owners_only'] && (await held()) && !!(await api('GET', `/admin/accounts?q=${encodeURIComponent(admin.email)}`, undefined, admin.token)).items[0].studio_roles.some((r) => r.role === 'owner'), refusal);

    // Audit: the changes just made, newest first; narrowed on the server by
    // kind and by whom an entry is about, in the address too.
    await go('/studio/audit');
    await until(`document.querySelector('[data-ui="audit-row"]')`, 8000);
    const actions = await js(`[...document.querySelectorAll('[data-ui="audit-row"]')].map((r) => r.dataset.action)`);
    check(s, 'audit: the role, Studio role, grant and settings changes are rows', ['role.grant', 'role.revoke', 'studio_role.grant', 'studio_role.revoke'].every((a) => actions.includes(a)) && actions.some((a) => a.startsWith('settings') || a.startsWith('setting')), [...new Set(actions)]);
    await pick('[data-ui="audit-kind"]', 'studio_role');
    await until(`(() => { const rows = [...document.querySelectorAll('[data-ui="audit-row"]')]; return rows.length > 0 && rows.every((r) => r.dataset.action.startsWith('studio_role.')); })()`, 6000);
    const narrowed = await js(`[...document.querySelectorAll('[data-ui="audit-row"]')].map((r) => r.dataset.action)`);
    const served = (await api('GET', '/admin/audit?action=studio_role&limit=50', undefined, admin.token)).items.length;
    check(s, 'audit: the server narrows to one kind of change, the address says so, and it says how many loaded', narrowed.length === served && narrowed.every((a) => a.startsWith('studio_role.')) && (await js('location.search')).includes('action=studio_role') && (await js(`${ui('audit-count')}.textContent`)).includes(String(narrowed.length)), { narrowed: narrowed.length, served, count: await js(`${ui('audit-count')}.textContent`) });
    await clickOn('[data-ui="audit-about-account"]');
    await until(`location.search.includes('subject_account=')`, 6000);
    const about = new URLSearchParams(await js('location.search')).get('subject_account');
    await until(`[...document.querySelectorAll('[data-ui="audit-about-account"]')].every((b) => b.textContent.includes(${JSON.stringify(about)}))`, 6000);
    const aboutRows = await js(`document.querySelectorAll('[data-ui="audit-row"]').length`);
    const aboutServed = (await api('GET', `/admin/audit?action=studio_role&subject_account=${about}&limit=50`, undefined, admin.token)).items.length;
    check(s, 'audit: an entry about an account narrows the log to that account', aboutRows > 0 && aboutRows === aboutServed, { about, aboutRows, aboutServed });
    // From is a date field: today picked in its calendar narrows the log from the start of today, in the address too;
    // Clear the filters empties the field again.
    const auditSince = (path) => `document.querySelector('[data-ui="audit-since"] ${path}')`;
    await clickOn('[data-ui="audit-since"] [data-ui="date-trigger"]');
    await until(`${auditSince('[data-ui="date-popup"]')}?.matches(':popover-open')`, 5000);
    const today = await js(`${auditSince('[data-ui="date-popup"] td[data-today]')}?.dataset.value ?? null`);
    await clickOn('[data-ui="audit-since"] [data-ui="date-popup"] td[data-today]');
    const sinceAsked = await until(`location.search.includes('since=') && !${auditSince('[data-ui="date-popup"]')}?.matches(':popover-open')`, 6000);
    const sinceSent = sent.filter((r) => r.url.includes('/admin/audit?') && r.url.includes('since=')).at(-1)?.url ?? null;
    const sinceAt = sinceSent ? new URL(sinceSent).searchParams.get('since') : null;
    check(s, 'audit: a day picked in From narrows the log from the start of that day, where the viewer is', !!today && sinceAsked && sinceAt === new Date(`${today}T00:00`).toISOString(), { today, sinceAt, search: await js('location.search') });
    await clickOn('[data-ui="audit-reset"]');
    await until(`!location.search && document.querySelectorAll('[data-ui="audit-row"]').length >= ${actions.length}`, 6000);
    const sinceCleared = await js(`${auditSince('input.ui-date-field')}?.value ?? null`);
    check(s, 'audit: Clear the filters empties From', sinceCleared === '', sinceCleared);
    await shot('studio-audit-1280-light');

    // Moderation: open reports of every type, what each shows of its subject, and what a moderator does with one
    // (docs/api-shared.md, "Reports"). Mira reports Yuri's profile and a post of his, through the API.
    {
        const yuriId = (await api('GET', '/me', undefined, other.token)).active_profile_id;
        const wrote = await api('POST', '/feed-posts', { body_html: '<p>A post the check reports</p>' }, other.token);
        const postId = wrote.object.id;
        await api('POST', '/reports', { subject_type: 'profile', subject_id: yuriId, reason: 'spam', note: 'An e2e note for the moderators' }, member.token);
        await api('POST', `/content/${postId}/report`, { reason: 'misinformation' }, member.token);
        const row = (type, target) => `document.querySelector('[data-ui="moderation-report"][data-type="${type}"][data-target="${target}"]')`;
        await go('/studio/moderation');
        await until(`${row('profile', yuriId)} && ${row('content', postId)}`, 8000);
        const shown = await js(`(() => {
            const card = (r) => ({ kind: r.querySelector('[data-ui="moderation-kind"]')?.textContent, title: r.querySelector('.moderation-title')?.textContent ?? null, text: r.querySelector('[data-ui="moderation-text"]')?.textContent ?? null, note: r.querySelector('[data-ui="moderation-note"]')?.textContent ?? null, open: r.querySelector('[data-ui="moderation-open"]')?.getAttribute('href') ?? null, actions: [...r.querySelectorAll('[data-ui="moderation-action"]')].map((b) => b.dataset.action) });
            return { profile: card(${row('profile', yuriId)}), post: card(${row('content', postId)}) };
        })()`);
        check(s, 'moderation: a person reported shows who, the note, a link to the profile, and Dismiss alone', shown.profile.kind === words['web.studio.moderation.kind.person'] && shown.profile.title === other.name && shown.profile.note === 'An e2e note for the moderators' && shown.profile.open === `/people/${yuriId}` && shown.profile.actions.join() === 'dismiss', shown.profile);
        check(s, 'moderation: a post reported shows its words, a link to it, and Dismiss, Hide and Delete', shown.post.text === 'A post the check reports' && shown.post.open === `/feed-posts/${postId}` && shown.post.actions.join() === 'dismiss,reject,delete', shown.post);
        await pick('[data-ui="moderation-type"]', 'profile');
        const narrowed = await until(`[...document.querySelectorAll('[data-ui="moderation-report"]')].every((r) => r.dataset.type === 'profile') && ${row('profile', yuriId)}`, 6000);
        check(s, 'moderation: the list narrows to one type of subject, as una-rs answers it', narrowed && sent.some((r) => /\/api\/v1\/moderation\/reports\?.*subject_type=profile/.test(r.url)), await js(`[...document.querySelectorAll('[data-ui="moderation-report"]')].map((r) => r.dataset.type)`));
        await pick('[data-ui="moderation-type"]', '');
        await until(row('content', postId), 6000);
        // Delete asks first; Cancel deletes nothing.
        await clickOn(`[data-ui="moderation-report"][data-type="content"][data-target="${postId}"] [data-ui="moderation-action"][data-action="delete"]`);
        await until(ui('moderation-ask'), 6000);
        const askDelete = await js(`({ title: document.querySelector('[data-ui="prompt"] .ui-dialog-title')?.textContent, focus: document.activeElement?.dataset.ui })`);
        await clickOn('[data-ui="moderation-ask-cancel"]');
        await until(`!${ui('moderation-ask')}`, 4000);
        const stillOpen = (await api('GET', '/moderation/reports?subject_type=content&limit=100', undefined, admin.token)).items.some((r) => r.target_id === postId);
        check(s, 'moderation: Delete asks first, focus on Cancel, and Cancel deletes nothing', askDelete.title === words['web.studio.moderation.ask.delete'] && askDelete.focus === 'moderation-ask-cancel' && stillOpen && (await js(`document.activeElement?.dataset.action`)) === 'delete', { askDelete, stillOpen, focus: await focused() });
        // Hide: the post is rejected and the report closed.
        await clickOn(`[data-ui="moderation-report"][data-type="content"][data-target="${postId}"] [data-ui="moderation-action"][data-action="reject"]`);
        await until(`!${row('content', postId)}`, 8000);
        let hidden = false;
        try {
            await api('GET', `/content/${postId}/social`, undefined, member.token);
        } catch {
            hidden = true;
        }
        check(s, 'moderation: Hide rejects the post, which its reader no longer sees, and closes the report', hidden && !(await api('GET', '/moderation/reports?limit=100', undefined, admin.token)).items.some((r) => r.target_id === postId), { hidden });
        // Dismiss: recorded in the audit log, about the person.
        await clickOn(`[data-ui="moderation-report"][data-type="profile"][data-target="${yuriId}"] [data-ui="moderation-action"][data-action="dismiss"]`);
        await until(`!${row('profile', yuriId)}`, 8000);
        const dismissed = (await api('GET', '/admin/audit?action=moderation.report_dismiss&limit=20', undefined, admin.token)).items.filter((e) => e.target === yuriId);
        check(s, 'moderation: Dismiss closes the report, recorded in the audit log about the person', dismissed.length === 1 && dismissed[0].details?.type === 'profile', dismissed);
        await shot('studio-moderation-1280-light');
        await api('DELETE', `/feed-posts/${postId}`, undefined, other.token);
    }

    // Phone width, light: each area.
    if (SHOTS) {
        await viewport(390, 844);
        for (const [path, name, ready] of [
            ['/studio', 'studio-home', 'dashboard'],
            ['/studio/settings/identity', 'studio-settings', 'settings-form'],
            ['/studio/permissions', 'studio-permissions', 'permission-grid'],
            ['/studio/roles', 'studio-roles', 'roles-table'],
            ['/studio/accounts', 'studio-accounts', 'account'],
            ['/studio/audit', 'studio-audit', 'audit-row'],
        ]) {
            await go(path);
            await until(ui(ready), 8000);
            await shot(`${name}-390-light`);
        }
        await viewport(1280, 800);
    }
}

// ---------- Studio's second batch, as the owner: languages, pages and menus, modules, agents ----------
if (group('studio-batch2')) {
    const s = 'studio-batch2';
    await as(admin);
    await viewport(1280, 800);
    /** The confirm dialog, if this write asked for it: the owner's password and code. */
    const confirmIfAsked = async () => {
        if (!(await until(`document.activeElement?.getAttribute('name') === 'password' && ${ui('prompt')}`, 1500))) return false;
        await typeText(admin.password);
        await js(`document.querySelector('[role=dialog] input[name=code]')?.focus()`);
        await typeText(await nextCode(admin));
        await key('Enter');
        await until(`!document.querySelector('[role=dialog] input[name=password]')`, 6000);
        return true;
    };
    const keyRow = (k) => `[data-ui="word"][data-key="${k}"]`;
    const keysOf = async (locale, q) => (await api('GET', `/admin/i18n/keys?locale=${locale}&q=${encodeURIComponent(q)}`, undefined, admin.token)).items;

    // Languages: a key found by its name, its built-in words beside the site's, saved and put back.
    await go('/studio/languages/en');
    await until(`${ui('language-list')} && document.querySelector('[data-ui="word"]')`, 8000);
    const langs = await js(`[...document.querySelectorAll('[data-ui="language"]')].map((l) => l.dataset.locale)`);
    check(s, 'languages: every language listed, with the words of the one chosen below', langs.includes('en') && langs.includes('ru') && (await js(`${ui('words')}.dataset.locale`)) === 'en', langs);
    await js(`${ui('words-search')}.focus()`);
    await typeText('menu.sign_in');
    await until(`document.querySelector('${keyRow('menu.sign_in')}')`, 6000);
    const shipped = await js(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-shipped"]').textContent`);
    check(s, "languages: a search finds the key, with its built-in words beside the field for the site's", shipped === words['menu.sign_in'], shipped);
    await js(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-box"]').focus()`);
    await typeText(`Enter ${tag}`);
    // Unsaved: leaving back to the launcher asks first, Stay keeps the words.
    await clickOn('[data-ui="studio-home-link"]');
    const asked = await until(ui('leave'), 4000);
    await clickOn('[data-ui="leave-stay"]');
    await until(`!${ui('leave')}`, 3000);
    const stayed = await js(`[location.pathname, document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-box"]')?.value]`);
    check(s, 'unsaved words: leaving asks first, and Stay keeps them', asked && stayed[0] === '/studio/languages/en' && stayed[1] === `Enter ${tag}`, stayed);
    const unload = await js(`(() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return e.defaultPrevented; })()`);
    check(s, 'unsaved words: closing the tab asks too (beforeunload)', unload, unload);
    await clickOn(`${keyRow('menu.sign_in')} [data-ui="word-save"]`);
    await confirmIfAsked();
    await until(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-changed"]')`, 6000);
    const savedWord = (await keysOf('en', 'menu.sign_in')).find((k) => k.key === 'menu.sign_in');
    check(s, "languages: Save stores the site's words for the key", savedWord?.message === `Enter ${tag}`, savedWord?.message);
    await shot('studio-languages-1280-light');
    // Typed while a save is on its way: still a draft, so it isn't lost when the viewer leaves.
    {
        const box = `${keyRow('menu.sign_in')} [data-ui="word-box"]`;
        const endOfBox = () => js(`(() => { const i = document.querySelector('${box}'); i.focus(); i.setSelectionRange(i.value.length, i.value.length); })()`);
        await endOfBox();
        await typeText(' more');
        const held = await hold('PUT', '*/api/v1/admin/i18n/en/*');
        await clickOn(`${keyRow('menu.sign_in')} [data-ui="word-save"]`);
        await confirmIfAsked();
        const paused = await held.paused;
        await endOfBox();
        await typeText(' again');
        await held.release();
        const answered = await until(`!document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-reset"]')?.getAttribute('aria-disabled')`, 6000);
        await sleep(150);
        const after = await js(`[document.querySelector('${box}')?.value, !document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-save"]')?.getAttribute('aria-disabled'), (() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return e.defaultPrevented; })()]`);
        const stored = (await keysOf('en', 'menu.sign_in')).find((k) => k.key === 'menu.sign_in');
        check(s, 'languages: words typed while a save is on its way stay a draft, and the tab asks before they go', paused && answered && after[0] === `Enter ${tag} more again` && after[1] && after[2] && stored?.message === `Enter ${tag} more`, { paused, answered, after, stored: stored?.message });
    }
    await clickOn(`${keyRow('menu.sign_in')} [data-ui="word-reset"]`);
    await until(`!document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-changed"]')`, 6000);
    const reset = (await keysOf('en', 'menu.sign_in')).find((k) => k.key === 'menu.sign_in');
    check(s, 'languages: Back to built in removes them', reset && reset.message === null, reset?.message);
    // Russian: a plural key says the language's four forms.
    await pick('[data-ui="words-language"]', 'ru');
    await until(`${ui('words')}?.dataset.locale === 'ru'`, 6000);
    const russian = await picked('[data-ui="words-language"]');
    await js(`${ui('words-search')}.focus()`);
    await typeText('web.studio.accounts.shown');
    await until(`document.querySelector('${keyRow('web.studio.accounts.shown')}')`, 6000);
    const forms = await js(`document.querySelector('${keyRow('web.studio.accounts.shown')} .ui-help[id$="-forms"]')?.textContent ?? null`);
    check(s, 'languages: a plural says the forms Russian has: one, few, many, other', !!forms && forms.includes('one, few, many, other'), forms);
    // The plural template writes Russian's forms into the plural the key has, on the argument it counts.
    const pluralBox = `document.querySelector('${keyRow('web.studio.accounts.shown')} [data-ui="word-box"]')`;
    await clickOn(`${keyRow('web.studio.accounts.shown')} [data-ui="word-plural"]`);
    const template = await js(`${pluralBox}.value`);
    check(s, 'languages: the plural template has the forms Russian has, on the counted argument, with its exact numbers', /^\{count, plural, =0 \{[^}]*\} one \{[^}]*\} few \{[^}]*\} many \{[^}]*\} other \{[^}]*\}\}$/.test(template), template);
    // Typed words the list no longer shows are said, with a way back to them.
    await js(`(() => { const i = ${ui('words-search')}; i.focus(); i.select(); })()`);
    await typeText('menu.sign_in');
    await until(`document.querySelector('${keyRow('menu.sign_in')}') && !document.querySelector('${keyRow('web.studio.accounts.shown')}')`, 6000);
    const hidden = await js(`${ui('words-hidden-drafts')}?.textContent ?? null`);
    check(s, 'languages: words typed in a key the search no longer lists are said to be there', !!hidden && hidden.includes('1'), hidden);
    // A whole language comes in as a file: all of it or none. The key is on screen as it comes in.
    const file = JSON.stringify({ 'menu.sign_in': `Войти ${tag}` });
    await js(`(() => { const i = ${ui('words-import')}; const d = new DataTransfer(); d.items.add(new File([${JSON.stringify(file)}], 'ru.json', { type: 'application/json' })); i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await confirmIfAsked();
    const imported = await until(`${ui('import-result')}?.textContent.includes('1')`, 8000);
    const ruWord = (await keysOf('ru', 'menu.sign_in')).find((k) => k.key === 'menu.sign_in');
    check(s, 'languages: importing a file stores its words, and says how many', imported && ruWord?.message === `Войти ${tag}`, await js(`${ui('import-result')}?.textContent ?? null`));
    const importedBox = (await until(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-box"]')?.value === ${JSON.stringify(`Войти ${tag}`)}`, 4000)) && (await until(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-changed"]')`, 2000));
    check(s, "languages: a key listed while its words are imported shows the imported words in its box", importedBox, await js(`document.querySelector('${keyRow('menu.sign_in')} [data-ui="word-box"]')?.value ?? null`));
    await clickOn('[data-ui="words-show-drafts"]');
    const draftsShown = await js(`[...document.querySelectorAll('[data-ui="word"]')].map((w) => w.dataset.key)`);
    check(s, 'languages: Show them lists the keys with unsaved words', draftsShown.join() === 'web.studio.accounts.shown' && (await js(`${pluralBox}?.value`)) === template, draftsShown);
    // A language picked in the select is held by the question; Stay puts the select back on the language shown.
    await pick('[data-ui="words-language"]', 'en');
    const heldPick = await until(ui('leave'), 4000);
    await clickOn('[data-ui="leave-stay"]');
    await until(`!${ui('leave')}`, 3000);
    const afterStay = [await picked('[data-ui="words-language"]', russian), await js(`${ui('words')}.dataset.locale`), await js('location.pathname')];
    check(s, 'languages: Stay after picking another language puts the select back on the one shown', heldPick && !!russian && afterStay.join() === `${russian},ru,/studio/languages/ru`, { russian, afterStay });
    // The draft dropped: nothing is unsaved any more.
    // Pressed by script: the import's toast can sit over the row for a moment.
    await js(`document.querySelector('${keyRow('web.studio.accounts.shown')} [data-ui="word-reset"]').click()`);
    const clean = await until(`(() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return !e.defaultPrevented && !${ui('words-drafts')} && !${ui('words-hidden-drafts')}; })()`, 3000);
    check(s, 'languages: a dropped draft leaves nothing unsaved', clean, await js(`(() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return { prevented: e.defaultPrevented, drafts: ${ui('words-drafts')}?.textContent ?? null, hidden: ${ui('words-hidden-drafts')}?.textContent ?? null, box: ${pluralBox}?.value ?? null, reset: !!document.querySelector('${keyRow('web.studio.accounts.shown')} [data-ui="word-reset"]'), focus: document.activeElement?.dataset.ui ?? document.activeElement?.tagName }; })()`));
    await confirmed(admin);
    await api('DELETE', `/admin/i18n/ru/menu.sign_in`, undefined, admin.token).catch(() => {});
    // The order of languages, by keyboard: the second picked up, moved above the first, put down.
    const before = (await api('GET', '/admin/i18n/languages', undefined, admin.token)).languages.filter((l) => l.taken).map((l) => l.locale);
    const second = before[1];
    await js(`document.querySelector('[data-move="lang-${second}"]').focus()`);
    await key('Enter');
    await key('ArrowUp');
    await until(`document.querySelector('[data-ui="language-rows"] [data-ui="language"]')?.dataset.locale === '${second}'`, 6000);
    await confirmIfAsked();
    await sleep(800);
    await key('Enter');
    const after = (await api('GET', '/admin/i18n/languages', undefined, admin.token)).languages.filter((l) => l.taken).map((l) => l.locale);
    check(s, 'languages: a language picked up by keyboard and moved up keeps its place, and focus stays on its handle', after[0] === second && (await js(`document.activeElement?.dataset.move`)) === `lang-${second}`, { before, after, focus: await focused() });
    await api('PUT', '/admin/i18n/languages/order', { locales: before }, admin.token);

    // Pages: a new page, two blocks, moved by keyboard and by dragging, previewed, saved, deleted.
    const uri = `/e2e-${tag}`;
    await go('/studio/pages');
    await until(ui('pages-table'), 8000);
    await shot('studio-pages-1280-light');
    await clickOn('[data-ui="page-new"]');
    await until(`${ui('page-new-form')} && document.activeElement?.getAttribute('name') === 'uri'`, 5000);
    await typeText(uri);
    await js(`document.querySelector('[data-ui="page-new-form"] input[name=title]').focus()`);
    await typeText('E2E page');
    await key('Enter');
    await confirmIfAsked();
    const built = await until(`${ui('builder')}?.dataset.page === ${JSON.stringify(uri)}`, 8000);
    check(s, 'pages: New page makes one and opens its builder', built, await js('location.pathname'));
    // Its header's cover is placed in its frame before it goes up, as every cover is (docs/web-controls.md, "Placing a cover").
    const coverSent = sent.length;
    const chooseCover = async () => {
        await js(`(() => { const b = atob('${png(600, 900, [40, 120, 90]).toString('base64')}'); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i);
            const dt = new DataTransfer(); dt.items.add(new File([a], 'page.png', { type: 'image/png' }));
            const input = document.querySelector('[data-ui="header-settings"] input[type="file"]'); input.files = dt.files; input.dispatchEvent(new Event('change', { bubbles: true })); })()`);
        await until(ui('cover-crop-stage'), 8000);
        await sleep(400);
    };
    const uploadsSent = () => sent.slice(coverSent).filter((r) => r.method === 'POST' && /\/uploads/.test(r.url)).length;
    await chooseCover();
    await key('Escape');
    await until(`!${ui('cover-crop-stage')}`, 4000);
    const givenUp = { sent: uploadsSent(), cover: await js(`!!${ui('header-cover-clear')}`), focus: await js(`document.activeElement?.dataset.ui`) };
    await chooseCover();
    await clickOn('[data-ui="cover-crop-apply"]');
    const placed = await until(`${ui('header-cover-clear')} && !${ui('cover-crop-stage')}`, 8000);
    check(s, 'pages: a cover is placed in its frame before it is uploaded, and given up, none is', placed && uploadsSent() === 1 && givenUp.sent === 0 && !givenUp.cover && givenUp.focus === 'header-cover-upload', { placed, sent: uploadsSent(), givenUp });
    await clickOn('[data-ui="header-cover-clear"]');
    await until(`!${ui('header-cover-clear')}`, 4000);
    const types = await api('GET', '/admin/layout/blocks', undefined, admin.token);
    const text = types.find((b) => b.kind === 'layout.text') ?? types[0];
    for (const [n, title] of [[1, 'First'], [2, 'Second']]) {
        await pick('[data-ui=\"block-add-kind\"]', text.kind);
        await clickOn('[data-ui="block-add"]');
        await until(`document.querySelectorAll('[data-ui="block"]').length >= ${n} && document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]')`, 4000);
        await js(`document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]').focus()`);
        await typeText(title);
        await sleep(100);
    }
    const order = () => js(`[...document.querySelectorAll('[data-ui="cell"][data-cell="main"] [data-ui="block"] .block-name strong')].map((n) => n.textContent)`);
    const added = await order();
    const secondKey = await js(`[...document.querySelectorAll('[data-ui="block"]')].find((b) => b.querySelector('.block-name strong').textContent === 'Second')?.dataset.key ?? null`);
    await js(`document.querySelector('[data-move="block-${secondKey}"]').focus()`);
    await key('Enter');
    await key('ArrowUp');
    await sleep(150);
    await key('Enter');
    const moved = await order();
    const said = await js(`${ui('move-status')}?.textContent ?? null`);
    check(s, 'pages: a block picked up by keyboard moves up its cell, focus on its handle, and the move is said', added.join() === 'First,Second' && moved.join() === 'Second,First' && (await js(`document.activeElement?.dataset.move`)) === `block-${secondKey}` && !!said, { added, moved, said });
    // And dragged back below with the mouse (HTML drag and drop).
    await js(`(() => { const d = new DataTransfer(); const h = document.querySelector('[data-move="block-${secondKey}"]'); h.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: d })); const t = [...document.querySelectorAll('[data-ui="block"]')].find((b) => b.dataset.key !== ${JSON.stringify(secondKey)}); const r = t.getBoundingClientRect(); t.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: d, clientX: r.x + 5, clientY: r.bottom - 2 })); t.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: d, clientX: r.x + 5, clientY: r.bottom - 2 })); h.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: d })); })()`);
    await sleep(150);
    const draggedOrder = await order();
    check(s, 'pages: dragging a block onto the lower half of another puts it after', draggedOrder.join() === 'First,Second', draggedOrder);
    // A block whose number parameter holds what its form refuses, then removed: it doesn't hold the save.
    const isInteger = (p) => p?.type === 'integer' || (Array.isArray(p?.type) && p.type.includes('integer'));
    const counted = types.find((b) => Object.values(b.params?.properties ?? {}).some(isInteger));
    if (counted) {
        const param = Object.entries(counted.params.properties).find(([, p]) => isInteger(p))[0];
        await pick('[data-ui=\"block-add-kind\"]', counted.kind);
        await clickOn('[data-ui="block-add"]');
        const field = `[data-ui="block-panel"] [data-path="${param}"] input`;
        await until(`document.querySelector('${field}')`, 4000);
        await js(`(() => { const i = document.querySelector('${field}'); i.focus(); i.select(); })()`);
        await typeText('abc');
        const refused = await until(`document.querySelector('${field}')?.getAttribute('aria-invalid') === 'true'`, 2000);
        await clickOn('[data-ui="block-panel"] [data-ui="block-remove"]');
        check(s, `pages: a refused ${param} is said at its field, and the block removed`, refused && (await order()).join() === 'First,Second', { refused, order: await order() });
    }
    // A count refused again, then another block added (its panel opens) and the first opened again: its form is
    // drawn from what it last took, and Save sends. A kind that needs nothing else, so the page can be saved.
    const listed = types.find((b) => Object.values(b.params?.properties ?? {}).some(isInteger) && !(b.params?.required ?? []).length);
    if (listed) {
        const param = Object.entries(listed.params.properties).find(([, p]) => isInteger(p))[0];
        const field = `[data-ui="block-panel"] [data-path="${param}"] input`;
        await pick('[data-ui=\"block-add-kind\"]', listed.kind);
        await clickOn('[data-ui="block-add"]');
        await until(`document.querySelector('${field}')`, 4000);
        const countedKey = await js(`document.querySelector('[data-ui="block-panel"]')?.closest('[data-ui="block"]')?.dataset.key ?? null`);
        await js(`(() => { const i = document.querySelector('${field}'); i.focus(); i.select(); })()`);
        await typeText('abc');
        const refusedAgain = await until(`document.querySelector('${field}')?.getAttribute('aria-invalid') === 'true'`, 2000);
        await pick('[data-ui=\"block-add-kind\"]', text.kind);
        await clickOn('[data-ui="block-add"]');
        await until(`document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]') && document.querySelector('[data-ui="block-panel"]')?.closest('[data-ui="block"]')?.dataset.key !== ${JSON.stringify(countedKey)}`, 4000);
        await js(`document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]').focus()`);
        await typeText('Third');
        await clickOn(`[data-ui="block"][data-key="${countedKey}"] [data-ui="block-open"]`);
        await until(`document.querySelector('${field}')`, 4000);
        const reopened = await js(`[document.querySelector('${field}')?.getAttribute('aria-invalid') ?? null, document.querySelectorAll('[data-ui="builder"] [aria-invalid="true"]').length]`);
        const putsBefore = sent.filter((r) => r.method === 'PUT' && r.url.includes('/admin/layout/pages/')).length;
        const errorText = () => js(`document.querySelector('[data-ui="builder"] .form-error, [data-ui="builder"] [data-ui="field-error"], [data-ui="page-error"]')?.textContent ?? null`);
        await clickOn('[data-ui="page-save"]');
        await confirmIfAsked();
        const sentAfter = await until(`!${ui('page-unsaved')}`, 8000);
        const putsAfter = sent.filter((r) => r.method === 'PUT' && r.url.includes('/admin/layout/pages/')).length;
        check(s, `pages: a refused ${param} is let go when another block's panel opens, so Save sends`, refusedAgain && reopened[0] !== 'true' && reopened[1] === 0 && sentAfter && putsAfter === putsBefore + 1, { kind: listed.kind, refusedAgain, reopened, sent: putsAfter - putsBefore, error: await errorText() });
        // Both taken out again, so the page goes on with First and Second.
        for (const name of [null, 'Third']) {
            const k = name ? await js(`[...document.querySelectorAll('[data-ui="block"]')].find((b) => b.querySelector('.block-name strong').textContent === ${JSON.stringify(name)})?.dataset.key ?? null`) : null;
            if (k) await clickOn(`[data-ui="block"][data-key="${k}"] [data-ui="block-open"]`);
            await until(`document.querySelector('[data-ui="block-panel"] [data-ui="block-remove"]')`, 4000);
            await clickOn('[data-ui="block-panel"] [data-ui="block-remove"]');
            await sleep(100);
        }
        check(s, 'pages: the extra blocks are removed again', (await order()).join() === 'First,Second', await order());
    } else check(s, 'pages: a block kind with a count and nothing required, for the refused-count save', false, types.map((b) => b.kind));
    // Back with unsaved changes asks too (the router's popstate); Stay keeps the builder and the draft.
    await js('history.back()');
    const backAsked = await until(ui('leave'), 4000);
    await clickOn('[data-ui="leave-stay"]');
    await until(`!${ui('leave')}`, 3000);
    const backStayed = await js(`[location.pathname.startsWith('/studio/pages/'), ${ui('builder')}?.dataset.page, !!${ui('page-unsaved')}]`);
    check(s, 'pages: Back with unsaved blocks asks first, and Stay keeps the builder and its draft', backAsked && backStayed[0] && backStayed[1] === uri && backStayed[2], backStayed);
    // Preview before saving: una-rs resolves the draft.
    await clickOn('[data-ui="preview-run"]');
    await confirmIfAsked();
    await until(`document.querySelectorAll('[data-ui="preview-block"]').length === 2`, 6000);
    check(s, 'pages: Preview shows the unsaved page as una-rs resolves it', (await js(`document.querySelectorAll('[data-ui="preview-block"]').length`)) === 2, await js(`${ui('preview-result')}?.innerText.slice(0, 200) ?? null`));
    await clickOn('[data-ui="page-save"]');
    await confirmIfAsked();
    await until(`!${ui('page-unsaved')}`, 8000);
    const savedPage = (await api('GET', '/admin/layout/pages', undefined, admin.token)).find((p) => p.uri === uri);
    const definition = savedPage ? await api('GET', `/admin/layout/pages/${savedPage.id}`, undefined, admin.token) : null;
    check(s, 'pages: Save stores the blocks in the order shown', definition?.blocks.map((b) => b.title).join() === 'First,Second', definition?.blocks.map((b) => [b.cell, b.title]) ?? (await js(`${ui('page-error')}?.textContent ?? document.querySelector('[data-ui="builder"] .form-error, [data-ui="builder"] [data-ui="field-error"]')?.textContent ?? null`)));
    check(s, 'pages: the page has a link to open it', (await js(`${ui('page-open')}?.getAttribute('href')`)) === uri, await js(`${ui('page-open')}?.getAttribute('href') ?? null`));
    // Typed while a save is on its way: kept on screen and still unsaved, the open block's title keeping the focus.
    {
        const endOf = (sel) => js(`(() => { const i = document.querySelector('${sel}'); i.focus(); i.setSelectionRange(i.value.length, i.value.length); })()`);
        const firstKey = await js(`[...document.querySelectorAll('[data-ui="block"]')].find((b) => b.querySelector('.block-name strong').textContent === 'First')?.dataset.key ?? null`);
        const firstOpen = `[data-ui="block"][data-key="${firstKey}"] [data-ui="block-open"]`;
        if ((await js(`document.querySelector('${firstOpen}')?.getAttribute('aria-expanded')`)) !== 'true') await clickOn(firstOpen);
        await until(`document.querySelector('[data-ui="block"][data-key="${firstKey}"] [data-ui="block-panel"] [data-ui="block-title"]')`, 4000);
        await endOf('[data-ui="page-title"]');
        await typeText(' Rev');
        const held = await hold('PUT', '*/api/v1/admin/layout/pages/*');
        await clickOn('[data-ui="page-save"]');
        await confirmIfAsked();
        const paused = await held.paused;
        await endOf('[data-ui="page-title"]');
        await typeText(' typed');
        await endOf('[data-ui="block-panel"] [data-ui="block-title"]');
        await typeText(' during');
        await held.release();
        const answered = await until(`${ui('page-save')}?.getAttribute('aria-disabled') !== 'true'`, 6000);
        const after = await js(`[${ui('page-title')}?.value, document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]')?.value ?? null, !!${ui('page-unsaved')}, document.activeElement?.dataset.ui ?? document.activeElement?.tagName, (() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return e.defaultPrevented; })()]`);
        const stored = savedPage ? await api('GET', `/admin/layout/pages/${savedPage.id}`, undefined, admin.token) : null;
        check(s, 'pages: what is typed while a save is on its way stays on screen and unsaved, and the tab asks before it goes', paused && answered && after[0] === 'E2E page Rev typed' && after[1] === 'First during' && after[2] && after[3] === 'block-title' && after[4] && stored?.title === 'E2E page Rev' && stored?.blocks[0]?.title === 'First', { paused, answered, after, stored: [stored?.title, stored?.blocks.map((b) => b.title)] });
        await clickOn('[data-ui="page-save"]');
        await confirmIfAsked();
        await until(`!${ui('page-unsaved')}`, 8000);
        const again = savedPage ? await api('GET', `/admin/layout/pages/${savedPage.id}`, undefined, admin.token) : null;
        check(s, 'pages: and the next Save stores it', again?.title === 'E2E page Rev typed' && again?.blocks.map((b) => b.title).join() === 'First during,Second', [again?.title, again?.blocks.map((b) => b.title)]);
    }
    const unloadsBefore = unloadDialogs.length;
    const builderClean = await js(`(() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return !e.defaultPrevented; })()`);
    await clickOn('[data-ui="pages-back"]');
    const backFree = (await until(ui('pages-table'), 6000)) && !(await js(`!!${ui('leave')}`));
    check(s, 'pages: once saved, the builder asks nothing when left (in the app or the tab)', builderClean && backFree, { builderClean, backFree });
    await js('history.back()');
    await until(`${ui('builder')}?.dataset.page === ${JSON.stringify(uri)}`, 8000);
    await shot('studio-page-builder-1280-light');
    // Pressed by script: the Saved toast sits over the bar's far end for a moment.
    await js(`${ui('page-delete')}.click()`);
    await until(ui('page-delete-form'), 4000);
    await clickOn('[data-ui="page-delete-form-submit"]');
    await confirmIfAsked();
    const pageGone = await until(`${ui('pages-table')} && !document.querySelector('tr[data-page="${uri}"]')`, 8000);
    check(s, 'pages: Delete asks, then deletes it and goes back to the pages', pageGone && !(await api('GET', '/admin/layout/pages', undefined, admin.token)).some((p) => p.uri === uri), pageGone);
    // Nothing left unsaved: loading another page raises no "leave this page?".
    await go('/studio/pages?tab=menus');
    check(s, 'pages: a saved and deleted page leaves nothing for the tab to ask about', unloadDialogs.length === unloadsBefore, unloadDialogs.slice(unloadsBefore));

    // A block's key follows it through a save, though una-rs answers the blocks by cell and not as they were sent:
    // on a page with a side cell, a block added to main and saved keeps its panel, and what is typed next is its own.
    {
        const cellsUri = `/e2e-cells-${tag}`;
        await go('/studio/pages');
        await until(ui('pages-table'), 8000);
        await clickOn('[data-ui="page-new"]');
        await until(`${ui('page-new-form')} && document.activeElement?.getAttribute('name') === 'uri'`, 5000);
        await typeText(cellsUri);
        await js(`document.querySelector('[data-ui="page-new-form"] input[name=title]').focus()`);
        await typeText('E2E cells');
        await key('Enter');
        await confirmIfAsked();
        await until(`${ui('builder')}?.dataset.page === ${JSON.stringify(cellsUri)}`, 8000);
        await js(`document.querySelector('[data-ui="page-layout-option"][data-value="sidebar_right"]').click()`);
        await until(`document.querySelector('[data-ui="cell"][data-cell="side"]')`, 4000);
        const addTo = async (cell, title) => {
            await pick('[data-ui="block-add-kind"]', text.kind);
            await pick('[data-ui="block-add-cell"]', cell);
            await clickOn('[data-ui="block-add"]');
            await until(`document.querySelector('[data-ui="cell"][data-cell="${cell}"] [data-ui="block-panel"] [data-ui="block-title"]')?.value === ''`, 4000);
            await js(`document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]').focus()`);
            await typeText(title);
            await sleep(100);
        };
        const savePage = async () => {
            await clickOn('[data-ui="page-save"]');
            await confirmIfAsked();
            return until(`!${ui('page-unsaved')}`, 8000);
        };
        const openPanel = () => js(`(() => { const p = document.querySelector('[data-ui="block-panel"]'); const b = p?.closest('[data-ui="block"]'); return [p?.querySelector('[data-ui="block-title"]')?.value ?? null, b?.closest('[data-ui="cell"]')?.dataset.cell ?? null, b?.dataset.key ?? null]; })()`);
        const storedBlocks = async () => {
            const page = (await api('GET', '/admin/layout/pages', undefined, admin.token)).find((p) => p.uri === cellsUri);
            return page ? (await api('GET', `/admin/layout/pages/${page.id}`, undefined, admin.token)).blocks.map((b) => `${b.cell}:${b.title}`) : null;
        };
        await addTo('main', 'M1');
        await addTo('side', 'S1');
        await savePage();
        // Added last in the builder's list, behind the side block; una-rs answers it before that one.
        await addTo('main', 'NEW');
        const before = await openPanel();
        const savedNew = await savePage();
        const after = await openPanel();
        check(s, 'pages: after a save the open panel is still the block that was added to main, not the side block una-rs answers after it', savedNew && before[0] === 'NEW' && after[0] === 'NEW' && after[1] === 'main' && after[2] === before[2], { before, after, stored: await storedBlocks() });
        if (after[0] !== null) {
            await js(`(() => { const i = document.querySelector('[data-ui="block-panel"] [data-ui="block-title"]'); i.focus(); i.setSelectionRange(i.value.length, i.value.length); })()`);
            await typeText(' more');
            await savePage();
        }
        const storedAfter = await storedBlocks();
        check(s, 'pages: and what is typed in it next is stored as its title, the other blocks as they were', storedAfter?.join() === 'main:M1,main:NEW more,side:S1', storedAfter);
        await js(`${ui('page-delete')}.click()`);
        await until(ui('page-delete-form'), 4000);
        await clickOn('[data-ui="page-delete-form-submit"]');
        await confirmIfAsked();
        await until(`${ui('pages-table')} && !document.querySelector('tr[data-page="${cellsUri}"]')`, 8000);
        await go('/studio/pages?tab=menus');
    }

    // Menus: a new one, two items, the second moved under the first by keyboard, saved, deleted.
    const menuName = `e2e_${tag}`;
    await until(ui('menu-list'), 8000);
    await clickOn('[data-ui="menu-new"]');
    await until(`${ui('menu-new-form')} && document.activeElement?.getAttribute('name') === 'name'`, 5000);
    await typeText(menuName);
    await key('Enter');
    await until(`${ui('menu-editor')}?.dataset.menu === ${JSON.stringify(menuName)}`, 6000);
    for (const [label, path] of [['One', '/one'], ['Two', '/two']]) {
        await clickOn('[data-ui="item-add"]');
        await until(`document.activeElement?.dataset.ui === 'item-label'`, 4000);
        await typeText(label);
        await js(`(() => { const i = document.querySelector('[data-ui="item-panel"] [data-ui="item-path"]'); i.focus(); i.select(); })()`);
        await typeText(path);
    }
    const two = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].find((i) => i.dataset.label === 'Two')?.dataset.itemKey ?? null`);
    await js(`document.querySelector('[data-move="item-${two}"]').focus()`);
    await key('Enter');
    await key('ArrowRight');
    await sleep(150);
    await key('Enter');
    const nested = await js(`!!document.querySelector('[data-ui="menu-item"][data-label="One"] .children [data-ui="menu-item"][data-label="Two"]')`);
    await clickOn('[data-ui="menu-save"]');
    await confirmIfAsked();
    await until(`!${ui('menu-unsaved')}`, 8000);
    await sleep(300);
    const menu = (await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === menuName);
    check(s, 'menus: an item moved right by keyboard goes under the one above, and Save stores it so', nested && menu?.items.length === 1 && menu.items[0].label === 'One' && menu.items[0].children?.[0]?.label === 'Two' && menu.items[0].children[0].target.path === '/two', { nested, items: menu?.items });
    const menuUnloads = unloadDialogs.length;
    const menuClean = await js(`(() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return !e.defaultPrevented; })()`);
    check(s, 'menus: once saved, the editor asks nothing when the tab closes', menuClean, menuClean);
    await shot('studio-menu-1280-light');
    // Typed while a save is on its way: still unsaved, so neither the app nor the tab lets it go unasked.
    {
        const oneOpen = '[data-ui="menu-item"][data-label="One"] [data-ui="item-open"]';
        if ((await js(`document.querySelector('${oneOpen}')?.getAttribute('aria-expanded')`)) !== 'true') await clickOn(oneOpen);
        const label = '[data-ui="menu-item"][data-label="One"] [data-ui="item-panel"] [data-ui="item-label"]';
        await until(`document.querySelector('${label}')`, 4000);
        const endOfLabel = () => js(`(() => { const i = document.querySelector('[data-ui="item-panel"] [data-ui="item-label"]'); i.focus(); i.setSelectionRange(i.value.length, i.value.length); })()`);
        await endOfLabel();
        await typeText(' Two');
        const held = await hold('PUT', '*/api/v1/admin/layout/menus/*');
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        const paused = await held.paused;
        await endOfLabel();
        await typeText(' Three');
        await held.release();
        const answered = await until(`${ui('menu-save')}?.getAttribute('aria-disabled') !== 'true'`, 6000);
        const after = await js(`[document.querySelector('[data-ui="item-panel"] [data-ui="item-label"]')?.value ?? null, !!${ui('menu-unsaved')}, (() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return e.defaultPrevented; })()]`);
        const stored = (await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === menuName);
        check(s, 'menus: what is typed while a save is on its way stays unsaved, and the tab asks before it goes', paused && answered && after[0] === 'One Two Three' && after[1] && after[2] && stored?.items[0]?.label === 'One Two', { paused, answered, after, stored: stored?.items[0]?.label });
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        const again = (await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === menuName);
        check(s, 'menus: and the next Save stores it', again?.items[0]?.label === 'One Two Three', again?.items[0]?.label);
    }
    // Pressed by script: the Saved toast sits over the bar's far end for a moment.
    await js(`${ui('menu-delete')}.click()`);
    await until(ui('menu-delete-form'), 4000);
    await clickOn('[data-ui="menu-delete-form-submit"]');
    await confirmIfAsked();
    await until(ui('menu-list'), 8000);
    check(s, 'menus: Delete asks, then deletes it', !(await api('GET', '/admin/layout/menus', undefined, admin.token)).some((m) => m.name === menuName), menuName);
    await go('/studio/modules');
    check(s, 'menus: a saved and deleted menu leaves nothing for the tab to ask about', unloadDialogs.length === menuUnloads && !(await js(`!!${ui('leave')}`)), unloadDialogs.slice(menuUnloads));

    // Row menus (docs/web-frame.md, "Row actions"): profile_row's actions picked from the declared ones, reordered
    // by keyboard and saved; what People's rows then offer, Dismiss pressed; and the menu put back as it was.
    {
        const storedRow = async () => ((await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === 'profile_row')?.items ?? []).map((i) => i.target.action ?? i.target.type);
        const was = await storedRow();
        await go('/studio/pages?tab=menus');
        await until(`document.querySelector('[data-ui="menu"][data-menu="profile_row"]')`, 8000);
        const listed = await js(`(() => { const r = document.querySelector('[data-ui="menu"][data-menu="profile_row"]'); return [r.dataset.kind, r.querySelector('[data-ui="menu-kind"]')?.textContent.trim() ?? null]; })()`);
        check(s, 'row menus: profile_row is listed as an action menu', listed[0] === 'actions' && listed[1] === words['web.studio.menus.kind.actions'], listed);
        await go('/studio/pages/menu/profile_row');
        await until(`${ui('menu-editor')}?.dataset.menu === 'profile_row' && ${ui('menu-rows')}`, 8000);
        const about = await js(`${ui('menu-rows')}.textContent`);
        await clickOn('[data-ui="item-add"]');
        await until(`document.activeElement?.closest('[data-ui="item-action"]')`, 4000);
        const picked = await js(`document.activeElement.querySelector('.ui-select-value')?.textContent.trim() ?? null`);
        check(s, 'row menus: the editor says which rows it is for, and Add an action picks one the menu lacks, focus on its choice', was.join() === 'graph.follow' && about.includes(words['row_menu.profile_row']) && picked === words['row_action.identity.dismiss'] && (await js(`${ui('item-action-help')}?.textContent`)) === words['row_action.identity.dismiss.help'], { was, picked });
        const added = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].at(-1).dataset.itemKey`);
        await js(`document.querySelector('[data-move="item-${added}"]').focus()`);
        await key('Enter');
        await key('ArrowUp');
        await sleep(150);
        await key('Enter');
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const reordered = await storedRow();
        check(s, 'row menus: moved up by keyboard and saved, Dismiss comes before Follow', reordered.join() === 'identity.dismiss,graph.follow', reordered);

        await go('/people');
        await until(`document.querySelector('.member-main [data-ui="row-action"][data-action="identity.dismiss"]')`, 8000);
        const row = await js(`(() => { const r = document.querySelector('.member-main [data-ui="row-action"][data-action="identity.dismiss"]').closest('[data-ui="person"]'); return { id: r.dataset.id, actions: [...r.querySelectorAll('[data-ui="row-action"]')].map((b) => b.dataset.action) }; })()`);
        check(s, 'row menus: People’s rows offer what the menu holds, in its order', row.actions.join() === 'identity.dismiss,graph.follow', row);
        await clickOn(`[data-ui="person"][data-id="${row.id}"] [data-ui="row-action"][data-action="identity.dismiss"]`);
        await until(`!document.querySelector('.member-main [data-ui="person"][data-id="${row.id}"]')`, 6000);
        await sleep(300);
        const hidden = !(await api('GET', '/people?limit=100', undefined, admin.token)).items.some((p) => p.id === row.id);
        const toast = await until(`${ui('toast')}?.textContent.length > 0`, 4000);
        check(s, 'row menus: Dismiss takes the row out once una-rs has it, focus on the next row’s name, said in a toast', hidden && toast && (await js(`document.activeElement?.classList.contains('person-name')`)), { hidden, focus: await focused() });
        await api('DELETE', `/profiles/${row.id}/dismiss`, undefined, admin.token);

        await go('/studio/pages/menu/profile_row');
        await until(`${ui('menu-editor')}?.dataset.menu === 'profile_row'`, 8000);
        const dismissKey = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')][0].dataset.itemKey`);
        await clickOn(`[data-item-key="${dismissKey}"] [data-ui="item-open"]`);
        await until(`document.querySelector('[data-item-key="${dismissKey}"] [data-ui="item-remove"]')`, 4000);
        await clickOn(`[data-item-key="${dismissKey}"] [data-ui="item-remove"]`);
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const restored = await storedRow();
        check(s, 'row menus: an action removed and saved is gone; the menu is as it was', restored.join() === was.join(), restored);
    }

    // A discussion row's manage menu (discussion_row): content's actions, seeded with all nine; one switched off leaves
    // every row's menu, Add an action offers it back (and nothing of another subject), and the menu is as it was.
    {
        const storedDisc = async () => ((await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === 'discussion_row')?.items ?? []).map((i) => i.target.action ?? i.target.type);
        const was = await storedDisc();
        await api('POST', '/discussions', { title: 'A discussion for the row menu check', body_html: '<p>Its body.</p>' }, admin.token);
        const offered = async () => (await api('GET', '/discussions?limit=5', undefined, member.token)).items.flatMap((d) => (d.actions ?? []).map((a) => a.action));
        const before = await offered();
        await go('/studio/pages/menu/discussion_row');
        await until(`${ui('menu-editor')}?.dataset.menu === 'discussion_row' && ${ui('menu-rows')}`, 8000);
        const about = await js(`${ui('menu-rows')}.textContent`);
        const rows = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((r) => ({ key: r.dataset.itemKey, text: r.textContent }))`);
        const report = rows.find((r) => r.text.includes(words['row_action.social.report']));
        check(
            s,
            'row menus: discussion_row says which rows it is for and holds the nine content actions it was seeded with, worded',
            was.join() === 'social.favorite,discussions.subscribe,discussions.mark_read,social.edit,discussions.resolve,discussions.pin,discussions.lock,social.report,social.delete' && about.includes(words['row_menu.discussion_row']) && rows.length === 9 && !!report && before.includes('social.report'),
            { was, rows: rows.map((r) => r.text.trim().slice(0, 40)), before },
        );
        await clickOn(`[data-item-key="${report.key}"] [data-ui="item-open"]`);
        await until(`document.querySelector('[data-item-key="${report.key}"] [data-ui="item-remove"]')`, 4000);
        await clickOn(`[data-item-key="${report.key}"] [data-ui="item-remove"]`);
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const without = await offered();
        check(s, 'row menus: Report switched off in discussion_row leaves every discussion row’s menu', !(await storedDisc()).includes('social.report') && without.length > 0 && !without.includes('social.report'), { without });
        await clickOn('[data-ui="item-add"]');
        await until(`document.activeElement?.closest('[data-ui="item-action"]')`, 4000);
        const picked = await js(`document.activeElement.querySelector('.ui-select-value')?.textContent.trim() ?? null`);
        const back = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].at(-1).dataset.itemKey`);
        // The first action the menu lacks, in the catalog's order: discussion_row takes Feature too (slice M3), which
        // it isn't seeded with, so Report is chosen from the same select.
        if (picked !== words['row_action.social.report']) await pick(`[data-item-key="${back}"] [data-ui="item-action"]`, 'social.report');
        const chosen = await js(`document.querySelector('[data-item-key="${back}"] [data-ui="item-action"] .ui-select-value')?.textContent.trim() ?? null`);
        await js(`document.querySelector('[data-move="item-${back}"]').focus()`);
        await key('Enter');
        await key('ArrowUp');
        await sleep(150);
        await key('Enter');
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const restored = await storedDisc();
        check(s, 'row menus: Add an action offers a content action the menu lacks (Feature or Report), not an action of people’s or groups’ rows; Report chosen, moved above Delete and saved, the menu is as it was', [words['row_action.social.feature'], words['row_action.social.report']].includes(picked) && chosen === words['row_action.social.report'] && restored.join() === was.join() && (await offered()).includes('social.report'), { picked, chosen, restored });
    }

    // A post row's menu (post_row), seeded with the five actions every kind shares: Report switched off leaves every
    // post row's menu for a member, and Add an action offers it back.
    {
        const storedPost = async () => ((await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.name === 'post_row')?.items ?? []).map((i) => i.target.action ?? i.target.type);
        const was = await storedPost();
        await api('POST', '/posts', { title: 'A post for the row menu check', body_html: '<p>Its body.</p>', audience: 'public' }, admin.token);
        const offered = async () => (await api('GET', '/posts?limit=5', undefined, member.token)).items.flatMap((p) => (p.actions ?? []).map((a) => a.action));
        const before = await offered();
        await go('/studio/pages/menu/post_row');
        await until(`${ui('menu-editor')}?.dataset.menu === 'post_row' && ${ui('menu-rows')}`, 8000);
        const about = await js(`${ui('menu-rows')}.textContent`);
        const rows = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].map((r) => ({ key: r.dataset.itemKey, text: r.textContent }))`);
        const report = rows.find((r) => r.text.includes(words['row_action.social.report']));
        check(
            s,
            'row menus: post_row says which rows it is for and holds the five actions every kind shares, Delete last',
            was.join() === 'social.edit,social.favorite,social.feature,social.report,social.delete' && about.includes(words['row_menu.post_row']) && rows.length === 5 && !!report && before.includes('social.report'),
            { was, rows: rows.map((r) => r.text.trim().slice(0, 40)), before },
        );
        await clickOn(`[data-item-key="${report.key}"] [data-ui="item-open"]`);
        await until(`document.querySelector('[data-item-key="${report.key}"] [data-ui="item-remove"]')`, 4000);
        await clickOn(`[data-item-key="${report.key}"] [data-ui="item-remove"]`);
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const without = await offered();
        check(s, 'row menus: Report switched off in post_row leaves every post row’s menu', !(await storedPost()).includes('social.report') && without.length > 0 && !without.includes('social.report'), { without });
        await clickOn('[data-ui="item-add"]');
        await until(`document.activeElement?.closest('[data-ui="item-action"]')`, 4000);
        const picked = await js(`document.activeElement.querySelector('.ui-select-value')?.textContent.trim() ?? null`);
        const back = await js(`[...document.querySelectorAll('[data-ui="menu-item"]')].at(-1).dataset.itemKey`);
        await js(`document.querySelector('[data-move="item-${back}"]').focus()`);
        await key('Enter');
        await key('ArrowUp');
        await sleep(150);
        await key('Enter');
        await clickOn('[data-ui="menu-save"]');
        await confirmIfAsked();
        await until(`!${ui('menu-unsaved')}`, 8000);
        await sleep(300);
        const restored = await storedPost();
        // What the editor picks from is the catalog's actions for the menu's lists (studio/menus.tsx, `actionsFor`).
        const catalog = await api('GET', '/admin/layout/row-actions', undefined, admin.token);
        const spec = catalog.menus.find((m) => m.name === 'post_row');
        const takes = catalog.actions.filter((x) => x.subject === spec.subject && (!spec.lists.length || !x.lists.length || x.lists.some((l) => spec.lists.includes(l)))).map((x) => x.name);
        check(
            s,
            'row menus: Add an action offers Report back, not a discussion’s or an event’s own; moved above Delete and saved, the menu is as it was',
            picked === words['row_action.social.report'] && takes.includes('social.report') && !takes.some((n) => n.startsWith('discussions.') || n.startsWith('events.')) && restored.join() === was.join() && (await offered()).includes('social.report'),
            { picked, takes, restored },
        );
    }

    // Modules: what each brings, and one switched off and on again.
    const modules = await api('GET', '/admin/modules', undefined, admin.token);
    const free = modules.find((m) => !m.core && m.enabled && !modules.some((x) => x.enabled && x.depends_on.includes(m.name)));
    await go('/studio/modules');
    await until(`document.querySelectorAll('[data-ui="module"]').length === ${modules.length}`, 8000);
    const settingsLinks = await js(`[...document.querySelectorAll('[data-module="identity"] [data-ui="module-settings"]')].map((a) => a.getAttribute('href'))`);
    check(s, 'modules: every module listed, each with the settings groups it owns, linking into Configuration', settingsLinks.includes('/studio/settings/identity'), settingsLinks);
    await shot('studio-modules-1280-light');
    if (free) {
        await clickOn(`[data-module="${free.name}"] [data-ui="module-toggle"]`);
        await confirmIfAsked();
        await until(`document.querySelector('[data-module="${free.name}"]')?.dataset.enabled === 'false'`, 8000);
        const off = (await api('GET', '/admin/modules', undefined, admin.token)).find((m) => m.name === free.name).enabled;
        await clickOn(`[data-module="${free.name}"] [data-ui="module-toggle"]`);
        await confirmIfAsked();
        await until(`document.querySelector('[data-module="${free.name}"]')?.dataset.enabled === 'true'`, 8000);
        const on = (await api('GET', '/admin/modules', undefined, admin.token)).find((m) => m.name === free.name).enabled;
        check(s, `modules: ${free.name} switched off, then on again`, off === false && on === true, { off, on });
    }
    const needed = modules.find((m) => !m.core && m.enabled && modules.some((x) => x.enabled && x.depends_on.includes(m.name)));
    if (needed) {
        const why = await js(`[document.querySelector('[data-module="${needed.name}"] [data-ui="module-toggle"]')?.getAttribute('aria-disabled'), document.getElementById('why-${needed.name}')?.textContent]`);
        check(s, 'modules: one that other modules need says so, and its switch is held', why[0] === 'true' && why[1].length > 0, why);
    }

    // Agents: a provider (its key sent without an Idempotency-Key), a webhook agent, its key shown once.
    const tabNamed = (name) => js(`[...document.querySelectorAll('[role=tab]')].find((t) => t.textContent === ${JSON.stringify(name)}).click()`);
    const providerName = `E2E provider ${tag}`;
    const agentName = `E2E agent ${tag}`;
    await go('/studio/agents');
    await until(`document.querySelector('[role=tab]')`, 8000);
    await tabNamed(words['web.studio.agents.providers']);
    await until(ui('provider-list'), 6000);
    await clickOn('[data-ui="provider-new"]');
    await until(`${ui('provider-form')} && document.activeElement?.getAttribute('name') === 'name'`, 5000);
    await typeText(providerName);
    await js(`document.querySelector('[data-ui="provider-form"] input[name=api_key]').focus()`);
    await typeText(`test-${randomBytes(12).toString('hex')}`);
    const posted = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/admin/agents/providers'));
    await key('Enter');
    await confirmIfAsked();
    const provider = await until(`document.querySelector('[data-ui="providers-table"] tr[data-provider="${providerName}"]')`, 8000);
    const stored = (await api('GET', '/admin/agents/providers', undefined, admin.token)).find((p) => p.name === providerName);
    const keyless = posted().length > 0 && posted().every((r) => !Object.keys(r.headers ?? {}).some((h) => h.toLowerCase() === 'idempotency-key'));
    check(s, 'agents: a new provider is listed with its key stored, sent without an Idempotency-Key (x-una-secret)', provider && stored?.has_key === true && keyless, { has_key: stored?.has_key, posts: posted().length, keyless });
    await tabNamed(words['web.studio.agents.agents']);
    await until(ui('agent-list'), 6000);
    await clickOn('[data-ui="agent-new"]');
    await until(`${ui('agent-form')} && document.activeElement?.getAttribute('name') === 'name'`, 5000);
    await typeText(agentName);
    await pick('[data-ui="agent-provider"]', stored?.id ?? '');
    await pick('[data-ui="agent-trigger"]', 'webhook');
    await clickOn('[data-ui="agent-form-submit"]');
    await confirmIfAsked();
    const card = `[data-ui="agent"][data-agent="${agentName}"]`;
    await until(`document.querySelector('${card}')`, 8000);
    // Before its key is issued: the key itself is never in a screenshot.
    await shot('studio-agents-1280-light');
    await clickOn(`${card} [data-ui="agent-key"]`);
    await until(ui('agent-key-form'), 4000);
    await clickOn('[data-ui="agent-key-form-submit"]');
    await confirmIfAsked();
    const shown = await until(`${ui('agent-key-value')}?.value.length === 64`, 8000);
    const agentNow = (await api('GET', '/admin/agents', undefined, admin.token)).find((a) => a.name === agentName);
    await clickOn('[data-ui="agent-key-done"]');
    const closed = await until(`!${ui('agent-key-shown')} && !${ui('agent-key-value')}`, 4000);
    check(s, "agents: a webhook agent's key is shown once with the address to call, and leaves the page when closed", shown && agentNow?.has_webhook_key === true && closed, { shown, has_webhook_key: agentNow?.has_webhook_key, closed });
    await clickOn(`${card} [data-ui="agent-delete"]`);
    await until(ui('agent-delete-form'), 4000);
    await clickOn('[data-ui="agent-delete-form-submit"]');
    await confirmIfAsked();
    await until(`!document.querySelector('${card}')`, 6000);
    await tabNamed(words['web.studio.agents.providers']);
    await until(ui('provider-list'), 6000);
    // Pressed by script: the Deleted toast may sit over the row's end.
    await js(`document.querySelector('[data-ui="providers-table"] tr[data-provider="${providerName}"] [data-ui="provider-delete"]').click()`);
    await until(ui('provider-delete-form'), 4000);
    await clickOn('[data-ui="provider-delete-form-submit"]');
    await confirmIfAsked();
    await until(`!document.querySelector('[data-ui="providers-table"] tr[data-provider="${providerName}"]')`, 6000);
    check(s, 'agents: the agent and the provider are deleted after the question', !(await api('GET', '/admin/agents', undefined, admin.token)).some((a) => a.name === agentName) && !(await api('GET', '/admin/agents/providers', undefined, admin.token)).some((p) => p.name === providerName), 'deleted');

    // Permissions: only what this site changed.
    const changedKey = (await api('GET', '/admin/permissions', undefined, admin.token)).find((p) => p.default_roles.includes('member') && !p.overrides.member).key;
    await confirmed(admin);
    await api('PUT', `/admin/roles/member/permissions/${changedKey}`, { allowed: false, quota: null }, admin.token);
    await go('/studio/permissions');
    await until(`document.querySelector('[data-ui="permission-cell"]')`, 8000);
    await clickOn('[data-ui="permissions-changed-only"]');
    await sleep(150);
    const rows = await js(`[...document.querySelectorAll('tr[data-permission]')].map((r) => r.dataset.permission)`);
    const overridden = (await api('GET', '/admin/permissions', undefined, admin.token)).filter((p) => Object.keys(p.overrides).length).map((p) => p.key);
    check(s, 'permissions: "only what this site changed" lists exactly the permissions with an override', rows.includes(changedKey) && rows.length === overridden.length && rows.every((r) => overridden.includes(r)), { rows: rows.length, overridden: overridden.length });
    await api('DELETE', `/admin/roles/member/permissions/${changedKey}`, undefined, admin.token);

    // Configuration: typed while a save is on its way stays in its field, focused and unsaved (the form isn't
    // drawn again for its own save's answer), and the tab asks before it goes.
    {
        await go('/studio/settings/site');
        await until(`${ui('settings-form')}?.dataset.group === 'site'`, 8000);
        const NAME = '[data-ui="settings-form"] [data-path="name"] input';
        const endOfName = () => js(`(() => { const i = document.querySelector('${NAME}'); i.focus(); i.setSelectionRange(i.value.length, i.value.length); })()`);
        const siteName = async () => (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'site').value.name;
        const was = await siteName();
        await endOfName();
        await typeText(' X');
        const held = await hold('PUT', '*/api/v1/admin/settings/site');
        await clickOn('[data-ui="settings-save"]');
        await confirmIfAsked();
        const paused = await held.paused;
        await endOfName();
        await typeText(' B');
        await held.release();
        // Save is pressable again once una-rs has answered, as the form still has what was typed since.
        const answered = await until(`${ui('settings-save')} && !${ui('settings-save')}.hasAttribute('aria-disabled')`, 6000);
        await sleep(150);
        const after = await js(`[document.querySelector('${NAME}')?.value ?? null, document.activeElement === document.querySelector('${NAME}'), !!${ui('settings-unsaved')}, (() => { const e = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(e); return e.defaultPrevented; })()]`);
        const stored = await siteName();
        check(s, 'configuration: what is typed while a save is on its way stays in its field, focused and unsaved, and the tab asks before it goes', paused && answered && after[0] === `${was} X B` && after[1] && after[2] && after[3] && stored === `${was} X`, { paused, answered, after, stored });
        await clickOn('[data-ui="settings-save"]');
        await confirmIfAsked();
        await until(`!${ui('settings-unsaved')}`, 8000);
        const again = await siteName();
        check(s, 'configuration: and the next Save stores it, leaving nothing unsaved', again === `${was} X B` && !(await js(`!!${ui('settings-unsaved')}`)), again);
        // The site's name as it was.
        await js(`(() => { const i = document.querySelector('${NAME}'); i.focus(); i.select(); })()`);
        await typeText(was);
        await clickOn('[data-ui="settings-save"]');
        await confirmIfAsked();
        await until(`!${ui('settings-unsaved')}`, 8000);
    }

    // Configuration: unsaved changes ask before another group; Leave goes.
    await go('/studio/settings/identity');
    await until(`${ui('settings-form')}?.dataset.group === 'identity'`, 8000);
    await js(`(() => { const i = document.querySelector('[data-ui="settings-form"] [data-path="min_password_length"] input'); i.focus(); i.select(); })()`);
    await typeText('13');
    await clickOn('[data-ui="settings-group"][data-group="site"]');
    const askedHere = await until(ui('leave'), 4000);
    await clickOn('[data-ui="leave-go"]');
    const left = await until(`${ui('settings-form')}?.dataset.group === 'site'`, 6000);
    check(s, 'configuration: unsaved changes ask before another group, and Leave goes there', askedHere && left, await js('location.pathname'));

    // Phone width, light: each new area.
    if (SHOTS) {
        await viewport(390, 844);
        for (const [path, name, ready] of [
            ['/studio/languages', 'studio-languages', 'word'],
            ['/studio/pages', 'studio-pages', 'pages-table'],
            ['/studio/pages?tab=menus', 'studio-menus', 'menu-list'],
            ['/studio/modules', 'studio-modules', 'module'],
            ['/studio/agents', 'studio-agents', 'agent-list'],
        ]) {
            await go(path);
            await until(ui(ready), 8000);
            await shot(`${name}-390-light`);
        }
        const home = (await api('GET', '/admin/layout/pages', undefined, admin.token)).find((p) => p.uri === '/');
        if (home) {
            await go(`/studio/pages/${home.id}`);
            await until(ui('cells'), 8000);
            await shot('studio-page-builder-390-light');
            // A block open, picked up: its moves and its settings at phone width.
            if (await js(`!!document.querySelector('[data-ui="block-open"]')`)) {
                await clickOn('[data-ui="block-open"]');
                await until(ui('block-panel'), 4000);
                await js(`document.querySelector('[data-ui="block"] [data-ui="move-handle"]')?.focus()`);
                await key('Enter');
                // Below the app's sticky bar: the block's head and its moves in sight.
                await js(`(() => { document.querySelector('[data-ui="block"]').scrollIntoView({ block: 'start' }); window.scrollBy(0, -120); })()`);
                const wide = await js('document.documentElement.scrollWidth');
                check(s, 'pages: at 390 px an open, picked-up block fits the screen', wide <= 390, wide);
                await shot('studio-page-block-390-light');
                await key('Escape');
            }
        }
        const someMenu = (await api('GET', '/admin/layout/menus', undefined, admin.token)).find((m) => m.items.length > 0);
        if (someMenu) {
            await go(`/studio/pages/menu/${encodeURIComponent(someMenu.name)}`);
            await until(ui('menu-editor'), 8000);
            await clickOn('[data-ui="item-open"]');
            await until(ui('item-panel'), 4000);
            const fits = await js(`(() => { const s = document.querySelector('[data-ui="item-target"]'); return [document.documentElement.scrollWidth, s.scrollWidth <= s.clientWidth + 1]; })()`);
            check(s, "menus: at 390 px a menu item's fields fit, Leads to read whole", fits[0] <= 390 && fits[1], fits);
            await js(`document.querySelector('[data-ui="item-target"]').scrollIntoView({ block: 'center' })`);
            await shot('studio-menu-390-light');
        }
        await viewport(1280, 800);
    }
}

// ---------- A page editor, whose Studio role holds studio.structure alone ----------
if (group('studio-structure')) {
    const s = 'studio-structure';
    await clearSession();
    await signInAs(pager, { code: true });
    await go('/studio');
    await until(`${ui('studio')} && ${ui('launcher')}`, 8000);
    const areas = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area).sort()`);
    // Settings too since stage 2c: the `navigation` settings group is studio.structure's.
    check(s, 'Studio shows the apps studio.structure opens: settings (navigation), pages and menus, profile fields, and modules', areas.join() === 'fields,modules,pages,settings', areas);
    await go('/studio/pages');
    await until(ui('pages-table'), 8000);
    const first = await js(`document.querySelector('[data-ui="page-link"]')?.getAttribute('href')`);
    await go(first);
    await until(ui('builder'), 8000);
    const typed = await js(`!!document.querySelector('[data-ui="page-roles"] input') && !document.querySelector('[data-ui="page-roles"] input[type=checkbox]')`);
    check(s, "pages: who may open a page is typed as role keys, as una-rs won't list roles to this editor", typed, typed);
    const before = await loadedChunks();
    await go('/studio/languages');
    await until(ui('area-closed'), 8000);
    const after = await loadedChunks();
    check(s, "Languages isn't open to them, and none of its code loads", !after.includes(chunkOf('src/studio/languages.tsx')), after.filter((c) => !before.includes(c)));
    await go('/studio/agents');
    await until(ui('area-closed'), 8000);
    check(s, 'nor Agents', !(await loadedChunks()).includes(chunkOf('src/studio/agents.tsx')), 'closed');
    // What the screens say matches what una-rs answers this editor's token.
    const answer = async (path) => {
        const res = await fetch(API + path, { headers: { accept: 'application/json', authorization: `Bearer ${pager.token}` } });
        const body = await res.json().catch(() => null);
        return `${res.status} ${body?.code ?? ''}`.trim();
    };
    const answers = { languages: await answer('/admin/i18n/languages'), agents: await answer('/admin/agents'), pages: await answer('/admin/layout/pages'), menus: await answer('/admin/layout/menus') };
    check(s, 'una-rs refuses this editor Languages and Agents (403 permission_denied) and answers Pages and menus', answers.languages === '403 permission_denied' && answers.agents === '403 permission_denied' && answers.pages === '200' && answers.menus === '200', answers);
    // A plain member: none of it.
    await clearSession();
    await signInAs(member);
    await go('/studio/pages');
    await until(ui('not-found'), 8000);
    const denied = await js(`document.querySelector('h1')?.textContent`);
    check(s, 'a plain member at /studio/pages is told Studio is not open to them, and loads no Studio code', denied === words['web.studio.denied.title'] && !(await loadedChunks()).includes(STUDIO_CHUNK), denied);
}

// ---------- An editor whose Studio role holds studio.content alone ----------
if (group('studio-content')) {
    const s = 'studio-content';
    await clearSession();
    await signInAs(editor, { code: true });
    const link = await js(`!!${ui('nav-studio')}`);
    await go('/studio');
    await until(`${ui('studio')} && ${ui('launcher')}`, 8000);
    const areas = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area).sort()`);
    check(s, 'Studio shows only the apps studio.content opens: categories, settings and modules (any part lists them)', link && areas.join() === 'categories,modules,settings', areas);
    await go('/studio/settings');
    await until(`document.querySelector('[data-ui="settings-group"]')`, 8000);
    const groups = await js(`[...document.querySelectorAll('[data-ui="settings-group"]')].map((g) => g.dataset.group).sort()`);
    const content = ['albums', 'discussions', 'events', 'files', 'groups', 'messages', 'photos', 'posts', 'threads', 'videos'];
    check(s, "configuration lists only the content modules' groups", groups.length > 0 && groups.every((g) => content.includes(g)) && !groups.includes('site'), groups);
    const before = await loadedChunks();
    await go('/studio/permissions');
    await until(ui('area-closed'), 8000);
    const after = await loadedChunks();
    const permissionsChunk = chunkOf('src/studio/permissions.tsx');
    check(s, 'an area it doesn\'t open says so and loads none of its code', !after.includes(permissionsChunk), { closed: await js(`${ui('area-closed')}?.textContent`), loaded: after.filter((c) => !before.includes(c)) });
}

// ---------- Categories, as the content editor, as someone holding one kind's permission alone, and refused ----------
if (group('studio-categories')) {
    await categoryChecks({ api, API, js, until, clickOn, typeText, key, pick, go, check, ui, viewport, media, shot, words, loadedChunks, chunkOf, STUDIO_CHUNK, clearSession, signInAs, verifyEmail, twoFactor, confirmed, nextCode, password, tag, errors, admin, editor, member });
}

// ---------- Staff whose member role holds admin.assign_roles, and no Studio role ----------
if (group('studio-staff')) {
    const s = 'studio-staff';
    await clearSession();
    await signInAs(staff, { code: true });
    const link = await js(`!!${ui('nav-studio')}`);
    await go('/studio');
    await until(`${ui('studio')} && ${ui('launcher')}`, 8000);
    const areas = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area).sort()`);
    check(s, 'Studio shows to staff holding admin.assign_roles and no Studio role, with what it opens: roles and accounts', link && areas.join() === 'accounts,roles', { link, areas });
    await go('/studio/accounts');
    const listed = await until(`document.querySelector('[data-ui="account"]')`, 8000);
    check(s, 'and Accounts lists the accounts for them, as una-rs answers', listed, await js(`${ui('accounts-count')}?.textContent ?? null`));
}

// ---------- Studio's tools, as the owner: the launcher's own categories, jobs, revisions, agents' oversight, types, packs ----------
if (group('studio-tools')) {
    const s = 'studio-tools';
    await as(admin);
    await go('/');
    const link = await until(ui('nav-studio'), 8000);
    check(s, 'Studio shows in the bar for an admin', link, link);
    await clickOn('[data-ui="nav-studio"]');
    await until(`${ui('studio')} && ${ui('launcher')}`, 8000);
    const apps = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area)`);
    const cats = await js(`[...document.querySelectorAll('[data-ui="category-group"]')].map((g) => g.dataset.category)`);
    const detached = await js(`!!${ui('studio-bar')} && !document.querySelector('[data-ui="rail"]')`);
    const chunks = await loadedChunks();
    check(s, "Studio loads as its own OS shell chunk with the owner's fourteen apps across seven categories", chunks.includes(STUDIO_CHUNK) && detached && apps.length === 14 && cats.length === 7, { chunk: STUDIO_CHUNK, detached, apps, cats });
    // Custom Launcher categories + accessible app-to-category placement + cleanup.
    await clickOn('[data-ui="launcher-customize"]');
    await until(`${ui('new-category')}`, 5000);
    await clickOn('[data-ui="new-category"]');
    await until(`${ui('category-form')}`, 5000);
    await js(`document.querySelector('[data-ui="category-form"] input[name=title]').focus()`);
    await typeText('Operations');
    await clickOn('[data-ui="category-form-submit"]');
    const asked = await until(`${ui('confirm-form')} && document.activeElement?.getAttribute('name') === 'password'`, 6000);
    if (asked) {
        await typeText(admin.password);
        await js(`document.querySelector('[data-ui="confirm-form"] input[name=code]').focus()`);
        await typeText(await nextCode(admin));
        await key('Enter');
    }
    const createdCat = await until(`document.querySelector('[data-ui="customize-category"][data-category="operations"]') && !document.querySelector('[data-ui="prompt"]') && !document.querySelector('[data-ui="tile-category"][data-area="jobs"]')?.closest('[inert]')`, 8000);
    check(s, 'Customize creates a custom Launcher category (after confirming)', createdCat, createdCat);
    await pick('[data-ui="tile-category"][data-area="jobs"]', 'operations');
    const movedApp = await until(`document.querySelector('[data-ui="customize-category"][data-category="operations"] [data-area="jobs"]')`, 8000);
    check(s, 'Customize moves an app into the custom category via its category picker', movedApp, movedApp);
    await clickOn('[data-ui="launcher-customize"]');
    const shownCat = await until(`document.querySelector('[data-ui="category-group"][data-category="operations"] [data-area="jobs"]')`, 5000);
    check(s, 'Launcher displays the custom category with the moved app outside Customize mode', shownCat, shownCat);
    await clickOn('[data-ui="launcher-customize"]');
    await until(`document.querySelector('[data-ui="delete-category"][data-category="operations"]')`, 5000);
    await clickOn('[data-ui="delete-category"][data-category="operations"]');
    await until(`${ui('category-delete')}`, 5000);
    await clickOn('[data-ui="category-delete-submit"]');
    const deletedCat = await until(`!document.querySelector('[data-ui="customize-category"][data-category="operations"]') && document.querySelector('[data-ui="customize-category"][data-category="system"] [data-area="jobs"]')`, 8000);
    check(s, 'Deleting a custom category returns its apps to their built-in categories', deletedCat, deletedCat);
    await clickOn('[data-ui="launcher-customize"]');
    await until(`document.querySelector('[data-ui="category-group"][data-category="system"] [data-area="jobs"]')`, 5000);
    // Settings saved anywhere have every open page ask `/me` again: an answer that says the same draws nothing anew.
    await confirmed(admin);
    const asIs = (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'feature_switches').value;
    const tiles = `[...document.querySelectorAll('[data-ui="studio-app"]')]`;
    await js(`(() => { window.__tiles = ${tiles}; performance.clearResourceTimings(); })()`);
    await api('PUT', '/admin/settings/feature_switches', asIs, admin.token);
    const meAgain = await until(`performance.getEntriesByType('resource').some((e) => e.name.endsWith('/api/v1/me'))`, 8000);
    await sleep(500);
    const sameTiles = await js(`[window.__tiles.length, ${tiles}.filter((e, i) => e === window.__tiles[i]).length]`);
    check(s, 'settings saved elsewhere that change nothing for the viewer leave the Launcher as it was drawn', meAgain && sameTiles[0] === 14 && sameTiles[1] === 14, { meAgain, sameTiles });
    await clickOn('[data-ui="studio-app"][href="/studio/jobs"]');
    const jobsReady = await until(`${ui('jobs-overview')} && ${ui('studio-crumb-app')}?.getAttribute('href') === '/studio/jobs'`, 8000);
    check(s, 'Studio Jobs screen loads its queue overview with breadcrumb', jobsReady, { url: await js('location.pathname') });
    await forgetSelectedChecks({ js, until, clickOn, check, ui, send, alone });
    await clickOn('[role="tab"][data-value="workflows"]');
    const wfReady = await until(`${ui('workflows-overview')} && ${ui('workflows-list')}`, 8000);
    check(s, 'Studio Jobs Workflows tab loads durable workflows overview and list', wfReady, wfReady);
    await clickOn('[data-ui="studio-switcher-trigger"]');
    await until(`document.querySelector('[data-ui="switcher-app"][href="/studio/settings"]')`, 5000);
    // Studio's menus have the one highlight that follows the pointer too (app/glider.ts): on the row, which has no
    // hover fill of its own.
    const highlit = async (rows, meanwhile) => {
        const out = [];
        for (const n of meanwhile ? [3] : [1, 2]) {
            const [x, y] = await js(`(() => { const r = [...document.querySelectorAll('${rows}')].filter((e) => !e.hasAttribute('aria-current') && e.getClientRects().length)[${n}].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
            await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
            // Read once the row is lit and the fade, the slide and the menu's own growing in are over, however long a busy
            // machine takes to draw them: a menu still growing is drawn smaller than what its highlight is measured in.
            await sleep(100);
            await meanwhile?.();
            await until(`document.elementFromPoint(${x}, ${y})?.closest('${rows}')?.closest('[data-glider="on"]') && !document.getAnimations().some((a) => a.playState === 'running' && (a.effect?.pseudoElement === '::before' ? a.effect.target.matches('[data-glider]') : a.effect?.target?.querySelector('[data-glider="on"]')))`, 5000);
            out.push(
                await js(`(() => {
                    const row = document.elementFromPoint(${x}, ${y}).closest('${rows}');
                    const host = row?.closest('[data-glider="on"]');
                    if (!host) return null;
                    const s = getComputedStyle(host, '::before');
                    const [h, r] = [host.getBoundingClientRect(), row.getBoundingClientRect()];
                    const [dx, dy = 0] = s.translate.split(' ').map(parseFloat);
                    return { lit: s.opacity, own: getComputedStyle(row).backgroundColor, off: Math.round(Math.abs(h.x + host.clientLeft - host.scrollLeft + dx - r.x) + Math.abs(h.y + host.clientTop - host.scrollTop + dy - r.y) + Math.abs(parseFloat(s.width) - r.width)) };
                })()`),
            );
        }
        return out;
    };
    const menus = { switcher: await highlit('.switcher-item') };
    // A row reached in the last frames of the menu's growing in: held there at a hair under its size, then let go.
    await js(`window.__grows = ${ui('studio-switcher')}.animate({ scale: ['0.9955', '0.9955'] }, 60000); undefined`);
    const [grown] = await highlit('.switcher-item', () => js(`window.__grows.cancel()`));
    check(s, 'a row reached as the app switcher ends growing in has the highlight on it, as wide as it', grown?.lit === '1' && grown.off === 0, grown);
    await clickOn('[data-ui="switcher-app"][href="/studio/settings"]');
    await until(`${ui('settings-form')}`, 8000);
    menus.settings = await highlit('.settings-groups a');
    check(s, "Studio's app switcher and settings menu light the row under the pointer with their one highlight", Object.values(menus).flat().every((m) => m && m.lit === '1' && m.off <= 1 && m.own === 'rgba(0, 0, 0, 0)'), menus);
    // A panel is out of the page's flow the moment another tab is chosen, whatever in it still moves (a row's hover fading):
    // left there, it held the new one below it until that was over, and what was about to be pressed jumped away.
    const panels = await js(`(async () => {
        const shown = () => [...document.querySelectorAll('[data-ui="tab-panel"]')].filter((p) => p.getClientRects().length).length;
        const frame = () => new Promise((r) => requestAnimationFrame(r));
        document.querySelector('[data-ui="tab-panel"] [data-ui="settings-group"]').animate({ opacity: [0.5, 1] }, 1000);
        const seen = [shown()];
        document.querySelector('[role="tab"][data-value="revisions"]').click();
        for (let i = 0; i < 6; i++) { await frame(); seen.push(shown()); }
        return seen;
    })()`);
    check(s, 'choosing another tab takes the last one off the page at once, though something in it still moves', panels.every((n) => n === 1), panels);
    const revReady = await until(`${ui('revisions-overview')} && ${ui('revisions-list')}`, 8000);
    check(s, 'Studio Settings Revisions tab loads overview and timeline', revReady, revReady);
    await clickOn('[data-ui="revision-new"]');
    await until(`${ui('revision-create-dialog')} && !document.querySelector('[data-ui="revision-create-dialog"]')?.closest('[inert]')`, 5000);
    await js(`document.querySelector('[data-ui="revision-create-dialog"] input[name="title"]').focus()`);
    await typeText('Smoke uploads toggle');
    await pick('[data-ui="revision-draft-switch"]', 'uploads_enabled');
    await pick('[data-ui="revision-draft-enabled"]', 'false');
    await clickOn('[data-ui="revision-create-dialog-submit"]');
    const revDiff = await until(`${ui('revision-diff')} && document.querySelector('[data-ui="revision-diff"]')?.textContent?.includes('uploads_enabled') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Staging a configuration draft renders its typed before/after diff', revDiff, revDiff);
    // Another admin saves settings of their own meanwhile: the draft being read stays open, its differences read again.
    await js(`document.querySelector('[data-ui="revision-diff"]').closest('[data-ui="revision-row"]').__kept = true`);
    await confirmed(admin);
    // The draft holds every switch as it was: one turned off now is one more it would change.
    const switches = (await api('GET', '/admin/settings', undefined, admin.token)).find((g) => g.key === 'feature_switches').value;
    const differs = `${ui('revision-diff')}?.textContent.includes('reports_enabled')`;
    const differed = await js(differs);
    let draftRead = false;
    let andBack = false;
    try {
        await api('PUT', '/admin/settings/feature_switches', { ...switches, reports_enabled: false }, admin.token);
        draftRead = await until(differs, 8000);
    } finally {
        await api('PUT', '/admin/settings/feature_switches', switches, admin.token);
        andBack = await until(`${ui('revision-diff')} && !(${differs})`, 8000);
    }
    check(s, 'settings saved elsewhere leave the open draft open, in its place, and show its differences as they are now', !differed && draftRead && andBack && (await js(`document.querySelector('[data-ui="revision-diff"]')?.closest('[data-ui="revision-row"]').__kept === true`)), { differed, draftRead, andBack });
    await clickOn('[data-ui="revision-publish"]');
    await until(`${ui('revision-confirm-dialog-submit')}`, 5000);
    await clickOn('[data-ui="revision-confirm-dialog-submit"]');
    const revPublished = await until(`document.querySelector('[data-ui="revisions-current"]')?.textContent?.includes('r1') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Publishing a configuration revision advances current revision to r1', revPublished, await js(`document.querySelector('[data-ui="revisions-current"]')?.textContent`));
    await until(`document.querySelector('[data-ui="revision-rollback"]') && !document.querySelector('[data-ui="prompt"]')`, 5000);
    await clickOn('[data-ui="revision-rollback"]');
    await until(`${ui('revision-confirm-dialog-submit')}`, 5000);
    await clickOn('[data-ui="revision-confirm-dialog-submit"]');
    const revRolled = await until(`document.querySelector('[data-ui="revisions-current"]')?.textContent?.includes('r2') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Rolling back a published revision appends r2 and restores prior state', revRolled, await js(`document.querySelector('[data-ui="revisions-current"]')?.textContent`));
    await clickOn('[data-ui="studio-switcher-trigger"]');
    await until(`document.querySelector('[data-ui="switcher-app"][href="/studio/agents"]')`, 5000);
    await clickOn('[data-ui="switcher-app"][href="/studio/agents"]');
    const oversightReady = await until(`${ui('agents-oversight')} && ${ui('oversight-summary')} && ${ui('emergency-stop')} && (document.querySelector('[data-ui="oversight-approvals-empty"]') || document.querySelector('[data-ui="agent-approval-row"]')) && (document.querySelector('[data-ui="oversight-rules-empty"]') || document.querySelector('[data-ui="agent-rule-row"]'))`, 8000);
    check(s, 'Studio Agents opens on Oversight Workbench with budgets and emergency stop', oversightReady, oversightReady);
    // Turns reports off, or back (`on`): what every signed-in page may do changes with it.
    const reports = (on) => api('PUT', '/admin/settings/feature_switches', on ? switches : { ...switches, reports_enabled: false }, admin.token);
    await oversightListChecks({ js, until, clickOn, pick, check, send, sleep, alone, reports });
    await until(`(() => { const b = document.querySelector('[data-ui="rule-new"]'); if (!b || document.querySelector('[data-ui="prompt"], .ui-backdrop') || b.closest('[inert]')) return false; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return !!(hit && (hit === b || b.contains(hit))); })()`, 5000);
    await clickOn('[data-ui="rule-new"]');
    await until(`${ui('rule-create-dialog')}`, 5000);
    await js(`document.querySelector('[data-ui="rule-create-dialog"] input[name="name"]').focus()`);
    await typeText('Smoke deny feed');
    await js(`document.querySelector('[data-ui="rule-create-dialog"] input[name="param"]').focus()`);
    await typeText('post_to_feed');
    await clickOn('[data-ui="rule-create-dialog-submit"]');
    const ruleAdded = await until(`document.querySelector('[data-ui="agent-rule-row"][data-mode="enforced"]') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Oversight workbench compiles and displays a new enforced rule', ruleAdded, ruleAdded);
    await clickOn('[data-ui="emergency-stop"]');
    await until(`${ui('emergency-stop-dialog-submit')}`, 5000);
    await clickOn('[data-ui="emergency-stop-dialog-submit"]');
    const stoppedBanner = await until(`${ui('emergency-stop-banner')} && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Global Emergency Stop engages immediately from Studio Oversight', stoppedBanner, stoppedBanner);
    await clickOn('[data-ui="emergency-resume"]');
    await until(`${ui('emergency-stop-dialog-submit')}`, 5000);
    await clickOn('[data-ui="emergency-stop-dialog-submit"]');
    const resumed = await until(`!document.querySelector('[data-ui="emergency-stop-banner"]') && ${ui('emergency-stop')} && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Global Emergency Stop releases cleanly from Studio Oversight', resumed, resumed);
    await clickOn('[data-ui="rule-delete"]');
    await until(`${ui('rule-delete-dialog-submit')}`, 5000);
    await clickOn('[data-ui="rule-delete-dialog-submit"]');
    await until(`!document.querySelector('[data-ui="agent-rule-row"]') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    await clickOn('[data-ui="studio-switcher-trigger"]');
    await until(`document.querySelector('[data-ui="switcher-app"][href="/studio/fields"]')`, 5000);
    await clickOn('[data-ui="switcher-app"][href="/studio/fields"]');
    const fieldsReady = await until(`document.querySelectorAll('[data-ui="field-row"]').length > 0`, 8000);
    check(s, 'Studio App Switcher jumps to Profile fields and loads standard fields', fieldsReady, { count: await js(`document.querySelectorAll('[data-ui="field-row"]').length`) });
    await clickOn('[data-ui="field-new"]');
    const fieldDialogOpen = await until(`${ui('field-form')} && !document.querySelector('[data-ui="field-form"]')?.closest('[inert]')`, 5000);
    check(s, 'Studio Profile fields New field button opens editor dialog', fieldDialogOpen, fieldDialogOpen);
    await key('Escape');
    await until(`!document.querySelector('[data-ui="prompt"], .ui-backdrop')`, 5000);
    await clickOn('[role="tab"][data-value="types"]');
    // Until the last tab's panel has gone, it is still above this one, and the button is measured where it won't be.
    const typesTabReady = await until(`${ui('studio-custom-types')} && ${ui('type-new-draft')} && [...document.querySelectorAll('[data-ui="tab-panel"]')].filter((p) => p.getClientRects().length).length === 1`, 8000);
    check(s, 'Studio Profile fields opens Custom types tab', typesTabReady, typesTabReady);
    await clickOn('[data-ui="type-new-draft"]');
    await until(`${ui('type-draft-dialog')}`, 5000);
    await js(`document.querySelector('[data-ui="type-draft-dialog"] input[name="type_key"]').focus()`);
    await typeText('job_listing');
    await js(`document.querySelector('[data-ui="type-draft-dialog"] input[name="label_en"]').focus()`);
    await typeText('Job listing');
    await js(`document.querySelector('[data-ui="type-draft-dialog"] input[name="label_ru"]').focus()`);
    await typeText('Вакансия');
    await js(`document.querySelector('[data-ui="type-draft-dialog"] input[name="plural_en"]').focus()`);
    await typeText('Job listings');
    await js(`document.querySelector('[data-ui="type-draft-dialog"] input[name="plural_ru"]').focus()`);
    await typeText('Вакансии');
    await clickOn('[data-ui="type-draft-dialog-submit"]');
    const typeDrafted = await until(`(() => { const b = document.querySelector('[data-ui="type-row"][data-type-key="job_listing"][data-status="draft"] [data-ui="type-publish"]'); if (!b || document.querySelector('[data-ui="prompt"], .ui-backdrop') || b.closest('[inert]')) return false; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return !!(hit && (hit === b || b.contains(hit))); })()`, 8000);
    check(s, 'Studio Custom types creates a zero-DDL TypeManifest draft', typeDrafted, typeDrafted);
    await clickOn('[data-ui="type-row"][data-type-key="job_listing"][data-status="draft"] [data-ui="type-publish"]');
    await until(`${ui('type-confirm-dialog-submit')}`, 5000);
    await clickOn('[data-ui="type-confirm-dialog-submit"]');
    const typePublished = await until(`document.querySelector('[data-ui="type-row"][data-type-key="job_listing"][data-status="published"]') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Studio Custom types publishes v1 by SHA-256 digest', typePublished, typePublished);
    await clickOn('[data-ui="type-row"][data-type-key="job_listing"][data-status="published"] [data-ui="type-toggle-disabled"]');
    const typeDisabled = await until(`document.querySelector('[data-ui="type-row"][data-type-key="job_listing"][data-disabled="true"]')`, 8000);
    check(s, 'Studio Custom types disables a published type without dropping data', typeDisabled, typeDisabled);
    await clickOn('[data-ui="type-row"][data-type-key="job_listing"][data-disabled="true"] [data-ui="type-toggle-disabled"]');
    await until(`document.querySelector('[data-ui="type-row"][data-type-key="job_listing"][data-disabled="false"]')`, 8000);
    await clickOn('[data-ui="studio-switcher-trigger"]');
    await until(`document.querySelector('[data-ui="switcher-app"][href="/studio/modules"]')`, 5000);
    await clickOn('[data-ui="switcher-app"][href="/studio/modules"]');
    await until(`document.querySelector('[role="tab"][data-value="packs"]')`, 8000);
    await clickOn('[role="tab"][data-value="packs"]');
    const packsReady = await until(`document.querySelector('[data-ui="pack-stage-recipe"][data-pack-key="job_board"]')`, 8000);
    check(s, 'Studio Modules opens App packs tab with starter recipes', packsReady, packsReady);
    await clickOn('[data-ui="pack-stage-recipe"][data-pack-key="job_board"]');
    // The steps above left about a dozen notices, which show three at a time for four seconds each and reach up to the new
    // row's Install: it can be pressed once they have gone.
    const packDrafted = await until(`(() => { const b = document.querySelector('[data-ui="pack-row"][data-pack-key="job_board"][data-status="draft"] [data-ui="pack-install"]'); if (!b || document.querySelector('[data-ui="prompt"], .ui-backdrop') || b.closest('[inert]')) return false; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return !!(hit && (hit === b || b.contains(hit))); })()`, 25_000);
    check(s, 'Studio App packs stages job_board starter recipe as a draft', packDrafted, packDrafted);
    await clickOn('[data-ui="pack-row"][data-pack-key="job_board"][data-status="draft"] [data-ui="pack-install"]');
    await until(`${ui('pack-confirm-dialog-submit')}`, 5000);
    await clickOn('[data-ui="pack-confirm-dialog-submit"]');
    const packInstalled = await until(`document.querySelector('[data-ui="pack-row"][data-pack-key="job_board"][data-status="installed"]') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Studio App packs installs job_board v1 atomically by SHA-256 digest', packInstalled, packInstalled);
    await clickOn('[role="tab"][data-value="signals"]');
    const signalFromPack = await until(`document.querySelector('[data-ui="signal-row"][data-signal-key="job_listing_audit"]')`, 8000);
    check(s, 'Studio Signals tab shows bundled job_listing_audit signal from installed App pack', signalFromPack, signalFromPack);
    await clickOn('[data-ui="signal-new"]');
    await until(`${ui('signal-create-dialog')}`, 5000);
    await js(`document.querySelector('[data-ui="signal-create-dialog"] input[name="signal_key"]').focus()`);
    await typeText('smoke_audit');
    await js(`document.querySelector('[data-ui="signal-create-dialog"] input[name="label_en"]').focus()`);
    await typeText('Smoke audit');
    await js(`document.querySelector('[data-ui="signal-create-dialog"] input[name="label_ru"]').focus()`);
    await typeText('Тестовый аудит');
    await clickOn('[data-ui="signal-create-dialog-submit"]');
    const signalCreated = await until(`document.querySelector('[data-ui="signal-row"][data-signal-key="smoke_audit"]') && !document.querySelector('[data-ui="prompt"]')`, 8000);
    check(s, 'Studio Signals creates a budgeted declared signal', signalCreated, signalCreated);
}

// ---------- The main navigation: the sidebar, the drawer, the phone bar and More, counts, the layout per screen ----------
// The palette's shortcut as this platform has it: ⌘K on a Mac (modifier 4), Ctrl+K elsewhere (2).
const MAC = await js(`/Mac|iP(hone|ad)/.test(navigator.platform)`);
const chord = async (k, code, vk, modifiers) => {
    const base = { key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers };
    await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...base });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    await sleep(40);
};
const ctrlK = () => chord('k', 'KeyK', 75, MAC ? 4 : 2);
/** Types `text` as key presses, each a keydown the page sees (Input.insertText makes none). */
async function typeKeys(text) {
    for (const ch of text) {
        const base = { key: ch, code: `Key${ch.toUpperCase()}`, windowsVirtualKeyCode: ch.toUpperCase().charCodeAt(0), nativeVirtualKeyCode: ch.toUpperCase().charCodeAt(0) };
        await send('Input.dispatchKeyEvent', { type: 'keyDown', ...base, text: ch, unmodifiedText: ch });
        await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    }
}
const PALETTE_CHUNK = chunkOf('src/frame/palette.tsx');
/** Every CSS rule, inside @media too, whose selector is `selector`. */
const rulesOf = (selector) => `(() => { const out = []; const walk = (rules) => { for (const r of rules) { if (r.cssRules) walk(r.cssRules); if (r.selectorText === ${JSON.stringify(selector)}) out.push(r); } }; for (const s of document.styleSheets) { try { walk(s.cssRules); } catch {} } return out; })()`;
const visibleLabels = (selector) => js(`[...document.querySelectorAll(${JSON.stringify(selector)})].filter((e) => e.offsetParent).map((e) => e.querySelector('.nav-label')?.textContent ?? e.textContent.trim())`);
const navMenu = (token) => fetch(API + '/layout/navigation', { headers: token ? { authorization: `Bearer ${token}` } : {} }).then((r) => r.json());
const VERTICAL = { desktop: 'vertical', tablet: 'vertical', phone: 'vertical', phone_bar: true };
const HORIZONTAL = { desktop: 'horizontal', tablet: 'horizontal', phone: 'horizontal', phone_bar: false };
if (group('navigation')) {
    const s = 'navigation';
    // Guests start with UNA's visitors' menu in the top bar: the sidebar's checks below give them the members' layout.
    await clearSession();
    await viewport(1280, 800);
    await go('/');
    await until(`document.querySelector('header.bar [data-ui="sections"] a')`, 5000);
    const visitor = await visibleLabels('header.bar [data-ui="sections"] a');
    const guestNav = await navMenu();
    check(s, "a guest's navigation is the visitors' menu (Home, About, Contact) in the top bar, no sidebar, and no phone bar by default", guestNav.rail.name === 'visitor' && visitor.join() === [words['menu.home'], words['menu.about'], words['menu.contact']].join() && !(await js(`!!${ui('rail')}`)) && guestNav.arrangement.phone_bar === false, { visitor, arrangement: guestNav.arrangement });
    await confirmed(admin);
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed', guest_menu: 'main', guest: VERTICAL }, admin.token);
    await go('/');
    await until(`${ui('rail')}?.querySelector('a')`, 5000);
    const guestMain = (await navMenu()).rail.items.filter((i) => !(i.hidden_on ?? []).includes('desktop')).map((i) => words[i.label_key] ?? i.label);
    const rail = await visibleLabels('[data-ui="rail"] .rail-items .nav-item[href]');
    check(s, "1280: the rail shows the site's rail menu (main), in its order, with icons", rail.join() === guestMain.join() && (await js(`document.querySelectorAll('[data-ui="rail"] svg.icon').length`)) >= rail.length, rail);
    const marked = await js(`[...document.querySelectorAll('[data-ui="rail"] [aria-current=page]')].map((a) => a.getAttribute('href'))`);
    check(s, 'the current item is marked aria-current=page', marked.join() === '/', marked);
    const bar = await js(`!!${ui('tabbar')}?.offsetParent`);
    check(s, 'no phone bar at 1280', !bar, bar);
    // The sidebar holds the site and the tools: no top bar, the site's mark at its head, search and sign-in at its foot.
    const sidebar = await js(`[!document.querySelector('header.bar'), !!document.querySelector('[data-ui="rail"] .rail-head .brand'), !!document.querySelector('[data-ui="rail"] .rail-foot [data-ui="palette-open"]'), !!document.querySelector('[data-ui="rail"] .rail-foot [data-ui="sign-in-link"]'), Math.round(${ui('rail')}.getBoundingClientRect().top)]`);
    check(s, "1280 vertical: the sidebar replaces the top bar, with the site at its head and search and sign-in at its foot, from the window's top", sidebar.slice(0, 4).every(Boolean) && sidebar[4] === 0, sidebar);
    const first = await loadedChunks();
    check(s, "the navigation's chunk loads no UI SDK", !first.some((c) => UI_CHUNKS.includes(c)), first.filter((c) => c.endsWith('.js')).join(', '));
    // ⌘ or Ctrl alone, and ⌘C or Ctrl+C, load nothing of the palette: only its K, or the search field, does.
    await js(`document.activeElement?.blur()`);
    await chord('Meta', 'MetaLeft', 91, 4);
    await chord('Control', 'ControlLeft', 17, 2);
    await chord('c', 'KeyC', 67, MAC ? 4 : 2);
    await sleep(300);
    const afterKeys = await loadedChunks();
    check(s, '⌘ or Ctrl alone and ⌘C or Ctrl+C load no palette code and no UI SDK', !afterKeys.includes(PALETTE_CHUNK) && !afterKeys.some((c) => UI_CHUNKS.includes(c)), afterKeys.filter((c) => c.endsWith('.js') && !first.includes(c)).join(', ') || 'nothing new');
    // Folding: icons alone, kept by this browser, the page's column wider.
    const wide = await js(`Math.round(document.querySelector('main').getBoundingClientRect().width)`);
    await until(`${ui('rail-edge')}`, 5000);
    const footRows = await js(`[...document.querySelectorAll('[data-ui="rail"] .rail-foot > *')].map((e) => e.dataset.ui)`);
    check(s, "the sidebar's foot has no row that folds it: its edge does", !footRows.includes('rail-toggle') && footRows[0] === 'palette-open', footRows);
    await clickOn('[data-ui="rail-edge"]');
    await sleep(400);
    const folded = await js(`[Math.round(document.querySelector('main').getBoundingClientRect().width), ${ui('rail-edge')}.getAttribute('aria-valuetext'), localStorage.getItem('una.rail'), !!document.querySelector('[data-ui="rail"] .nav-item[href="/"] .nav-label')?.getBoundingClientRect().width]`);
    check(s, 'the rail folds to icons: the page gets the room, the edge says so, and this browser keeps it', folded[0] > wide + 100 && folded[1] === words['web.nav.collapse'] && folded[2] === 'icons', { before: wide, after: folded });
    await go('/');
    const kept = await js(`document.querySelector('.shell')?.hasAttribute('data-folded')`);
    await until(`${ui('rail-edge')}`, 5000);
    await clickOn('[data-ui="rail-edge"]');
    check(s, 'folded after a reload, before the rail has loaded (its room is the frame\'s)', kept, kept);
    // The edge (frame/rail-edge.tsx): a press folds and unfolds, a drag sets the width from 200 to 360 px, which this
    // browser keeps before the rail's chunk comes, and a drag well under 200 folds it.
    await until(`${ui('rail-edge')}`, 5000);
    // The width glides (280 ms, nav.css): the edge is pressed where it stops.
    await sleep(400);
    const isFolded = `document.querySelector('.shell').hasAttribute('data-folded')`;
    await clickOn('[data-ui="rail-edge"]');
    await sleep(400);
    const pressFolds = await js(isFolded);
    await clickOn('[data-ui="rail-edge"]');
    await sleep(400);
    const pressUnfolds = !(await js(isFolded));
    check(s, "a press on the sidebar's edge folds it, and another unfolds it", pressFolds && pressUnfolds, [pressFolds, pressUnfolds]);
    // Drags the edge to where the sidebar would be `width` px wide.
    const dragEdge = async (width) => {
        const at = await js(`(() => { const r = ${ui('rail-edge')}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2, ${ui('rail')}.getBoundingClientRect().x]; })()`);
        const to = at[2] + width;
        await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: at[0], y: at[1] });
        await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: at[0], y: at[1], button: 'left', clickCount: 1, buttons: 1 });
        for (const x of [(at[0] + to) / 2, to]) await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: at[1], button: 'left', buttons: 1 });
        await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: to, y: at[1], button: 'left', clickCount: 1 });
        // After the width's glide (280 ms, nav.css).
        await sleep(400);
        return js(`[Math.round(${ui('rail')}.getBoundingClientRect().width), localStorage.getItem('una.rail.width'), ${isFolded}]`);
    };
    const wider = await dragEdge(300);
    const widest = await dragEdge(700);
    check(s, "a drag on the edge sets the sidebar's width, at most 360 px, and this browser keeps it", wider[0] === 300 && widest[0] === 360 && widest[1] === '360' && !widest[2], { wider, widest });
    await go('/');
    const keptWidth = await js(`Math.round(${ui('rail')}.getBoundingClientRect().width)`);
    check(s, 'the width holds across a reload, before the rail has loaded', keptWidth === 360, keptWidth);
    await until(`${ui('rail-edge')}`, 5000);
    const least = await dragEdge(160);
    const under = await dragEdge(80);
    check(s, 'dragged under 200 px the sidebar stops at 200; well under, it folds to its icons', least[0] === 200 && under[2] === true, { least, under });
    await clickOn('[data-ui="rail-edge"]');
    await js(`localStorage.removeItem('una.rail.width'), document.documentElement.style.removeProperty('--rail-width')`);
    // Tablets: icons alone, and nothing to fold.
    await viewport(768, 800);
    await go('/');
    await until(`${ui('rail')}?.querySelector('a')`, 5000);
    await until(`${ui('rail-edge')}`, 5000);
    const tablet = await js(`[getComputedStyle(${ui('rail-edge')}).display, getComputedStyle(document.querySelector('[data-ui="rail"] .nav-item[href="/"] .nav-label')).position]`);
    check(s, '768: the rail is icons alone, and its edge, which folds it, is hidden', tablet[0] === 'none' && tablet[1] === 'absolute', tablet);
    await viewport(1280, 800);

    // Phones: the bar, four items and More; a member-only item isn't there for a guest.
    await viewport(390, 844, true);
    await go('/');
    await until(`${ui('tabbar')}?.offsetParent`, 5000);
    const guestBar = await visibleLabels('[data-ui="tabbar"] .nav-item');
    const box = await js(`(() => { const r = ${ui('tabbar')}.querySelector('ul').getBoundingClientRect(); return [Math.round(r.height), Math.round(innerHeight - ${ui('tabbar')}.getBoundingClientRect().bottom)]; })()`);
    check(s, '390: the bar at the bottom, 56 px or less, with four items and More; the rail is gone', guestBar.length === 5 && guestBar[4] === words['web.nav.more'] && box[0] <= 56 && box[1] === 0 && !(await js(`!!${ui('rail')}?.offsetParent`)), { items: guestBar, height: box[0] });
    check(s, "a guest's bar leaves out Activity, which is visible_to members", !guestBar.includes(words['menu.activity']) && guestBar.join() === [words['menu.home'], words['menu.posts'], words['menu.groups'], words['menu.events'], words['web.nav.more']].join(), guestBar);
    // The inset is 0 in a desktop browser, so the rule is what's checked, with the viewport that lets iOS report it.
    const safe = await js(`[${rulesOf('.tabbar')}.map((r) => r.style.getPropertyValue('padding-block-end')).filter(Boolean), document.querySelector('meta[name=viewport]').content]`);
    check(s, "the bar pads by the home indicator's inset, which viewport-fit=cover makes iOS report", safe[0].includes('env(safe-area-inset-bottom)') && /viewport-fit=cover/.test(safe[1]), safe);
    const order = await js(`!!(document.querySelector('main').compareDocumentPosition(${ui('tabbar')}) & Node.DOCUMENT_POSITION_FOLLOWING)`);
    check(s, 'the bar comes after the page in the document, so Tab reaches it last, where it is drawn', order, order);
    // More, by keyboard: a sheet, focus inside, Escape back to More.
    await js(`${ui('nav-more')}.focus()`);
    await key('Enter');
    const sheet = await until(`${ui('sheet')} && document.activeElement?.closest('[data-ui="sheet"]')`, 5000);
    // Its slide up ends at the bottom edge.
    await until(`Math.abs(${ui('sheet')}.getBoundingClientRect().bottom - innerHeight) <= 1`, 2000);
    const more = await visibleLabels('[data-ui="more-list"] .nav-item');
    const sheetBox = await js(`(() => { const r = ${ui('sheet')}.getBoundingClientRect(); return [Math.round(r.bottom), innerHeight, ${ui('sheet')}.getAttribute('role') ?? ${ui('sheet')}.closest('[role=dialog]')?.getAttribute('role'), ${ui('nav-more')}.getAttribute('aria-expanded')]; })()`);
    check(s, "More opens a sheet from the bottom with the rest: the bar's About, then the rail's items the bar hasn't", sheet && more[0] === words['menu.about'] && more.includes(words['menu.people']) && !more.includes(words['menu.posts']) && Math.abs(sheetBox[0] - sheetBox[1]) <= 1, { more, sheet: sheetBox });
    await key('Escape');
    await until(`!${ui('sheet')}`, 3000);
    const back = await js(`document.activeElement === ${ui('nav-more')}`);
    check(s, 'Escape closes More and gives focus back to it', back, await focused());
    // A link in More follows it and closes the sheet.
    await clickOn('[data-ui="nav-more"]');
    await until(`${ui('more-list')}`, 5000);
    await sleep(300);
    await clickOn('[data-ui="more-list"] a[href="/people"]');
    const followed = await until(`location.pathname === '/people' && !${ui('sheet')}`, 5000);
    const moreCurrent = await js(`[${ui('nav-more')}?.hasAttribute('data-current'), ${ui('nav-more-current')}?.textContent.trim(), ${ui('nav-more')}?.textContent]`);
    check(s, 'a press on an item in More goes there and closes the sheet; More is marked as holding the current page, in words too', followed && moreCurrent[0] && moreCurrent[1] === words['web.nav.more_current'], { path: await js('location.pathname'), moreCurrent });

    // Vertical on phones: the top bar's menu button opens the sidebar's menu in a drawer from the start edge.
    await go('/');
    await until(`${ui('drawer-open')}`, 5000);
    await js(`${ui('drawer-open')}.focus()`);
    await key('Enter');
    const drawer = await until(`${ui('drawer')} && document.activeElement?.closest('[data-ui="drawer"]')`, 5000);
    await until(`Math.abs(${ui('drawer')}.getBoundingClientRect().left) <= 1`, 2000);
    const drawerItems = await visibleLabels('[data-ui="drawer-nav"] .nav-item');
    const phoneMain = (await navMenu()).rail.items.filter((i) => !(i.hidden_on ?? []).includes('phone')).map((i) => words[i.label_key] ?? i.label);
    check(s, "390 vertical: the menu button opens a drawer with the main menu (as phones show it), focus inside", drawer && drawerItems.join() === phoneMain.join(), { drawerItems, phoneMain });
    await key('Escape');
    await until(`!${ui('drawer')}`, 3000);
    check(s, 'Escape closes the drawer and gives focus back to the menu button', await js(`document.activeElement === ${ui('drawer-open')}`), await focused());
    await clickOn('[data-ui="drawer-open"]');
    await until(`${ui('drawer-nav')}`, 5000);
    await sleep(400);
    await clickOn('[data-ui="drawer-nav"] a[href="/people"]');
    check(s, 'a press on an item in the drawer goes there and closes it', await until(`location.pathname === '/people' && !${ui('drawer')}`, 5000), await js('location.pathname'));

    // A member: Activity in the bar, with the unread notification Yuri's follow made, said in words too.
    await signInAs(member);
    await until(`${ui('tabbar')}?.offsetParent`, 5000);
    const memberBar = await visibleLabels('[data-ui="tabbar"] .nav-item');
    const counted = await until(`document.querySelector('[data-ui="tabbar"] a[href="/notifications"] [data-ui="nav-count"]')?.textContent === '1'`, 10000);
    const said = await js(`document.querySelector('[data-ui="tabbar"] a[href="/notifications"] .visually-hidden')?.textContent`);
    check(s, "a member's bar has Activity, which carries the unread count from the sync stream, in a badge and in words", memberBar.includes(words['menu.activity']) && counted && said === '1 new', { items: memberBar, said });
    const memberNav = await navMenu(member.token);
    check(s, 'the API says where the count comes from: the badge of the stream', JSON.stringify(memberNav.bar.items.find((i) => i.target.path === '/notifications')?.count) === '{"source":"badge","badge":"notifications"}', memberNav.bar.items.map((i) => i.count));
    // One item in the bar: Activity is in More, whose dot is said in words.
    await confirmed(admin);
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed', bar_items: 1 }, admin.token);
    await go('/');
    const moreCount = await until(`${ui('nav-more-count')}?.textContent.trim() === '1 new'`, 10000);
    check(s, 'with Activity in More, More says the count inside it in words, beside its dot', moreCount && (await js(`!!${ui('nav-more')}.querySelector('.dot')`)), await js(`${ui('nav-more')}?.textContent`));
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed', bar_items: 4 }, admin.token);
    await viewport(1280, 800);
    await go('/');
    await js(`${ui('menu-trigger')}.focus()`);
    await key('Enter');
    await until(`document.querySelector('[role=menu]')`, 5000);
    // The count is the badges', which the page may still be asking for when the menu opens.
    const notifications = `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((e) => e.getAttribute('href') === '/notifications')?.textContent`;
    await until(`${notifications}?.includes('1')`, 8000);
    const notif = await js(notifications);
    // The menu's own items, without its foot's display tools (frame/display-tools.tsx).
    const accountItems = await js(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((e) => !e.closest('.ui-menu-foot')).map((e) => e.querySelector('.ui-menu-text')?.textContent ?? e.textContent.trim())`);
    check(s, "the account menu is the site's account menu, with Notifications' count", notif?.includes('1') && accountItems.includes(words['menu.dashboard']) && accountItems.at(-1) === words['menu.sign_out'], { items: accountItems, notifications: notif });
    await key('Escape');

    // Horizontal on every screen, without the phone bar: the main menu's items in the top bar; no sidebar, no phone bar.
    await confirmed(admin);
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed', member: HORIZONTAL, guest: HORIZONTAL }, admin.token);
    await go('/');
    const top = await until(`document.querySelector('header.bar ${'[data-ui="sections"]'} a')`, 5000);
    const topItems = await visibleLabels('header.bar [data-ui="sections"] a');
    const noRail = await js(`!document.querySelector('[data-ui="rail"]') && document.querySelector('.shell').dataset.layout`);
    // However many sections, the page never scrolls sideways, and the site's name and the bar's buttons stay on screen.
    const REFLOW = `(() => { const name = document.querySelector('.brand-name').getBoundingClientRect(); const account = document.querySelector('header.bar .account-button, header.bar [data-ui="sign-in-link"]').getBoundingClientRect();
        return [document.documentElement.scrollWidth, innerWidth, Math.round(name.width), Math.round(account.right) <= innerWidth]; })()`;
    for (const width of [1280, 768]) {
        await viewport(width, 800);
        await go('/people');
        await until(`document.querySelector('header.bar [data-ui="sections"] a')`, 5000);
        const r = await js(REFLOW);
        check(s, `top at ${width}: no sideways scroll, the site's name and the account button on screen`, r[0] <= r[1] && r[2] > 0 && r[3], { scrollWidth: r[0], innerWidth: r[1], name: r[2], account: r[3] });
        if (width === 768) await shot('top-768-light');
    }
    await viewport(390, 844, true);
    await go('/');
    const noBar = await js(`!document.querySelector('[data-ui="tabbar"]')`);
    check(s, "horizontal everywhere (the navigation settings): the main menu's items as sections in the top bar, no sidebar and no phone bar", top && topItems[0] === words['menu.home'] && noRail === 'top' && noBar, { items: topItems, layout: noRail, noBar });
    await viewport(1280, 800);
    // A member's footer (frame/footer.tsx) is the top layout's alone: a quiet line under a short page, at the window's
    // bottom; with the sidebar (vertical) there is none, as the account menu holds its links and tools.
    await go('/about');
    const quiet = await until(`${ui('site-footer')}?.dataset.style === 'compact' && getComputedStyle(${ui('site-footer')}).display !== 'none'`, 10000);
    const placed = await js(`(() => { const f = ${ui('site-footer')}.getBoundingClientRect(); return { bottom: Math.round(f.bottom + scrollY), end: Math.max(document.documentElement.scrollHeight, innerHeight) }; })()`);
    check(s, "horizontal: a member sees the compact footer under the page, at the window's bottom when the page is shorter", quiet && Math.abs(placed.end - placed.bottom) <= 1, placed);
    await confirmed(admin);
    await api('PUT', '/admin/settings/navigation', { member_home: '/feed', member: VERTICAL, guest: HORIZONTAL, guest_menu: 'visitor' }, admin.token);
}

// ---------- The command palette, by keyboard ----------
if (group('palette')) {
    const s = 'palette';
    await as(member);
    // What is typed right after the shortcut, while the palette's code is still coming (slowed here), lands in its field.
    await go('/');
    await js(`document.activeElement?.blur()`);
    await send('Network.setCacheDisabled', { cacheDisabled: true });
    await send('Network.emulateNetworkConditions', { offline: false, latency: 400, downloadThroughput: -1, uploadThroughput: -1 });
    await ctrlK();
    await typeKeys('seed');
    const early = await until(`document.activeElement?.matches('[data-ui="palette-input"]') && document.activeElement.value === 'seed'`, 8000);
    await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await send('Network.setCacheDisabled', { cacheDisabled: false });
    check(s, `${MAC ? '⌘K' : 'Ctrl+K'} then typing at once, before the palette's code has come: the field opens with what was typed`, early, await js(`document.activeElement?.value ?? null`));
    await key('Escape');
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    const shortcut = await js(`${ui('palette-open')}.getAttribute('aria-keyshortcuts')`);
    check(s, "the search field names this platform's shortcut alone", shortcut === (MAC ? 'Meta+K' : 'Control+K'), shortcut);

    await go('/');
    const sentBefore = sent.length;
    const before = await loadedChunks();
    const COMMANDS_CHUNK = chunkOf('src/studio/commands.ts');
    await js(`${ui('palette-open')}.focus()`);
    await ctrlK();
    const opened = await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    const combo = await js(`(() => { const i = document.activeElement; return [i.getAttribute('role'), i.getAttribute('aria-label'), document.getElementById(i.getAttribute('aria-controls'))?.getAttribute('role'), document.querySelector('[data-ui="palette"]').closest('[role=dialog]') ? 'dialog' : document.querySelector('[data-ui="palette"]').getAttribute('role')]; })()`);
    check(s, 'Ctrl+K opens the palette: a dialog whose field, focused, is a named combobox over a listbox', opened && combo[0] === 'combobox' && combo[1] === words['web.palette.input'] && combo[2] === 'listbox' && combo[3] === 'dialog', combo);
    // One emoji is one character: too short to search, as una-rs counts, so the field says what to type and asks nothing.
    await typeText('🙂');
    await sleep(500);
    const emoji = await js(`[${ui('palette-empty')}?.textContent ?? '', ${ui('palette-status')}?.textContent ?? '']`);
    const emojiSearches = sent.slice(sentBefore).filter((r) => r.url.includes('/search/profiles?q='));
    check(s, 'a single emoji is too short to search: the prompt, no request and no failure', emoji[0] === words['web.palette.min'] && emojiSearches.length === 0 && emoji[1] !== words['web.palette.failed'], { emoji, searches: emojiSearches.length });
    await key('Backspace');
    await key('Backspace');
    await typeText('se');
    await sleep(100);
    await typeText('ed');
    const people = await until(`[...document.querySelectorAll('[data-ui="palette-item"]')].some((e) => !e.hidden && /^go:[/](people|organizations)[/][0-9]+$/.test(e.dataset.value))`, 6000);
    const shown = await js(`[...document.querySelectorAll('[data-ui="palette-item"]')].filter((e) => !e.hidden).map((e) => e.dataset.value.split('/').slice(0, 2).join('/'))`);
    const searches = sent.slice(sentBefore).filter((r) => r.url.includes('/search/profiles?q='));
    check(s, 'typing a name finds people and groups, one search once typing pauses (two characters at least)', people && shown.some((v) => v === 'go:/groups') && searches.length === 1 && searches[0].url.endsWith('q=seed'), { shown: [...new Set(shown)], searches: searches.map((r) => r.url.split('?')[1]) });
    const status = await js(`${ui('palette-status')}.textContent`);
    check(s, 'the polite status says how many matched', /\d/.test(status) && (await js(`${ui('palette-status')}.getAttribute('role')`)) === 'status', status);
    await key('ArrowDown');
    const active = await js(`(() => { const i = document.activeElement; const a = document.getElementById(i.getAttribute('aria-activedescendant')); return [i.matches('[data-ui="palette-input"]'), a?.dataset.value ?? null]; })()`);
    check(s, 'ArrowDown moves the highlight with focus kept in the field (aria-activedescendant)', active[0] && /^go:\/(people|organizations)\/\d+$/.test(active[1] ?? ''), active);
    await key('Enter');
    const went = await until(`location.pathname === ${JSON.stringify(active[1]?.slice(3))} && !document.querySelector('[data-ui="palette"]')`, 5000);
    check(s, 'Enter goes to the person and closes the palette', went, await js('location.pathname'));
    // The new page takes focus to its heading once it has loaded (frame/title.ts): wait for it.
    await until(`document.activeElement?.tagName === 'H1'`, 3000);
    // Escape closes it, and focus goes back to what had it.
    await js(`${ui('palette-open')}.focus()`);
    await key('Enter');
    await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    const items = await js(`[...document.querySelectorAll('[data-ui="palette-item"]')].filter((e) => !e.hidden).map((e) => e.dataset.value)`);
    check(s, 'the search field in the bar opens it too; a member gets no Studio areas or settings, and loads none of their code', !items.some((v) => v.startsWith('go:/studio') || v.startsWith('field:')) && !(await loadedChunks()).includes(COMMANDS_CHUNK) && items.includes('go:/posts/new'), { items: items.length, chunk: COMMANDS_CHUNK, loaded: (await loadedChunks()).filter((c) => !before.includes(c)) });
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    const focusBack = await js(`document.activeElement === ${ui('palette-open')}`);
    check(s, 'Escape closes the palette and gives focus back to the search field', focusBack, await focused());

    // The owner: Studio's areas and settings by name.
    await clearSession();
    const noticesBefore = sent.length;
    const asksOf = (part) => sent.slice(noticesBefore).filter((r) => r.url.endsWith(part)).length;
    // Guests have the top bar here and members the sidebar: the owner's navigation is held back until Studio's count
    // has been answered in the guests' bar, so the sidebar is drawn after it, as a slow answer had it now and then.
    let late = true;
    const answered = (p) => late && p.response.url.endsWith('/admin/studio/notices') && setTimeout(() => (late = false), 300);
    on('Network.responseReceived', answered);
    const restore = alone('Fetch.requestPaused', async (p) => {
        for (const t0 = Date.now(); late && asksOf('/auth/login') > 0 && Date.now() - t0 < 6000; ) await sleep(50);
        void send('Fetch.continueRequest', { requestId: p.requestId });
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/layout/navigation*' }] });
    await signInAs(admin, { code: true });
    await until(ui('rail'), 8000);
    await sleep(1500);
    await send('Fetch.disable');
    restore();
    off('Network.responseReceived', answered);
    const notices = asksOf('/admin/studio/notices');
    check(s, "Studio's count is asked once when the navigation shows, not per item or render", notices === 1, notices);
    await ctrlK();
    await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    await until(`[...document.querySelectorAll('[data-ui="palette-item"]')].some((e) => e.dataset.value.startsWith('field:'))`, 8000);
    await typeText(words['web.studio.area.roles']);
    await until(`(() => { const a = document.getElementById(document.activeElement.getAttribute('aria-activedescendant')); return a?.dataset.value === 'go:/studio/roles'; })()`, 3000);
    const roles = await js(`document.getElementById(document.activeElement.getAttribute('aria-activedescendant'))?.dataset.value`);
    await key('Enter');
    const studio = await until(`location.pathname === '/studio/roles' && ${ui('studio')}`, 8000);
    check(s, "an owner finds Studio's Roles by name, highlighted first; Enter opens it", roles === 'go:/studio/roles' && studio, { highlighted: roles, path: await js('location.pathname') });
    await ctrlK();
    await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    await typeText(words['form.identity.min_password_length']);
    const setting = await until(`[...document.querySelectorAll('[data-ui="palette-item"]')].some((e) => !e.hidden && e.dataset.value === 'field:/studio/settings/identity#f-identity-min_password_length')`, 4000);
    check(s, "and a setting by the words Configuration shows it with", setting, await js(`[...document.querySelectorAll('[data-ui="palette-item"]')].filter((e) => !e.hidden).slice(0, 3).map((e) => e.textContent)`));
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
}

// ---------- A chunk that doesn't come: asked again, never kept failed ----------
if (group('chunk-failure')) {
    const s = 'chunk-failure';
    await as(admin);
    // A chunk and its stylesheets, as Vite's manifest has them (what it imports statically, too).
    const cssOf = (src, out = new Set()) => {
        const c = manifest[src];
        if (!c) return out;
        for (const f of c.css ?? []) out.add(f.split('/').pop());
        for (const i of c.imports ?? []) cssOf(i, out);
        return out;
    };
    const NAV_CHUNK = chunkOf('src/frame/nav.tsx');
    // Its own while it runs, as CDP's handlers stay: what `fail` names gets no answer, as offline, and what
    // `unavailable` names a 503, as a server being deployed answers.
    let mine = true;
    let fail = () => false;
    let unavailable = () => false;
    const asked = [];
    // And what was asked for to load it (GET), apart from a HEAD that only asks whether it is there.
    const loads = [];
    on('Fetch.requestPaused', (p) => {
        if (!mine) return;
        const file = p.request.url.split('?')[0].split('/').pop();
        asked.push(file);
        if (p.request.method === 'GET') loads.push(file);
        if (fail(file)) void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'InternetDisconnected' });
        else if (unavailable(file)) void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 503, responseHeaders: [{ name: 'content-type', value: 'text/plain' }], body: '' });
        else void send('Fetch.continueRequest', { requestId: p.requestId });
    });
    await send('Network.setCacheDisabled', { cacheDisabled: true });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/assets/*' }] });
    const errorsBefore = errors.length;

    // The navigation's chunk fails once at boot: asked again after a second, and the rail comes.
    let navFailed = 0;
    fail = (file) => file === NAV_CHUNK && navFailed++ === 0;
    await viewport(1280, 800);
    await go('/');
    const rail = await until(`${ui('rail')}?.querySelector('a.nav-item')`, 6000);
    check(s, "the navigation's chunk failing at boot is asked again, and the rail comes", rail && asked.filter((f) => f === NAV_CHUNK).length >= 2, { asked: asked.filter((f) => f === NAV_CHUNK).length });

    // A deploy under way: the navigation's chunk and its stylesheet answered 503 for more attempts than the three
    // a stylesheet was once given. The server never says the stylesheet is gone (a 404), so it is asked for again
    // before every attempt at the chunk, and once both come the rail has its rules. `online` cuts each wait short.
    {
        const NAV_CSS = [...cssOf('src/frame/nav.tsx')].find((f) => f.startsWith('nav-'));
        const cssLoads = () => loads.filter((f) => f === NAV_CSS).length;
        const reached = async (n, ms) => {
            for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(25)) if (cssLoads() >= n) return true;
            return false;
        };
        loads.length = 0;
        unavailable = (file) => file === NAV_CHUNK || file === NAV_CSS;
        await go('/');
        // The stylesheet's own link, then a copy before each new attempt at the chunk.
        const ATTEMPTS = 5;
        for (let n = 1; n <= ATTEMPTS && (await reached(n, 20000)); n++) {
            // The chunk's own answer for this attempt is in before the next is started.
            await sleep(300);
            if (n < ATTEMPTS) await js(`window.dispatchEvent(new Event('online'))`);
        }
        const tried = cssLoads();
        const bare = await js(`!${ui('rail')}?.querySelector('a.nav-item')`);
        unavailable = () => false;
        await js(`window.dispatchEvent(new Event('online'))`);
        const railAgain = await until(`${ui('rail')}?.querySelector('a.nav-item')`, 20000);
        const styled = await until(`(() => { const sheets = [...document.styleSheets].filter((x) => x.href?.endsWith('/' + ${JSON.stringify(NAV_CSS)})); return sheets.length === 1 && sheets[0].cssRules.length > 0 && getComputedStyle(${ui('rail')}.querySelector('a.nav-item')).display === 'flex'; })()`, 3000);
        check(s, "the navigation's chunk and stylesheet answered 503 through more than three attempts both come once the server has them, the rail with its stylesheet's rules", tried >= ATTEMPTS && bare && railAgain && styled, {
            asked: tried,
            bare,
            rail: railAgain,
            sheets: await js(`[...document.styleSheets].filter((x) => x.href?.endsWith('/' + ${JSON.stringify(NAV_CSS)})).map((x) => x.cssRules.length)`),
            display: await js(`(() => { const a = ${ui('rail')}?.querySelector('a.nav-item'); return a ? getComputedStyle(a).display : null; })()`),
        });
    }

    // The palette's code and its stylesheet fail at the first press: closed again, said in a toast; the next press opens it, styled.
    fail = () => false;
    await go('/people');
    const css = [...cssOf('src/frame/palette.tsx')].filter((f) => f.startsWith('ui-'));
    fail = (file) => file === PALETTE_CHUNK || css.includes(file);
    await js(`document.activeElement?.blur()`);
    await ctrlK();
    // Said once the attempt has failed and the entry script still answers (not a new build): then the next press is a new attempt.
    const told = await until(`document.body.innerText.includes(${JSON.stringify(words['web.problem.network'])})`, 8000);
    const closed = await js(`!!document.querySelector('[data-ui="palette"]')`);
    check(s, 'the palette whose code fails to come stays closed', !closed, closed);
    check(s, 'the press that failed was said in a toast, in the catalog\'s words', told, words['web.problem.network']);
    check(s, 'and nothing says a new version is out: the server still has this page\'s build', !(await js(`!!${ui('new-build')}`)), await js(`${ui('new-build')}?.textContent ?? null`));
    fail = () => false;
    await ctrlK();
    const opened = await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 6000);
    const styled = await js(`${JSON.stringify(css)}.every((f) => [...document.styleSheets].some((s) => s.href?.endsWith('/' + f)))`);
    check(s, 'once it comes, the next press opens it, with the stylesheet that failed asked for again', opened && styled, { opened, styled, css });
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    // The search field too: the failure isn't kept for it either.
    await clickOn('[data-ui="palette-open"]');
    const field = await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    check(s, 'and the search field opens it', field, await focused());
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    check(s, 'none of it is an uncaught error', errors.length === errorsBefore, errors.slice(errorsBefore, errorsBefore + 3));

    // A Russian layout: Chrome off a Mac says л for Ctrl+K, its key still KeyK.
    await js(`document.activeElement?.blur()`);
    await chord('л', 'KeyK', 75, MAC ? 4 : 2);
    const cyrillic = await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
    check(s, `${MAC ? '⌘' : 'Ctrl+'}K with a Russian layout on (key л, code KeyK) opens the palette`, cyrillic, await focused());
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    await chord('л', 'KeyL', 76, MAC ? 4 : 2);
    await sleep(300);
    const other = await js(`!!document.querySelector('[data-ui="palette"]')`);
    check(s, "and another key's letter on it (л on KeyL, ⌘ or Ctrl held) doesn't", !other, other);

    await send('Fetch.disable');
    mine = false;
    await send('Network.setCacheDisabled', { cacheDisabled: false });
}

// ---------- A stylesheet gone for good: the chunks that don't need it still come ----------
if (group('stylesheet-gone')) {
    const s = 'stylesheet-gone';
    // As a deploy that removed a stylesheet the page holds: una serve answers 404 for a hashed name it doesn't have.
    const GONE = `gone-${tag}.css`;
    const breakOne = () =>
        js(`new Promise((done) => { const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/assets/${GONE}'; l.onerror = () => done(true); l.onload = () => done(false); document.head.append(l); })`);
    const goneAsked = (from) => sent.slice(from).filter((r) => r.url.endsWith('/' + GONE)).length;

    // The confirm dialog: a session of the owner's that hasn't confirmed yet.
    await viewport(1280, 800);
    await clearSession();
    await signInAs(admin, { code: true });
    await go('/studio/settings/site');
    await until(`${ui('settings-form')}?.dataset.group === 'site'`, 8000);
    const failedToLoad = await breakOne();
    await js(`(() => { const i = document.querySelector('[data-ui="settings-form"] [data-path="name"] input'); i.focus(); i.select(); })()`);
    await typeText(`Gone ${tag}`);
    await until(`!document.querySelector('[data-ui="settings-save"]').hasAttribute('aria-disabled')`, 3000);
    await js(`document.querySelector('[data-ui="settings-save"]').focus()`);
    await key('Enter');
    const asked = await until(`${ui('prompt')} && document.querySelector('[role=dialog]')`, 10000);
    check(s, 'with a stylesheet answered 404, an admin write that needs confirming still opens the confirm dialog', failedToLoad && asked, { failedToLoad, asked });
    await key('Escape');
    await until(`!document.querySelector('[role=dialog]')`, 3000);

    // On a phone: More, the palette and a route's page.
    await viewport(390, 844, true);
    await go('/');
    await until(`${ui('tabbar')}?.offsetParent`, 5000);
    const from = sent.length;
    await breakOne();
    await clickOn('[data-ui="nav-more"]');
    const sheet = await until(`${ui('sheet')}`, 5000);
    check(s, 'and More opens its sheet', sheet, sheet);
    await key('Escape');
    await until(`!${ui('sheet')}`, 3000);
    await js(`document.activeElement?.blur()`);
    await ctrlK();
    const palette = await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 6000);
    check(s, 'and the palette opens', palette, await focused());
    await key('Escape');
    await until(`!document.querySelector('[data-ui="palette"]')`, 3000);
    // The router changes the address once the page's chunk has come.
    const href = await js(`document.querySelector('[data-ui="tabbar"] a.nav-item:not([href="/"])')?.getAttribute('href')`);
    await clickOn(`[data-ui="tabbar"] a.nav-item[href="${href}"]`);
    const routed = await until(`location.pathname === ${JSON.stringify(href)}`, 6000);
    check(s, "and a link to a page whose chunk hadn't loaded shows it", routed, { href, now: await js(`location.pathname`) });
    // Its own link, a copy before the next chunk, and a HEAD that the server answers 404: gone, so no more (a second
    // copy only if a chunk was asked for before that answer came). Before every chunk, it would be four loads.
    const n = goneAsked(from);
    const heads = sent.slice(from).filter((r) => r.url.endsWith('/' + GONE) && r.method === 'HEAD').length;
    check(s, 'the stylesheet that is gone is asked for again once and, the server saying it is gone (HEAD), not before every chunk after', n - heads >= 2 && n - heads <= 3 && heads >= 1 && heads <= 2, { loads: n - heads, heads });
    await viewport(1280, 800);
}

// ---------- A deploy since the page loaded: told apart from being offline, with a reload ----------
if (group('new-build')) {
    const s = 'new-build';
    await as(admin);
    const ENTRY = manifest['index.html'].file.split('/').pop();
    const RESOLVED_CHUNK = chunkOf('src/pages/resolved.tsx');
    // The deploy: the server has another build, so this page's entry script and its changed chunks are 404s.
    let mine = true;
    let deployed = false;
    // What asks whether this page's build is gone waits here while `probes` is a list.
    let probes = null;
    const asked = [];
    on('Fetch.requestPaused', (p) => {
        if (!mine) return;
        const file = p.request.url.split('?')[0].split('/').pop();
        asked.push(`${p.request.method} ${file}`);
        const gone = () => void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 404, responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }], body: '' });
        if (deployed && file === ENTRY && p.request.method === 'HEAD') probes ? probes.push(gone) : gone();
        else if (deployed && [PALETTE_CHUNK, RESOLVED_CHUNK].includes(file)) gone();
        else void send('Fetch.continueRequest', { requestId: p.requestId });
    });
    await send('Network.setCacheDisabled', { cacheDisabled: true });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/assets/*' }] });
    const errorsBefore = errors.length;
    await viewport(1280, 800);
    await go('/');
    // About, a link both menus have, as the guest below follows it: a member's sidebar, a guest's top bar (by default
    // guests have the visitors' menu: Home, About and Contact).
    const href = '/about';
    const LINK = `:is([data-ui="rail"], header.bar [data-ui="sections"]) a[href="${href}"]`;
    await until(`document.querySelector(${JSON.stringify(LINK)})`, 5000);
    deployed = true;

    // A press: the palette's chunk is gone. No toast about the connection; a note that a new version is out, with Reload.
    await js(`document.activeElement?.blur()`);
    await ctrlK();
    const shown = await until(`${ui('new-build')}`, 6000);
    const note = await js(`[${ui('new-build')}?.getAttribute('role'), ${ui('new-build')}?.textContent, ${ui('new-build-reload')}?.textContent, !!document.querySelector('[data-ui="palette"]')]`);
    check(s, "a press whose chunk a deploy removed says a new version is out, as an alert, with Reload, in the catalog's words", shown && note[0] === 'alert' && note[1].includes(words['web.update.title']) && note[2] === words['web.update.reload'] && !note[3], note);
    await sleep(1500);
    const toldOffline = await js(`document.body.innerText.includes(${JSON.stringify(words['web.problem.network'])})`);
    check(s, "and doesn't say to check the connection", !toldOffline, toldOffline);
    await shot('new-build-1280-light');

    // While the page is known stale a link is followed by the browser: the server's page, the new build's.
    deployed = false;
    await js('window.__old = true');
    await clickOn(LINK);
    const loaded = await until(`!window.__old && location.pathname === ${JSON.stringify(href)} && document.documentElement.dataset.ready !== undefined && !${ui('new-build')}`, 10000);
    check(s, "then a link loads its page from the server, not from this page's chunks", loaded, { href, now: await js(`location.pathname`) });

    // A route whose chunk is gone, before anything said so: the app's router moves the address at once (a reload
    // then loads that page), the route's fallback stands there under the note, and the chunk isn't asked for every 30 s.
    // As a guest, from a page of the app's own: a member's pages are one chunk, which every page of theirs has
    // loaded (docs/web-member.md), so only a guest meets a page whose chunk hasn't come. The session is put back after.
    const kept = (await send('Network.getCookies')).result.cookies.map(({ name, value, domain, path, httpOnly, secure, sameSite, session, expires }) => ({ name, value, domain, path, httpOnly, secure, ...(sameSite ? { sameSite } : {}), ...(session ? {} : { expires }) }));
    await clearSession();
    await go('/sign-in');
    await until(`document.querySelector(${JSON.stringify(LINK)})`, 5000);
    deployed = true;
    const triesFrom = asked.length;
    // The pointer over the link already asks for the chunk: were its 404 looked into before the press, the page would be
    // known stale and the browser would follow the link, as above. The answer waits for the press.
    probes = [];
    await clickOn(LINK);
    probes.splice(0).forEach((answer) => answer());
    probes = null;
    const routeNote = await until(`${ui('new-build')}`, 6000);
    await sleep(4000);
    const route = await js(`[location.pathname, !!${ui('new-build')}, !!document.querySelector('main .public-page')]`);
    const tries = asked.slice(triesFrom).filter((a) => a === `GET ${RESOLVED_CHUNK}`).length;
    check(s, "a route whose chunk a deploy removed: the address moves to it, its fallback stands under the note (no page of it shown), and the chunk isn't asked for again once the page is known stale", routeNote && route[0] === href && route[1] && !route[2] && tries >= 1 && tries <= 2, { route, tries });

    // Reload: the page again, from the server.
    deployed = false;
    await js('window.__old = true');
    await clickOn('[data-ui="new-build-reload"]');
    const reloaded = await until(`!window.__old && document.documentElement.dataset.ready !== undefined && !${ui('new-build')}`, 10000);
    check(s, 'Reload loads the page again, and the note is gone', reloaded, await js(`location.pathname`));
    check(s, 'none of it is an uncaught error', errors.length === errorsBefore, errors.slice(errorsBefore, errorsBefore + 3));
    await send('Network.setCookies', { cookies: kept });

    await send('Fetch.disable');
    mine = false;
    await send('Network.setCacheDisabled', { cacheDisabled: false });
}

// ---------- A boot whose words never come: never a blank page ----------
if (group('stalled-boot')) {
    const s = 'stalled-boot';
    await as(admin);
    // CDP's Fetch domain holds the catalog's requests and never answers them, as a deploy that hangs did.
    let stalling = true;
    const held = [];
    on('Fetch.requestPaused', (p) => {
        if (stalling && /\/api\/v1\/i18n(\/|$|\?)/.test(p.request.url)) held.push(p.requestId);
        else void send('Fetch.continueRequest', { requestId: p.requestId });
    });
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/i18n*' }] });
    // Nothing from the browser's cache either: the catalog is asked over the network, and held.
    await send('Network.setCacheDisabled', { cacheDisabled: true });
    for (const [lang, want] of [
        ['en-US,en', 'The site isn’t answering'],
        ['ru-RU,ru', 'Сайт не отвечает'],
    ]) {
        await send('Network.setUserAgentOverride', { userAgent: await js('navigator.userAgent'), acceptLanguage: lang });
        const t0 = Date.now();
        await js('window.__old = true').catch(() => {});
        await send('Page.navigate', { url: BASE + '/' });
        // At once, before any answer: the frame's outline from index.html, never a blank page.
        const outline = await until(`!window.__old && document.querySelector('#app header.bar .brand-mark') && document.querySelector('#app .shell main')`, 1500);
        check(s, `the catalog stalls (${lang.split(',')[0]}): within 1.5 s the page shows the frame's outline, not a blank page`, outline, { ms: Date.now() - t0 });
        const shown = await until(`!window.__old && ${ui('offline')}`, 12000);
        const page = await js(`[document.querySelector('h1')?.textContent, ${ui('offline-retry')}?.textContent, document.body.innerText.trim().length > 0, document.documentElement.lang, ${ui('offline')}.hasAttribute('aria-busy'), !!${ui('offline')}.querySelector('[role=alert] h1')]`);
        const wantLang = lang.slice(0, 2);
        check(s, `then after its time limit the frame says so in the bundle's words, in their language, as an alert, with Try again`, shown && page[0] === want && page[2] && page[3] === wantLang && !page[4] && page[5], { page, ms: Date.now() - t0 });
        if (lang.startsWith('ru')) await shot('stalled-boot-1280-light');
    }
    await send('Network.setUserAgentOverride', { userAgent: await js('navigator.userAgent'), acceptLanguage: 'en-US,en' });
    // Try again while an attempt hangs drops it and asks anew at once.
    const heldBefore = held.length;
    await clickOn('[data-ui="offline-retry"]');
    const anew = await until(`true`, 10).then(async () => {
        for (let i = 0; i < 20 && held.length === heldBefore; i++) await sleep(50);
        return held.length > heldBefore;
    });
    check(s, 'Try again while the catalog hangs asks for it again at once', anew, { before: heldBefore, after: held.length });
    // The shortcut does nothing without words: the palette doesn't pop up later when they come.
    await ctrlK();
    stalling = false;
    for (const id of held) void send('Fetch.failRequest', { requestId: id, errorReason: 'TimedOut' });
    await js(`${ui('offline-retry')}?.focus()`);
    await clickOn('[data-ui="offline-retry"]');
    const back = await until(`!${ui('offline')} && document.querySelector('[data-ui="palette-open"]')`, 10000);
    await sleep(300);
    const after = await js(`[document.activeElement?.id ?? null, !!document.querySelector('[data-ui="palette"]')]`);
    check(s, 'once it answers, Try again (or the next retry) shows the app, focus goes to the page, and the shortcut pressed while offline opens nothing', back && after[0] === 'main' && !after[1], { h1: await js(`document.querySelector('h1')?.textContent ?? null`), focus: after[0], palette: after[1] });
    await send('Fetch.disable');
    await send('Network.setCacheDisabled', { cacheDisabled: false });
}

// ---------- Screenshots of the navigation: the rail and the palette at 1280, the bar, More and the palette at 390 ----------
if (SHOTS && WHOLE) {
    await as(admin);
    for (const dark of [false, true]) {
        const theme = dark ? 'dark' : 'light';
        await media({ dark });
        await viewport(1280, 800);
        await go('/');
        await until(`${ui('rail')}?.querySelector('a')`, 5000);
        await shot(`rail-1280-${theme}`);
        await ctrlK();
        await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
        await typeText('seed');
        await until(`[...document.querySelectorAll('[data-ui="palette-item"]')].some((e) => !e.hidden && /^go:[/](people|organizations)[/][0-9]+$/.test(e.dataset.value))`, 6000);
        await shot(`palette-1280-${theme}`);
        await key('Escape');
        await viewport(390, 844, true);
        await go('/');
        await until(`${ui('tabbar')}?.offsetParent`, 5000);
        await shot(`bar-390-${theme}`);
        await clickOn('[data-ui="nav-more"]');
        await until(`${ui('more-list')}`, 5000);
        await shot(`more-390-${theme}`);
        await key('Escape');
        await until(`!${ui('sheet')}`, 3000);
        await clickOn('[data-ui="palette-open"]');
        await until(`document.activeElement?.matches('[data-ui="palette-input"]')`, 5000);
        await typeText('seed');
        await until(`[...document.querySelectorAll('[data-ui="palette-item"]')].some((e) => !e.hidden && /^go:[/](people|organizations)[/][0-9]+$/.test(e.dataset.value))`, 6000);
        await shot(`palette-390-${theme}`);
        await key('Escape');
    }
    await viewport(1280, 800);
    await media();
}

// ---------- The member app: the gate, feeds and the item view (docs/web-member.md) ----------
// Before the provider scenario, which starts from no session and signs the owner in again when it ends.
if (group('member')) await memberScenarios();

// ---------- Sign-in through a provider (docs/sign-in-providers.md): the buttons, and what the callback page shows ----------
// The stand-in provider approves at once, so a press on its button comes back to /auth/callback/e2e by itself.
// Sign-ups through it count with the script's own registrations against `register:ip` (ten an hour): this makes
// two accounts and one refused attempt.
const offeredHere = IDP_PORT ? (await api('GET', '/system/discovery')).sign_in.providers.find((p) => p.id === PROVIDER) : null;
const providers = group('providers');
if (providers && !offeredHere) {
    console.log(`(no stand-in provider: the server doesn't offer "${PROVIDER}", or IDP_PORT isn't set; the provider checks are left out)`);
}
if (providers && offeredHere) {
    const s = 'providers';
    // Earlier scenarios' handlers for paused requests are set aside while this one answers its own: one of them
    // letting a request go on would beat the answer stood in here.
    const others = handlers.get('Fetch.requestPaused') ?? [];
    handlers.set('Fetch.requestPaused', []);
    const CALLBACK = `/auth/callback/${PROVIDER}`;
    const button = `[data-ui="provider"][data-provider="${PROVIDER}"]`;
    const outcome = () => js(`${ui('external')}?.dataset.outcome ?? null`);
    const posts = (from, part) => sent.slice(from).filter((r) => r.method === 'POST' && r.url.includes('/api/v1/auth/external/') && r.url.endsWith(part)).length;
    const whoAmI = () => js(`fetch('/api/v1/me', { headers: { accept: 'application/json' } }).then((r) => (r.ok ? r.json() : null)).then((m) => m?.account?.email ?? null)`);
    /** Whether the browser is on this site at `path`, the app shown. */
    const at = (path) => `location.origin === ${JSON.stringify(BASE)} && location.pathname === ${JSON.stringify(path)} && document.documentElement.dataset.ready !== undefined`;
    /** A new visit to the sign-in page as a guest, nothing kept of an earlier sign-in. */
    const fresh = async (path = '/sign-in') => {
        await clearSession();
        await go(path);
        await js(`sessionStorage.clear()`);
        await until(`document.querySelector('${button}') || document.querySelector('input[name=email]')`, 8000);
    };
    const press = async (selector = button) => {
        if (!(await until(`document.querySelector('${selector}')`, 8000))) throw new Error('no provider button: ' + (await js(`document.body.innerText.slice(0, 300)`)));
        await clickOn(selector);
    };
    const settled = (what) => until(`${ui('external')}?.dataset.outcome === '${what}'`, 15000);
    const focusOnHeading = () => js(`document.activeElement?.dataset?.ui === 'outcome' && document.activeElement.tagName === 'H1'`);
    const ana = { sub: `ana-${tag}`, email: `web-e2e-ana-${tag}@example.test`, email_verified: true, name: 'Ana Provider' };

    // The button: only when the site offers the provider, under the password form.
    await fresh();
    const offered = await js(`(() => { const b = document.querySelector('${button}'); const f = document.querySelector('[data-ui="sign-in"] form'); return b && f ? [b.tagName, b.type, b.textContent.trim(), !!f.querySelector('input[name=password]'), !!(f.querySelector('button[type=submit]').compareDocumentPosition(b) & 4), ${ui('or')}?.textContent.trim()] : null; })()`);
    check(s, 'the sign-in page has a button for the provider discovery offers, by its name, under the password form', offered && offered[0] === 'BUTTON' && offered[1] === 'button' && offered[2] === fill('web.sign_in.with', { name: offeredHere.name }) && offered[3] && offered[4] && offered[5] === words['web.sign_in.or'], offered);
    const outside = requests.filter((u) => !u.startsWith(BASE) && !u.startsWith('data:'));
    check(s, 'and loads nothing from elsewhere for it: no logo, no script', outside.length === 0, outside);
    await shot('sign-in-provider-1280-light');

    // No provider offered (discovery's answer stood in: the provider is in the server's configuration for the whole
    // run): the page is as it was before there were providers.
    const discovery = await api('GET', '/system/discovery');
    const none = (p) => void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 200, responseHeaders: [{ name: 'content-type', value: 'application/json' }], body: Buffer.from(JSON.stringify({ ...discovery, sign_in: { ...discovery.sign_in, providers: [] } })).toString('base64') });
    on('Fetch.requestPaused', none);
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/system/discovery' }] });
    await fresh();
    const plain = await js(`(() => { const f = document.querySelector('[data-ui="sign-in"] form'); return f && [...f.children].map((e) => e.tagName + (e.className ? '.' + e.className.split(' ')[0] : '')); })()`);
    check(s, "with no provider offered the page is the password form alone, as before", JSON.stringify(plain) === JSON.stringify(['H1', 'LABEL.ui-field', 'LABEL.ui-field', 'BUTTON.button', 'P.muted']) && !(await js(`!!document.querySelector('[data-ui="provider"], [data-ui="or"]')`)), plain);
    await send('Fetch.disable');
    off('Fetch.requestPaused', none);

    // Someone new, whose provider gave a name and a verified email: an account is made, and the page goes on to ?next=.
    idp.person = ana;
    await fresh('/sign-in?next=%2Fposts');
    let from = sent.length;
    await js(`document.querySelector('${button}').focus()`);
    await key('Enter');
    const signedUp = await until(at('/posts'), 15000);
    const anaIs = signedUp ? await whoAmI() : null;
    check(s, 'Enter on the button goes to the provider and comes back signed in, at ?next=', signedUp && anaIs === ana.email, { at: await js('location.href'), who: anaIs });
    check(s, 'one start and one callback were posted, neither with an Idempotency-Key', posts(from, '/start') === 1 && posts(from, '/callback') === 1 && sent.slice(from).filter((r) => r.url.includes('/auth/external/')).every((r) => !Object.keys(r.headers).some((h) => h.toLowerCase() === 'idempotency-key')), { start: posts(from, '/start'), callback: posts(from, '/callback') });
    const leftovers = await js(`[sessionStorage.getItem('una.external'), history.length]`);
    check(s, "nothing of the sign-in is kept in the tab once it is done", leftovers[0] === null, leftovers);

    // Coming back: the callback page says it is working while the API answers; ?next= never leaves the site.
    await fresh('/sign-in?next=%2F%2Fevil.example%2Fx');
    const held = await hold('POST', '*/api/v1/auth/external/*/callback', 15000);
    await press();
    const waiting = await held.paused;
    const working = await js(`[${ui('external')}?.dataset.outcome, document.querySelector('[data-ui="external"] h1')?.textContent, document.querySelector('[data-ui="external-working"]')?.getAttribute('role'), document.querySelector('[data-ui="external-working"]')?.textContent.trim(), document.title]`);
    check(s, 'while the callback is answered the page says it is finishing the sign-in, in a status region', waiting && working[0] === 'working' && working[1] === words['web.external.working.title'] && working[2] === 'status' && working[3] === fill('web.external.working.text', { name: offeredHere.name }) && working[4].startsWith(words['web.external.working.title']), working);
    await held.release();
    const home = await until(`${at('/')} && ${ui('member-home')}`, 15000);
    check(s, 'a person the provider knows is signed in to their account; a ?next= on another origin leads home', home && (await whoAmI()) === ana.email, await js('location.href'));

    // The second factor, asked after the provider.
    const anaAccount = { token: (await providerSession(ana)).session.token, person: ana };
    await twoFactor(anaAccount);
    people.ana = { person: ana, account: anaAccount };
    await fresh('/sign-in?next=%2Fposts');
    await press();
    const asked = await settled('code');
    const codeField = await js(`[document.activeElement?.name, location.search, !!sessionStorage.getItem('una.external')]`);
    check(s, 'an account with two-factor on is asked its code, the field focused, the provider\'s code gone from the address', asked && codeField[0] === 'code' && codeField[1] === '' && codeField[2], codeField);
    await go(CALLBACK);
    const stillAsked = await settled('code');
    check(s, 'a reload shows the code step again, not a spent callback', stillAsked, await outcome());
    await js(`document.querySelector('input[name=code]').focus()`);
    await typeText(await nextCode(anaAccount));
    await key('Enter');
    const verified = await until(at('/posts'), 15000);
    check(s, 'the code finishes the sign-in, on to ?next=', verified && (await whoAmI()) === ana.email, await js('location.href'));

    // A provider that gave too little: the sign-up form, with the agreement a password sign-up shows.
    idp.person = { sub: `bare-${tag}` };
    await fresh('/sign-in?next=%2Fposts');
    from = sent.length;
    await press();
    const needsForm = (await settled('signup')) && (await until(`document.querySelector('[data-ui="external-signup"] input[name=display_name]')`, 8000));
    const form = await js(`(() => { const f = ${ui('external-signup')}; if (!f) return null; const email = f.querySelector('input[name=email]'); return {
        heading: document.querySelector('[data-ui="external"] h1').textContent,
        focus: document.activeElement?.dataset?.ui ?? document.activeElement?.tagName,
        fields: [...f.querySelectorAll('input, select, textarea')].map((e) => e.name),
        labels: [...f.querySelectorAll('.ui-label')].map((e) => e.textContent),
        emailRequired: email?.required, emailType: email?.type,
        emailHelp: email && document.getElementById(email.getAttribute('aria-describedby')?.split(' ')[0])?.textContent,
        notice: ${ui('signup-notice')}?.textContent, links: [...(${ui('signup-notice')}?.querySelectorAll('a') ?? [])].map((a) => a.getAttribute('href')),
        title: document.title, search: location.search }; })()`);
    const agreement = fill('form.identity.register.notice', { terms: words['form.identity.notice.terms'], privacy: words['form.identity.notice.privacy'] });
    check(s, 'a provider that gave no name or email leads to the sign-up form: the heading focused, the name, a username and the email asked', needsForm && form.heading === words['web.external.signup.title'] && form.focus === 'outcome' && ['display_name', 'handle', 'email'].every((f) => form.fields.includes(f)) && form.emailRequired && form.emailType === 'email' && form.labels.includes(words['form.identity.email']) && form.title.startsWith(words['web.external.signup.title']) && form.search === '', form ?? (await js(`document.querySelector('[data-ui="external"]')?.innerText.slice(0, 300)`)));
    check(s, "the email says it will be confirmed, in the form's own words", form?.emailHelp === words['form.identity.external_signup.email.help'], form?.emailHelp);
    check(s, 'the form shows the agreement a password sign-up shows, with its links', form?.notice === agreement && JSON.stringify(form.links) === JSON.stringify(['/terms', '/privacy']), [form?.notice, form?.links]);
    await shot('external-signup-1280-light');
    await go(CALLBACK);
    const formAgain = (await settled('signup')) && posts(from, '/callback') === 1;
    check(s, 'a reload shows the form again and posts no second callback', formAgain, { outcome: await outcome(), callbacks: posts(from, '/callback') });
    await until(`document.querySelector('[data-ui="external-signup"] input[name=display_name]')`, 8000);
    await js(`document.querySelector('[data-ui="external-signup"] input[name=display_name]').focus()`);
    await typeText('Bea Bare');
    await js(`document.querySelector('[data-ui="external-signup"] input[name=handle]').focus()`);
    await typeText(`mira${tag}`);
    await js(`document.querySelector('[data-ui="external-signup"] input[name=email]').focus()`);
    const bareEmail = `web-e2e-bare-${tag}@example.test`;
    people.bare = { person: { sub: `bare-${tag}` }, email: bareEmail };
    await typeText(bareEmail);
    await key('Enter');
    await until(`document.querySelector('[data-ui="external-signup"] [role=alert]')`, 8000);
    const taken = await js(`[document.querySelector('[data-ui="external-signup"] [role=alert]')?.textContent.trim(), ${ui('external')}?.dataset.outcome, document.querySelector('[data-ui="external-signup"] input[name=display_name]')?.value]`);
    check(s, "a username someone has is refused in the catalog's words, in a live region, and what was typed stays", taken[0] === words['problem.handle_taken'] && taken[1] === 'signup' && taken[2] === 'Bea Bare', taken);
    await js(`(() => { const i = document.querySelector('[data-ui="external-signup"] input[name=handle]'); i.focus(); i.select(); })()`);
    await typeText(`bea${tag}`);
    await key('Enter');
    const made = await until(at('/posts'), 15000);
    check(s, 'the form makes the account and signs it in, on to ?next=', made && (await whoAmI()) === bareEmail, { at: await js('location.href'), text: made ? '' : await js(`document.body.innerText.slice(0, 300)`) });

    // An account has the email and a password: never joined by the provider's word; the words say what to do.
    idp.person = { sub: `squat-${tag}`, email: member.email, email_verified: true, name: 'Not Mira' };
    await fresh('/sign-in?next=%2Fposts');
    await press();
    const refused = await settled('failed');
    const link = await js(`[document.querySelector('[data-ui="external"] h1')?.textContent, document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), ${ui('link-sign-in')}?.getAttribute('href'), ${ui('link-mail')}?.getAttribute('href'), location.search, sessionStorage.getItem('una.external'), document.cookie.includes('una_csrf'), !!document.querySelector('${button}')]`);
    check(s, "external_link_required: the catalog's words for it under a heading that says an account has the email, with the ways into that account", refused && link[0] === words['web.external.link.title'] && link[1] === words['problem.external_link_required'] && link[2] === '/sign-in?next=%2Fposts' && link[3] === '/forgot-password', link);
    check(s, 'nobody is signed in, the code is out of the address and nothing is kept', link[4] === '' && link[5] === null && !link[6] && !link[7], link.slice(4));
    check(s, 'focus is on the heading', await focusOnHeading(), await focused());
    await shot('external-link-required-1280-light');

    // The person refuses at the provider: said without asking the API, with a way to try again that works.
    idp.person = ana;
    idp.deny = true;
    await fresh('/sign-in?next=%2Fposts');
    from = sent.length;
    await press();
    const denied = await settled('denied');
    // The way to try again comes with the providers the page asks for, which can be a moment after the outcome.
    await until(`document.querySelector('${button}')`, 6000);
    const cancelled = await js(`[document.querySelector('[data-ui="external"] h1')?.textContent, ${ui('external-denied')}?.textContent.trim(), ${ui('external-denied')}?.getAttribute('role'), document.querySelector('${button}')?.textContent.trim(), ${ui('back-to-sign-in')}?.getAttribute('href'), location.search]`);
    check(s, 'a sign-in refused at the provider says so, posts no callback, and offers the provider again and the way back', denied && cancelled[0] === words['web.external.denied.title'] && cancelled[1] === fill('web.external.denied.text', { name: offeredHere.name }) && cancelled[2] === 'alert' && cancelled[3] === fill('web.external.again', { name: offeredHere.name }) && cancelled[4] === '/sign-in?next=%2Fposts' && cancelled[5] === '' && posts(from, '/callback') === 0 && (await focusOnHeading()), cancelled);
    idp.deny = false;
    // Two-factor is on for Ana now: reaching its step is the sign-in started again.
    await press();
    const again = await settled('code');
    check(s, 'Try again starts a new sign-in from that page, which keeps ?next=', again && posts(from, '/start') === 2 && (await js(`JSON.parse(sessionStorage.getItem('una.external')).next`)) === '/posts', { outcome: await outcome(), starts: posts(from, '/start') });

    // The provider out of reach when the code is exchanged: the API's 503 isn't sent again (the state is spent).
    idp.tokenStatus = 500;
    await fresh();
    from = sent.length;
    await press();
    const down = await settled('failed');
    const unavailable = await js(`[document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), document.querySelector('[data-ui="external"] [role=alert]')?.dataset.remedy, !!document.querySelector('${button}'), !!${ui('external-resend')}]`);
    check(s, 'the provider failing is said in the catalog\'s words, the callback posted once, and a new sign-in offered', down && unavailable[0] === words['problem.provider_unavailable'] && unavailable[1] === 'restart' && unavailable[2] && !unavailable[3] && posts(from, '/callback') === 1, { ...unavailable, callbacks: posts(from, '/callback') });
    idp.tokenStatus = 200;

    // Nothing answers the callback: the same code and state are posted again, with no second sign-in started.
    await fresh('/sign-in?next=%2Fposts');
    from = sent.length;
    let dropped = 0;
    const drop = (p) => {
        if (p.request.method === 'POST' && dropped++ === 0) void send('Fetch.failRequest', { requestId: p.requestId, errorReason: 'InternetDisconnected' });
        else void send('Fetch.continueRequest', { requestId: p.requestId });
    };
    on('Fetch.requestPaused', drop);
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/auth/external/*/callback' }] });
    await press();
    const offline = await settled('failed');
    const net = await js(`[document.querySelector('[data-ui="external"] h1')?.textContent, document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), !!${ui('external-resend')}, /[?&]code=/.test(location.search), !!sessionStorage.getItem('una.external')]`);
    check(s, "a callback nothing answered says the site couldn't be reached and offers to try again, the code kept", offline && net[0] === words['web.external.failed.title'] && net[1] === words['web.problem.network'] && net[2] && net[3] && net[4] && (await focusOnHeading()), net);
    await clickOn('[data-ui="external-resend"]');
    const resent = await settled('code');
    await send('Fetch.disable');
    off('Fetch.requestPaused', drop);
    check(s, 'Try again posts the same callback, which the API answers: one sign-in started, two callbacks', resent && posts(from, '/start') === 1 && posts(from, '/callback') === 2, { outcome: await outcome(), starts: posts(from, '/start'), callbacks: posts(from, '/callback') });

    // A state already spent: the API's refusal, and a new sign-in offered.
    const spent = (p) => void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 401, responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }], body: Buffer.from('{"code":"external_state_invalid"}').toString('base64') });
    await fresh();
    on('Fetch.requestPaused', spent);
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/auth/external/*/callback' }] });
    await press();
    const expired = await settled('failed');
    await send('Fetch.disable');
    off('Fetch.requestPaused', spent);
    // Its button's name comes with what the site offers, an answer of its own.
    await until(`document.querySelector('${button}')`, 8000);
    const stale = await js(`[document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), document.querySelector('${button}')?.textContent.trim(), location.search, sessionStorage.getItem('una.external')]`);
    check(s, "an expired or spent sign-in (external_state_invalid) is said in the catalog's words, with the provider's button to start again", expired && stale[0] === words['problem.external_state_invalid'] && stale[1] === fill('web.external.again', { name: offeredHere.name }) && stale[2] === '' && stale[3] === null, stale);

    // An address this tab never started (another tab's, an old one): no callback is posted.
    await fresh();
    from = sent.length;
    await go(`${CALLBACK}?code=not-ours&state=not-ours`);
    const lost = (await settled('lost')) && (await until(`document.querySelector('[data-ui="external"] [role=alert]')`, 8000));
    const notOurs = await js(`[document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), !!document.querySelector('${button}'), ${ui('back-to-sign-in')}?.getAttribute('href')]`);
    check(s, "a callback address this tab didn't start posts nothing and offers to start again", lost && notOurs[0] === words['problem.external_state_invalid'] && notOurs[1] && notOurs[2] === '/sign-in' && posts(from, '/callback') === 0, { ...notOurs, callbacks: posts(from, '/callback') });

    // A provider the site doesn't have.
    await go('/auth/callback/nosuch?code=a&state=b');
    const unknown = (await settled('lost')) && (await until(`document.querySelector('[data-ui="external"] [role=alert]')`, 8000));
    const nosuch = await js(`[document.querySelector('[data-ui="external"] [role=alert]')?.textContent.trim(), !!document.querySelector('[data-ui="provider"]'), ${ui('back-to-sign-in')}?.getAttribute('href'), document.title]`);
    check(s, "an unknown provider's address says the site has no such way in, with only the way back", unknown && nosuch[0] === words['problem.provider_unknown'] && !nosuch[1] && nosuch[2] === '/sign-in' && nosuch[3].startsWith(words['web.external.failed.title']), nosuch);

    // 390 px wide, and right to left: nothing leaves the card.
    await viewport(390, 844);
    const fits = async () => {
        const r = await js(`(() => { const c = document.querySelector('.auth .card').getBoundingClientRect(); const inside = [...document.querySelectorAll('.auth .card *')].every((e) => { const b = e.getBoundingClientRect(); return b.width === 0 || (b.left >= c.left - 1 && b.right <= c.right + 1); }); return [document.documentElement.scrollWidth, document.documentElement.clientWidth, inside]; })()`);
        return r[0] <= r[1] && r[2] ? null : r;
    };
    const narrow = [];
    idp.person = { sub: `squat-${tag}`, email: member.email, email_verified: true, name: 'Not Mira' };
    await fresh('/sign-in');
    narrow.push(['sign-in', await fits()]);
    await shot('sign-in-provider-390-light');
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(100);
    narrow.push(['sign-in rtl', await fits()]);
    await shot('sign-in-provider-390-rtl');
    await press();
    await settled('failed');
    narrow.push(['link required', await fits()]);
    await shot('external-link-required-390-light');
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(100);
    narrow.push(['link required rtl', await fits()]);
    check(s, 'at 390 px, left to right and right to left, the buttons and the outcome stay inside the card', narrow.every(([, r]) => r === null), narrow);
    await js(`document.documentElement.dir = 'ltr'`);
    await viewport(1280, 800);

    // Passwords off: only the providers, and the way back in by mail.
    execFileSync(UNA_BIN, ['admin', 'password-sign-in', 'off'], { stdio: 'ignore' });
    try {
        for (let i = 0; i < 100 && (await api('GET', '/system/discovery')).sign_in.password; i++) await sleep(100);
        await fresh();
        await until(ui('sign-in-services'), 8000);
        const only = await js(`[!!document.querySelector('[data-ui="sign-in"] input'), !!document.querySelector('[data-ui="sign-in"] form'), document.querySelector('${button}')?.textContent.trim(), !!${ui('or')}, ${ui('recover-link')}?.getAttribute('href'), ${ui('recover-link')}?.textContent.trim(), [...document.querySelectorAll('[data-ui="sign-in"] a')].map((a) => a.getAttribute('href'))]`);
        check(s, 'where passwords are off the page has no password form: the providers, and the way back in by mail', !only[0] && !only[1] && only[2] === fill('web.sign_in.with', { name: offeredHere.name }) && !only[3] && only[4] === '/recover-account' && only[5] === words['web.sign_in.recover'] && only[6].length === 1, only);
        await shot('sign-in-passwords-off-1280-light');
        await clickOn('[data-ui="recover-link"]');
        await until(`${ui('recover')}?.dataset.step === 'ask' && document.querySelector('[data-ui="recover"] input[name=email]')`, 8000);
        from = sent.length;
        await js(`document.querySelector('[data-ui="recover"] input[name=email]').focus()`);
        await typeText(member.email);
        await key('Enter');
        const mailed = await until(`${ui('recover')}?.dataset.step === 'sent'`, 8000);
        const sentPage = await js(`[document.querySelector('[data-ui="recover"] h1')?.textContent, ${ui('recover-sent')}?.textContent.trim(), ${ui('recover-sent')}?.getAttribute('role'), document.activeElement?.dataset?.ui]`);
        const forgot = sent.slice(from).filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/auth/password/forgot')).length;
        check(s, 'the recovery page asks the email and has the mail sent, saying the same whoever asks, the heading focused', mailed && sentPage[0] === words['web.recover.sent.title'] && sentPage[1] === fill('web.recover.sent.text', { email: member.email }) && sentPage[2] === 'status' && sentPage[3] === 'outcome' && forgot === 1, { ...sentPage, forgot });
        // The mailed link: nothing is posted until the button is pressed, and a bad token is said in the catalog's words.
        from = sent.length;
        await go('/recover-account?token=not-a-token');
        await until(ui('recover-confirm'), 8000);
        const unposted = sent.slice(from).filter((r) => r.method === 'POST').length;
        await clickOn('[data-ui="recover-confirm"]');
        await until(`document.querySelector('[data-ui="recover"] [role=alert]')`, 8000);
        const badToken = await js(`document.querySelector('[data-ui="recover"] [role=alert]')?.textContent.trim()`);
        check(s, "a recovery link waits for its button, and one that isn't good says so", unposted === 0 && badToken === words['problem.invalid_token'], { unposted, badToken });
        // An account that keeps a second factor: the API asks its code (the answer stood in here).
        const challenge = (p) => void send('Fetch.fulfillRequest', { requestId: p.requestId, responseCode: 200, responseHeaders: [{ name: 'content-type', value: 'application/json' }], body: Buffer.from('{"status":"two_factor_required","challenge":"stand-in"}').toString('base64') });
        on('Fetch.requestPaused', challenge);
        await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/auth/password/reset' }] });
        await clickOn('[data-ui="recover-confirm"]');
        const recoverCode = await until(`${ui('recover')}?.dataset.step === 'code' && document.activeElement?.name === 'code'`, 8000);
        await send('Fetch.disable');
        off('Fetch.requestPaused', challenge);
        check(s, 'a recovery that needs the second factor asks its code', recoverCode, await js(`${ui('recover')}?.dataset.step`));
        // The provider still signs people in.
        idp.person = { sub: `bare-${tag}` };
        await fresh('/sign-in?next=%2Fposts');
        await press();
        const stillIn = await until(at('/posts'), 15000);
        check(s, 'and the provider signs people in as before', stillIn && (await whoAmI()) === bareEmail, await js('location.href'));
    } finally {
        execFileSync(UNA_BIN, ['admin', 'password-sign-in', 'on'], { stdio: 'ignore' });
        for (let i = 0; i < 100 && !(await api('GET', '/system/discovery')).sign_in.password; i++) await sleep(100);
    }
    // The scenarios after this one start from no session (the owner signs in again after the notifications).
    await clearSession();
    await go('/');
    await js(`sessionStorage.clear()`);
    handlers.set('Fetch.requestPaused', [...others, ...(handlers.get('Fetch.requestPaused') ?? [])]);
}

// ---------- Stage 4c: the composer, comments, reactions and reports (scripts/e2e-compose.mjs) ----------
// Before the notifications, whose member is this scenario's writer.
if (group('compose')) await composeScenarios();

// ---------- Stage 4d: a profile's page and People (scripts/e2e-profiles.mjs) ----------
// Before the notifications too, which end signed in as the owner for the scenarios after them.
if (group('profiles')) await profileScenarios();

// ---------- Notifications (stage 4b): the list, the count, the bell's quick view, the settings ----------
if (group('notifications')) {
    const s = 'notifications';
    await clearSession();
    // Nina, and what others did that she is told of: forty reactions (pages of the list), then one of each
    // other kind the API lets another account cause, the newest last. Three people follow her: one row.
    // She is the run's writer, whom the scenario before left with a few notifications of her own: read before
    // these are made, and counted (`prior`), so every count below is of what this scenario caused.
    const nina = writer;
    const ninaId = (await api('GET', '/me', undefined, nina.token)).active_profile_id;
    const asNina = (path) => api('GET', path, undefined, nina.token);
    const unreadOf = async () => (await asNina('/notifications/unread-count')).unread;
    /** The API's unread count once it is `want`, polled for up to `ms`; what it last said otherwise. */
    const unreadAfter = async (want, ms = 8000) => {
        for (const t0 = Date.now(); ; await sleep(200)) {
            const n = await unreadOf();
            if (n === want || Date.now() - t0 >= ms) return n;
        }
    };
    const settled = async (want, ms = 30000) => {
        for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(200)) if ((await unreadOf()) >= want) return true;
        return false;
    };
    const quiet = async () => {
        for (let last = -1, same = 0; same < 3; await sleep(300)) {
            const now = (await asNina('/notifications?limit=100')).items.length;
            same = now === last ? same + 1 : 0;
            last = now;
        }
    };
    await quiet();
    await api('POST', '/notifications/read', {}, nina.token);
    const prior = (await asNina('/notifications?limit=100')).items.length;
    const posts = [];
    for (let i = 0; i < 40; i++) posts.push(await api('POST', '/feed-posts', { body_html: `<p>Nina's note ${i + 1}</p>` }, nina.token));
    for (const p of posts) await api('PUT', `/content/${p.object.id}/reaction`, { kind: 'like' }, other.token);
    await settled(40);
    await api('POST', `/content/${posts[0].object.id}/comments`, { body: 'Well said' }, other.token);
    const yuriPost = await api('POST', '/feed-posts', { body_html: "<p>Yuri's note</p>" }, other.token);
    const ninaComment = await api('POST', `/content/${yuriPost.object.id}/comments`, { body: 'Nina was here' }, nina.token);
    await api('POST', `/content/${yuriPost.object.id}/comments`, { body: 'So you were', parent_id: ninaComment.id }, other.token);
    await api('POST', `/activities/${posts[1].id}/repost`, undefined, other.token);
    const group = await api('POST', '/groups', { display_name: `Readers ${tag}` }, other.token);
    await api('POST', `/groups/${group.id}/invitations`, { profile_id: ninaId }, other.token);
    for (const who of [editor, staff, other]) await api('POST', `/profiles/${ninaId}/follow`, {}, who.token);
    await api('POST', `/profiles/${ninaId}/friend`, undefined, other.token);
    const seededAll = await settled(46);
    const seeded = await unreadOf();
    const firstPage = (await asNina('/notifications?limit=20')).items;
    const kinds = [...new Set(firstPage.map((n) => n.kind))].sort();
    const WANTED = ['graph.followed', 'graph.friend_requested', 'groups.invited', 'social.comment', 'social.reacted', 'social.reply', 'timeline.reposted'];
    check(s, 'set up: another account caused a notification of each of seven kinds, three follows as one row', seededAll && seeded === 46 && prior < 12 && WANTED.every((k) => kinds.includes(k)) && firstPage.find((n) => n.kind === 'graph.followed')?.actors === 3, { seeded, prior, kinds });

    /** A row's words as the catalog has them, for what the API answers: the actor, "and N others", the title. */
    const plural = (message, n) => message.replace(/\{others, plural, one \{([^}]*)\} other \{([^}]*)\}\}/, (_, one, many) => (n === 1 ? one : many).replace('#', n));
    const expected = (n) => {
        const name = n.actor?.display_name ?? words['web.notifications.someone'];
        const people = n.actors <= 1 ? name : n.actors === 2 ? fill('notify.email.actor_and_one', { actor: name }) : plural(words['notify.email.actor_and_others'], n.actors - 1).replace('{actor}', name);
        return fill(`web.notifications.kind.${n.kind}`, { actor: people, title: n.data?.title, reaction: words[`reaction.${n.data?.kind}`] ?? n.data?.kind });
    };
    const rowsOf = (within) => js(`[...document.querySelectorAll('${within} [data-ui="notification"]')].map((r) => ({ id: r.dataset.id, kind: r.dataset.kind, unread: r.dataset.unread !== undefined, words: r.querySelector('[data-ui="notification-words"]').textContent, href: r.querySelector('a')?.getAttribute('href') ?? null, time: r.querySelector('time')?.textContent ?? '' }))`);
    const bellCount = () => js(`${ui('bell-count')}?.textContent ?? '0'`);
    const reads = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/api/v1/notifications/read')).length;
    const QUICK = chunkOf('src/notifications/quick.tsx');
    const PAGE = chunkOf('src/pages/notifications.tsx');

    await clearSession();
    await signInAs(nina);
    // The bell and the tab's title carry the stream's badge; none of the list's code has loaded.
    const counted = await until(`${ui('bell-count')}?.textContent === '${seeded}'`, 10000);
    const bell = await js(`[${ui('bell-trigger')}.getAttribute('aria-label'), ${ui('bell-trigger')}.getAttribute('aria-haspopup'), document.title]`);
    check(s, 'the bell carries the unread count from the stream, in its badge and in its name, and the tab title leads with it', counted && bell[0] === `${seeded} unread notifications` && bell[1] === 'dialog' && bell[2] === `(${seeded}) ${words['menu.home']} · ${originalName}`, { bell, count: await bellCount() });
    const before = await loadedChunks();
    check(s, 'none of it is in the first load: no quick view, no page, no UI SDK chunk until the bell is pressed', QUICK && PAGE && !before.includes(QUICK) && !before.includes(PAGE) && !before.some((c) => UI_CHUNKS.includes(c)), before.filter((c) => /notif|quick|list/.test(c)).join(', ') || 'none');
    const polled = requests.filter((u) => /\/api\/v1\/(notifications|sync)/.test(u)).length;
    check(s, 'and nothing was asked for to count them: no request to /notifications or /sync', polled === 0, `${polled} requests`);

    // Another account acts: the count rises with no reload and no request from the page.
    requests.length = 0;
    await api('POST', `/profiles/${ninaId}/friend`, undefined, staff.token);
    const rose = await until(`${ui('bell-count')}?.textContent === '${seeded + 1}'`, 15000);
    const title = await js('document.title');
    check(s, "a notification another account causes raises the count and the title's without a reload or a request", rose && title.startsWith(`(${seeded + 1}) `) && requests.filter((u) => /\/api\/v1\/(notifications|sync)/.test(u)).length === 0, { count: await bellCount(), title, asked: requests.filter((u) => /\/api\/v1\/(notifications|sync)/.test(u)) });

    // The quick view, by keyboard.
    await js(`${ui('bell-trigger')}.focus()`);
    await key('Enter');
    const opened = await until(`document.querySelectorAll('[data-ui="bell"] [data-ui="notification"]').length > 0`, 10000);
    await sleep(300);
    const quick = await rowsOf('[data-ui="bell"]');
    const inQuick = await js(`!!document.activeElement?.closest('[data-ui="bell"]')`);
    const fresh = (await asNina('/notifications?limit=6')).items;
    check(s, 'Enter on the bell opens the quick view with focus inside and the latest six, the new one first', opened && inQuick && quick.length === 6 && quick[0].kind === 'graph.friend_requested' && quick.map((r) => r.id).join() === fresh.map((n) => n.id).join(), { rows: quick.map((r) => r.kind), focus: await focused() });
    check(s, 'each in the catalog\'s words, with a time', quick.every((r, i) => r.words === expected(fresh[i]) && r.time.length > 0), quick.map((r) => r.words));
    check(s, 'looking is not reading: opening the quick view marks nothing, and the count stays', reads() === 0 && (await bellCount()) === String(seeded + 1), { reads: reads(), count: await bellCount() });
    await key('Escape');
    await until(`!${ui('bell')}`);
    const backOnBell = await js(`document.activeElement === ${ui('bell-trigger')}`);
    check(s, 'Escape closes it and gives focus back to the bell', backOnBell, await focused());
    // Following a row marks that one read, closes the quick view and goes where it leads.
    await key('Enter');
    await until(`document.querySelectorAll('[data-ui="bell"] [data-ui="notification"]').length > 0`, 5000);
    await sleep(300);
    const staffProfile = fresh[0].actor.id;
    await clickOn('[data-ui="bell"] [data-ui="notification"] a');
    const followed = await until(`location.pathname === '/people/${staffProfile}' && !${ui('bell')}`, 5000);
    const lowered = await until(`${ui('bell-count')}?.textContent === '${seeded}'`, 8000);
    check(s, 'following a row goes to what it is about, closes the quick view, marks that one read and lowers the count', followed && lowered && reads() === 1 && (await unreadAfter(seeded)) === seeded, { path: await js('location.pathname'), count: await bellCount(), reads: reads() });

    // The full page, from the quick view's link. The page arrived at takes focus to its heading once it is drawn: asked of
    // the bell before that, Enter would be the heading's.
    await until(`document.activeElement?.tagName === 'H1'`, 5000);
    await js(`${ui('bell-trigger')}.focus()`);
    await key('Enter');
    await until(`${ui('bell-all')}`, 5000);
    await sleep(300);
    const readsBefore = reads();
    await clickOn('[data-ui="bell-all"]');
    const onPage = await until(`location.pathname === '/notifications' && document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length === 20`, 10000);
    const pageTitle = await js('document.title');
    const heading = await js(`document.activeElement?.tagName === 'H1' && document.activeElement.textContent`);
    check(s, '"See all" opens the page: twenty rows, its name in the title after the count, focus on its heading', onPage && pageTitle.endsWith(`${words['page.notifications']} · ${originalName}`) && heading === words['page.notifications'], { pageTitle, heading, rows: (await rowsOf('[data-ui="notifications"]')).length });
    const list = (await asNina('/notifications?limit=20')).items;
    const rows = await rowsOf('[data-ui="notifications"]');
    const wrong = rows.filter((r, i) => r.id !== list[i].id || r.words !== expected(list[i]));
    const shownKinds = [...new Set(rows.map((r) => r.kind))];
    check(s, "every row is the API's, in its order, in the catalog's words for its kind", wrong.length === 0 && WANTED.every((k) => shownKinds.includes(k)), wrong.length ? wrong : rows.filter((r, i) => rows.findIndex((x) => x.kind === r.kind) === i).map((r) => r.words));
    const followRow = rows.find((r) => r.kind === 'graph.followed');
    check(s, 'three follows are one row, "… and 2 others started following you", as the API grouped them', / and 2 others started following you$/.test(followRow?.words ?? ''), followRow?.words);
    const targets = Object.fromEntries(rows.map((r) => [r.kind, r.href]));
    check(s, 'rows lead to what they are about: a person, a group, an item (stage 4f, scripts/e2e-links.mjs, checks where)', /^\/people\/\d+$/.test(targets['graph.followed'] ?? '') && targets['groups.invited'] === `/groups/${group.id}` && /^\/feed-posts\/\d+#comment-\d+$/.test(targets['social.comment'] ?? '') && /^\/feed-posts\/\d+$/.test(targets['social.reacted'] ?? ''), targets);
    // Showing them is reading them: one request for the page's rows, the count falls, the rows keep their dot this visit.
    const afterOpen = await until(`(${ui('bell-count')}?.textContent ?? '0') === '${seeded - 19}'`, 8000);
    const dots = (await rowsOf('[data-ui="notifications"]')).filter((r) => r.unread).length;
    // The bar may show the lower count (from the read's answer) before the API's own count is read again: polled until
    // it says the same, or eight seconds, rather than read once.
    const apiCount = await unreadAfter(seeded - 19);
    check(s, 'opening the page marks the rows it shows read with one request, the count falls by them, and they keep their dot for this visit', afterOpen && reads() === readsBefore + 1 && apiCount === seeded - 19 && dots === 19, { count: await bellCount(), reads: reads() - readsBefore, api: apiCount, dots });
    await shot('notifications-1280-light');

    // Mark all as read: the ones on pages not loaded too.
    await js(`${ui('notifications-read-all')}.focus()`);
    await key('Enter');
    const cleared = await until(`!${ui('bell-count')} && !document.title.startsWith('(')`, 8000);
    const stillFocused = await js(`document.activeElement === ${ui('notifications-read-all')} && document.activeElement.getAttribute('aria-disabled')`);
    // The bell is cleared at once, the API by the write that follows.
    const leftUnread = await unreadAfter(0);
    check(s, '"Mark all as read" clears the count on the bell and in the title, at the API too, and keeps focus', cleared && leftUnread === 0 && stillFocused === 'true', { count: await bellCount(), title: await js('document.title'), api: leftUnread, stillFocused });

    // A new one while the list is open: said politely, kept aside, nothing moves until asked.
    const top = (await rowsOf('[data-ui="notifications"]'))[0].id;
    await api('POST', `/profiles/${ninaId}/friend`, undefined, editor.token);
    const waiting = await until(`${ui('notifications-new')}`, 15000);
    const status = await js(`[${ui('notifications-status')}.textContent.trim(), ${ui('notifications-status')}.getAttribute('role'), ${ui('notifications-new')}.textContent.trim()]`);
    const unmoved = await rowsOf('[data-ui="notifications"]');
    check(s, 'a new one arrives in the open list without moving it: a polite status says so, a button offers it, and the count is 1', waiting && status[0] === '1 new notification' && status[1] === 'status' && status[2] === 'Show 1 new' && unmoved.length === 20 && unmoved[0].id === top && (await bellCount()) === '1', { status, rows: unmoved.length, count: await bellCount() });
    await js(`${ui('notifications-new')}.focus()`);
    await key('Enter');
    await until(`document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length === 21`, 5000);
    await sleep(200);
    const shownNew = await rowsOf('[data-ui="notifications"]');
    const focusNew = await js(`document.activeElement?.dataset.id ?? null`);
    const seen = await until(`!${ui('bell-count')}`, 8000);
    check(s, 'asked for, it is the first row, focus moves to it, and shown it is read', shownNew[0].kind === 'graph.friend_requested' && shownNew[0].words === fill('web.notifications.kind.graph.friend_requested', { actor: editor.name }) && focusNew === shownNew[0].id && seen && !(await js(`!!${ui('notifications-new')}`)), { first: shownNew[0].words, focusNew, count: await bellCount() });

    // Older pages: the button, by keyboard, and the end of the list scrolled into view.
    const older = await js(`(() => { const b = ${ui('notifications-older')}; b?.focus({ preventScroll: true }); return b?.textContent.trim(); })()`);
    await key('Enter');
    const second = await until(`document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length === 41`, 8000);
    await sleep(200);
    const all = (await asNina('/notifications?limit=100')).items;
    const afterOlder = await rowsOf('[data-ui="notifications"]');
    const focusOlder = await js(`document.activeElement?.dataset.id ?? null`);
    check(s, '"Show older" by keyboard adds the next page after what is shown and moves focus to its first row', older === words['web.notifications.older'] && second && focusOlder === afterOlder[21].id && afterOlder.map((r) => r.id).join() === all.slice(0, 41).map((n) => n.id).join(), { older, rows: afterOlder.length, focusOlder });
    await js(`window.scrollTo(0, document.documentElement.scrollHeight)`);
    const whole = await until(`document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length === ${all.length} && !${ui('notifications-older')}`, 8000);
    const pagesAsked = sent.filter((r) => r.method === 'GET' && /\/api\/v1\/notifications\?limit=20&cursor=/.test(r.url)).length;
    check(s, 'scrolling to the end brings the last page, each page asked for once, and the button goes when there is no more', whole && pagesAsked === 2 && all.length === prior + seeded + 2, { rows: (await rowsOf('[data-ui="notifications"]')).length, of: all.length, pagesAsked });

    // Phones and right to left.
    await viewport(390, 844);
    await go('/notifications');
    await until(`document.querySelectorAll('[data-ui="notifications"] [data-ui="notification"]').length === 20`, 10000);
    const phone = await js(`[document.documentElement.scrollWidth <= document.documentElement.clientWidth, !!${ui('bell-trigger')}?.offsetParent, !!document.querySelector('[data-ui="tabbar"] a[href="/notifications"]')?.offsetParent || !!${ui('nav-more')}?.offsetParent]`);
    check(s, 'at 390 px the page does not scroll sideways; the bell gives way to the phone bar', phone[0] && !phone[1] && phone[2], phone);
    await shot('notifications-390-light');
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(150);
    const rtl = await js(`(() => { const r = document.querySelector('[data-ui="notification"]'); const a = r.querySelector('.avatar').getBoundingClientRect(); const w = r.querySelector('.note-text').getBoundingClientRect(); return [document.documentElement.scrollWidth <= document.documentElement.clientWidth, a.left > w.left]; })()`);
    check(s, 'right to left it mirrors, the picture at the right of the words, and still fits', rtl[0] && rtl[1], rtl);
    await js(`document.documentElement.dir = 'ltr'`);
    await viewport(1280, 800);

    // The settings: each kind, channel by channel.
    await go('/settings/notifications');
    const haveSettings = await until(`document.querySelectorAll('[data-ui="notification-switch"]').length > 0`, 10000);
    const apiSettings = await asNina('/me/notification-settings');
    const table = await js(`({ title: document.title, groups: [...document.querySelectorAll('[data-ui="notification-settings-group"]')].map((t) => t.querySelector('caption').textContent), kinds: [...document.querySelectorAll('[data-ui="notification-settings-group"] tbody th')].map((t) => t.textContent.trim()), switches: document.querySelectorAll('[data-ui="notification-switch"]').length, columns: [...document.querySelector('[data-ui="notification-settings-group"]').querySelectorAll('thead th')].slice(1).map((t) => t.textContent.trim()) })`);
    const groupsWanted = [...new Set(apiSettings.map((x) => x.group))].map((g) => words[`notify.group.${g}`]).sort();
    const labelOfKind = (k) => words[`${k.slice(0, k.indexOf('.'))}.notification.${k.slice(k.indexOf('.') + 1)}.label`];
    check(s, "the settings list every kind the API answers under its group, in the catalog's words, a switch for each channel it offers", haveSettings && [...table.groups].sort().join() === groupsWanted.join() && apiSettings.every((x) => table.kinds.includes(labelOfKind(x.kind))) && table.switches === apiSettings.reduce((n, x) => n + x.channels.length, 0) && table.columns[0] === words['notify.channel.in_app'], table);
    const target = apiSettings.find((x) => x.kind === 'social.comment');
    const channel = target.channels.find((c) => c.channel === 'in_app');
    const sel = `[data-ui="notification-switch"][data-kind="social.comment"][data-channel="in_app"]`;
    const named = await js(`(() => { const i = document.querySelector('${sel}'); return [i.getAttribute('role'), i.getAttribute('aria-labelledby').split(' ').map((id) => document.getElementById(id)?.textContent.trim()).join(' / '), i.checked]; })()`);
    await js(`document.querySelector('${sel}').focus()`);
    const putsBefore = sent.filter((r) => r.method === 'PUT' && r.url.endsWith('/me/notification-settings')).length;
    await key(' ');
    const saved = await until(`document.querySelector('${sel}').checked === ${!channel.enabled} && document.querySelector('${sel}').getAttribute('aria-busy') === null`, 8000);
    await sleep(300);
    const nowApi = (await asNina('/me/notification-settings')).find((x) => x.kind === 'social.comment').channels.find((c) => c.channel === 'in_app');
    const puts = sent.filter((r) => r.method === 'PUT' && r.url.endsWith('/me/notification-settings')).length - putsBefore;
    check(s, 'a switch is named by its kind and its channel, and Space saves it at once with one request; focus stays on it', named[0] === 'switch' && named[1] === `${labelOfKind('social.comment')} / ${words['notify.channel.in_app']}` && named[2] === channel.enabled && saved && nowApi.enabled === !channel.enabled && nowApi.chosen && puts === 1 && (await js(`document.activeElement === document.querySelector('${sel}')`)), { named, saved, api: nowApi, puts });
    await key(' ');
    await until(`document.querySelector('${sel}').checked === ${channel.enabled} && document.querySelector('${sel}').getAttribute('aria-busy') === null`, 8000);
    // The account's own switches above them: `/me` changes, the profile doesn't.
    const news = `document.querySelector('[data-ui="setting-email_news"]')`;
    const newsWas = await js(`(() => { document.querySelector('${sel}').__kept = true; return ${news}.checked; })()`);
    const newsSaved = [];
    for (const want of [!newsWas, newsWas]) {
        await clickOn('[data-ui="setting-email_news"]');
        newsSaved.push(await until(`${news}.checked === ${want} && ${news}.getAttribute('aria-busy') === null`, 8000));
    }
    await sleep(300);
    const switchKept = await js(`document.querySelector('${sel}')?.__kept === true`);
    check(s, "an email switch of the account's is saved with the settings under it left as they were drawn", newsSaved.every(Boolean) && switchKept, { newsSaved, switchKept });
    const push = await js(`(() => { const i = document.querySelector('[data-ui="notification-switch"][data-channel="push"]'); return i ? [i.disabled, document.getElementById(i.getAttribute('aria-describedby'))?.textContent.trim()] : null; })()`);
    check(s, 'a channel nothing can go out on is off as a whole and says why (push, with no device registered); with no push column there is nothing to say', push === null || (push[0] === true && push[1] === words['notify.settings.push_none']), push ?? 'no push column');
    await viewport(390, 844);
    await go('/settings/notifications');
    await until(`document.querySelectorAll('[data-ui="notification-switch"]').length > 0`, 10000);
    const narrow = await js(`document.documentElement.scrollWidth <= document.documentElement.clientWidth`);
    check(s, 'at 390 px the settings fit', narrow, await js(`[document.documentElement.scrollWidth, document.documentElement.clientWidth]`));
    await shot('notification-settings-390-light');
    await viewport(1280, 800);

    // Stage 4f, with Nina still signed in: links from these rows, a poll voted in, who reacted (scripts/e2e-links.mjs).
    await linksChecks({ api, js, until, go, key, clickOn, check, ui, sleep, words, fill, sent, requests, viewport, shot, alone, send, focused, nina, ninaId, other, editor, staff, admin, confirmed, posts, yuriPost, ninaComment });

    // A guest is asked to sign in, and brought back.
    await clearSession();
    await go('/notifications');
    await until(ui('members-sign-in'), 8000);
    const gate = await js(`${ui('members-sign-in')}?.getAttribute('href')`);
    check(s, '/notifications asks a guest to sign in and comes back after; no list is asked for', gate === '/sign-in?next=%2Fnotifications' && !requests.some((u) => u.includes('/api/v1/notifications')), gate);
}

// ---------- Stage 4e: groups (scripts/e2e-groups.mjs) ----------
// After the notifications, whose writer the groups' owner is: what she is told of here isn't counted there. It
// comes back to the session it started in.
if (group('groups')) await groupScenarios();

// ---------- The member pages' forms (scripts/e2e-forms.mjs), back in the session they started in after ----------
if (group('forms')) await formScenarios();

// ---------- Stage 4h: the messenger (scripts/e2e-messages.mjs), in the owner's session ----------
if (group('messages')) {
    await as(admin);
    await messageScenarios(admin);
}

// ---------- A group's threads (scripts/e2e-threads.mjs), in the owner's session ----------
if (group('threads')) {
    await as(admin);
    await threadScenarios(admin);
}

// ---------- Stage 4j: search (scripts/e2e-search.mjs), in the owner's session ----------
if (group('search')) {
    await as(admin);
    await searchScenarios(admin);
}

// ---------- Layout shift on a member's pages (scripts/e2e-layout.mjs), in the owner's session ----------
if (group('layout')) {
    await as(admin);
    await layoutScenarios(admin);
}

// ---------- View transitions on a member's pages (scripts/e2e-transitions.mjs), in the owner's session ----------
if (group('transitions')) {
    await as(admin);
    await transitionScenarios(admin);
}

// ---------- The hover highlight in menus and tab bars (scripts/e2e-hover.mjs), and a list's rows in each frame
// (scripts/e2e-frames.mjs), in the owner's session ----------
if (group('hover')) {
    await as(admin);
    await hoverScenarios();
}
if (group('frames')) {
    await as(admin);
    await frameScenarios();
}
if (group('columns')) {
    await as(admin);
    await columnScenarios();
}
if (group('sections')) {
    await as(admin);
    await sectionScenarios();
}

// ---------- 320 px wide (WCAG 1.4.10): no page scrolls sideways ----------
if (group('reflow')) {
    const s = 'reflow';
    await as(admin);
    await viewport(320, 700);
    const wide = [];
    const pages = ['/', '/sign-in', '/no-such-page', '/studio', '/studio/accounts', '/studio/roles', '/studio/settings', '/studio/permissions', '/studio/languages', '/studio/pages', '/studio/modules', '/studio/agents', '/studio/audit'];
    for (const path of pages) {
        await go(path);
        if (path.startsWith('/studio')) await until(`${ui('studio')} && !document.querySelector('[aria-busy=true]')`, 8000);
        await sleep(150);
        const r = await js(`[document.documentElement.scrollWidth, document.documentElement.clientWidth]`);
        // What sticks out, to say where to look: the outermost elements past the edge.
        const out = r[0] > r[1] ? await js(`(() => { const W = document.documentElement.clientWidth; return [...document.querySelectorAll('body *')].filter((e) => e.getBoundingClientRect().right > W + 1 && e.parentElement.getBoundingClientRect().right <= W + 1).slice(0, 5).map((e) => e.tagName.toLowerCase() + '.' + [...e.classList].join('.') + ' in ' + e.parentElement.className); })()`) : [];
        if (r[0] > r[1]) wide.push(`${path}: ${r[0]} > ${r[1]} (${out.join(', ')})`);
    }
    check(s, `none of ${pages.length} pages scrolls sideways at 320 px`, wide.length === 0, wide.length ? wide : 'all fit');
    // On a phone a group's form starts near the top: the groups are a select above it, not thirty links.
    await viewport(390, 800);
    await go('/studio/settings/identity');
    await until(`${ui('settings-form')}?.dataset.group === 'identity'`, 8000);
    const top = await js(`Math.round(${ui('settings-form')}.getBoundingClientRect().top + scrollY)`);
    const picker = await js(`!!${ui('settings-select')}?.offsetParent && !document.querySelector('.settings-groups.all')?.offsetParent`);
    check(s, "configuration on a phone: the groups are a select, and the group's form starts on the first screen", picker && top < 800, { top, picker });
    await viewport(1280, 800);
}

// ---------- Right to left ----------
if (group('rtl')) {
    const s = 'rtl';
    await as(admin);
    await go('/studio/roles');
    await until(`document.querySelector('[role=tab]')`, 8000);
    await js(`document.documentElement.dir = 'rtl'`);
    await sleep(100);
    const sides = await js(`(() => { const s = document.querySelector('.studio-bar-start').getBoundingClientRect(); const e = document.querySelector('.studio-bar-end').getBoundingClientRect(); return [Math.round(s.left), Math.round(e.left)]; })()`);
    check(s, 'the bar start sits at the inline start: the right', sides[0] > sides[1], sides);
    await js(`document.querySelector('[role=tab][aria-selected=true]').focus()`);
    await key('ArrowLeft');
    const next = await js(`document.activeElement.textContent`);
    check(s, 'tabs: ArrowLeft selects the next tab in right-to-left text', next === words['web.studio.roles.studio'], next);
    await key('ArrowRight');
    await js(`${ui('menu-trigger')}.focus()`);
    await key('Enter');
    await until(`document.querySelector('[role=menu]')`);
    await sleep(250);
    const menu = await js(`(() => { const m = document.querySelector('[role=menu]').getBoundingClientRect(); const t = ${ui('menu-trigger')}.getBoundingClientRect(); return [Math.round(m.left), Math.round(t.left), Math.round(m.right), Math.round(t.right)]; })()`);
    check(s, 'the account menu lines up with its button at the inline end (left)', Math.abs(menu[0] - menu[1]) <= 2, menu);
    await key('Escape');
    await shot('studio-1280-rtl');
    await js(`document.documentElement.dir = 'ltr'`);
}

// ---------- Russian, and its plurals ----------
if (group('russian')) {
    const s = 'russian';
    await as(admin);
    await go('/');
    // The language is a submenu of the account menu's foot (frame/display-tools.tsx).
    await clickOn('[data-ui="menu-trigger"]');
    await until(ui('account-language'), 5000);
    await clickOn('[data-ui="account-language"]');
    await until(`document.querySelector('[role=menu] [data-value="ru"]')`, 5000);
    const opts = await js(`[...document.querySelectorAll('[role=menuitemradio]')].map((o) => o.dataset.value)`);
    await clickOn('[role=menu] [data-value="ru"]');
    const ru = await until(`document.documentElement.lang === 'ru' && ${ui('member-home')}?.textContent.includes('Обновления в реальном времени')`, 6000);
    check(s, "choosing Russian in the account menu's language shows the app in Russian", ru, { languages: opts, lang: await js('document.documentElement.lang') });
    await key('Escape');
    const unread = await js(`[...document.querySelectorAll('.facts dd')].map((d) => d.textContent).find((t) => t.includes('непрочитан'))`);
    check(s, 'plurals use Russian rules: 0 непрочитанных', unread === '0 непрочитанных', unread);
    const me = await api('GET', '/me', undefined, admin.token);
    check(s, "and it is the account's language now", me.account.locale === 'ru', me.account.locale);
    await api('PATCH', '/me', { locale: 'en' }, admin.token);
}

// ---------- Dark mode ----------
if (group('dark')) {
    const s = 'dark';
    await as(admin);
    await media({ dark: true });
    await go('/');
    const bg = await js(`getComputedStyle(document.body).backgroundColor`);
    check(s, "the system's dark scheme gives the dark tokens", bg === 'rgb(10, 10, 12)', bg);
    await clickOn('[data-ui="menu-trigger"]');
    await until(ui('account-theme'), 5000);
    await clickOn('[data-ui="account-theme"]');
    await until(`document.querySelector('[role=menu] [data-value="light"]')`, 5000);
    await clickOn('[role=menu] [data-value="light"]');
    const light = await js(`[document.documentElement.dataset.theme, getComputedStyle(document.body).backgroundColor]`);
    check(s, 'choosing Light wins over the system', light[0] === 'light' && light[1] === 'rgb(244, 244, 245)', light);
    await go('/');
    const kept = await js(`[document.documentElement.dataset.theme, getComputedStyle(document.body).backgroundColor, window.__csp]`);
    check(s, 'the choice is kept, set before paint by the inline script the CSP allows by hash', kept[0] === 'light' && kept[1] === 'rgb(244, 244, 245)' && kept[2].length === 0, kept);
    await js(`localStorage.removeItem('una.theme')`);
}

// ---------- Screenshots: dark and phone width ----------
if (SHOTS && WHOLE) {
    await as(admin);
    await media({ dark: true });
    await go('/');
    await shot('home-1280-dark');
    await go('/studio');
    await until(ui('studio'), 8000);
    await shot('studio-1280-dark');
    for (const dark of [false, true]) {
        await media({ dark });
        await viewport(390, 844);
        await go('/');
        await shot(`home-390-${dark ? 'dark' : 'light'}`);
        await go('/studio');
        await until(ui('studio'), 8000);
        await shot(`studio-390-${dark ? 'dark' : 'light'}`);
        await viewport(1280, 800);
    }
}

// ---------- Reduced motion ----------
if (group('motion')) {
    const s = 'motion';
    await as(admin);
    for (const reduce of [false, true]) {
        await media({ reduce });
        await go('/');
        await js(`${ui('menu-trigger')}.focus()`);
        await key('Enter');
        await until(`document.querySelector('[role=menu]')`);
        const t = await js(`getComputedStyle(document.querySelector('[data-ui="menu"]')).transitionDuration`);
        const root = await js(`getComputedStyle(document.documentElement).getPropertyValue('--dur').trim()`);
        check(s, reduce ? 'reduced motion: the menu has no transition, the duration tokens are 0' : 'full motion: the menu transitions', reduce ? t.split(',').every((d) => d.trim() === '0s') && /^0m?s$/.test(root) : t.split(',').some((d) => d.trim() !== '0s'), { transitionDuration: t, '--dur': root });
        await key('Escape');
    }
    await media();
}

// ---------- The confirm dialog and the sign-in page, for the screenshots at other sizes ----------
if (SHOTS && WHOLE) {
    for (const [width, height, dark] of [
        [1280, 800, true],
        [390, 844, false],
        [390, 844, true],
    ]) {
        await media({ dark });
        await viewport(width, height);
        // A fresh session: the last confirmation holds for ten minutes, so sign in again to be asked.
        await clearSession();
        await signInAs(admin, { code: true });
        await go('/studio/settings/site');
        await until(`${ui('settings-form')}?.dataset.group === 'site'`, 8000);
        await js(`(() => { const i = document.querySelector('[data-ui="settings-form"] [data-path="name"] input'); i.focus(); i.select(); })()`);
        await typeText(`Shot ${tag}`);
        await js(`document.querySelector('[data-ui="settings-save"]').focus()`);
        await key('Enter');
        await until(`${ui('prompt')}`, 6000);
        await shot(`confirm-${width}-${dark ? 'dark' : 'light'}`);
        await key('Escape');
        await clearSession();
        await go('/sign-in');
        await shot(`sign-in-${width}-${dark ? 'dark' : 'light'}`);
    }
    await viewport(1280, 800);
    await media();
}

// ---------- Stage 5.1: one realtime socket for a browser's tabs (scripts/e2e-sync.mjs) ----------
if (group('sync')) await syncScenarios();

// ---------- Stage 5.2: opening offline from the store, and its wipe (scripts/e2e-offline.mjs) ----------
if (group('offline')) await offlineScenarios();

// ---------- Stage 5.3: the outbox (scripts/e2e-outbox.mjs) ----------
if (group('outbox')) await outboxScenarios();

// ---------- Stage 5.4: pages from the store (scripts/e2e-store.mjs) ----------
if (group('store')) await storeScenarios();

// ---------- Payments' pages, for members and in Studio (scripts/e2e-payments.mjs) ----------
if (group('payments')) await paymentScenarios();

// ---------- Stage 4k: settings (scripts/e2e-settings.mjs), last: they end sessions ----------
if (group('settings')) {
    if (IDP_PORT && !people.ana) {
        const ana = { sub: `ana-${tag}`, email: `web-e2e-ana-${tag}@example.test`, email_verified: true, name: 'Ana Provider' };
        const anaAccount = { token: (await providerSession(ana)).session.token, person: ana };
        await twoFactor(anaAccount);
        people.ana = { person: ana, account: anaAccount };
        const bare = { sub: `bare-${tag}` };
        const bareEmail = `web-e2e-bare-${tag}@example.test`;
        const step = await providerSession(bare);
        await api('POST', '/auth/external/complete', { token: step.token, display_name: 'Bea Bare', handle: `bea${tag}`, email: bareEmail });
        people.bare = { person: bare, email: bareEmail };
    }
    await settingsScenarios();
}

await finish();

// ---------- Nothing refused, nothing thrown ----------
async function finish() {
    const missed = Object.keys(GROUPS).filter((g) => !opened.has(g));
    if (missed.length) throw new Error(`Never opened: ${missed.join(', ')}`);
    check('page', 'no CSP refusals on any page', refusals.length === 0, refusals.slice(0, 5));
    check('page', 'no uncaught errors in any page', errors.length === 0, errors.slice(0, 5));
    const failed = results.filter((r) => !r.pass);
    console.log(`\n${results.length - failed.length} of ${results.length} checks passed`);
    if (JSON_OUT) writeFileSync(JSON_OUT, JSON.stringify({ base: BASE, chrome: version.Browser, results }, null, 2) + '\n');
    ws.close();
    await stopChrome();
    process.exit(failed.length ? 1 : 0);
}
