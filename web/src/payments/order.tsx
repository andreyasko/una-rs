/**
 * `/payments/orders/{id}`: one of the member's orders, where the provider
 * sends the buyer back. A pending order is confirmed with the provider
 * first (`confirmOrder`), `?cancelled=1` or not: the query says only which
 * way the buyer left the provider's page, never whether they paid. One
 * still pending is asked about again a few times, further and further
 * apart, then the person asks. A paid one says what it gave and from when
 * (`getOrderTerm`, and its subscription's next charge), and the member's
 * own permissions are read again, since the role may have added some.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { loadMe } from '../app/session';
import { useTitle } from '../frame/title';
import { BARE, PageHeader } from '../member/page-header';
import type { Crumb } from '../member/crumbs';
import { NotFound } from '../pages/not-found';
import { Failed } from '../settings/parts';
import { Busy, Wait } from '../ui/wait';
import { allSubscriptions, askOffered, confirmOrder, loadOrder, loadStanding, loadTerm, selling } from './api';
import { ASK_AGAIN_MS, orderState, type Order, type OrderTerm, type Subscription } from './model';
import { ROLES_PATH } from './routes';
import { amount, day, price, withWords } from './words';

type Gave = { term: OrderTerm['term']; sub: Subscription | null };
const NOTHING: Gave = { term: null, sub: null };

/** The way back: the member's payments, whose list has this order. */
const UP: Crumb[] = [{ label: '', label_key: 'web.payments.mine', path: '/settings/payments', icon: 'credit-card' }];

