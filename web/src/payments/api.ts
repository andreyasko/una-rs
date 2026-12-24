/**
 * What payments' pages read from una-rs, and the two flags the rest of the
 * app shows its ways in by (`offered`): whether this site sells anything to
 * this member, or they have orders. Asked once for the tab and account;
 * null until it has come, and a site with no payments never shows a trace.
 * What was answered last is kept in the browser until the account signs out
 * (`offeredBefore`), for the settings menu to draw from at once.
 */
import { createSignal } from 'solid-js';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { recall, remember } from '../app/storage';
import type { Offer, Order, OrderTerm, Standing, Subscription } from './model';

const [flags, setFlags] = createSignal<{ account: string; selling: boolean; orders: boolean } | null>(null);
let asking: { account: string; answer: Promise<unknown> } | null = null;

/** The account whose answer it is, then `:1` where payments are shown to it (app/local.ts removes it at sign-out). */
const BEFORE = 'una.payments';
const keep = (account: string, s: Standing) => {
    setFlags({ account, selling: s.selling, orders: s.has_orders });
    remember(BEFORE, `${account}:${s.selling || s.has_orders ? 1 : 0}`);
};

/** A read on a server built without payments (404): nothing is on sale and nobody has orders. Any other failure is one. */
const orNothing =
    <T,>(nothing: T) =>
    (e: unknown): T => {
        if (e instanceof Problem && e.status === 404) return nothing;
        throw e;
    };

/** The acting profile's standing, asked now; what it says of the site and the account is kept. */
export const loadStanding = async (account: string): Promise<Standing> => {
    const s = await get<Standing>('/payments/standing').catch(orNothing<Standing>({ selling: false, has_orders: false, roles: [], prices: [] }));
    keep(account, s);
    return s;
};

/** Asks whether payments are offered, once for the account; settles either way. */
export function askOffered(account: string): Promise<unknown> {
    if (asking?.account !== account) {
        const answer = loadStanding(account).catch(() => {
            if (asking?.answer === answer) asking = null;
        });
        asking = { account, answer };
    }
    return asking.answer;
}

const of = (account: string) => (flags()?.account === account ? flags() : null);
/** Whether payments are shown to this account: something is on sale, or they have orders. Null: not known yet. */
export const offered = (account: string): boolean | null => {
    const f = of(account);
    return f && (f.selling || f.orders);
};
/** The same as this browser heard it last; null when it never asked for this account. */
export const offeredBefore = (account: string): boolean | null => {
    const [whose, shown] = (recall(BEFORE) ?? '').split(':');
    return whose === account ? shown === '1' : null;
};
export const selling = (account: string): boolean => of(account)?.selling ?? false;

export const loadOffers = () => get<Offer[]>('/payments/role-prices').catch(orNothing<Offer[]>([]));
export const startCheckout = (offer: string) => send<Schemas['Checkout']>('POST', '/payments/checkout', { kind: 'roles.price', id: offer });

const order = (id: string) => `/payments/orders/${encodeURIComponent(id)}`;
export const loadOrder = (id: string) => get<Order>(order(id));
export const loadTerm = (id: string) => get<OrderTerm>(`${order(id)}/term`).then((x) => x.term);
export const confirmOrder = (id: string) => send<Order>('POST', `${order(id)}/confirm`);

const page = (path: string, cursor: string | null, limit = 20) => `${path}?limit=${limit}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`;
export const loadOrders = (cursor: string | null) => get<Schemas['Page_Order']>(page('/payments/orders', cursor));
export const loadSubscriptions = (cursor: string | null) => get<Schemas['Page_Subscription']>(page('/payments/subscriptions', cursor));
/** Every subscription of the account's, however many pages of them there are; or as far as the one `wanted`. */
export async function allSubscriptions(wanted?: string | null): Promise<Subscription[]> {
    const all: Subscription[] = [];
    let cursor: string | null = null;
    do {
        const got: Schemas['Page_Subscription'] = await get(page('/payments/subscriptions', cursor, 100));
        all.push(...got.items);
        cursor = got.next_cursor ?? null;
    } while (cursor && !all.some((s) => s.id === wanted));
    return all;
}
export const cancelSubscription = (id: string) => send<Subscription>('POST', `/payments/subscriptions/${encodeURIComponent(id)}/cancel`);
export const resumeSubscription = (id: string) => send<Subscription>('POST', `/payments/subscriptions/${encodeURIComponent(id)}/resume`);
