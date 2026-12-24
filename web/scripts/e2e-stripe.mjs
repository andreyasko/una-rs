// A stand-in for Stripe, for the payments scenario (scripts/e2e-payments.mjs): the few calls una-rs makes, spoken as
// modules/payments/tests/payments.rs's fake speaks them, and a checkout page of its own where a "buyer" pays, leaves,
// or comes back before the payment is settled. It keeps everything in memory, listens on this machine alone, and takes
// only the test key scripts/e2e-server.sh gives una-rs, which sends its key nowhere but to Stripe or a loopback
// address with a test key (docs/payments.md, "Configuration").

import { createHmac } from 'node:crypto';
import { createServer } from 'node:http';

export const STAND_IN_KEY = 'sk_test_stand_in';
const WEBHOOK_SECRET = 'whsec_stand_in';
const DAY = 86_400;
const now = () => Math.floor(Date.now() / 1000);

/** Listens on `port`; answers the fake, whose `lost` and `down` say how refunds are answered and what it holds. */
export async function standInStripe(port) {
    const base = `http://127.0.0.1:${port}`;
    const fake = { base, sessions: new Map(), subscriptions: new Map(), invoices: new Map(), refunds: new Map(), keys: new Map(), /** Make refunds, then answer 503, as if the answer was lost, and don't say which were made. */ lost: false, /** Answer every call 503, as if it couldn't be reached. */ down: false, pay, renew, tell, close: () => server.close() };
    const missing = [404, { error: { type: 'invalid_request_error', code: 'resource_missing' } }];
    const unit = { day: 1, week: 7, month: 30, year: 365 };
    const list = (data) => [200, { object: 'list', data }];

    function open(form, key) {
        const again = fake.keys.get(key);
        if (again) return again;
        const id = `cs_test_${fake.sessions.size + 1}`;
        const session = {
            id,
            object: 'checkout.session',
            status: 'open',
            payment_status: 'unpaid',
            amount_total: Number(form['line_items[0][price_data][unit_amount]']),
            currency: form['line_items[0][price_data][currency]'],
            client_reference_id: form.client_reference_id,
            payment_intent: null,
            livemode: false,
            url: `${base}/pay/${id}`,
            mode: form.mode,
            subscription: null,
            invoice: null,
            form,
        };
        fake.sessions.set(id, session);
        fake.keys.set(key, session);
        return session;
    }
    let told = 0;
    /** Tells una-rs at `site` of `object`, as Stripe's signed webhook does. */
    async function tell(site, type, object) {
        const body = JSON.stringify({ id: `evt_test_${++told}`, object: 'event', type, livemode: false, data: { object } });
        const at = now();
        const signature = createHmac('sha256', WEBHOOK_SECRET).update(`${at}.${body}`).digest('hex');
        const answer = await fetch(`${site}/api/v1/payments/stripe/webhook`, { method: 'POST', headers: { 'content-type': 'application/json', 'stripe-signature': `t=${at},v1=${signature}` }, body });
        if (!answer.ok) throw new Error(`the webhook answered ${answer.status}: ${await answer.text()}`);
    }
    /** The buyer pays: a payment, or a subscription with its first invoice (nothing charged in a trial or before a deferred start). */
    function pay(id) {
        const s = fake.sessions.get(id);
        if (s.status !== 'open') return;
        const { form } = s;
        s.status = 'complete';
        if (s.mode === 'payment') return void Object.assign(s, { payment_status: 'paid', payment_intent: `pi_${id}` });
        const period = unit[form['line_items[0][price_data][recurring][interval]']] * Number(form['line_items[0][price_data][recurring][interval_count]']) * DAY;
        const free = form['subscription_data[trial_period_days]'] ? now() + Number(form['subscription_data[trial_period_days]']) * DAY : Number(form['subscription_data[trial_end]'] ?? 0) || null;
        const sub = `sub_test_${fake.subscriptions.size + 1}`;
        const invoice = `in_test_${fake.invoices.size + 1}`;
        const metadata = { una_order: s.client_reference_id };
        fake.invoices.set(invoice, {
            id: invoice,
            object: 'invoice',
            status: 'paid',
            amount_paid: free ? 0 : s.amount_total,
            currency: s.currency,
            billing_reason: 'subscription_create',
            livemode: false,
            parent: { type: 'subscription_details', subscription_details: { subscription: sub, metadata } },
            payment_intent: free ? null : `pi_${invoice}`,
        });
        fake.subscriptions.set(sub, {
            id: sub,
            object: 'subscription',
            status: free ? 'trialing' : 'active',
            cancel_at_period_end: false,
            livemode: false,
            trial_end: free,
            latest_invoice: invoice,
            items: { data: [{ current_period_end: free ?? now() + period }] },
            metadata,
        });
        Object.assign(s, { payment_status: free ? 'no_payment_required' : 'paid', subscription: sub, invoice, ...(free ? { amount_total: 0 } : {}) });
    }
    /** A subscription's next period begins and is charged, told of to una-rs at `site`; one whose charge fails moves on to the period too, unpaid. */
    async function renew(site, id, { failed = false } = {}) {
        const s = fake.subscriptions.get(id);
        const { form } = [...fake.sessions.values()].find((x) => x.subscription === id);
        const [item] = s.items.data;
        item.current_period_end = Math.max(item.current_period_end, now()) + unit[form['line_items[0][price_data][recurring][interval]']] * Number(form['line_items[0][price_data][recurring][interval_count]']) * DAY;
        const first = fake.invoices.get(s.latest_invoice);
        const invoice = `in_test_${fake.invoices.size + 1}`;
        fake.invoices.set(invoice, { ...first, id: invoice, status: failed ? 'open' : 'paid', amount_paid: failed ? 0 : Number(form['line_items[0][price_data][unit_amount]']), billing_reason: 'subscription_cycle', payment_intent: failed ? null : `pi_${invoice}` });
        Object.assign(s, { status: failed ? 'past_due' : 'active', trial_end: null, latest_invoice: invoice });
        await tell(site, failed ? 'invoice.payment_failed' : 'invoice.paid', fake.invoices.get(invoice));
    }
    function refund(form, key) {
        let made = fake.keys.get(key);
        if (!made) {
            const metadata = Object.fromEntries(Object.entries(form).flatMap(([k, v]) => (/^metadata\[(.+)\]$/.test(k) ? [[k.slice(9, -1), v]] : [])));
            const currency = [...fake.sessions.values(), ...fake.invoices.values()].find((x) => x.payment_intent === form.payment_intent)?.currency;
            made = { id: `re_test_${fake.refunds.size + 1}`, object: 'refund', status: 'succeeded', currency, amount: Number(form.amount), payment_intent: form.payment_intent, reason: form.reason ?? null, metadata };
            fake.refunds.set(made.id, made);
            fake.keys.set(key, made);
        }
        return fake.lost ? [503, { error: { type: 'api_error' } }] : [200, made];
    }
    function answer(method, path, query, form, key) {
        const [, , kind, sub, last] = path.split('/');
        if (kind === 'checkout' && sub === 'sessions') {
            if (method === 'POST') return [200, open(form, key)];
            return fake.sessions.has(last) ? [200, fake.sessions.get(last)] : missing;
        }
        if (kind === 'subscriptions') {
            const s = fake.subscriptions.get(sub);
            if (!s) return missing;
            if (method === 'DELETE') Object.assign(s, { status: 'canceled', ended_at: now() });
            if (method === 'POST' && 'cancel_at_period_end' in form) s.cancel_at_period_end = form.cancel_at_period_end === 'true';
            return [200, s];
        }
        if (kind === 'invoices') return fake.invoices.has(sub) ? [200, fake.invoices.get(sub)] : missing;
        if (kind === 'refunds') {
            if (method === 'POST') return refund(form, key);
            if (sub) return fake.refunds.has(sub) ? [200, fake.refunds.get(sub)] : missing;
            if (fake.lost) return [503, { error: { type: 'api_error' } }];
            return list([...fake.refunds.values()].filter((r) => r.payment_intent === query.get('payment_intent')));
        }
        if (kind === 'payment_intents') {
            const s = [...fake.sessions.values()].find((x) => x.payment_intent === sub);
            return s ? [200, { id: sub, object: 'payment_intent', metadata: { una_order: s.client_reference_id } }] : missing;
        }
        if (kind === 'invoice_payments') {
            const [invoice, intent] = [query.get('invoice'), query.get('payment[payment_intent]')];
            const paid = [...fake.invoices.values()].filter((i) => i.payment_intent && (!invoice || i.id === invoice) && (!intent || i.payment_intent === intent));
            return list(paid.map((i) => ({ object: 'invoice_payment', invoice: i.id, status: 'paid', payment: { type: 'payment_intent', payment_intent: i.payment_intent } })));
        }
        return missing;
    }

    const server = createServer(async (req, res) => {
        const url = new URL(req.url, base);
        const page = /^\/pay\/(cs_test_\d+)(?:\/(paid|left|later))?$/.exec(url.pathname);
        if (page) {
            // The provider's own page: three ways off it, by links.
            const s = fake.sessions.get(page[1]);
            if (!s) return void res.writeHead(404).end();
            if (!page[2]) {
                res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
                return void res.end(`<!doctype html><title>Stand-in checkout</title><html data-ready><h1>Stand-in checkout</h1><p id="total">${s.amount_total} ${s.currency}</p>${['paid', 'left', 'later'].map((w) => `<p><a id="${w}" href="/pay/${s.id}/${w}">${w}</a></p>`).join('')}`);
            }
            if (page[2] === 'paid') pay(s.id);
            return void res.writeHead(303, { location: page[2] === 'left' ? s.form.cancel_url : s.form.success_url }).end();
        }
        let body = '';
        for await (const chunk of req) body += chunk;
        if (fake.down) return void res.writeHead(503, { 'content-type': 'application/json' }).end('{"error":{"type":"api_error"}}');
        const [status, json] = req.headers.authorization === `Bearer ${STAND_IN_KEY}` ? answer(req.method, url.pathname, url.searchParams, Object.fromEntries(new URLSearchParams(body)), req.headers['idempotency-key']) : [401, { error: { type: 'invalid_request_error' } }];
        res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(json));
    });
    await new Promise((resolve, reject) => server.once('error', reject).listen(port, '127.0.0.1', resolve));
    server.unref();
    return fake;
}
