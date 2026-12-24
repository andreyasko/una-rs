/**
 * What this browser keeps of a member, and how it is let go (docs/web-offline.md, "Wiping"): the account's store
 * (its own OPFS directory, `.una-sync-<account>`, which the sync worker opens), the service worker with its caches
 * of the app's own files, and the pointer a page opened offline starts from (`una.offline`: who was signed in,
 * and a digest of the session's CSRF cookie, so a page of another session, or of none, draws nothing).
 *
 * - Signing out removes all three. Another account signing in on this browser removes every other account's
 *   directory (`sweep`, at each worker's start). The session ending otherwise (a 401) drops the pointer and the
 *   service worker, so nothing is drawn offline and a guest's pages are as they were, and keeps the directory
 *   for the same account's next sign-in (5.3's writes wait there for it).
 * - The service worker's caches hold nothing of anyone: the bare shell and the build's files, the same for
 *   every visitor (sync/sw.ts). Per-account data lives only in the account's directory.
 *
 * Every step may fail (no OPFS, a private window, a worker still holding the store's handles a moment): each is
 * tried again for a while, and the next start or sign-in sweeps what is left.
 *
 * In the desktop app (docs/desktop.md) the account's store is a file the app keeps, in a directory of the account's
 * own in its data directory, which these remove through the app as they remove an OPFS directory here.
 */
import { csrfCookie } from './api';
import { recall, remember } from './storage';
import type { Who } from '../sync/protocol';

/** The pointer a page opened offline starts from. */
export const POINTER = 'una.offline';
/** The prefix of the account stores' directories, and of the service worker's caches (sync/sw.ts). */
export const STORE_PREFIX = '.una-sync-';
export const CACHE_PREFIX = 'una-app-';
/** The service worker's script, at one path in every build. */
export const SW_SCRIPT = '/sw.js';
/** How long removing a store waits for the worker that held it to let its access handles go. */
const REMOVE_FOR_MS = 5000;

export type Pointer = Who & { session: string };

const ACCOUNT = /^[0-9A-Za-z_-]{1,64}$/;
export const storeDir = (account: string) => `${STORE_PREFIX}${account}`;

type Tauri = { __TAURI_INTERNALS__?: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> } };
/** Whether the page runs in the desktop app, whose native core keeps the store (docs/desktop.md). */
export const desktop = () => typeof (globalThis as Tauri).__TAURI_INTERNALS__?.invoke === 'function';
/** One of the desktop app's commands; it refuses any to a page of another origin than its server's. */
export const invoke = <T>(cmd: string, args?: Record<string, unknown>) => (globalThis as Tauri).__TAURI_INTERNALS__!.invoke(cmd, args) as Promise<T>;

/** A digest of the session's CSRF cookie, which changes with every session: what ties the pointer to this one. */
export async function sessionTag(cookie: string | null = csrfCookie()): Promise<string | null> {
    if (!cookie || typeof crypto?.subtle?.digest !== 'function') return null;
    const bytes = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(cookie)));
    return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** Notes who is signed in here, for this session: written as their stream starts. */
export async function writePointer(who: Who): Promise<void> {
    const session = await sessionTag().catch(() => null);
    if (session && ACCOUNT.test(who.account)) remember(POINTER, JSON.stringify({ ...who, session } satisfies Pointer));
}

export function readPointer(): Pointer | null {
    try {
        const p = JSON.parse(recall(POINTER) ?? 'null') as Partial<Pointer> | null;
        return p && typeof p.account === 'string' && ACCOUNT.test(p.account) && typeof p.profile === 'string' && typeof p.session === 'string'
            ? { account: p.account, profile: p.profile, session: p.session }
            : null;
    } catch {
        return null;
    }
}

export const dropPointer = () => remember(POINTER, null);

/** The pointer, when it is this session's: a page with another session's cookie, or none, gets null. */
export async function pointerHere(): Promise<Pointer | null> {
    const p = readPointer();
    if (!p) return null;
    const now = await sessionTag().catch(() => null);
    return now !== null && now === p.session ? p : null;
}

type Listing = FileSystemDirectoryHandle & { keys(): AsyncIterableIterator<string> };

async function root(): Promise<Listing | null> {
    try {
        return (await navigator.storage.getDirectory()) as Listing;
    } catch {
        return null;
    }
}

/**
 * Removes an account's store, trying again while a worker that held its files lets them go: its OPFS directory, and
 * in the desktop app its file there too (false while its worker still has it open).
 */
