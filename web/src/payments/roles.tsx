/**
 * `/payments/roles`: the roles on sale (`listRoleOffers`), a card for each
 * with its prices, and beside them what the acting profile has now and what
 * each price would do (`getPaymentStanding`): start now, be added to what
 * they have, wait until a day, or replace the role they have. Buying opens
 * the order (`createCheckout`) and leaves for the provider's page, which
 * sends the buyer back to the order's own page (order.tsx).
 *
 * A role renewed by a subscription whose last charge failed is one held
 * until a day, not one that renews on it: the standing says neither, so the
 * subscriptions are read for a member who holds a renewed one.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { Icon } from '../frame/icon';
import { useTitle } from '../frame/title';
import { BARE, PageHeader } from '../member/page-header';
import { NotFound } from '../pages/not-found';
import { Failed } from '../settings/parts';
import { Wait } from '../ui/wait';
import { allSubscriptions, loadOffers, loadStanding, startCheckout } from './api';
import { byRole, safeCheckout, unpaid, type Offer, type PriceStanding, type RoleOffers, type RoleStanding, type Standing, type Subscription } from './model';
import { day, price, withWords } from './words';

/** Refusals after which what the page says is out of date. */
const STALE = new Set(['price_off', 'role_held', 'subscribed', 'role_not_for_sale', 'not_found']);

const HEADER = { ...BARE, title_key: 'web.payments.roles.title', title_visible: true, icon: 'credit-card' };

export function RolesPage(props: { me: Me }): JSX.Element {
    useTitle(() => t('web.payments.roles.title'));
    const [shown, setShown] = createSignal<{ roles: RoleOffers[]; standing: Standing; subs: Subscription[] } | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    /** The price being bought: one at a time, and none again until the page is left or it failed. */
    const [buying, setBuying] = createSignal<string | null>(null);
    const [refused, setRefused] = createSignal<{ offer: string; words: string } | null>(null);
    /** What the acting profile has, with its subscriptions where one renews a role. */
    const mine = async (): Promise<[Standing, Subscription[]]> => {
        const standing = await loadStanding(props.me.account.id);
        const subs = standing.roles.some((r) => r.renews) ? await allSubscriptions() : [];
        return [standing, subs.filter((s) => s.profile_id === props.me.active_profile_id)];
    };
    const load = async () => {
        setFailure(null);
        try {
            const [offers, [standing, subs]] = await withWords(Promise.all([loadOffers(), mine()]));
            setShown({ roles: byRole(offers), standing, subs });
        } catch (e) {
            setFailure(e);
        }
    };
    queueMicrotask(() => void load());
    // Back from the provider's page to this one as the browser kept it: the press is over.
    const back = (e: PageTransitionEvent) => {
        if (!e.persisted) return;
        setBuying(null);
        void load();
    };
    window.addEventListener('pageshow', back);
    onCleanup(() => window.removeEventListener('pageshow', back));
    /** Why a price was refused, once it is off the page with its row: said over the others instead. */
    const lost = () => {
        const r = refused();
        return r && !shown()?.roles.some((g) => g.offers.some((o) => o.id === r.offer)) ? r.words : '';
    };
    const allowed = () => props.me.permissions.includes('payments.buy');

    const buy = async (offer: Offer) => {
        if (buying()) return;
        setBuying(offer.id);
        setRefused(null);
        try {
            const { url } = await startCheckout(offer.id);
            const to = safeCheckout(url);
            if (!to) throw new Problem(0, 'payment_provider_unavailable');
            window.location.assign(to);
        } catch (e) {
            setBuying(null);
            setRefused({ offer: offer.id, words: problemText(e) });
            if (e instanceof Problem && STALE.has(e.code)) void load();
        }
    };

    return (
        <Show
            when={shown()}
            fallback={
                <Show when={failure()} fallback={<Wait class="page layout-page" ui="payments-wait" />}>
                    {(f) => (
                        <div class="page layout-page" data-layout="single" data-width="wide">
                            <PageHeader header={HEADER} />
                            <section class="card">
                                <Failed error={f()} retry={load} />
                            </section>
                        </div>
                    )}
                </Show>
            }
        >
            {(s) => (
                <Show when={(s().standing.selling && s().roles.length) || lost()} fallback={<NotFound />}>
                    <div class="page layout-page" data-layout="single" data-width="wide" data-ui="payment-roles">
                        <PageHeader
                            header={HEADER}
                            buttons={
                                s().standing.has_orders
                                    ? (size) => (
                                          <a class={`button ${size()}`} href="/settings/payments" data-ui="payments-mine">
                                              <Icon name="credit-card" />
                                              <span class="page-head-label">{t('web.payments.mine')}</span>
                                          </a>
                                      )
                                    : undefined
                            }
                        />
                        <p class="muted pay-about">{t('web.payments.roles.about')}</p>
                        <Show when={lost()}>
                            {(words) => (
                                <p class="form-error" role="alert" tabindex="-1" data-ui="payment-problem" ref={(el: HTMLElement) => requestAnimationFrame(() => el.focus())}>
                                    {words()}
                                </p>
                            )}
                        </Show>
                        <Show when={!allowed()}>
                            <p class="pay-note" data-ui="payments-refused">
                                {t(props.me.profiles.length ? 'web.payments.not_allowed' : 'problem.profile_required')}
                            </p>
                        </Show>
                        <div class="pay-roles">
                            <For each={s().roles} keyed={(r) => r.role}>
                                {(r) => (
                                    <RoleCard
                                        role={r()}
                                        standing={s().standing}
                                        subs={s().subs}
                                        allowed={allowed()}
                                        buying={buying()}
                                        refused={refused()}
                                        onBuy={(o) => void buy(o)}
                                    />
                                )}
                            </For>
                        </div>
                    </div>
                </Show>
            )}
        </Show>
    );
}

