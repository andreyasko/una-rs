/**
 * Studio > Payments, for `studio.users`: every order (`listPaymentOrders`),
 * newest first, a page at a time, by status and by buyer, both in the
 * address so a list can be shared; and one order (`getPaymentOrder`,
 * `/studio/payments/{id}`) with its refunds and Refund
 * (`refundPaymentOrder`), of all that is left or of a part, which asks who
 * you are first, as every change of an admin's does.
 *
 * A refund whose answer never came is not shown as failed: una-rs keeps it
 * as `opening`, and asking again goes on with that one, never a second. So
 * while there is one, the order says its outcome isn't known and the only
 * button is the one that finishes it.
 */
import { createMemo, createSignal, flush, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText } from '../app/problems';
import { useLocation } from '../app/router';
import { people, SEARCH_MIN_LENGTH } from '../app/search';
import { newKey, send } from '../app/send';
import { chargedNothing, statusWord } from '../payments/model';
import { amount, price, withWords } from '../payments/words';
import { AsyncCombobox } from '../ui/combobox';
import { ChoiceControl } from '../ui/form-controls';
import { Busy } from '../ui/wait';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';
import { readAmount } from './prices';
import { me } from '../app/session';

type AdminOrder = Schemas['AdminOrder'];
type Status = Schemas['OrderStatus'];
const STATUSES: Status[] = ['pending', 'paid', 'expired', 'failed'];
const BASE = '/studio/payments';

export function Payments(props: { order: string | undefined }): JSX.Element {
    return (
        <Show when={props.order} keyed fallback={<Orders />}>
            {(id) => <OneOrder id={id} />}
        </Show>
    );
}

const locale = () => catalog()?.locale ?? 'en';
const words = (o: Schemas['Order']) => price({ ...o, period: o.period ?? null });
const buyer = (a: AdminOrder) => a.buyer_name ?? t('web.studio.payments.buyer_gone');
/** Why staff should look at it, by una-rs's code. */
const failure = (code: string) => (has(`web.studio.payments.failure.${code}`) ? t(`web.studio.payments.failure.${code}`) : code);
const left = (a: AdminOrder) => a.order.amount - a.order.refunded_amount;

function StatusPill(props: { order: AdminOrder }): JSX.Element {
    const o = () => props.order.order;
    const status = () => statusWord(o());
    /** Staff are told why an order failed, where una-rs says: a member's own page can't. */
    const words = () => {
        const why = `web.studio.payments.status.${props.order.failure}`;
        return t(status() === 'failed' && has(why) ? why : `web.payments.status.${status()}`);
    };
    return (
        <span class="chips">
            <span class={`u-pill ${status() === 'paid' ? 'ok' : status() === 'pending' || status() === 'free' ? 'accent' : ''}`} data-ui="order-status">
                {words()}
            </span>
            <Show when={!props.order.live}>
                <span class="u-pill">{t('web.studio.payments.test')}</span>
            </Show>
        </span>
    );
}

type Filters = { status: string; profile: string };
const readFilters = (search: string): Filters => {
    const q = new URLSearchParams(search);
    const status = q.get('status') ?? '';
    const profile = q.get('profile') ?? '';
    return { status: (STATUSES as string[]).includes(status) ? status : '', profile: /^\d{1,19}$/.test(profile) ? profile : '' };
};

