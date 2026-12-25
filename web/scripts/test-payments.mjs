// Payments' pages (docs/payments.md, "The pages"), in Node (type stripping):
// which address is which, and that una-rs's gate has them; a role's prices in
// order; what an order's page says it has come to, for each state a buyer can
// come back to; when cancelling ends a subscription at once; and that only an
// http(s) address of the provider's is gone to. Also: every word the pages may
// ask the catalog for is there, in English and Russian.
//
//   node scripts/test-payments.mjs

import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { answers } from '../src/app/gate.ts';
import { formatMessage } from '../src/app/message.ts';
import { ASK_AGAIN_MS, buyAgain, byRole, chargedNothing, endsNow, orderState, orderText, safeCheckout, startsLater, statusWord } from '../src/payments/model.ts';
import { orderPath, paymentsAt, ROLES_PATH } from '../src/payments/routes.ts';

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
const NOW = Date.parse('2026-12-01T12:00:00Z');
const at = (days) => new Date(NOW + days * 86_400_000).toISOString();

test('the roles on sale, an order, and nothing else', () => {
    assert.deepEqual(paymentsAt('/payments/roles'), { kind: 'roles' });
    assert.deepEqual(paymentsAt('/payments/roles/'), { kind: 'roles' });
    assert.deepEqual(paymentsAt('/payments/orders/12'), { kind: 'order', id: '12', cancelled: false });
    assert.deepEqual(paymentsAt('/payments/orders/12', '?cancelled=1'), { kind: 'order', id: '12', cancelled: true });
    assert.equal(paymentsAt('/payments/orders/12', '?cancelled=yes').cancelled, false);
    for (const p of ['/payments', '/payments/orders', '/payments/orders/x', '/payments/orders/1/2', '/payments/orders/12345678901234567890', '/roles', '/settings/payments']) assert.equal(paymentsAt(p), null, p);
    assert.deepEqual(paymentsAt(orderPath('7')), { kind: 'order', id: '7', cancelled: false });
});