/** What the member has of a role now, in a few words; `failed`, its last charge did. */
export function heldWords(s: RoleStanding, failed: boolean): string {
    if (s.starts_at) return t('web.payments.held.from', { date: day(s.starts_at) });
    if (!s.until) return t('web.payments.held.for_good');
    return t(failed ? 'web.payments.held.past_due' : s.renews ? 'web.payments.held.renews' : 'web.payments.held.until', { date: day(s.until) });
}

function RoleCard(props: {
    role: RoleOffers;
    standing: Standing;
    subs: Subscription[];
    allowed: boolean;
    buying: string | null;
    refused: { offer: string; words: string } | null;
    onBuy: (offer: Offer) => void;
}): JSX.Element {
    const heading = () => `pay-role-${props.role.role}`;
    const held = () => props.standing.roles.filter((r) => r.role === props.role.role);
    const renewsAnother = () => props.standing.roles.some((r) => r.role !== props.role.role && r.renews);
    const of = (o: Offer) => props.standing.prices.find((p) => p.id === o.id);
    return (
        <section class="card pay-role" aria-labelledby={heading()} data-ui="payment-role" data-role={props.role.role}>
            <div class="pay-role-head">
                <h2 id={heading()}>{props.role.title}</h2>
                <For each={held()}>
                    {(h) => {
                        const failed = unpaid(h, props.subs);
                        return (
                            <span class={`u-pill ${failed ? 'warn' : 'accent'}`} data-ui="payment-held">
                                {heldWords(h, failed)}
                            </span>
                        );
                    }}
                </For>
            </div>
            <Show when={props.role.about}>
                <p class="muted">{props.role.about}</p>
            </Show>
            <ul class="rows pay-offers">
                <For each={props.role.offers} keyed={(o) => o.id}>
                    {(o) => <OfferRow offer={o()} standing={of(o())} stops={renewsAnother()} role={props.role.title} allowed={props.allowed} busy={props.buying} refused={props.refused?.offer === o().id ? props.refused.words : ''} onBuy={() => props.onBuy(o())} />}
                </For>
            </ul>
        </section>
    );
}

function OfferRow(props: { offer: Offer; standing: PriceStanding | undefined; stops: boolean; role: string; allowed: boolean; busy: string | null; refused: string; onBuy: () => void }): JSX.Element {
    const words = () => price({ ...props.offer, period: props.offer.period ?? null });
    const free = () => props.standing?.trial_days ?? 0;
    const buying = () => props.standing?.buying;
    const sold = () => buying() !== 'held' && buying() !== 'subscribed';
    const what = () => {
        const b = buying();
        if (!b) return '';
        const key = props.offer.recurring && (b === 'starts_now' || b === 'waits') ? `${b}.recurring` : b;
        const words = t(`web.payments.buying.${key}`, { date: day(props.standing?.starts_at) });
        // Buying another role ends the one renewed now, which they should know before they pay.
        return props.stops && (b === 'waits' || b === 'replaces') ? `${words} ${t('web.payments.buying.stops')}` : words;
    };
    const label = () => t(free() ? 'web.payments.try' : props.offer.recurring ? 'web.payments.subscribe' : 'web.payments.buy');
    return (
        <li class="pay-offer" data-ui="payment-offer" data-offer={props.offer.id} data-buying={buying()}>
            <div class="pay-offer-line">
                <div class="pay-offer-words">
                    <p class="pay-price">{words()}</p>
                    <Show when={free()}>
                        <p data-ui="payment-trial">{t('web.payments.trial', { count: free() })}</p>
                    </Show>
                    <Show when={what()}>
                        <p class={buying() === 'replaces' ? 'pay-warn small' : 'muted small'} data-ui="payment-outcome">
                            {what()}
                        </p>
                    </Show>
                </div>
                <Show when={sold() && props.allowed}>
                    <button
                        type="button"
                        class="button primary"
                        data-ui="payment-buy"
                        aria-label={`${label()}: ${props.role}, ${words()}`}
                        aria-disabled={props.busy ? 'true' : undefined}
                        aria-busy={props.busy === props.offer.id ? 'true' : undefined}
                        onClick={() => props.onBuy()}
                    >
                        {label()}
                    </button>
                </Show>
                <Show when={buying() === 'subscribed'}>
                    <a class="button" href="/settings/payments">
                        {t('web.payments.manage')}
                    </a>
                </Show>
            </div>
            <Show when={props.refused}>
                <p class="form-error" role="alert" data-ui="payment-problem">
                    {props.refused}
                </p>
            </Show>
        </li>
    );
}