export function OrderPage(props: { id: string; cancelled: boolean; me: Me }): JSX.Element {
    const [order, setOrder] = createSignal<Order | null>(null);
    const [gave, setGave] = createSignal<Gave>(NOTHING);
    const [asking, setAsking] = createSignal(false);
    /** The provider has said how the order stands: before that, nobody is told that nothing was charged. */
    const [answered, setAnswered] = createSignal(false);
    const [failure, setFailure] = createSignal<unknown>(null);
    let timer: ReturnType<typeof setTimeout> | undefined;
    let gone = false;
    onCleanup(() => {
        gone = true;
        clearTimeout(timer);
    });

    /** Shows `o` with what it gave, in one step: a paid order never says first that it gave nothing. */
    const show = async (o: Order) => {
        const [term, subs] =
            o.status === 'paid' ? await Promise.all([loadTerm(o.id), o.subscription_id ? allSubscriptions(o.subscription_id) : null]) : [null, null];
        if (gone) return;
        setGave({ term, sub: subs?.find((s) => s.id === o.subscription_id) ?? null });
        setOrder(o);
    };
    /** Asks the provider, then again while it is pending; the buyer who said they gave up is asked about once. */
    const ask = async (tries: readonly number[]) => {
        clearTimeout(timer);
        setAsking(true);
        setFailure(null);
        try {
            const o = await confirmOrder(props.id);
            if (gone) return;
            setAnswered(true);
            const wait = o.status === 'pending' ? tries[0] : undefined;
            if (o.status === 'paid') {
                void loadMe().catch(() => {});
                void loadStanding(props.me.account.id).catch(() => {});
            }
            await show(o);
            if (wait !== undefined && !gone) {
                timer = setTimeout(() => void ask(tries.slice(1)), wait);
                return;
            }
        } catch (e) {
            if (!gone) setFailure(e);
        }
        if (!gone) setAsking(false);
    };
    const load = async () => {
        setFailure(null);
        try {
            void askOffered(props.me.account.id);
            const o = await withWords(loadOrder(props.id));
            if (gone) return;
            if (o.status === 'pending') setAsking(true);
            await show(o);
            if (o.status === 'pending' && !gone) await ask(props.cancelled ? [] : ASK_AGAIN_MS);
        } catch (e) {
            if (!gone) setFailure(e);
        }
    };
    queueMicrotask(() => void load());

    const state = () => orderState(order()!, gave(), { now: asking(), cancelled: props.cancelled && answered() });
    const heading = () => (order() ? t(`web.payments.order.${state()}`, { role: order()!.title }) : t('web.payments.order.title'));
    useTitle(heading);
    /** What the state means for them, with its day or its money. */
    const text = () => {
        const o = order()!;
        const { term, sub } = gave();
        const s = state();
        if (s === 'paid') {
            if (sub?.status === 'trialing' && sub.cancel_at_period_end) return t('web.payments.order.paid.trial_ends', { date: day(sub.trial_end) });
            if (sub?.status === 'trialing') return t('web.payments.order.paid.trial', { date: day(sub.trial_end), price: amount(sub.amount, sub.currency) });
            if (sub && !sub.cancel_at_period_end) return t('web.payments.order.paid.renews', { date: day(sub.current_period_end), price: amount(sub.amount, sub.currency) });
            const until = sub?.current_period_end ?? term?.ends_at;
            return until ? t('web.payments.order.paid.until', { date: day(until) }) : t('web.payments.order.paid.for_good');
        }
        if (s === 'waits') return t('web.payments.order.waits.text', { date: day(term?.starts_at) });
        if (s === 'later') return t('web.payments.order.later.text', { date: day(o.starts_at), price: amount(o.amount, o.currency) });
        if (s === 'ended') return t('web.payments.order.ended.text', { date: day(sub?.ended_at ?? term?.ended_at ?? term?.ends_at) });
        if (s === 'refunded') return t('web.payments.order.refunded.text', { amount: amount(o.refunded_amount, o.currency) });
        // Cancelled since: tried once more or not, it doesn't go on.
        if (s === 'past_due' && sub?.cancel_at_period_end) return t('web.payments.sub.past_due.ends');
        return t(`web.payments.order.${s}.text`);
    };
    const open = () => order()!.status === 'pending';
    const missing = () => failure() instanceof Problem && (failure() as Problem).status === 404;

    return (
        <Show
            when={order()}
            fallback={
                <Show when={failure()} fallback={<Wait class="page layout-page" ui="payments-wait" />}>
                    <Show when={!missing()} fallback={<NotFound />}>
                        <div class="page layout-page" data-layout="single" data-width="wide">
                            <PageHeader header={BARE} up={UP} />
                            <section class="card">
                                <Failed error={failure()} retry={load} />
                            </section>
                        </div>
                    </Show>
                </Show>
            }
        >
            {(o) => (
                <div class="page layout-page" data-layout="sidebar_right" data-width="wide" data-ui="payment-order" data-order={o().id} data-state={state()}>
                    <PageHeader header={BARE} up={UP} />
                    <div class="layout-main">
                        <section class="card pay-order" aria-labelledby="pay-order-heading">
                            <div class="pay-state" role="status">
                                <h1 id="pay-order-heading" tabindex="-1">
                                    {heading()}
                                </h1>
                                <p>{text()}</p>
                            </div>
                            <Show when={failure()}>
                                <p class="form-error" role="alert" data-ui="payment-problem">
                                    {problemText(failure())}
                                </p>
                            </Show>
                            <div class="actions start">
                                <Show when={open()}>
                                    <button type="button" class="button" data-ui="payment-check" aria-disabled={asking() ? 'true' : undefined} onClick={() => !asking() && void ask([])}>
                                        <Show when={asking()} fallback={t('web.payments.check')}>
                                            <Busy>{t('web.payments.checking')}</Busy>
                                        </Show>
                                    </button>
                                </Show>
                                <Show when={['left', 'expired', 'failed'].includes(state()) && selling(props.me.account.id)}>
                                    <a class="button primary" href={ROLES_PATH} data-ui="payment-again">
                                        {t('web.payments.see_roles')}
                                    </a>
                                </Show>
                                <Show when={!open()}>
                                    <a class="button" href="/settings/payments" data-ui="payments-mine">
                                        {t('web.payments.mine')}
                                    </a>
                                </Show>
                            </div>
                        </section>
                    </div>
                    <aside class="layout-side">
                        <section class="card" aria-label={t('web.payments.order.title')}>
                            <dl class="facts pay-facts">
                                <dt>{t('web.payments.order.what')}</dt>
                                <dd>{o().title}</dd>
                                <dt>{t('web.payments.order.price')}</dt>
                                <dd data-ui="payment-price">{price({ ...o(), period: o().period ?? null })}</dd>
                                <Show when={o().refunded_amount}>
                                    <dt>{t('web.payments.order.given_back')}</dt>
                                    <dd data-ui="payment-refunded">{amount(o().refunded_amount, o().currency)}</dd>
                                </Show>
                                <dt>{t('web.payments.order.made')}</dt>
                                <dd>{day(o().created_at)}</dd>
                                <dt>{t('web.payments.order.number')}</dt>
                                <dd>
                                    <bdi>{o().id}</bdi>
                                </dd>
                            </dl>
                        </section>
                    </aside>
                </div>
            )}
        </Show>
    );
}
