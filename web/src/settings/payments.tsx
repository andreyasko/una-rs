/**
 * Settings > Payments (docs/payments.md, "The pages"): the member's
 * subscriptions (`listMySubscriptions`), each with its next charge or its
 * end, and Cancel, which first says until when the role stays, or Resume;
 * then their orders with what was given back, each a link to its page.
 * Both newest first, a page at a time. Listed only where the site sells
 * something or the member has orders (`offered`, settings.tsx). A lazy
 * chunk; its rows change in place, with no transition.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { cancelSubscription, loadOrders, loadSubscriptions, resumeSubscription, selling } from '../payments/api';
import { endsNow, startsLater, statusWord, type Order, type Subscription } from '../payments/model';
import { orderPath, ROLES_PATH } from '../payments/routes';
import { amount, day, price, withWords } from '../payments/words';
import { Wait } from '../ui/wait';
import { Failed } from './parts';
import '../payments/payments.css';

const Confirm = lazy(() => import('../groups/confirm').then((m) => ({ default: m.Confirm })));

export function PaymentsSection(props: { me: Me }): JSX.Element {
    const whose = (id: string | null | undefined) => (props.me.profiles.length > 1 ? (props.me.profiles.find((p) => p.id === id)?.display_name ?? null) : null);
    const subscriptions = paged(loadSubscriptions);
    const orders = paged(loadOrders);
    const [come, setCome] = createSignal(false);
    queueMicrotask(() => void withWords(Promise.all([subscriptions.more(), orders.more()])).then(() => setCome(true)));
    return (
        <div class="settings-body" data-ui="settings-payments">
            {/* All at once: nothing moves down as what is over it comes. */}
            <Show when={come()} fallback={<Wait part />}>
                <Listed ui="payment-subscriptions" title={t('web.payments.subscriptions')} none={t('web.payments.subscriptions.none')} list={subscriptions}>
                    {(s) => <SubscriptionRow sub={s()} whose={whose(s().profile_id)} onChanged={subscriptions.put} />}
                </Listed>
                <Listed ui="payment-orders" title={t('web.payments.orders')} none={t('web.payments.orders.none')} list={orders}>
                    {(o) => <OrderRow order={o()} whose={whose(o().profile_id)} />}
                </Listed>
                <Show when={selling(props.me.account.id)}>
                    <p>
                        <a class="button" href={ROLES_PATH} data-ui="payments-roles">
                            {t('web.payments.see_roles')}
                        </a>
                    </p>
                </Show>
            </Show>
        </div>
    );
}

/** A list read a page at a time by its cursor; a row already shown isn't listed twice. */
function paged<T extends { id: string }>(ask: (cursor: string | null) => Promise<{ items: T[]; next_cursor?: string | null }>) {
    const [rows, setRows] = createSignal<T[] | null>(null);
    const [next, setNext] = createSignal<string | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const more = async () => {
        if (busy()) return;
        setBusy(true);
        setFailure(null);
        try {
            const page = await ask(next());
            const shown = new Set((rows() ?? []).map((r) => r.id));
            setRows([...(rows() ?? []), ...page.items.filter((r) => !shown.has(r.id))]);
            setNext(page.next_cursor ?? null);
        } catch (e) {
            setFailure(e);
        } finally {
            setBusy(false);
        }
    };
    const put = (row: T) => setRows((rows() ?? []).map((r) => (r.id === row.id ? row : r)));
    return { rows, next, failure, busy, more, put };
}

function Listed<T extends { id: string }>(props: { ui: string; title: string; none: string; list: ReturnType<typeof paged<T>>; children: (row: () => T) => JSX.Element }): JSX.Element {
    const heading = () => `${props.ui}-heading`;
    return (
        <section class="card" aria-labelledby={heading()} data-ui={props.ui}>
            <h2 id={heading()}>{props.title}</h2>
            <Show when={props.list.rows()} fallback={<Show when={props.list.failure()} fallback={<Wait part />}>{(f) => <Failed error={f()} retry={props.list.more} />}</Show>}>
                {(rows) => (
                    <Show
                        when={rows().length}
                        fallback={
                            <p class="muted" data-ui={`${props.ui}-none`}>
                                {props.none}
                            </p>
                        }
                    >
                        <ul class="rows">
                            <For each={rows()} keyed={(r) => r.id}>
                                {(r) => props.children(r)}
                            </For>
                        </ul>
                        <Show when={props.list.failure()}>
                            <p class="form-error" role="alert">
                                {problemText(props.list.failure())}
                            </p>
                        </Show>
                        <Show when={props.list.next()}>
                            <button type="button" class="button small" data-ui={`${props.ui}-more`} aria-disabled={props.list.busy() ? 'true' : undefined} onClick={() => void props.list.more()}>
                                {t('web.settings.people.more')}
                            </button>
                        </Show>
                    </Show>
                )}
            </Show>
        </section>
    );
}

/** What is next for a subscription: its end, its first charge or its next one. */
function nextWords(s: Subscription): string {
    if (s.status === 'ended') return t('web.payments.sub.ended', { date: day(s.ended_at) });
    if (startsLater(s) && s.cancel_at_period_end) return t('web.payments.sub.stopped');
    if (startsLater(s)) return t('web.payments.sub.starts', { date: day(s.starts_at), price: amount(s.amount, s.currency) });
    // The provider has moved its period on, unpaid: its end isn't the day the role is held until.
    if (s.status === 'past_due' && s.cancel_at_period_end) return t('web.payments.sub.past_due.ends');
    if (s.cancel_at_period_end) return t('web.payments.sub.ends', { date: day(s.current_period_end) });
    if (s.status === 'past_due') return t('web.payments.sub.past_due');
    if (s.status === 'trialing') return t('web.payments.sub.trial', { date: day(s.trial_end), price: amount(s.amount, s.currency) });
    return t('web.payments.sub.next', { date: day(s.current_period_end), price: amount(s.amount, s.currency) });
}