async function remove(dir: Listing | null, account: string): Promise<boolean> {
    const until = Date.now() + REMOVE_FOR_MS;
    let opfs = !dir;
    let native = !desktop();
    for (;;) {
        try {
            if (!opfs) await dir!.removeEntry(storeDir(account), { recursive: true });
            opfs = true;
        } catch (e) {
            if ((e as DOMException)?.name === 'NotFoundError') opfs = true;
        }
        try {
            native ||= await invoke<boolean>('sync_remove', { account });
        } catch {
            // Tried again below.
        }
        if (opfs && native) return true;
        if (Date.now() > until) return false;
        await new Promise((r) => setTimeout(r, 100));
    }
}

/** The account stores this browser (or the desktop app) holds, by account id. */
export async function storesHere(): Promise<string[]> {
    const found: string[] = desktop() ? await invoke<string[]>('sync_stores').catch(() => []) : [];
    const dir = await root();
    if (!dir || typeof dir.keys !== 'function') return found;
    try {
        for await (const name of dir.keys()) if (name.startsWith(STORE_PREFIX)) found.push(name.slice(STORE_PREFIX.length));
    } catch {
        // Nothing listed: nothing removed.
    }
    return [...new Set(found)];
}

/** Removes every account's store but `keep`'s (none: all of them). */
export async function sweep(keep: string | null): Promise<void> {
    const dir = await root();
    if (!dir && !desktop()) return;
    for (const account of await storesHere()) if (account !== keep) await remove(dir, account);
}

/** Whether `account`'s store is here: the app's, in the desktop app, where its worker opens that one. */
export async function hasStore(account: string): Promise<boolean> {
    if (desktop()) return ACCOUNT.test(account) && invoke<boolean>('sync_has', { account }).catch(() => false);
    const dir = await root();
    if (!dir || !ACCOUNT.test(account)) return false;
    try {
        await dir.getDirectoryHandle(storeDir(account));
        return true;
    } catch {
        return false;
    }
}

/** Registers the service worker, for a member whose browser runs the sync worker (realtime.ts, after first paint). */
export function registerServiceWorker(): void {
    if (!('serviceWorker' in navigator)) return;
    void navigator.serviceWorker.register(SW_SCRIPT, { scope: '/', updateViaCache: 'none' }).catch((e: unknown) => console.warn('offline: the service worker did not register', e));
}

/** The service worker and its caches, gone: a guest's pages are as they were before any member signed in here. */
export async function forgetServiceWorker(): Promise<void> {
    try {
        const registrations = (await navigator.serviceWorker?.getRegistrations()) ?? [];
        await Promise.all(registrations.map((r) => r.unregister()));
    } catch {
        // None to forget.
    }
    try {
        const names = await caches.keys();
        await Promise.all(names.filter((n) => n.startsWith(CACHE_PREFIX)).map((n) => caches.delete(n)));
    } catch {
        // No caches here.
    }
}

/** Accounts whose store a sign-out couldn't remove yet (a worker in another tab still held it): the next page removes them. */
export const WIPE = 'una.wipe';
const pending = (): string[] => {
    try {
        const list = JSON.parse(recall(WIPE) ?? '[]') as unknown;
        return Array.isArray(list) ? list.filter((a): a is string => typeof a === 'string' && ACCOUNT.test(a)) : [];
    } catch {
        return [];
    }
};
const setPending = (list: string[]) => remember(WIPE, list.length ? JSON.stringify([...new Set(list)]) : null);

/** Signed out: nothing of the account stays (the realtime stream is stopped first, which ends the worker). */
export async function wipeOffline(account: string | null): Promise<void> {
    dropPointer();
    // The outbox went with the store: nothing waits for a sign-in (app/outbox.ts's note).
    remember('una.outbox', null);
    // Nor what the settings menu was drawn with (payments/api.ts).
    remember('una.payments', null);
    const own = account && ACCOUNT.test(account) ? account : null;
    // Noted first: a tab closed before the removal finishes leaves it for the next page.
    if (own) setPending([...pending(), own]);
    const removed = await Promise.all([forgetServiceWorker(), own ? root().then((dir) => (!!dir || desktop()) && remove(dir, own)) : true, sweep(null)]);
    if (own && removed[1]) setPending(pending().filter((a) => a !== own));
}

/**
 * Removes the stores a sign-out left (`WIPE`): at a guest's page, and before a leader starts its worker, which holds
 * no store then, so nothing has their files open but a worker that is closing, which `remove` waits out.
 */
export async function wipePending(): Promise<void> {
    const list = pending();
    if (!list.length) return;
    const dir = await root();
    if (!dir && !desktop()) return;
    const left: string[] = [];
    for (const account of list) if (!(await remove(dir, account))) left.push(account);
    setPending(left);
}

/** The session ended without a sign-out here (a 401, a sign-out in another browser): nothing drawn offline, no service worker; the store waits. */
export async function sessionGone(): Promise<void> {
    dropPointer();
    await forgetServiceWorker();
}
