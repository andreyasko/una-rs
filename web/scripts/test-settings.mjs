// Settings (docs/web-member-settings.md, stage 4k): which address is which and
// whose each section is; the checkup's rules for each case in its table; what
// the confirm dialog offers each kind of account; the providers' rows (Remove's
// state, the vouch warning only where it applies, a provider no longer offered);
// a session's device; the recovery codes' file; the QR code. Also holds the
// client to the server (the gate's default list, the catalog in English and
// Russian) and reads the sources for the plan's rules: no blocks/ import, writes
// only through app/send.ts, nothing asked on a timer, the member's page carrying
// only the addresses and lazy imports, and the entry no route of settings'.
//
//   node scripts/test-settings.mjs

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { answers } from '../src/app/gate.ts';
import { checkup, confirmOffer, deviceOf, grouped, lastWayOut, minutesLeft, parseConfirmMessage, passwordRow, providerRows, recoveryFile, sessionOrder, studioRole } from '../src/settings/model.ts';
import { qrMatrix, qrPath } from '../src/settings/qr.ts';
import { known, OLD_ADDRESSES, SECTIONS, settingsAt } from '../src/settings/routes.ts';

let passed = 0;
function test(name, run) {
    try {
        run();
        passed++;
    } catch (e) {
        console.error(`FAIL  ${name}\n${e.stack ?? e}`);
        process.exitCode = 1;
    }
}
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