/** What cancelling does: at once where nothing was paid, else at the paid period's end, whose day isn't known here once a charge failed. */
function cancelWords(s: Subscription): string {
    const role = s.title;
    if (endsNow(s)) return t(s.starts_at ? 'web.payments.cancel_ask.unstarted' : 'web.payments.cancel_ask.trial', { role });
    if (s.status === 'past_due') return t('web.payments.cancel_ask.past_due', { role });
    return t('web.payments.cancel_ask.until', { role, date: day(s.current_period_end) });
}

function SubscriptionRow(props: { sub: Subscription; whose: string | null; onChanged: (s: Subscription) => void }): JSX.Element {
    const [asked, setAsked] = createSignal<HTMLElement | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    let row: HTMLLIElement | undefined;
    const s = () => props.sub;
    const changed = (now: Subscription) => {
        props.onChanged(now);
        setSaid(nextWords(now));
        // The button pressed is another now, or none: focus stays in the row.
        queueMicrotask(focusRow);
    };
    const focusRow = () => (row?.querySelector<HTMLElement>('button') ?? row)?.focus();
    /** The dialog gives focus back to the button that opened it, which cancelling may have taken away. */
    const closed = () => {
        setAsked(null);
        requestAnimationFrame(() => row?.isConnected && !row.contains(document.activeElement) && focusRow());
    };
    const resume = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            changed(await resumeSubscription(s().id));
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    const pill = () => (s().status === 'ended' ? '' : s().cancel_at_period_end ? 'ending' : startsLater(s()) ? 'waiting' : s().status);
    return (
        <li class="pay-row" ref={(el: HTMLLIElement) => (row = el)} tabindex="-1" data-ui="payment-subscription" data-subscription={s().id} data-status={s().status} data-ending={s().cancel_at_period_end ? 'true' : 'false'}>
            <div class="pay-row-line">
                <div class="pay-row-words">
                    <p class="pay-row-title">
                        <span>{s().title}</span>
                        <span class={`u-pill ${pill() === 'past_due' ? 'warn' : pill() === '' || pill() === 'ending' ? '' : 'accent'}`}>{t(`web.payments.sub.status.${pill() || 'ended'}`)}</span>
                    </p>
                    <p>{price({ ...s(), period: s().period, recurring: true })}</p>
                    <p class={s().status === 'past_due' ? 'pay-warn small' : 'muted small'} data-ui="payment-next">
                        {nextWords(s())}
                    </p>
                    <Show when={props.whose}>{(name) => <p class="muted small">{t('web.payments.whose', { name: name() })}</p>}</Show>
                </div>
                <Show when={s().status !== 'ended'}>
                    <Show
                        when={s().cancel_at_period_end}
                        fallback={
                            <button type="button" class="button small" data-ui="payment-cancel" aria-label={t('web.payments.cancel_named', { role: s().title })} onClick={(e) => setAsked(e.currentTarget)}>
                                {t('web.payments.cancel')}
                            </button>
                        }
                    >
                        <button type="button" class="button small" data-ui="payment-resume" aria-label={t('web.payments.resume_named', { role: s().title })} aria-disabled={busy() ? 'true' : undefined} onClick={() => void resume()}>
                            {t('web.payments.resume')}
                        </button>
                    </Show>
                </Show>
            </div>
            <p class="visually-hidden" role="status">
                {said()}
            </p>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="payment-problem">
                    {problemText(error())}
                </p>
            </Show>
            <Show when={asked()}>
                <Loading>
                    <Confirm
                        title={t('web.payments.cancel_ask', { role: s().title })}
                        text={cancelWords(s())}
                        confirm={t('web.payments.cancel')}
                        keep={t('web.payments.keep')}
                        danger
                        opener={asked()}
                        onConfirm={async () => changed(await cancelSubscription(s().id))}
                        onClosed={closed}
                    />
                </Loading>
            </Show>
        </li>
    );
}

function OrderRow(props: { order: Order; whose: string | null }): JSX.Element {
    const o = () => props.order;
    const status = () => statusWord(o());
    return (
        <li class="pay-row" data-ui="payment-order-row" data-order={o().id} data-status={status()}>
            <div class="pay-row-line">
                <div class="pay-row-words">
                    <p class="pay-row-title">
                        <a href={orderPath(o().id)}>{o().title}</a>
                        <span class={`u-pill ${status() === 'paid' ? 'ok' : status() === 'pending' || status() === 'free' ? 'accent' : ''}`}>{t(`web.payments.status.${status()}`)}</span>
                    </p>
                    <p>{price({ ...o(), period: o().period ?? null })}</p>
                    <Show when={o().refunded_amount && status() !== 'refunded'}>
                        <p class="small" data-ui="payment-refunded">
                            {t('web.payments.partly_refunded', { amount: amount(o().refunded_amount, o().currency) })}
                        </p>
                    </Show>
                    <p class="muted small">{[day(o().created_at), props.whose ? t('web.payments.whose', { name: props.whose }) : ''].filter(Boolean).join(' · ')}</p>
                </div>
            </div>
        </li>
    );
}
