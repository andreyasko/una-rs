/**
 * What payments' pages work out from una-rs's answers: a role's prices in
 * order, what an order has come to, and when a pending one is asked about
 * again. Pure: scripts/test-payments.mjs runs it in Node.
 */
import type { Schemas } from '../app/api';

export type Offer = Schemas['RoleOffer'];
export type Standing = Schemas['PaymentStanding'];
export type PriceStanding = Schemas['PriceStanding'];
export type RoleStanding = Schemas['RoleStanding'];
export type Order = Schemas['Order'];
export type OrderTerm = Schemas['OrderTerm'];
export type Subscription = Schemas['Subscription'];
export type Period = Schemas['Period'];

export type RoleOffers = { role: string; title: string; about: string; offers: Offer[] };

const DAYS = { day: 1, week: 7, month: 30.44, year: 365.25 } as const;
/** How long a price's term is, to order a role's prices by; for good is the longest. */
const span = (p: Period | null | undefined) => (p ? DAYS[p.unit] * p.count : Infinity);

/** The offers grouped by role, in the order una-rs gives roles; a role's prices from the shortest term to for good. */
export function byRole(offers: readonly Offer[]): RoleOffers[] {
    const roles = new Map<string, RoleOffers>();
    for (const o of offers) {
        const group = roles.get(o.role) ?? { role: o.role, title: o.role_title, about: o.role_description, offers: [] };
        group.offers.push(o);
        roles.set(o.role, group);
    }
    for (const g of roles.values()) g.offers.sort((a, b) => compare(span(a.period), span(b.period)) || a.amount - b.amount);
    return [...roles.values()];
}
const compare = (a: number, b: number) => (a === b ? 0 : a < b ? -1 : 1);

/**
 * What an order has come to, as its page says it:
 * - `checking`: not settled yet, and being asked about;
 * - `left`: the buyer came back without paying; `pending`: asked enough, not settled;
 * - `expired`, `failed`: closed with nothing paid, or the payment didn't go through;
 * - `paid`: the role is theirs; `waits`: it starts when another ends; `later`: a subscription charged first later;
 * - `stopped`: such a subscription stopped before that charge, so it never starts;
 * - `past_due`: its subscription's last charge failed, and is tried again;
 * - `ended`: what it gave is over; `undelivered`: paid, and nothing given (staff must settle it);
 * - `refunded`: all of it was given back.
 */
export type OrderState = 'checking' | 'left' | 'pending' | 'expired' | 'failed' | 'paid' | 'waits' | 'later' | 'stopped' | 'past_due' | 'ended' | 'undelivered' | 'refunded';

export function orderState(order: Order, gave: { term: OrderTerm['term']; sub: Subscription | null }, asking: { now: boolean; cancelled: boolean }, now = Date.now()): OrderState {
    if (order.status === 'pending') return asking.now ? 'checking' : asking.cancelled ? 'left' : 'pending';
    if (order.status !== 'paid') return order.status;
    if (order.refunded_amount >= order.amount) return 'refunded';
    const { term, sub } = gave;
    // A subscription the seller refused ended too, and gave nothing.
    if (!term && !order.starts_at) return 'undelivered';
    if (sub?.status === 'ended') return 'ended';
    if (sub?.status === 'past_due') return 'past_due';
    // One that started since gave the role with its renewals, which are orders of their own.
    if (!term) return sub && sub.status !== 'trialing' ? 'paid' : sub?.cancel_at_period_end ? 'stopped' : 'later';
    if (term.ended_at || (term.ends_at && !order.recurring && Date.parse(term.ends_at) <= now)) return 'ended';
    return term.waits ? 'waits' : 'paid';
}

/**
 * Whether an order's checkout charged nothing: a subscription's with free
 * days, or whose first charge is later. Each charge that follows is an order
 * of its own, so this one has no payment to give back.
 */
export const chargedNothing = (o: Pick<Order, 'recurring' | 'trial_days' | 'starts_at'>): boolean => o.recurring && (o.trial_days > 0 || !!o.starts_at);

/** An order's status as lists say it: a paid one given back in full is refunded, and one that charged nothing isn't "paid". */
export const statusWord = (o: Order): Order['status'] | 'refunded' | 'free' => (o.status !== 'paid' ? o.status : o.refunded_amount >= o.amount ? 'refunded' : chargedNothing(o) ? 'free' : 'paid');

/** How long after each answer an order still pending is asked about again; then the person asks. */
export const ASK_AGAIN_MS: readonly number[] = [1500, 2500, 4000, 6000, 10000];

/** Whether the provider's page may be gone to: an http or https address, never a script. */
export function safeCheckout(url: string): string | null {
    try {
        const to = new URL(url);
        return to.protocol === 'https:' || to.protocol === 'http:' ? to.href : null;
    } catch {
        return null;
    }
}

/** Whether a subscription's first charge is still ahead, when the role it waits for ends. */
export const startsLater = (s: Pick<Subscription, 'starts_at'>, now = Date.now()): boolean => !!s.starts_at && Date.parse(s.starts_at) > now;

/**
 * Whether the role held is one whose last charge failed: una-rs says that it renews, and `until` is then the day it
 * is lost, not the next charge. Of several subscriptions, `subs` being the profile's, one that is paid ends its period
 * on the day its role says.
 */
export function unpaid(held: RoleStanding, subs: readonly Subscription[], now = Date.now()): boolean {
    if (!held.renews || held.starts_at || !held.until) return false;
    const until = Date.parse(held.until);
    const live = subs.filter((s) => s.status !== 'ended' && !s.cancel_at_period_end && !startsLater(s, now));
    return live.some((s) => s.status === 'past_due') && !live.some((s) => s.status !== 'past_due' && Date.parse(s.current_period_end) === until);
}

/** Whether cancelling ends a subscription at once: nothing has been paid for yet (its trial, or it starts later). */
export const endsNow = (s: Subscription, now = Date.now()): boolean => s.status === 'trialing' || startsLater(s, now);