// ---------- Addresses ----------
test('/settings is the list, each section its address, /confirm the mailed link’s page', () => {
    assert.deepEqual(settingsAt('/settings'), { kind: 'index' });
    assert.deepEqual(settingsAt('/settings/'), { kind: 'index' });
    assert.deepEqual(settingsAt('/settings/account'), { kind: 'section', id: 'account', moved: false });
    assert.deepEqual(settingsAt('/settings/security/'), { kind: 'section', id: 'security', moved: false });
    assert.deepEqual(settingsAt('/settings/notifications'), { kind: 'section', id: 'notifications', moved: false });
    assert.deepEqual(settingsAt('/confirm', '?token=abc'), { kind: 'confirm', token: 'abc' });
    assert.deepEqual(settingsAt('/confirm'), { kind: 'confirm', token: '' });
    assert.equal(settingsAt('/confirm', `?token=${'x'.repeat(900)}`).token.length, 512, 'a token is cut to what una-rs makes');
    for (const path of ['/settingsx', '/settings/privacy', '/settings/data', '/settings/blocked', '/settings/profiles', '/confirm/x', '/confirmed', '/', '/messages']) assert.equal(settingsAt(path), null, path);
});
test("NEO's addresses are the section their job went to, and take its address", () => {
    assert.deepEqual(settingsAt('/settings/password'), { kind: 'section', id: 'security', moved: true });
    assert.deepEqual(settingsAt('/settings/sessions/'), { kind: 'section', id: 'security', moved: true });
    // Your data is 4l's: NEO's deletion page stays NEO's until then.
    assert.equal(settingsAt('/settings/delete'), null);
    // The server's map is the same (crates/una-web/src/settings.rs).
    const rs = read('../../crates/una-web/src/settings.rs');
    for (const [from, to] of Object.entries(OLD_ADDRESSES)) assert.ok(rs.includes(`"${from}"`) && rs.includes(`Some("${to}")`), from);
});
test('the sections in their groups: the account’s, then the acting profile’s', () => {
    assert.deepEqual(
        SECTIONS.map((s) => [s.id, s.group]),
        [
            ['account', 'account'],
            ['security', 'account'],
            ['notifications', 'profile'],
        ],
    );
    for (const s of SECTIONS) assert.equal(s.path, `/settings/${s.id}`);
});
test('the site’s settings menu: what is under /settings is the app’s, a module’s page elsewhere is listed', () => {
    for (const p of ['/settings', '/settings/password', '/settings/delete', '/settings/notifications?x=1', '/settings/whatever']) assert.ok(known(p), p);
    for (const p of ['/payments/settings', '/settingsx', '/']) assert.ok(!known(p), p);
});
test("the gate's default list has 4k's addresses and leaves out 4l's (crates/una-web/src/lib.rs)", () => {
    const rs = read('../../crates/una-web/src/lib.rs');
    const list = [...rs.slice(rs.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    for (const p of ['/settings', '/settings/account', '/settings/security', '/settings/notifications', '/confirm']) assert.ok(answers(list, p), p);
    for (const p of ['/settings/privacy', '/settings/blocked', '/settings/profiles', '/settings/profiles/new', '/settings/data', '/settings/password']) assert.ok(!answers(list, p), p);
    // Every built section is answered by default.
    for (const s of SECTIONS) assert.ok(answers(list, s.path), s.path);
    const toml = read('../../una.example.toml');
    for (const p of ['"/settings"', '"/settings/account"', '"/settings/security"', '"/confirm"']) assert.ok(toml.includes(p), p);
});

// ---------- The checkup ----------
const account = (more = {}) => ({ email: 'ana@site.test', email_verified: true, two_factor: false, has_password: true, recovery_codes_left: null, ...more });
const me = (a = {}, permissions = []) => ({ account: account(a), permissions });
const link = (more = {}) => ({ provider: 'g', name: 'Google', offered: true, email: 'ana@gmail.com', email_verified: true, vouches: true, can_remove: true, created_at: '2026-11-01T00:00:00Z', last_used_at: '2026-11-20T00:00:00Z', ...more });
const ways = (password = true, providers = [{ id: 'g', name: 'Google' }, { id: 'm', name: 'Microsoft' }]) => ({ password, providers });
const kinds = (list) => list.map((a) => a.kind);
test('nothing to say for an account with a confirmed address and a password', () => {
    assert.deepEqual(checkup(me(), [], ways()), []);
    assert.deepEqual(checkup(me(), null, null), [], 'and nothing while the links come');
});
test('an unconfirmed address: Resend, said before the links have come', () => {
    assert.deepEqual(checkup(me({ email_verified: false }), null, null), [{ kind: 'email', email: 'ana@site.test' }]);
});
test("Studio's roles need two-factor: said while it is off", () => {
    assert.ok(studioRole(me({}, ['studio.content'])));
    assert.ok(!studioRole(me({}, ['admin.assign_roles', 'social.moderate'])));
    assert.deepEqual(kinds(checkup(me({}, ['studio.structure']), [], ways())), ['studio_two_factor']);
    assert.deepEqual(checkup(me({ two_factor: true }, ['studio.structure']), [], ways()), []);
});
test('a link that doesn’t vouch counts once two-factor is on, never a provider no longer offered', () => {
    const l = [link({ vouches: false })];
    assert.deepEqual(checkup(me(), l, ways()), [], 'without two-factor it costs nothing');
    assert.deepEqual(checkup(me({ two_factor: true }), l, ways()), [{ kind: 'vouch', provider: 'g', name: 'Google' }]);
    assert.deepEqual(kinds(checkup(me({ two_factor: true }), [link({ vouches: false, offered: false })], ways(true, []))), ['gone']);
});
test('one way in: a link alone, with what would add another', () => {
    assert.deepEqual(checkup(me({ has_password: false }), [link()], ways()), [{ kind: 'one_way', password: true, another: true }]);
    assert.deepEqual(checkup(me({ has_password: false }), [link()], ways(false, [{ id: 'g', name: 'Google' }])), [{ kind: 'one_way', password: false, another: false }], 'passwords off, no other provider');
    assert.deepEqual(checkup(me({ has_password: false }), [link(), link({ provider: 'm', name: 'Microsoft' })], ways()), [], 'two links');
    assert.deepEqual(checkup(me(), [link()], ways()), [], 'a password and a link');
    // Where passwords are off a password is no way in.
    assert.deepEqual(kinds(checkup(me(), [link()], ways(false))), ['one_way']);
    assert.deepEqual(checkup(me(), [], ways()), [], 'a password alone is mended by mail');
});
test('a provider the site no longer offers: Remove', () => {
    assert.deepEqual(checkup(me(), [link({ provider: 'old', name: 'Old', offered: false })], ways()), [{ kind: 'gone', provider: 'old', name: 'Old' }]);
});
test('the checkup in its order: the address, Studio, vouching, one way in, gone', () => {
    const all = checkup(me({ email_verified: false, has_password: false, two_factor: false }, ['studio.content']), [link({ vouches: false }), link({ provider: 'old', name: 'Old', offered: false })], ways());
    assert.deepEqual(kinds(all), ['email', 'studio_two_factor', 'one_way', 'gone']);
});

// ---------- Confirming it's you ----------
test('what the dialog offers each kind of account', () => {
    assert.deepEqual(confirmOffer(account(), []), { password: true, code: false, providers: [], mail: false, none: false }, 'a password');
    assert.deepEqual(confirmOffer(account({ two_factor: true }), [link()]), { password: true, code: true, providers: [{ id: 'g', name: 'Google' }], mail: false, none: false }, 'a password, two-factor, a link: Use Google instead');
    assert.deepEqual(confirmOffer(account({ has_password: false }), [link(), link({ provider: 'old', name: 'Old', offered: false })]), { password: false, code: false, providers: [{ id: 'g', name: 'Google' }], mail: true, none: false }, 'no password, a link offered: Continue with, and the mail');
    assert.deepEqual(confirmOffer(account({ has_password: false, email_verified: false }), [link()]), { password: false, code: false, providers: [{ id: 'g', name: 'Google' }], mail: false, none: false }, 'an unconfirmed address: no mail');
    assert.deepEqual(confirmOffer(account({ has_password: false }), [link({ offered: false })]), { password: false, code: false, providers: [], mail: true, none: false }, 'no provider offered: the mail alone');
    assert.deepEqual(confirmOffer(account({ has_password: false, email_verified: false }), []), { password: false, code: false, providers: [], mail: false, none: true }, 'nothing works: confirm the address first');
    assert.deepEqual(confirmOffer(account({ has_password: false }), null).providers, [], 'before the links come');
});
test('the mailed link’s page tells the waiting tab, and nothing else is taken for it', () => {
    assert.deepEqual(parseConfirmMessage({ type: 'confirmed', until: '2026-11-24T10:10:00Z' }), { type: 'confirmed', until: '2026-11-24T10:10:00Z' });
    for (const v of [null, 'confirmed', { type: 'confirmed' }, { type: 'done', until: 'x' }]) assert.equal(parseConfirmMessage(v), null);
});
test('the whole minutes a confirmation has left, one at least while it is open, ten at most; none once it ended', () => {
    const now = Date.parse('2026-11-24T10:00:00Z');
    assert.equal(minutesLeft('2026-11-24T10:09:01Z', now), 9);
    assert.equal(minutesLeft('2026-11-24T10:10:05Z', now), 10, 'a server clock a little ahead');
    assert.equal(minutesLeft('2026-11-24T10:01:00Z', now), 1);
    assert.equal(minutesLeft('2026-11-24T10:00:20Z', now), 1);
    assert.equal(minutesLeft('2026-11-24T10:00:00Z', now), 0);
    assert.equal(minutesLeft(null, now), 0);
    assert.equal(minutesLeft('nonsense', now), 0);
});

// ---------- Ways to sign in ----------
test('a row per provider offered, in discovery’s order, then links no longer offered', () => {
    const rows = providerRows(ways(), [link({ provider: 'm', name: 'Microsoft' }), link({ provider: 'old', name: 'Old', offered: false })], account());
    assert.deepEqual(
        rows.map((r) => [r.kind, r.provider]),
        [
            ['available', 'g'],
            ['linked', 'm'],
            ['gone', 'old'],
        ],
    );
});
test("Remove's state is the server's; the vouch flag rides on the row whatever two-factor is", () => {
    const [r] = providerRows(ways(true, [{ id: 'g', name: 'Google' }]), [link({ can_remove: false, vouches: false })], account());
    assert.equal(r.canRemove, false);
    assert.equal(r.vouches, false);
    assert.equal(r.email, 'ana@gmail.com');
});
test('Link’s line about which address keeps two-factor safe shows only with two-factor on', () => {
    assert.equal(providerRows(ways(), [], account()).every((r) => r.kind === 'available' && !r.keepSafe), true);
    assert.equal(providerRows(ways(), [], account({ two_factor: true })).every((r) => r.keepSafe), true);
});
test('the last way in names what settles it', () => {
    assert.deepEqual(lastWayOut(ways(), [link()], account({ has_password: false })), { password: true, link: true });
    assert.deepEqual(lastWayOut(ways(false, [{ id: 'g', name: 'Google' }]), [link()], account({ has_password: false })), { password: false, link: false });
});
test('the password row: none where passwords are off, Set without one, Change', () => {
    assert.equal(passwordRow(ways(false), account()), 'off');
    assert.equal(passwordRow(ways(), account({ has_password: false })), 'set');
    assert.equal(passwordRow(ways(), account()), 'change');
});

// ---------- Sessions ----------
test('a session’s browser and system by its user agent', () => {
    const cases = [
        ['Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36', 'Chrome', 'macOS'],
        ['Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0', 'Edge', 'Windows'],
        ['Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1', 'Safari', 'iOS'],
        ['Mozilla/5.0 (Android 15; Mobile; rv:132.0) Gecko/132.0 Firefox/132.0', 'Firefox', 'Android'],
        ['Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0', 'Firefox', 'Linux'],
        ['Mozilla/5.0 (Linux; Android 14; SM-S918B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/26.0 Chrome/122.0.0.0 Mobile Safari/537.36', 'Samsung Internet', 'Android'],
        ['Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36', 'Chrome', 'ChromeOS'],
        ['Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0 Mobile/15E148 Safari/604.1', 'Chrome', 'iOS'],
        ['curl/8.7.1', null, null],
        [null, null, null],
    ];
    for (const [ua, browser, os] of cases) assert.deepEqual(deviceOf(ua), { browser, os }, ua);
});
test('this browser first, then the most recently seen', () => {
    const s = (id, current, seen) => ({ id, current, last_seen_at: seen, created_at: '2026-11-01T00:00:00Z' });
    const order = sessionOrder([s('1', false, '2026-11-20T00:00:00Z'), s('2', false, '2026-11-23T00:00:00Z'), s('3', true, '2026-11-10T00:00:00Z')]).map((x) => x.id);
    assert.deepEqual(order, ['3', '2', '1']);
});

// ---------- Recovery codes and the QR code ----------
test('the recovery codes’ file: what it is, for whom, the codes one a line', () => {
    const file = recoveryFile(['aaaa-1111', 'bbbb-2222'], { title: 'Recovery codes', note: 'Each works once.' }, 'Site', 'ana@site.test', new Date('2026-11-24T12:00:00Z'));
    assert.equal(file, 'Recovery codes\nSite · ana@site.test · 2026-11-24\n\naaaa-1111\nbbbb-2222\n\nEach works once.\n');
    assert.equal(grouped('JBSWY3DPEHPK3PXP'), 'JBSW Y3DP EHPK 3PXP');
    assert.equal(grouped(' JBSW Y3D '), 'JBSW Y3D');
});
const bits = (m) => m.map((r) => r.map((b) => (b ? 1 : 0)).join('')).join('\n');
const sha = (s) => createHash('sha256').update(s).digest('hex');
test('the QR code: its size for the version the text needs, finders in three corners, the timing lines', () => {
    for (const [text, size] of [
        ['A', 21],
        ['x'.repeat(14), 21],
        ['x'.repeat(15), 25],
        ['otpauth://totp/Site:ana%40example.test?secret=JBSWY3DPEHPK3PXP&issuer=Site', 37],
        ['x'.repeat(2331), 177],
    ]) {
        const m = qrMatrix(text);
        assert.equal(m.length, size, `${text.length} bytes`);
        const finder = (x, y) => [0, 1, 2, 3, 4, 5, 6].every((i) => m[y][x + i] && m[y + 6][x + i] && m[y + i][x] && m[y + i][x + 6]) && m[y + 3][x + 3] && !m[y + 1][x + 1];
        assert.ok(finder(0, 0) && finder(size - 7, 0) && finder(0, size - 7), 'finders');
        for (let i = 8; i < size - 8; i++) assert.equal(m[6][i], i % 2 === 0, 'timing');
        assert.ok(m[size - 8][8], 'the dark module');
    }
    assert.throws(() => qrMatrix('x'.repeat(2332)), RangeError);
});
test('the QR code is the one zxing read back on 24 November 2026 (decoded at every version from 1 to 40 then)', () => {
    assert.equal(sha(bits(qrMatrix('otpauth://totp/Site:ana%40example.test?secret=JBSWY3DPEHPK3PXP&issuer=Site'))), '158aa3db3de2836b943cd12e3aa7fe2974b3b390b5ddf542932b7e1990a25c6a');
    assert.equal(sha(bits(qrMatrix('HELLO WORLD'))), '1e387bd8b7a170bfa73b461bab560d96940b4421c42ed9c4d787a62c0a0166fa');
    const path = qrPath([[true, false], [false, true]], 4);
    assert.equal(path, 'M4 4h1v1h-1zM5 5h1v1h-1z');
});

// ---------- The sources ----------
const dir = new URL('../src/settings/', import.meta.url);
const files = readdirSync(dir).filter((f) => /\.tsx?$/.test(f));
const source = (f) => readFileSync(new URL(f, dir), 'utf8');
test('settings imports nothing of blocks/, and writes only through app/send.ts', () => {
    for (const f of files) {
        const s = source(f);
        assert.ok(!/from '\.\.\/blocks\//.test(s), `${f} imports blocks/`);
        assert.ok(!/\bfetch\(/.test(s), `${f} calls fetch itself`);
    }
    for (const f of ['../src/frame/confirm.tsx', '../src/pages/confirm.tsx']) assert.ok(!/\bfetch\(/.test(read(f)), f);
});
test('nothing is asked on a timer: a timer only moves the clock or watches a window', () => {
    for (const f of [...files.map((f) => `../src/settings/${f}`), '../src/frame/confirm.tsx', '../src/pages/confirm.tsx']) {
        const s = read(f);
        for (const m of s.matchAll(/setInterval\(([\s\S]{0,200})/g)) assert.ok(!/\b(get|send|load\w*)\(/.test(m[1].split(/\n\s*\}, \d/)[0]), `${f}: ${m[1].slice(0, 80)}`);
    }
});
test('the pure modules import nothing', () => {
    for (const f of ['routes.ts', 'model.ts', 'qr.ts']) assert.ok(!/^import /m.test(source(f)), f);
});
test("the member's page carries the addresses and lazy imports alone; the entry no route of settings'", () => {
    const page = read('../src/member/page.tsx');
    assert.ok(page.includes("import { settingsAt } from '../settings/routes';"));
    for (const m of page.matchAll(/from '\.\.\/settings\/([^']+)'/g)) assert.equal(m[1], 'routes', 'a static import of settings beside routes.ts');
    assert.ok(page.includes("import('../settings/settings')") && page.includes("import('../pages/confirm')"));
    const main = read('../src/main.tsx');
    assert.ok(!main.includes('/settings') && !main.includes('notification-settings'), 'main.tsx routes settings');
});
test('every word settings shows is in the catalog, in English and Russian, plurals in four forms', () => {
    const en = JSON.parse(read('../../crates/una-web/i18n/en.json'));
    const ru = JSON.parse(read('../../crates/una-web/i18n/ru.json'));
    const all = {};
    for (const crate of readdirSync(new URL('../../crates/', import.meta.url))) {
        try {
            Object.assign(all, JSON.parse(read(`../../crates/${crate}/i18n/en.json`)));
        } catch {}
    }
    const sources = [...files.map((f) => source(f)), read('../src/frame/confirm.tsx'), read('../src/pages/confirm.tsx'), read('../src/pages/external.tsx')].join('\n');
    const keys = new Set([...sources.matchAll(/t\('((?:web|form|problem|page|menu)\.[a-z0-9_.]+)'/g)].map((m) => m[1]));
    for (const s of SECTIONS) keys.add(s.label).add(s.keywords);
    for (const k of keys) {
        assert.ok(k in all, `${k} has no words`);
        if (k.startsWith('web.')) assert.ok(k in ru && ru[k] !== en[k], `${k} has no Russian`);
        if (k in en && /plural/.test(en[k])) for (const form of ['one {', 'few {', 'many {', 'other {']) assert.ok(ru[k].includes(form), `${k}: ${form}`);
    }
});

console.log(`${passed} passed`);
