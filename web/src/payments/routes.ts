/**
 * Which of payments' addresses is which (docs/payments.md, "The pages"):
 * `/payments/roles`, the roles on sale, and `/payments/orders/{id}`, one
 * order, where the provider sends the buyer back. The member's page reads it
 * on every address, so it is apart from the rest and tiny.
 * Pure, with no imports: scripts/test-payments.mjs runs it in Node.
 */

export const ROLES_PATH = '/payments/roles';

export type Screen = { kind: 'roles' } | { kind: 'order'; id: string; cancelled: boolean };

/** The payments screen at `path` (with `search`, the query), or null for any other address. */
export function paymentsAt(path: string, search = ''): Screen | null {
    const p = path.length > 1 ? path.replace(/\/+$/, '') : path;
    if (p === ROLES_PATH) return { kind: 'roles' };
    const order = /^\/payments\/orders\/(\d{1,19})$/.exec(p);
    return order ? { kind: 'order', id: order[1]!, cancelled: new URLSearchParams(search).get('cancelled') === '1' } : null;
}

export const orderPath = (id: string) => `/payments/orders/${id}`;