test("una-rs's gate answers them (crates/una-web/src/lib.rs)", () => {
    const rs = read('../../crates/una-web/src/lib.rs');
    const list = [...rs.slice(rs.indexOf('pub const MEMBER_ROUTES')).split('];')[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    for (const p of [ROLES_PATH, orderPath('7'), '/settings/payments']) assert.ok(answers(list, p), p);
});

const offer = (id, role, period, amount = 999) => ({ id, role, role_title: role, role_description: '', amount, currency: 'EUR', period, recurring: false, trial_days: 0, immediate: false });
test("offers by role, in una-rs's order; prices from the shortest term to for good", () => {
    const roles = byRole([
        offer('1', 'gold', null),
        offer('2', 'gold', { unit: 'year', count: 1 }),
        offer('3', 'silver', { unit: 'month', count: 1 }),
        offer('4', 'gold', { unit: 'month', count: 1 }, 500),
        offer('5', 'gold', { unit: 'day', count: 14 }),
        offer('6', 'gold', { unit: 'month', count: 1 }, 400),
        offer('7', 'gold', null, 100),
    ]);
    assert.deepEqual(roles.map((r) => r.role), ['gold', 'silver']);
    assert.deepEqual(roles[0].offers.map((o) => o.id), ['5', '6', '4', '2', '7', '1']);
});

const order = (more = {}) => ({ id: '1', status: 'paid', amount: 999, refunded_amount: 0, recurring: false, trial_days: 0, starts_at: null, ...more });
const term = (more = {}) => ({ role: 'gold', starts_at: at(-1), ends_at: at(29), waits: false, ended_at: null, ...more });
const idle = { now: false, cancelled: false };
const state = (o, gave = {}, asking = idle) => orderState(order(o), { term: null, sub: null, ...gave }, asking, NOW);
test('what an order has come to', () => {
    assert.equal(state({ status: 'pending' }, {}, { now: true, cancelled: true }), 'checking', 'asked first, whatever the address says');
    assert.equal(state({ status: 'pending' }, {}, { now: false, cancelled: true }), 'left');
    assert.equal(state({ status: 'pending' }), 'pending');
    assert.equal(state({ status: 'expired' }), 'expired');
    assert.equal(state({ status: 'failed' }), 'failed');
    assert.equal(state({}, { term: term() }), 'paid');
    assert.equal(state({}, { term: term() }, { now: false, cancelled: true }), 'paid', 'paid in another tab, then left this one');
    assert.equal(state({}, { term: term({ ends_at: null }) }), 'paid', 'for good');
    assert.equal(state({}, { term: term({ waits: true, starts_at: at(20), ends_at: at(50) }) }), 'waits');
    assert.equal(state({ recurring: true, starts_at: at(20) }), 'later');
    assert.equal(state({ recurring: true, starts_at: at(20) }, { sub: { status: 'trialing' } }), 'later');
    assert.equal(state({ recurring: true, starts_at: at(20) }, { sub: { status: 'trialing', cancel_at_period_end: true } }), 'stopped', 'another role was bought, and it never starts');
    assert.equal(state({ recurring: true, starts_at: at(-2) }, { sub: { status: 'active' } }), 'paid', 'it started, and a renewal gave the role');
    assert.equal(state({}), 'undelivered', 'paid, and nothing given');
    assert.equal(state({}, { term: term({ ended_at: at(-2) }) }), 'ended', 'replaced');
    assert.equal(state({}, { term: term({ ends_at: at(-2) }) }), 'ended', 'run out');
    assert.equal(state({ recurring: true }, { term: term({ ends_at: at(-1) }), sub: { status: 'active' } }), 'paid', 'renewed since');
    assert.equal(state({ recurring: true }, { term: term(), sub: { status: 'ended' } }), 'ended');
    // What a failed charge's mail opens: never "is yours, the next charge is …".
    assert.equal(state({ recurring: true }, { term: term(), sub: { status: 'past_due' } }), 'past_due');
    assert.equal(state({ recurring: true, starts_at: at(-1) }, { sub: { status: 'past_due' } }), 'past_due', 'its first charge failed');
    // Its receipt says that nothing was given.
    assert.equal(state({ recurring: true }, { sub: { status: 'ended' } }), 'undelivered');
    assert.equal(state({ recurring: true, starts_at: at(20) }, { sub: { status: 'ended' } }), 'ended', 'cancelled before it started');
    assert.equal(state({ refunded_amount: 999 }, { term: term({ ended_at: at(0) }) }), 'refunded');
    assert.equal(state({ refunded_amount: 100 }, { term: term() }), 'paid', 'a part given back leaves the role');
});
test('an order that gave nothing says why', () => {
    const says = (o) => [state(o), orderText(order(o), state(o))];
    assert.deepEqual(says({ status: 'failed', failure: 'checkout_not_opened' }), ['failed', 'web.payments.order.failed.checkout_not_opened']);
    assert.deepEqual(says({ status: 'failed', failure: 'payment_failed' }), ['failed', 'web.payments.order.failed.payment_failed']);
    assert.deepEqual(says({ status: 'failed', failure: 'paid_mismatch' }), ['failed', 'web.payments.order.failed.paid_mismatch']);
    assert.deepEqual(says({ status: 'failed', failure: 'paid_mismatch', refunded_amount: 500 }), ['failed', 'web.payments.order.refunded.text'], 'given back since, whatever was charged');
    // Not paid when it was read, and a slow payment may still come: nobody is told that nothing was charged.
    for (const failure of ['mismatch', null, undefined, 'later_code']) assert.deepEqual(says({ status: 'failed', failure }), ['failed', 'web.payments.order.failed.text'], String(failure));
    assert.deepEqual(says({ failure: 'undelivered' }), ['undelivered', 'web.payments.order.undelivered.text']);
    assert.deepEqual(says({ failure: 'duplicate_subscription', recurring: true }), ['undelivered', 'web.payments.order.undelivered.duplicate_subscription']);
    // A second subscription that was to start later was stopped: it never starts, and was never charged.
    const later = { recurring: true, starts_at: at(20) };
    assert.deepEqual(says({ ...later, failure: 'duplicate_subscription' }), ['refused', 'web.payments.order.refused.duplicate_subscription']);
    assert.deepEqual(says({ ...later, failure: 'undelivered' }), ['refused', 'web.payments.order.refused.text']);
    assert.deepEqual(says({ recurring: true, trial_days: 14, failure: 'undelivered' }), ['refused', 'web.payments.order.refused.text']);
    assert.deepEqual(says({ failure: 'undelivered', refunded_amount: 999 }), ['refunded', 'web.payments.order.refunded.text']);
});
test('nobody is asked to buy again what they were just charged for', () => {
    const again = (o) => buyAgain(order(o), state(o));
    assert.ok(again({ status: 'failed', failure: 'checkout_not_opened' }));
    assert.ok(again({ status: 'failed', failure: 'payment_failed' }));
    assert.ok(again({ status: 'expired' }));
    assert.ok(!again({ status: 'failed', failure: 'paid_mismatch' }));
    assert.ok(!again({ status: 'pending' }));
    assert.ok(!again({}));
});
test('an order that charged nothing is no paid one, and has nothing to refund', () => {
    const word = (o) => statusWord(order(o));
    assert.ok(chargedNothing(order({ recurring: true, trial_days: 14 })));
    assert.ok(chargedNothing(order({ recurring: true, starts_at: at(20) })), 'charged first later');
    assert.ok(chargedNothing(order({ recurring: true, starts_at: at(-20) })), 'and its charges since are other orders');
    assert.ok(!chargedNothing(order({ recurring: true })), 'a renewal, or a first charge at once');
    assert.ok(!chargedNothing(order({})));
    assert.equal(word({}), 'paid');
    assert.equal(word({ recurring: true, trial_days: 14 }), 'free');
    assert.equal(word({ recurring: true, trial_days: 14, status: 'pending' }), 'pending');
    assert.equal(word({ refunded_amount: 999 }), 'refunded');
    assert.equal(word({ refunded_amount: 100 }), 'paid');
});
test('a subscription starts later until its first charge', () => {
    assert.ok(startsLater({ starts_at: at(1) }, NOW));
    assert.ok(!startsLater({ starts_at: at(-1) }, NOW));
    assert.ok(!startsLater({ starts_at: null }, NOW));
});
test('a pending order is asked about a few times, further and further apart', () => {
    assert.ok(ASK_AGAIN_MS.length >= 3 && ASK_AGAIN_MS.length <= 8);
    for (let i = 1; i < ASK_AGAIN_MS.length; i++) assert.ok(ASK_AGAIN_MS[i] > ASK_AGAIN_MS[i - 1]);
});

test('cancelling ends at once what nothing has been paid for', () => {
    assert.ok(endsNow({ status: 'trialing', starts_at: null }, NOW));
    assert.ok(endsNow({ status: 'active', starts_at: at(3) }, NOW));
    assert.ok(!endsNow({ status: 'active', starts_at: null }, NOW));
    assert.ok(!endsNow({ status: 'active', starts_at: at(-3) }, NOW));
});

test("only an http(s) address is gone to", () => {
    assert.equal(safeCheckout('https://checkout.stripe.com/c/pay/x#y'), 'https://checkout.stripe.com/c/pay/x#y');
    assert.equal(safeCheckout('http://127.0.0.1:12111/pay'), 'http://127.0.0.1:12111/pay');
    for (const u of ['javascript:alert(1)', 'data:text/html,x', '/payments/roles', '', 'nonsense']) assert.equal(safeCheckout(u), null, u);
});

test('every word the pages ask for is in the catalogs', () => {
    const files = ['payments', 'settings'].flatMap((d) => readdirSync(new URL(`../src/${d}/`, import.meta.url)).filter((f) => d === 'payments' || f === 'payments.tsx').map((f) => read(`../src/${d}/${f}`)));
    const asked = new Set(files.flatMap((s) => [...s.matchAll(/'(web\.payments\.[a-z_.]+[a-z_])'/g)].map((m) => m[1])));
    const units = ['day', 'week', 'month', 'year'];
    for (const u of units) for (const k of ['each', 'for']) asked.add(`web.payments.${k}.${u}`);
    for (const s of ['checking', 'left', 'pending', 'expired', 'failed', 'paid', 'waits', 'later', 'stopped', 'past_due', 'ended', 'undelivered', 'refused', 'refunded']) {
        asked.add(`web.payments.order.${s}`);
        if (s !== 'paid') asked.add(`web.payments.order.${s}.text`);
    }
    for (const b of ['starts_now', 'starts_now.recurring', 'added', 'waits', 'waits.recurring', 'replaces', 'stops', 'held', 'subscribed']) asked.add(`web.payments.buying.${b}`);
    for (const s of ['pending', 'paid', 'expired', 'failed', 'refunded', 'free']) asked.add(`web.payments.status.${s}`);
    for (const s of ['trialing', 'waiting', 'active', 'past_due', 'ending', 'ended']) asked.add(`web.payments.sub.status.${s}`);
    assert.ok(asked.size > 60, String(asked.size));
    for (const l of ['en', 'ru']) {
        const words = JSON.parse(read(`../../crates/una-web/i18n/${l}.json`));
        for (const k of asked) assert.ok(words[k], `${l}: ${k}`);
        for (const k of Object.keys(words).filter((x) => x.startsWith('web.payments.'))) assert.ok(asked.has(k) || k === 'web.payments.roles.keywords', `${l}: ${k} is asked for nowhere`);
    }
});

test('free days are worded as they are said, in Russian too', () => {
    const said = (l, count) => formatMessage(JSON.parse(read(`../../crates/una-web/i18n/${l}.json`))['web.payments.trial'], { count }, l);
    assert.deepEqual([1, 21].map((n) => said('en', n)), ['The first day is free.', 'The first 21 days are free.']);
    assert.deepEqual([1, 3, 14, 21].map((n) => said('ru', n)), ['Первый день бесплатно.', 'Первые 3 дня бесплатно.', 'Первые 14 дней бесплатно.', 'Первые 21 день бесплатно.']);
});

test('every reason una-rs gives an order for staff is worded', () => {
    const rs = ['orders', 'subscriptions', 'jobs'].map((f) => read(`../../modules/payments/src/${f}.rs`)).join('\n');
    const codes = new Set([...rs.matchAll(/(?:why: "|failure = ')([a-z_]+)["']/g)].map((m) => m[1]));
    assert.ok(codes.has('mismatch') && codes.size >= 6, [...codes].join());
    // The buyer is told each too: `Order.failure` leaves out one it doesn't list.
    const { enum: told } = JSON.parse(read('../../openapi.json')).components.schemas.OrderFailure;
    assert.deepEqual([...codes].sort(), [...told].sort());
    for (const l of ['en', 'ru']) {
        const words = JSON.parse(read(`../../crates/una-web/i18n/${l}.json`));
        for (const c of codes) assert.ok(words[`web.studio.payments.failure.${c}`], `${l}: ${c}`);
        // The two whose pill says more than that the order wasn't completed (studio/payments.tsx).
        for (const c of ['checkout_not_opened', 'payment_failed']) assert.ok(codes.has(c) && words[`web.studio.payments.status.${c}`], `${l}: ${c}`);
    }
});

if (!process.exitCode) console.log(`payments: ${passed} passed`);
