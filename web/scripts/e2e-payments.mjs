// The browser checks of payments' pages (docs/payments.md, "The pages"), run by scripts/e2e.mjs with its tools (`t`);
// `E2E_ONLY=payments` runs them alone. una-rs talks to a stand-in for Stripe (scripts/e2e-stripe.mjs) on STRIPE_PORT,
// whose checkout page the browser really goes to and comes back from:
//
// - a site that takes payments and sells nothing shows no trace of them, and Studio's prices and orders are only for
//   who may open them (the content editor, Eda, may not);
// - Studio (the owner, Ada): a price typed wrong is refused in words, then added after she confirms who she is; prices in
//   krónur and dinars go out in the right minor units; one switched off and one deleted;
// - a guest is asked to sign in and comes back; Wanda buys a term, leaves, comes back paid; then what the other prices
//   would do changes with it, a second term is added, and a payment that isn't settled is asked about until it is;
//   the receipt says what the order's page and the provider do, and its link opens that page, signed out too;
// - Mira subscribes, cancels, which says until when, and resumes; another member's order isn't hers to see; a charge that
//   fails is told by mail and in the app, and the order the mail opens says so;
// - Studio's orders: by status and by buyer, a part given back, then a refund whose answer is lost shown as not known
//   and finished, which refunds once, and Wanda's page says so;
// - Eda leaves a subscription at its checkout, with the provider silent too; tries a role for free and buys another;
//   meets a price switched off; a renewal of Mira's that fails; and what Studio says of an order that charged nothing;
// - 320 px, right to left, dark and Russian; nothing of it moves the page as it loads.
//
// No account of its own. Sign-ins, at most: Wanda four times and the owner three, Mira and Eda once each; the owner's and
// Eda's with their codes.

import { readFileSync } from 'node:fs';
import { standInStripe } from './e2e-stripe.mjs';