function Orders(): JSX.Element {
    const location = useLocation();
    const [filters, setFilters] = createSignal<Filters>(readFilters(location.search));
    const [items, setItems] = createSignal<AdminOrder[] | null>(null);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    // The filters are passed in, and only the latest request's answer is shown (as Accounts' list).
    let seq = 0;
    const fetchPage = async (f: Filters, more: boolean) => {
        const mine = ++seq;
        setBusy(true);
        setError(null);
        try {
            const q = new URLSearchParams({ limit: '20' });
            if (f.status) q.set('status', f.status);
            if (f.profile) q.set('profile_id', f.profile);
            if (more && next()) q.set('cursor', next()!);
            const page = await withWords(get<Schemas['Page_AdminOrder']>(`/admin/payment-orders?${q}`));
            if (mine !== seq) return;
            setItems(more ? [...(items() ?? []), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
        } catch (e) {
            if (mine === seq) setError(e);
        } finally {
            if (mine === seq) setBusy(false);
        }
    };
    const change = (patch: Partial<Filters>) => {
        const f = { ...filters(), ...patch };
        setFilters(f);
        const q = new URLSearchParams(Object.entries(f).filter(([, v]) => v));
        history.replaceState(history.state, '', q.size ? `${BASE}?${q}` : BASE);
        void fetchPage(f, false);
    };
    queueMicrotask(() => void fetchPage(filters(), false));
    /** The buyer field is made anew when the filter is set elsewhere, so it never names someone else. */
    const [fresh, setFresh] = createSignal(1);
    /** Whose orders these are, for a list opened by its address or from a row. */
    const only = () => {
        const name = filters().profile && items()?.find((a) => a.order.profile_id === filters().profile)?.buyer_name;
        return name ? t('web.studio.payments.only_buyer', { name }) : '';
    };
    return (
        <>
            <section class="card">
                <div class="filters" role="search" data-ui="orders-filter">
                    <div class="grow">
                        <Show when={fresh()} keyed>
                            {(_made) => (
                                <AsyncCombobox
                                    label={t('web.studio.payments.buyer')}
                                    placeholder={t('web.studio.accounts.placeholder')}
                                    load={people}
                                    minLength={SEARCH_MIN_LENGTH}
                                    onChange={(o) => change({ profile: o?.value ?? '' })}
                                    text={{
                                        loading: t('web.search.loading'),
                                        failed: t('web.search.failed'),
                                        count: (n) => t('web.search.people', { count: n }),
                                        empty: (q) => t('web.search.empty', { query: q }),
                                        prompt: t('web.search.prompt'),
                                        show: t('web.search.show'),
                                    }}
                                />
                            )}
                        </Show>
                    </div>
                    <ChoiceControl
                        id="orders-status"
                        ui="orders-status"
                        label={t('web.studio.prices.state')}
                        none={t('web.studio.accounts.any')}
                        choices={STATUSES.map((s) => ({ value: s, label: t(`web.payments.status.${s}`) }))}
                        value={filters().status}
                        onChange={(status) => change({ status })}
                    />
                </div>
                <p class="muted" role="status" data-ui="orders-count">
                    {[items() ? t('web.studio.payments.shown', { count: items()!.length }) : '', only()].filter(Boolean).join(' · ')}{' '}
                    <Show when={filters().profile || filters().status}>
                        <button type="button" class="button link" data-ui="orders-reset" onClick={() => (setFresh(fresh() + 1), change({ status: '', profile: '' }))}>
                            {t('web.studio.audit.reset')}
                        </button>
                    </Show>
                </p>
            </section>
            <ProblemNote error={error()} />
            <Show when={items()} fallback={<Show when={!error()}><div class="card" aria-busy="true"><Busy>{t('web.pending')}</Busy></div></Show>}>
                {(list) => (
                    <Show when={list().length} fallback={<p class="card muted" data-ui="orders-none">{t('web.studio.payments.none')}</p>}>
                        <div class="manage-wrap card flush" aria-busy={busy() ? 'true' : undefined}>
                            <div class="table-scroll">
                                <table class="table manage-table" data-ui="orders-table">
                                    <thead>
                                        <tr>
                                            <th scope="col">{t('web.studio.payments.what')}</th>
                                            <th scope="col">{t('web.studio.payments.buyer')}</th>
                                            <th scope="col">{t('web.studio.prices.state')}</th>
                                            <th scope="col">{t('web.payments.order.made')}</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        <For each={list()} keyed={(a) => a.order.id}>
                                            {(a) => (
                                                <tr data-order={a().order.id} data-status={a().order.status}>
                                                    <th scope="row" class="manage-primary-cell">
                                                        <div class="manage-copy">
                                                            <a class="manage-title" href={`${BASE}/${a().order.id}`}>
                                                                {a().order.title}
                                                            </a>
                                                            <span class="muted">{words(a().order)}</span>
                                                            <Show when={a().failure}>{(code) => <span class="field-error">{failure(code())}</span>}</Show>
                                                        </div>
                                                    </th>
                                                    <td data-label={t('web.studio.payments.buyer')}>
                                                        <Show when={a().order.profile_id && a().buyer_name} fallback={<span class="muted">{buyer(a())}</span>}>
                                                            <button type="button" class="button link" data-ui="orders-buyer" title={t('web.studio.payments.only_buyer', { name: buyer(a()) })} onClick={() => (setFresh(fresh() + 1), change({ profile: a().order.profile_id! }))}>
                                                                {buyer(a())}
                                                            </button>
                                                        </Show>
                                                    </td>
                                                    <td data-label={t('web.studio.prices.state')}>
                                                        <StatusPill order={a()} />
                                                        <Show when={a().order.refunded_amount && left(a()) > 0}>
                                                            <div class="muted">{t('web.payments.partly_refunded', { amount: amount(a().order.refunded_amount, a().order.currency) })}</div>
                                                        </Show>
                                                    </td>
                                                    <td class="nowrap muted" data-label={t('web.payments.order.made')}>
                                                        {when(a().order.created_at, locale())}
                                                    </td>
                                                </tr>
                                            )}
                                        </For>
                                    </tbody>
                                </table>
                            </div>
                        </div>
                    </Show>
                )}
            </Show>
            <Show when={next()}>
                <div>
                    <button type="button" class="button" data-ui="orders-more" aria-disabled={busy() ? 'true' : undefined} onClick={() => !busy() && void fetchPage(filters(), true)}>
                        {t('web.settings.people.more')}
                    </button>
                </div>
            </Show>
        </>
    );
}

const REASONS: Schemas['RefundReason'][] = ['requested_by_customer', 'duplicate', 'fraudulent'];

function OneOrder(props: { id: string }): JSX.Element {
    const path = `/admin/payment-orders/${encodeURIComponent(props.id)}`;
    const order = load(() => withWords(get<AdminOrder>(path)));
    const [asking, setAsking] = createSignal(false);
    const [part, setPart] = createSignal(false);
    /** The part as typed so far: one that comes to all that is left takes the role back too, and the dialog says so. */
    const [typed, setTyped] = createSignal('');
    const [reason, setReason] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<string | null>(null);
    /** A refund that was asked for and never answered. */
    const opening = createMemo(() => order.data()?.refunds.find((r) => r.status === 'opening') ?? null);
    const refundable = () => {
        const a = order.data();
        return !!a && a.order.status === 'paid' && left(a) > 0 && !chargedNothing(a.order) && may(me(), 'refundPaymentOrder');
    };
    const close = () => {
        setAsking(false);
        setPart(false);
        setTyped('');
        setReason('');
        setError(null);
        setLocal(null);
    };
    /** The refund nobody heard of: sent, and no answer said whether it was made. */
    let unheard: { minor: number; why: string | null; key: string } | null = null;
    const refund = async (minor: number, why: string | null) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        // One refund, however fast its button is pressed again.
        flush();
        // Asked for again after no answer, it is the same one: una-rs knows it by its key.
        const asked = unheard?.minor === minor && unheard.why === why ? unheard : { minor, why, key: newKey() };
        unheard = asked;
        try {
            const now = await send<AdminOrder>('POST', `${path}/refund`, { amount: minor, reason: why }, asked.key);
            unheard = null;
            order.set(now);
            close();
            const made = now.refunds.at(-1);
            notify({ title: t(made && made.status !== 'succeeded' ? 'web.studio.payments.refund_sent' : 'web.studio.payments.refunded', { amount: amount(minor, now.order.currency) }), kind: 'success' });
        } catch (e) {
            if (e instanceof Problem && e.status >= 400 && e.status < 500 && e.code !== 'idempotency_in_progress') unheard = null;
            // No answer from the provider: whether it was made is on the order, not in this refusal.
            if (e instanceof Problem && (e.status === 503 || e.code === 'network')) await order.reload();
            if (opening()) {
                // The order has it from here on, and offers to finish it.
                unheard = null;
                close();
            } else setError(e);
            focusInvalid('refund-form');
        } finally {
            setBusy(false);
        }
    };
    const leaves = (a: AdminOrder) => part() && readAmount(typed(), a.order.currency).amount !== left(a);
    const submit = (form: FormData) => {
        const a = order.data()!;
        setLocal(null);
        let minor = left(a);
        if (part()) {
            const read = readAmount(String(form.get('amount') ?? ''), a.order.currency);
            const wrong = read.error ?? (read.amount! > left(a) ? t('web.studio.payments.at_most', { amount: amount(left(a), a.order.currency) }) : null);
            if (wrong) {
                setLocal(wrong);
                return focusInvalid('refund-form');
            }
            minor = read.amount!;
        }
        // Said in full, never "all that is left": asked again after no answer, una-rs knows it for the same refund.
        void refund(minor, reason() || null);
    };
    const fact = (label: string, value: () => JSX.Element) => (
        <>
            <dt>{label}</dt>
            <dd>{value()}</dd>
        </>
    );
    return (
        <Waiting loaded={order}>
            <Show when={order.data()}>
                {(a) => (
                    <div class="studio-order" data-ui="admin-order" data-order={a().order.id} data-status={a().order.status}>
                        <p>
                            <a href={BASE} data-ui="orders-back">
                                {t('web.studio.payments.all')}
                            </a>
                        </p>
                        <section class="card studio-order-main" aria-labelledby="admin-order-heading">
                            <div class="toolbar">
                                <h2 id="admin-order-heading" class="card-title grow">
                                    {a().order.title} <StatusPill order={a()} />
                                </h2>
                                <Show when={refundable() && !opening()}>
                                    <button type="button" class="button small" data-ui="refund" onClick={() => setAsking(true)}>
                                        {t('web.studio.payments.refund')}
                                    </button>
                                </Show>
                            </div>
                            <Show when={a().failure}>
                                {(code) => (
                                    <p class="form-error" data-ui="order-failure" data-code={code()}>
                                        {failure(code())}
                                    </p>
                                )}
                            </Show>
                            <Show when={opening()}>
                                {(r) => (
                                    <div class="order-unknown" role="status" data-ui="refund-unknown">
                                        <p>{t('web.studio.payments.unknown', { amount: amount(r().amount, r().currency) })}</p>
                                        <Show when={may(me(), 'refundPaymentOrder')}>
                                            <button type="button" class="button small" data-ui="refund-finish" aria-disabled={busy() ? 'true' : undefined} onClick={() => void refund(r().amount, r().reason ?? null)}>
                                                <Show when={busy()} fallback={t('web.studio.payments.finish')}>
                                                    <Busy>{t('web.pending')}</Busy>
                                                </Show>
                                            </button>
                                        </Show>
                                    </div>
                                )}
                            </Show>
                            <Show when={a().order.status === 'paid' && chargedNothing(a().order)}>
                                <p class="muted" data-ui="order-free">
                                    {t('web.studio.payments.nothing_charged')}
                                </p>
                            </Show>
                            <Show when={!asking()}>
                                <ProblemNote error={error()} ui="refund-problem" />
                            </Show>
                            <dl class="details">
                                {fact(t('web.payments.order.price'), () => words(a().order))}
                                {fact(t('web.studio.payments.buyer'), () => (
                                    <Show when={a().order.profile_id && a().buyer_name} fallback={buyer(a())}>
                                        <a href={`${BASE}?profile=${a().order.profile_id}`}>{buyer(a())}</a>
                                        <Show when={a().buyer_handle}> @{a().buyer_handle}</Show>
                                    </Show>
                                ))}
                                {fact(t('web.payments.order.made'), () => when(a().order.created_at, locale()))}
                                <Show when={a().order.paid_at}>{fact(t('web.studio.payments.paid_at'), () => when(a().order.paid_at, locale()))}</Show>
                                <Show when={a().order.starts_at}>{fact(t('web.studio.payments.starts_at'), () => when(a().order.starts_at, locale()))}</Show>
                                <Show when={a().order.refunded_amount}>{fact(t('web.payments.order.given_back'), () => amount(a().order.refunded_amount, a().order.currency))}</Show>
                                {fact(t('web.payments.order.number'), () => <bdi>{a().order.id}</bdi>)}
                            </dl>
                        </section>
                        <Show when={a().refunds.length}>
                            <section class="card" aria-labelledby="order-refunds">
                                <h2 id="order-refunds" class="card-title">
                                    {t('web.studio.payments.refunds')}
                                </h2>
                                <ul class="rows" data-ui="order-refunds">
                                    <For each={a().refunds} keyed={(r) => r.id}>
                                        {(r) => (
                                            <li class="order-refund" data-status={r().status}>
                                                <strong>{amount(r().amount, r().currency)}</strong>
                                                <span class={`u-pill ${r().status === 'succeeded' ? 'ok' : ['opening', 'requires_action'].includes(r().status) ? 'warn' : r().status === 'failed' ? 'danger' : ''}`}>
                                                    {t(`web.studio.payments.refund_status.${r().status}`)}
                                                </span>
                                                <span class="muted">
                                                    {[when(r().created_at, locale()), r().reason ? t(`web.studio.payments.reason.${r().reason}`) : '', r().by_account ? '' : t('web.studio.payments.at_provider')].filter(Boolean).join(' · ')}
                                                </span>
                                            </li>
                                        )}
                                    </For>
                                </ul>
                            </section>
                        </Show>
                        <FormDialog
                            open={asking()}
                            title={t('web.studio.payments.refund_named', { what: a().order.title, name: buyer(a()) })}
                            description={t(leaves(a()) ? 'web.studio.payments.refund_part_about' : a().order.recurring ? 'web.studio.payments.refund_all_about.subscription' : 'web.studio.payments.refund_all_about')}
                            submit={t('web.studio.payments.refund')}
                            danger
                            busy={busy()}
                            error={fieldText(error(), 'amount') ? null : error()}
                            onSubmit={submit}
                            onClose={close}
                            ui="refund-form"
                            noValidate
                        >
                            <ChoiceControl
                                id="refund-how"
                                ui="refund-how"
                                label={t('web.studio.payments.how_much')}
                                required
                                choices={[
                                    { value: 'all', label: t('web.studio.payments.how_much.all', { amount: amount(left(a()), a().order.currency) }) },
                                    { value: 'part', label: t('web.studio.payments.how_much.part') },
                                ]}
                                value={part() ? 'part' : 'all'}
                                onChange={(v) => (setPart(v === 'part'), setTyped(''))}
                            />
                            <Show when={part()}>
                                <div onInput={(e: InputEvent) => (setLocal(null), setTyped((e.target as HTMLInputElement).value))}>
                                    <TextField name="amount" label={`${t('web.studio.prices.amount')}, ${a().order.currency}`} inputmode="decimal" error={local() ?? fieldText(error(), 'amount')} />
                                </div>
                            </Show>
                            <ChoiceControl
                                id="refund-reason"
                                ui="refund-reason"
                                label={t('web.studio.payments.reason')}
                                none={t('web.studio.payments.reason.none')}
                                choices={REASONS.map((r) => ({ value: r, label: t(`web.studio.payments.reason.${r}`) }))}
                                value={reason()}
                                onChange={setReason}
                            />
                        </FormDialog>
                    </div>
                )}
            </Show>
        </Waiting>
    );
}