export async function paymentChecks(t) {
    const { send, alone, api, as, go, js, until, key, typeText, clickOn, pick, check, ui, sleep, viewport, media, words, fill, shot, clearSession, nextCode, confirmed, sent, BASE, STRIPE_PORT, admin, member, writer, editor, tag } = t;
    const s = 'payments';
    if (!STRIPE_PORT) {
        console.log('(no STRIPE_PORT: run scripts/e2e-server.sh; the payment checks are left out)');
        return;
    }
    const stripe = await standInStripe(STRIPE_PORT);
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const text = (selector) => js(`${q(selector)}?.textContent.trim().replace(/[\\s\\u00a0\\u202f]+/g, ' ') ?? null`);
    const count = (selector) => js(`document.querySelectorAll(${JSON.stringify(selector)}).length`);
    const has = (selector, ms = 8000) => until(q(selector), ms);
    const into = async (selector, value) => {
        await js(`(() => { const i = ${q(selector)}; i.focus(); i.select?.(); })()`);
        await typeText(value);
    };
    const day = (iso) => new Intl.DateTimeFormat('en', { dateStyle: 'medium' }).format(new Date(iso));
    const sideways = () => js('document.documentElement.scrollWidth - document.documentElement.clientWidth');
    /** The confirm dialog, when the browser's session hasn't confirmed lately. */
    const confirmIfAsked = async (done) => {
        await until(`(${done}) || (${ui('prompt')} && ${q('[role=dialog] input[name=password]')})`, 10000);
        if (!(await js(`!!${q('[role=dialog] input[name=password]')}`))) return false;
        await into('[role=dialog] input[name=password]', admin.password);
        await into('[role=dialog] input[name=code]', await nextCode(admin));
        await key('Enter');
        await until(done, 15000);
        return true;
    };
    /** At the stand-in's own page: which way the buyer goes off it, and the address they come back to. */
    const atCheckout = async (way) => {
        const there = await until(`location.origin === ${JSON.stringify(stripe.base)} && ${q('#' + way)}`, 10000);
        if (!there) throw new Error('the browser did not reach the provider: ' + (await js(`location.href + ' ' + document.body.innerText.slice(0, 400)`)));
        const total = await js(`document.querySelector('#total').textContent`);
        await js(`document.querySelector(${JSON.stringify('#' + way)}).click()`);
        await until(`location.origin === ${JSON.stringify(BASE)} && ${ui('payment-order')}`, 15000);
        return total;
    };
    const state = (want, ms = 15000) => until(`${ui('payment-order')}?.dataset.state === ${JSON.stringify(want)}`, ms);
    const offer = (id) => `[data-ui="payment-offer"][data-offer="${id}"]`;
    /** Opens `path` with every read of payments answered `status`, and says whether `selector` is drawn. */
    const answering = async (status, path, selector) => {
        const restore = alone('Fetch.requestPaused', (p) =>
            void send('Fetch.fulfillRequest', {
                requestId: p.requestId,
                responseCode: status,
                responseHeaders: [{ name: 'content-type', value: 'application/problem+json' }],
                body: Buffer.from(JSON.stringify({ code: status === 404 ? 'not_found' : 'internal' })).toString('base64'),
            }),
        );
        await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/payments/*' }] });
        try {
            await go(path);
            return await has(selector);
        } finally {
            await send('Fetch.disable');
            restore();
        }
    };
    const orderText = () => text('[data-ui="payment-order"] .pay-state p');
    /** The newest mail to `email` about order `id` whose words include `about`, from the server's log: its text and the path of the link in it. */
    const mailed = async (email, id, about) => {
        const file = process.env.E2E_SERVER_LOG;
        const link = `${BASE}/payments/orders/${id}`;
        for (let i = 0; file && i < 100; i++) {
            const lines = readFileSync(file, 'utf8')
                .replace(/\u001b\[[0-9;]*m/g, '')
                .replace(/\\u\{a0\}|\u00a0/g, ' ')
                .split('\n')
                .filter((l) => l.includes('email not sent') && l.includes(email) && l.includes(link) && l.includes(about));
            if (lines.length) return { text: lines.at(-1), path: /https?:\/\/[^\s"\\]+/.exec(lines.at(-1).slice(lines.at(-1).indexOf(' body=')))[0].slice(BASE.length) };
            await sleep(100);
        }
        return null;
    };

    await viewport(1280, 800);
    await media();

    // ---------- Nothing on sale: no trace ----------
    await as(writer);
    await go('/settings');
    await has('[data-ui="settings-section"]');
    await sleep(500);
    const listed = await js(`[...document.querySelectorAll('[data-ui="settings-section"]')].map((a) => a.dataset.section)`);
    await go('/settings/payments');
    const noSection = await has('[data-ui="not-found"]');
    await go('/payments/roles');
    const noRoles = await has('[data-ui="not-found"]');
    check(s, 'with nothing on sale and no orders, settings lists no payments, and their addresses say there is no such page', !listed.includes('payments') && listed.length === 7 && noSection && noRoles, { listed, noSection, noRoles });

    // ---------- Studio: prices ----------
    await as(editor);
    await go('/studio');
    await has('[data-ui="launcher"]');
    const editorAreas = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area)`);
    await go('/studio/payments');
    const closed = await has('[data-ui="area-closed"]');
    const refusedOrders = await api('GET', '/admin/payment-orders', undefined, editor.token).then(() => 'answered', (e) => e.message);
    check(s, 'who may not see orders or prices isn’t shown them: no app, the area closed, and una-rs refuses', !editorAreas.includes('payments') && !editorAreas.includes('roles') && closed && refusedOrders.includes('403'), { editorAreas, closed, refusedOrders });

    // The roles sold: two of this run's own, which hold what a member's does and nothing sensitive.
    const patron = `e2e_patron_${tag}`;
    const maker = `e2e_maker_${tag}`;
    await confirmed(admin);
    await api('POST', '/admin/roles', { key: patron, title: 'Patron', description: 'Longer posts, and a badge.', copy_from: 'member' }, admin.token);
    await api('POST', '/admin/roles', { key: maker, title: 'Maker', copy_from: 'member' }, admin.token);
    await as(admin);
    await go('/studio/roles');
    const PRICES = `[...document.querySelectorAll('[role=tab]')].find((x) => x.textContent.trim() === ${JSON.stringify(words['web.studio.prices.tab'])})`;
    await until(PRICES, 8000);
    await js(`${PRICES}.click()`);
    await has('[data-ui="prices-none"]');
    await clickOn('[data-ui="price-new"]');
    await has('[data-ui="price-form"]');
    const FORM = '[data-ui="price-form"]';
    await pick(`${FORM} [data-ui="price-role"]`, patron);
    await into(`${FORM} input[name=amount]`, '1,000');
    await key('Enter');
    await has(`${FORM} .field-error`);
    const ambiguous = await text(`${FORM} .field-error`);
    const nothingSent = !sent.some((r) => r.method === 'POST' && r.url.endsWith('/admin/role-prices'));
    await into(`${FORM} input[name=amount]`, '9,99');
    await until(`${ui('price-preview')}?.textContent.includes('9.99')`, 3000);
    const before = await text('[data-ui="price-preview"]');
    await clickOn(`${FORM} [data-ui="price-recurring"]`);
    await until(`${ui('price-preview')}?.textContent !== ${JSON.stringify(before)}`, 3000);
    const preview = await text('[data-ui="price-preview"]');
    check(s, 'a new price: 1,000 is refused as either a thousand or one, 9,99 is read back as members will see it', ambiguous === words['web.studio.settings.ambiguous_number'] && nothingSent && before.includes('€9.99 for 1 month') && preview.includes('€9.99 a month'), { ambiguous, nothingSent, before, preview });
    await shot('studio-price-new-1280-light');
    await js(`${q(`${FORM} button[type=submit]`)}.focus()`);
    await key('Enter');
    const askedWho = await confirmIfAsked(`!${q(FORM)} && ${q('[data-price]')}`);
    const priceList = async () => api('GET', '/admin/role-prices', undefined, admin.token);
    const monthly = (await priceList())[0];
    check(s, 'adding it asks who she is first, and it goes out in cents, renewing each month', askedWho && monthly?.amount === 999 && monthly.currency === 'EUR' && monthly.recurring && monthly.period.count === 1 && monthly.period.unit === 'month' && monthly.role === patron, { askedWho, monthly });

    // Two more in other currencies, from the form again.
    const add = async (role, amount, currency, unit) => {
        await until(`!document.querySelector('[role=dialog], .ui-backdrop')`, 5000);
        await clickOn('[data-ui="price-new"]');
        await has(FORM);
        await pick(`${FORM} [data-ui="price-role"]`, role);
        await into(`${FORM} input[name=amount]`, amount);
        await into(`${FORM} input[name=currency]`, currency);
        await pick(`${FORM} [data-ui="price-unit"]`, unit);
        await js(`${q(`${FORM} button[type=submit]`)}.focus()`);
        await key('Enter');
        await confirmIfAsked(`!${q(FORM)}`);
        return (await priceList()).find((p) => p.currency === currency);
    };
    const krona = await add(maker, '500', 'ISK', '');
    const dinar = await add(maker, '1.250', 'KWD', 'week');
    const shownKrona = await text(`[data-price="${krona?.id}"] .manage-copy`);
    const shownDinar = await text(`[data-price="${dinar?.id}"] .manage-copy`);
    check(s, 'krónur have no minor unit and dinars three decimals: 500 and 1250 go out, shown as ISK 500 for good and KWD 1.250 for a week', krona?.amount === 500 && krona.period === null && dinar?.amount === 1250 && dinar.period.unit === 'week' && shownKrona.includes('ISK 500, for good') && shownDinar.includes('KWD 1.250 for 1 week'), { shownKrona, shownDinar });
    await clickOn(`[data-price="${dinar.id}"] [data-ui="price-switch"]`);
    await confirmIfAsked(`${q(`[data-price="${dinar.id}"]`)}?.dataset.active === 'false'`);
    const off = (await priceList()).find((p) => p.id === dinar.id)?.active;
    await until(`!document.querySelector('[data-ui="prices-table"] [aria-busy=true]')`, 3000);
    await clickOn(`[data-price="${dinar.id}"] [data-ui="price-delete"]`);
    await has('[data-ui="price-delete-form"]');
    await js(`${q('[data-ui="price-delete-form"] button[type=submit]')}.focus()`);
    await key('Enter');
    await confirmIfAsked(`!${q(`[data-price="${dinar.id}"]`)}`);
    const left = (await priceList()).map((p) => p.id);
    check(s, 'a price is switched off, and one nobody ordered at is deleted after a question', off === false && !left.includes(dinar.id) && left.length === 2, { off, left: left.length });
    await until(`!document.querySelector('[role=dialog], .ui-backdrop')`, 5000);
    await shot('studio-prices-1280-light');
    // The rest of the shop, through the API: a term of the same role, and one that replaces what is held.
    const create = (body) => api('POST', '/admin/role-prices', { recurring: false, trial_days: 0, immediate: false, currency: 'EUR', ...body }, admin.token);
    const quarter = await create({ role: patron, amount: 2500, period: { unit: 'month', count: 3 } });
    const swap = await create({ role: maker, amount: 1500, period: { unit: 'month', count: 1 }, immediate: true });
    const makerMonthly = await create({ role: maker, amount: 700, period: { unit: 'month', count: 1 }, recurring: true, trial_days: 14 });

    // ---------- A guest, then Wanda buys ----------
    await clearSession();
    await go('/payments/roles').catch(() => {});
    await until(`location.pathname === '/sign-in' && document.querySelector('input[name=email]')`, 8000);
    const gate = await js('location.pathname + location.search');
    await into('input[name=email]', writer.email);
    await into('input[name=password]', writer.password);
    await key('Enter');
    const backThere = await has('[data-ui="payment-roles"]', 10000);
    check(s, 'a guest is asked to sign in, and comes back to the roles', gate.startsWith('/sign-in') && backThere && (await js('location.pathname')) === '/payments/roles', gate);
    await has(offer(quarter.id));
    const fresh = await js(`[...document.querySelectorAll('[data-ui="payment-offer"]')].map((o) => [o.dataset.offer, o.dataset.buying])`);
    const cards = await js(`[...document.querySelectorAll('[data-ui="payment-role"] h2')].map((h) => h.textContent)`);
    const about = [await text(`${offer(monthly.id)} [data-ui="payment-outcome"]`), await text(`${offer(makerMonthly.id)} [data-ui="payment-trial"]`), await text(`${offer(krona.id)} .pay-price`)];
    check(
        s,
        'the roles on sale: a card a role, each price with its term and what buying it would do; all start now for who has none',
        cards.length === 2 && cards.includes('Patron') && cards.includes('Maker') && fresh.length === 5 && fresh.every(([, b]) => b === 'starts_now') && about[0] === words['web.payments.buying.starts_now.recurring'] && about[1] === 'The first 14 days are free.' && about[2] === 'ISK 500, for good',
        { cards, fresh: fresh.length, about },
    );
    await shot('roles-1280-light');

    await clickOn(`${offer(quarter.id)} [data-ui="payment-buy"]`);
    const total = await atCheckout('left');
    await state('left');
    const leftWords = [await text('#pay-order-heading'), await orderText(), await js('location.search'), await text('[data-ui="payment-again"]')];
    check(s, 'buying goes to the provider with the price; giving up comes back to the order, which says nothing was charged and offers the roles again', total === '2500 eur' && leftWords[0] === words['web.payments.order.left'] && leftWords[1] === words['web.payments.order.left.text'] && leftWords[2] === '?cancelled=1' && !!leftWords[3], { total, leftWords });
    await shot('order-left-1280-light');
    await clickOn('[data-ui="payment-again"]');
    await has(offer(quarter.id));
    await clickOn(`${offer(quarter.id)} [data-ui="payment-buy"]`);
    await atCheckout('paid');
    await state('paid');
    const paidId = await js(`${ui('payment-order')}.dataset.order`);
    const standing = async (who) => api('GET', '/payments/standing', undefined, who.token);
    const held = (await standing(writer)).roles.find((r) => r.role === patron);
    const paidWords = [await text('#pay-order-heading'), await orderText(), await text('[data-ui="payment-price"]')];
    check(s, 'paid, the order says the role is hers and until when, as una-rs has it', paidWords[0] === 'Patron is yours' && paidWords[1] === `Paid. You have it until ${day(held.until)}.` && paidWords[2] === '€25.00 for 3 months', { paidWords, until: held.until });
    await shot('order-paid-1280-light');

    await go('/payments/roles');
    await has(offer(quarter.id));
    const after = Object.fromEntries(await js(`[...document.querySelectorAll('[data-ui="payment-offer"]')].map((o) => [o.dataset.offer, o.dataset.buying])`));
    const outcomes = [await text('[data-ui="payment-held"]'), await text(`${offer(quarter.id)} [data-ui="payment-outcome"]`), await text(`${offer(swap.id)} [data-ui="payment-outcome"]`), await text(`${offer(krona.id)} [data-ui="payment-outcome"]`)];
    check(
        s,
        'now what she holds shows, and each price says what it would do: added to it, replacing it, or waiting for its end',
        after[quarter.id] === 'added' && after[swap.id] === 'replaces' && after[krona.id] === 'waits' && outcomes[0] === `Yours until ${day(held.until)}` && outcomes[1].includes(day(held.until)) && outcomes[2] === words['web.payments.buying.replaces'] && outcomes[3].includes(day(held.until)),
        { after, outcomes },
    );
    await shot('roles-held-1280-light');

    // A payment that isn't settled when she comes back: asked about again, with a way to ask herself, then paid.
    await clickOn(`${offer(krona.id)} [data-ui="payment-buy"]`);
    const kronur = await atCheckout('later');
    const checking = await state('checking', 5000);
    const session = [...stripe.sessions.values()].at(-1);
    const asks = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/confirm') && r.url.includes('/payments/orders/')).length;
    const first = asks();
    const askedAgain = await until(`false`, 3500).then(() => asks() > first);
    stripe.pay(session.id);
    const waits = await state('waits', 30000);
    const waitsWords = [await text('#pay-order-heading'), await orderText()];
    check(s, 'a payment not settled yet is asked about again by itself, and once it is, the role waits for the end of the one she has', checking && askedAgain && waits && waitsWords[1].includes(day(held.until)), { checking, askedAgain, waitsWords });
    await shot('order-waits-1280-light');
    const waitsId = await js(`${ui('payment-order')}.dataset.order`);
    const waitsPrice = await text('[data-ui="payment-price"]');
    const receipt = await mailed(writer.email, waitsId, 'your payment went through');
    check(s, 'a price in krónur is one amount everywhere: typed 500, the provider asked for its hundredths, the page and the receipt say 500', kronur === '50000 isk' && waitsPrice === 'ISK 500, for good' && receipt?.text.includes('500 ISK') && !receipt.text.includes('000 ISK'), { kronur, waitsPrice, receipt });
    await clearSession();
    await go(receipt?.path ?? '/').catch(() => {});
    await until(`location.pathname === '/sign-in' && document.querySelector('input[name=email]')`, 8000);
    await into('input[name=email]', writer.email);
    await into('input[name=password]', writer.password);
    await key('Enter');
    const opened = [await state('waits'), await js('location.pathname'), await js(`${ui('payment-order')}?.dataset.order`)];
    check(s, "the receipt's link opens the order it names, after signing in", opened[0] && opened[1] === `/payments/orders/${waitsId}` && opened[2] === waitsId, opened);

    // Given up on: asked a limited number of times, then the button asks.
    await go('/payments/roles');
    await has(offer(quarter.id));
    await clickOn(`${offer(quarter.id)} [data-ui="payment-buy"]`);
    await atCheckout('later');
    const gaveUp = await state('pending', 60000);
    const asksThen = asks();
    await sleep(3000);
    const quiet = asks() === asksThen;
    await shot('order-pending-1280-light');
    stripe.pay([...stripe.sessions.values()].at(-1).id);
    await clickOn('[data-ui="payment-check"]');
    const settled = await state('waits', 8000).then((x) => x || js(`${ui('payment-order')}.dataset.state`));
    check(s, 'one that stays pending stops being asked about, says not to pay again, and the button asks once more', gaveUp && quiet && settled !== 'pending' && settled !== 'checking', { gaveUp, quiet, settled });

    await go('/settings/payments');
    await has('[data-ui="payment-order-row"]');
    await until(`document.querySelectorAll('[data-ui="payment-order-row"]').length === 4`, 5000);
    const statuses = await js(`[...document.querySelectorAll('[data-ui="payment-order-row"]')].map((r) => r.dataset.status)`);
    check(s, 'her payments in settings: every order newest first with how it went, and no subscription', statuses.join() === 'paid,paid,paid,pending' && (await has('[data-ui="payment-subscriptions-none"]')), statuses);
    await shot('settings-orders-1280-light');
    const absent = [await answering(404, '/payments/roles', '[data-ui="not-found"]'), await answering(404, '/settings/payments', '[data-ui="not-found"]')];
    check(s, 'a server without the payments module: both addresses say there is no such page', absent.every(Boolean), absent);
    const failing = [await answering(500, '/payments/roles', 'main [role=alert]'), await answering(500, '/settings/payments', '[data-ui="settings-payments"] [role=alert]')];
    check(s, 'an answer that fails is said to be a failure, never that there is no such page', failing.every(Boolean), failing);

    // ---------- Mira subscribes, cancels and resumes ----------
    await as(member);
    await go(`/payments/orders/${paidId}`);
    const notHers = await has('[data-ui="not-found"]');
    check(s, "another member's order is not there for her", notHers, notHers);
    await go('/payments/roles');
    await has(offer(monthly.id));
    await clickOn(`${offer(monthly.id)} [data-ui="payment-buy"]`);
    await atCheckout('paid');
    await state('paid');
    const subscribed = (await api('GET', '/payments/subscriptions', undefined, member.token)).items[0];
    const renews = await orderText();
    check(s, 'a subscription, paid: the next charge, its day and the way out', renews === `Paid. The next charge is €9.99 on ${day(subscribed.current_period_end)}, unless you cancel before.`, renews);
    await clickOn('[data-ui="payment-order"] [data-ui="payments-mine"]');
    const row = `[data-subscription="${subscribed.id}"]`;
    await has(row);
    const next = await text(`${row} [data-ui="payment-next"]`);
    await shot('settings-subscription-1280-light');
    await js(`${q(`${row} [data-ui="payment-cancel"]`)}.focus()`);
    await key('Enter');
    await has('[data-ui="prompt"]');
    await until(`document.activeElement?.closest('[role=dialog]')`, 3000);
    const ask = await js(`({ title: ${ui('prompt')}.querySelector('.ui-dialog-title').textContent, text: ${ui('prompt')}.querySelector('.ui-dialog-description')?.textContent, focus: document.activeElement?.textContent })`);
    await shot('settings-cancel-1280-light');
    await key('Escape');
    await until(`!${ui('prompt')}`, 3000);
    const kept = await js(`[${q(row)}.dataset.ending, document.activeElement?.dataset.ui]`);
    await key('Enter');
    await has('[data-ui="prompt"]');
    await js(`[...${ui('prompt')}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(words['web.payments.cancel'])}).click()`);
    await until(`${q(row)}?.dataset.ending === 'true'`, 8000);
    const ends = await text(`${row} [data-ui="payment-next"]`);
    await until(`document.activeElement?.dataset.ui === 'payment-resume'`, 3000);
    const focusAfter = await js(`document.activeElement?.dataset.ui`);
    check(
        s,
        'cancelling asks first, saying until when the role stays; Escape keeps it, focus back on the button; confirmed, the row says when it ends and focus is on Resume',
        next === `Next charge: €9.99 on ${day(subscribed.current_period_end)}` && ask.title === 'Cancel Patron?' && ask.text.includes(day(subscribed.current_period_end)) && ask.focus === words['web.payments.keep'] && kept[0] === 'false' && kept[1] === 'payment-cancel' && ends.startsWith(`Ends ${day(subscribed.current_period_end)}`) && focusAfter === 'payment-resume',
        { next, ask, kept, ends, focusAfter },
    );
    await key('Enter');
    await until(`${q(row)}?.dataset.ending === 'false'`, 8000);
    const again = [await text(`${row} [data-ui="payment-next"]`), [...stripe.subscriptions.values()][0].cancel_at_period_end];
    check(s, 'resumed from the same place, it renews again, here and at the provider', again[0] === next && again[1] === false, again);
    const answered = sent.filter((r) => r.method === 'POST' && /\/payments\/(checkout|subscriptions)/.test(r.url));
    await go('/payments/roles');
    await has(offer(krona.id));
    const warned = await text(`${offer(krona.id)} [data-ui="payment-outcome"]`);
    check(s, 'while she is subscribed, another role’s price says her subscription would stop', warned.endsWith(words['web.payments.buying.stops']), warned);
    check(s, 'every write carries an Idempotency-Key', answered.length > 0 && answered.every((r) => Object.keys(r.headers).some((h) => h.toLowerCase() === 'idempotency-key')), answered.length);

    // Her next charge fails at the provider, which says so; then it goes through.
    const [remote] = [...stripe.subscriptions.values()];
    /** Asked of una-rs until it says so: a promise given to `until` would always be true. */
    const herSubscriptionIs = async (status) => {
        for (let i = 0; i < 100; i++) {
            if ((await api('GET', '/payments/subscriptions', undefined, member.token)).items[0].status === status) return true;
            await sleep(100);
        }
        return false;
    };
    const becomes = async (status) => {
        remote.status = status;
        await stripe.tell(BASE, 'customer.subscription.updated', remote);
        return herSubscriptionIs(status);
    };
    const failedCharge = await becomes('past_due');
    const firstOrder = (await api('GET', '/payments/orders', undefined, member.token)).items.at(-1).id;
    const warning = await mailed(member.email, firstOrder, "couldn't be charged");
    await go('/notifications');
    const NOTICE = '[data-ui="notification"][data-kind="payments.charge_failed"]';
    await has(NOTICE);
    const notice = await text(`${NOTICE} [data-ui="notification-words"]`);
    await shot('notice-charge-failed-1280-light');
    await clickOn(`${NOTICE} a`);
    const toPayments = (await has(row)) && (await js('location.pathname')) === '/settings/payments';
    const rowSays = await text(`${row} [data-ui="payment-next"]`);
    await go(warning?.path ?? '/');
    const pastDue = await state('past_due');
    const pastDueWords = [await text('#pay-order-heading'), await orderText()];
    await shot('order-past-due-1280-light');
    check(
        s,
        'a failed charge: a notice that leads to her payments, a mail whose order says it failed, not that the role is hers till the next charge',
        failedCharge && notice === "A payment for Patron didn't go through" && toPayments && rowSays === words['web.payments.sub.past_due'] && warning?.text.includes('9.99 EUR') && pastDue && pastDueWords[0] === "A payment for Patron didn't go through" && pastDueWords[1] === words['web.payments.order.past_due.text'],
        { failedCharge, notice, toPayments, rowSays, warning, pastDueWords },
    );
    const recovered = await becomes('active');
    check(s, 'paid after all, the subscription runs on', recovered, recovered);

    // Widths, direction, colours and language, and nothing moving as the pages load.
    const looks = {};
    const shifts = {};
    for (const [name, path, ready] of [
        ['roles', '/payments/roles', offer(monthly.id)],
        ['order', `/payments/orders/${(await api('GET', '/payments/orders', undefined, member.token)).items[0].id}`, '[data-ui="payment-order"][data-state="paid"]'],
        ['settings', '/settings/payments', row],
    ]) {
        await viewport(1280, 800);
        await go(path);
        await has(ready);
        await sleep(400);
        shifts[name] = await js(`window.__shifts.reduce((sum, x) => sum + x.value, 0)`);
        await viewport(390, 844);
        await sleep(150);
        await shot(`${name}-390-light`);
        await media({ dark: true });
        await shot(`${name}-390-dark`);
        await viewport(320, 640);
        await sleep(150);
        const narrow = await sideways();
        await js(`document.documentElement.dir = 'rtl'`);
        await sleep(150);
        looks[name] = [narrow, await sideways()];
        await shot(`${name}-320-rtl-dark`);
        await media();
    }
    check(s, 'at 320 px, both ways round, nothing scrolls sideways', Object.values(looks).flat().every((x) => x <= 0), looks);
    check(s, 'nothing moves as the pages load (under 0.1, the web vitals’ good)', Object.values(shifts).every((x) => x < 0.1), shifts);
    await viewport(1280, 800);
    await media({ dark: true });
    await go('/payments/roles');
    await has(offer(monthly.id));
    await shot('roles-1280-dark');
    await media();
    await api('PATCH', '/me', { locale: 'ru' }, member.token);
    await js(`localStorage.setItem('una.locale', 'ru')`);
    await go('/payments/roles');
    await until(`document.documentElement.lang === 'ru' && ${q(offer(monthly.id))}`, 8000);
    const russian = [await text('h1'), await text(`${offer(quarter.id)} .pay-price`), await text(`${offer(krona.id)} .pay-price`)];
    check(s, 'in Russian the money and the plurals are written its way', russian[0] === 'Членство' && russian[1] === '25,00 € за 3 месяца' && russian[2].endsWith(', бессрочно'), russian);
    await shot('roles-1280-ru');
    await go('/settings/payments');
    await has(row);
    await shot('settings-1280-ru');
    await viewport(390, 844);
    await shot('settings-390-ru');
    await viewport(1280, 800);
    await api('PATCH', '/me', { locale: 'en' }, member.token);
    await js(`localStorage.setItem('una.locale', 'en')`);

    // ---------- Studio: orders ----------
    await as(admin);
    await go('/studio');
    await has('[data-ui="studio-app"][data-area="payments"]');
    await clickOn('[data-ui="studio-app"][data-area="payments"]');
    await has('[data-order]');
    const all = await count('[data-ui="orders-table"] [data-order]');
    await pick('[data-ui="orders-filter"]', 'pending');
    await until(`document.querySelectorAll('[data-ui="orders-table"] [data-order]').length === 1`, 5000);
    const pendingOnly = await js(`[...document.querySelectorAll('[data-ui="orders-table"] [data-order]')].map((r) => r.dataset.status).join() + ' ' + location.search`);
    await clickOn('[data-ui="orders-reset"]');
    await until(`document.querySelectorAll('[data-ui="orders-table"] [data-order]').length === ${all}`, 5000);
    await clickOn(`[data-ui="orders-table"] [data-order="${paidId}"] [data-ui="orders-buyer"]`);
    await until(`document.querySelectorAll('[data-ui="orders-table"] [data-order]').length === 4`, 5000);
    const hers = await js(`[...document.querySelectorAll('[data-ui="orders-buyer"]')].map((b) => b.textContent.trim())`);
    const counted = await text('[data-ui="orders-count"]');
    check(s, 'orders in Studio: every member’s, by status, and by buyer from a row', all === 5 && pendingOnly === 'pending ?status=pending' && hers.length === 4 && hers.every((n) => n === writer.name) && counted.includes(fill('web.studio.payments.only_buyer', { name: writer.name })), { all, pendingOnly, hers, counted });
    await shot('studio-orders-1280-light');
    await clickOn(`[data-ui="orders-table"] [data-order="${paidId}"] a`);
    await has(`[data-ui="admin-order"][data-order="${paidId}"]`);
    await clickOn('[data-ui="refund"]');
    await has('[data-ui="refund-form"]');
    await pick('[data-ui="refund-form"] [data-ui="refund-how"]', 'part');
    await has('[data-ui="refund-form"] input[name=amount]');
    // Nothing is filled in for staff, and what comes to all that is left is said to take the role back.
    const refundSays = () => text('.ui-dialog-description');
    const partSays = [await js(`${q('[data-ui="refund-form"] input[name=amount]')}.value`), await refundSays()];
    await into('[data-ui="refund-form"] input[name=amount]', '25');
    await sleep(100);
    partSays.push(await refundSays());
    check(s, 'a part to refund starts empty and leaves the role; one that comes to everything says that the role goes too', partSays[0] === '' && partSays[1] === words['web.studio.payments.refund_part_about'] && partSays[2] === words['web.studio.payments.refund_all_about'], partSays);
    await into('[data-ui="refund-form"] input[name=amount]', '30');
    await key('Enter');
    await has('[data-ui="refund-form"] .field-error');
    const tooMuch = await text('[data-ui="refund-form"] .field-error');
    await into('[data-ui="refund-form"] input[name=amount]', '5,00');
    await shot('studio-refund-1280-light');
    await key('Enter');
    const askedAgainWho = await confirmIfAsked(`!${q('[data-ui="refund-form"]')} && ${q('[data-ui="order-refunds"] li')}`);
    const part = await api('GET', `/admin/payment-orders/${paidId}`, undefined, admin.token);
    check(s, 'a part is refunded: more than is left is refused in words, then 5 euros go back and the order keeps its role', tooMuch === fill('web.studio.payments.at_most', { amount: '€25.00' }) && part.order.refunded_amount === 500 && part.refunds.length === 1 && stripe.refunds.size === 1, { tooMuch, askedAgainWho, refunded: part.order.refunded_amount });
    await until(`!document.querySelector('[role=dialog], .ui-backdrop')`, 5000);

    // The provider makes the next one, and its answer is lost.
    stripe.lost = true;
    await clickOn('[data-ui="refund"]');
    await has('[data-ui="refund-form"]');
    await js(`${q('[data-ui="refund-form"] button[type=submit]')}.focus()`);
    await key('Enter');
    await confirmIfAsked(`${ui('refund-unknown')}`);
    const unknown = await js(`({ words: ${ui('refund-unknown')}?.textContent, refund: !!${ui('refund')}, row: ${q('[data-ui="order-refunds"] [data-status="opening"]')}?.textContent ?? null })`);
    await until(`!document.querySelector('[role=dialog], .ui-backdrop')`, 5000);
    await shot('studio-refund-unknown-1280-light');
    stripe.lost = false;
    await clickOn('[data-ui="refund-finish"]');
    await until(`!${ui('refund-unknown')} && ${q('[data-ui="order-refunds"] li:nth-child(2)[data-status="succeeded"]')}`, 10000);
    const whole = await api('GET', `/admin/payment-orders/${paidId}`, undefined, admin.token);
    check(
        s,
        'a refund whose answer is lost is shown as not known, with no other to start; asked again it is finished, once',
        unknown.words?.includes('€20.00') && !unknown.refund && unknown.row?.includes(words['web.studio.payments.refund_status.opening']) && whole.order.refunded_amount === 2500 && stripe.refunds.size === 2 && !(await js(`!!${ui('refund')}`)),
        { unknown, refunded: whole.order.refunded_amount, atProvider: stripe.refunds.size },
    );
    await shot('studio-order-refunded-1280-light');
    await viewport(390, 844);
    await shot('studio-order-390-light');
    await go('/studio/payments');
    await has('[data-order]');
    await sleep(150);
    const narrowStudio = await sideways();
    await shot('studio-orders-390-light');
    await media({ dark: true });
    await shot('studio-orders-390-dark');
    await media();
    await viewport(1280, 800);
    check(s, 'the orders fit a phone', narrowStudio <= 0, narrowStudio);
    const audited = (await api('GET', '/admin/audit?action=payments', undefined, admin.token)).items.concat((await api('GET', '/admin/audit?action=role_price', undefined, admin.token)).items).map((e) => e.action);
    check(s, 'the audit log has the prices and the refunds', ['payments.refund', 'role_price.create', 'role_price.update', 'role_price.delete'].every((a) => audited.includes(a)), [...new Set(audited)]);

    await as(writer);
    await go(`/payments/orders/${paidId}`);
    await state('refunded');
    const refundedWords = [await text('#pay-order-heading'), await orderText()];
    const gave = (await api('GET', `/payments/orders/${paidId}/term`, undefined, writer.token)).term;
    check(s, 'the buyer’s order says it was refunded and how much, and what it gave is gone', refundedWords[0] === words['web.payments.order.refunded'] && refundedWords[1].startsWith('€25.00') && !!gave?.ended_at, { refundedWords, gave });
    await shot('order-refunded-1280-light');
    await as(admin);
    await go('/studio/settings/payments');
    const REMIND = '[data-ui="setting"][data-path="renewal_reminder_days"]';
    await has(REMIND);
    const setting = [await text(REMIND), await js(`${q(`${REMIND} input`)}?.value`)];
    await shot('studio-settings-payments-1280-light');
    check(s, "Studio's settings have when reminders of a charge go out, in words", !!setting[0]?.includes('Days a reminder comes before a charge') && setting[1] === '7', setting);
    // ---------- Eda: checkouts left, silent and free ----------
    await as(editor);
    await go('/payments/roles');
    await has(offer(monthly.id));
    // A real double click, as a hand makes it.
    const at = await js(`(() => { const r = ${q(`${offer(monthly.id)} [data-ui="payment-buy"]`)}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    const checkouts = () => sent.filter((r) => r.method === 'POST' && r.url.endsWith('/payments/checkout')).length;
    const before2 = checkouts();
    for (const clickCount of [1, 2]) for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount });
    await atCheckout('left');
    const leftSub = await state('left');
    const leftId = await js(`${ui('payment-order')}.dataset.order`);
    const leftStatus = (await api('GET', `/payments/orders/${leftId}`, undefined, editor.token)).status;
    check(s, 'a double click opens one checkout; a subscription left at it stays open, not failed, and says nothing was charged', checkouts() - before2 === 1 && leftSub && leftStatus === 'pending', { checkouts: checkouts() - before2, leftSub, leftStatus });
    stripe.down = true;
    await go(`/payments/orders/${leftId}?cancelled=1`);
    const unsure = [await state('pending', 30000), await orderText(), !!(await text('[data-ui="payment-problem"]'))];
    stripe.down = false;
    check(s, 'with the provider silent, one who left is never told that nothing was charged', unsure[0] && unsure[1] === words['web.payments.order.pending.text'] && unsure[2], unsure);

    await go('/payments/roles');
    await has(offer(makerMonthly.id));
    await clickOn(`${offer(makerMonthly.id)} [data-ui="payment-buy"]`);
    await atCheckout('paid');
    await state('paid');
    const trialId = await js(`${ui('payment-order')}.dataset.order`);
    const trialSub = (await api('GET', '/payments/subscriptions', undefined, editor.token)).items[0];
    const trialSays = [await orderText()];
    // A term of another role stops the trial's renewal, and the order must not go on promising a charge.
    await go('/payments/roles');
    await has(offer(quarter.id));
    await clickOn(`${offer(quarter.id)} [data-ui="payment-buy"]`);
    await atCheckout('paid');
    await state('waits');
    // Stopped by a job, a moment after the payment.
    for (let i = 0; i < 100 && !(await api('GET', '/payments/subscriptions', undefined, editor.token)).items[0].cancel_at_period_end; i++) await sleep(100);
    await go(`/payments/orders/${trialId}`);
    await state('paid');
    trialSays.push(await orderText());
    await go('/settings/payments');
    const trialRow = `[data-ui="payment-order-row"][data-order="${trialId}"]`;
    await has(trialRow);
    trialSays.push(await js(`${q(trialRow)}.dataset.status`));
    check(s, 'a free trial says what it will charge, and once another role stopped it, that it charges nothing; its order is no paid one', trialSays[0].includes('€7.00') && trialSays[1] === fill('web.payments.order.paid.trial_ends', { date: day(trialSub.trial_end) }) && trialSays[2] === 'free', trialSays);

    // A price switched off while she looks: the row goes, the words stay and take the focus.
    await go('/payments/roles');
    await has(offer(quarter.id));
    await confirmed(admin);
    await api('PATCH', `/admin/role-prices/${quarter.id}`, { active: false }, admin.token);
    await clickOn(`${offer(quarter.id)} [data-ui="payment-buy"]`);
    await until(`!${q(offer(quarter.id))}`, 8000);
    await until(`document.activeElement?.dataset.ui === 'payment-problem'`, 3000);
    const goneSays = [await text('[data-ui="payment-problem"]'), await js(`document.activeElement?.dataset.ui`)];
    await shot('roles-price-off-1280-light');
    check(s, 'a price switched off meanwhile is refused in words that outlive its row', goneSays[0] === words['problem.price_off'] && goneSays[1] === 'payment-problem', goneSays);

    // The lists come late, past the wait a navigation holds for: nothing drawn moves.
    const restore = alone('Fetch.requestPaused', (p) => setTimeout(() => void send('Fetch.continueRequest', { requestId: p.requestId }), 1500));
    await send('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/payments/*' }] });
    await go('/settings/payments');
    await has('[data-ui="payment-order-row"]', 15000);
    await sleep(400);
    const late = await js('window.__shifts');
    await send('Fetch.disable');
    restore();
    check(s, 'on a slow connection the subscriptions and the orders come together, and push nothing down', late.reduce((sum, x) => sum + x.value, 0) < 0.005, late);

    // Mira's renewal fails after the provider moved its period on: the days she reads are the ones she paid for.
    await as(member);
    const paidUntil = (await standing(member)).roles.find((r) => r.role === patron).until;
    await stripe.renew(BASE, remote.id, { failed: true });
    await herSubscriptionIs('past_due');
    const moved = (await api('GET', '/payments/subscriptions', undefined, member.token)).items[0].current_period_end;
    const unpaidUntil = (await standing(member)).roles.find((r) => r.role === patron).until;
    await go('/settings/payments');
    await has(`${row} [data-ui="payment-cancel"]`);
    await clickOn(`${row} [data-ui="payment-cancel"]`);
    await has('[data-ui="confirm-ok"]');
    const unpaidAsk = await text('.ui-dialog-description');
    await shot('settings-cancel-past-due-1280-light');
    await key('Escape');
    check(s, 'past due, nothing she reads promises her the role for a period nobody paid for', Date.parse(moved) - Date.parse(paidUntil) > 20 * 86_400_000 && Math.abs(Date.parse(unpaidUntil) - Date.parse(paidUntil)) < 5 * 86_400_000 && unpaidAsk === fill('web.payments.cancel_ask.past_due', { role: 'Patron' }), { paidUntil, moved, unpaidUntil, unpaidAsk });

    await as(admin);
    await go(`/studio/payments/${trialId}`);
    const free = [await text('[data-ui="order-free"]'), await js(`!!${ui('refund')}`)];
    check(s, 'an order that charged nothing says so in Studio and offers no refund', free[0] === words['web.studio.payments.nothing_charged'] && !free[1], free);
    await viewport(390, 844);
    await go('/studio/roles');
    await until(PRICES, 8000);
    await js(`${PRICES}.click()`);
    await has('[data-price]');
    const reach = await js(`[...document.querySelectorAll('[data-price] button')].every((b) => { const r = b.getBoundingClientRect(); const c = b.closest('tr').getBoundingClientRect(); return r.left >= c.left && r.right <= c.right; })`);
    await shot('studio-prices-390-light');
    await viewport(1280, 800);
    check(s, "on a phone, a price's buttons are in its card", reach, reach);

    // What this group put on sale goes off it, for the scenarios after it.
    await confirmed(admin);
    for (const p of await priceList()) await api('PATCH', `/admin/role-prices/${p.id}`, { active: false }, admin.token);
    stripe.close();
}
