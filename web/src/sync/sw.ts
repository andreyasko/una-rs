/**
 * The service worker (docs/web-offline.md, "The service worker"): it lets a member's browser open the app with no
 * network, from the bare shell and the build's files it keeps, the page itself then drawn from the account's store
 * (app/offline.tsx). A member's page registers it after the first paint (app/realtime.ts); a guest never does, and
 * one a session left goes when the page finds nobody signed in (app/local.ts).
 *
 * - **Installing** keeps, in one cache named by this build, the bare shell (`/app-shell`, fetched without cookies,
 *   refused if it carries anyone's answers), the sync worker's script and the build's hashed files but Studio's
 *   (those a page already has come from the browser's cache, or the last build's cache), six at a time. It takes
 *   over only once all of them are in: an install that fails leaves the last worker in place, and the next try goes
 *   on from what this one kept. It takes over at once, and deletes every other build's cache.
 * - **A page** is the network's, as it was before there was a worker (navigation preload, so it waits for no
 *   worker to start), and is never kept: a member's shell carries their first answers. Only when the network
 *   doesn't answer, and the page is one the store keeps that the gate answers (sw-rules.ts's `OFFLINE_PAGES`), is
 *   it the kept shell. A page the network answered fetches the kept shell again behind it once that is an hour old.
 * - **A hashed file** comes from the cache, else the network, and is kept. **The sync worker's script** is the
 *   network's, else the kept copy, with the policy it was answered with.
 * - Nothing else is answered here: the API, the socket, other files.
 *
 * A new build's script differs from this one by its build id and its list, so the browser installs it at the next
 * page's check (`updateViaCache: 'none'`): a reload after a deploy is the new build's, online or not.
 *
 * scripts/build-sw.mjs builds this file into dist/sw.js, with the build's id and its list of files.
 */
import { bareShell, cacheable, CACHE_PREFIX, offlinePage, plan, SHELL, staleCaches, WORKER } from './sw-rules';

declare const __UNA_BUILD__: string;
declare const __UNA_PRECACHE__: string[];

// The worker's own globals, written out: the app's typings are the page's (the DOM's), and the webworker library
// beside them would retype the page's events.
type ExtendableEvent = Event & { waitUntil(promise: Promise<unknown>): void };
type FetchEvent = ExtendableEvent & { request: Request; preloadResponse: Promise<Response | undefined>; respondWith(answer: Promise<Response>): void };
type Scope = {
    location: Location;
    registration: { navigationPreload?: { enable(): Promise<void> } };
    clients: { claim(): Promise<void> };
    skipWaiting(): Promise<void>;
    addEventListener(type: 'install' | 'activate', listener: (e: ExtendableEvent) => void): void;
    addEventListener(type: 'fetch', listener: (e: FetchEvent) => void): void;
};
const sw = self as unknown as Scope;
const CACHE = `${CACHE_PREFIX}${__UNA_BUILD__}`;
/** How often, at most, a page the network answered refreshes the kept shell (a new gate list, the same build). */
const SHELL_EVERY_MS = 60 * 60 * 1000;
/** Files fetched at once while installing: a browser's connections to one host, and well under the server's cap a client. */
const AT_ONCE = 6;

async function keepShell(cache: Cache): Promise<void> {
    const answer = await fetch(SHELL, { credentials: 'omit', cache: 'no-cache' });
    if (!bareShell(answer, await answer.clone().text())) throw new Error('the shell is not the bare one');
    await cache.put(SHELL, answer);
}

async function precache(): Promise<void> {
    const cache = await caches.open(CACHE);
    await keepShell(cache);
    const worker = await fetch(WORKER, { cache: 'no-cache' });
    if (!cacheable(worker)) throw new Error(`${WORKER}: ${worker.status}`);
    await cache.put(WORKER, worker);
    // A file the last build had is the same bytes under the same name: taken from its cache, not the network. A few
    // at a time; one an install got before it failed is kept, and the next try goes on from there.
    const queue = [...__UNA_PRECACHE__];
    const next = async (): Promise<void> => {
        for (let url = queue.shift(); url !== undefined; url = queue.shift()) {
            if (await cache.match(url)) continue;
            const answer = (await caches.match(url)) ?? (await fetch(url));
            if (!cacheable(answer)) throw new Error(`${url}: ${answer.status}`);
            await cache.put(url, answer);
        }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, next));
}

/** The kept shell, fetched again when it is over an hour old by its own `Date` (a gate list changed, the same build). */
async function refreshShell(): Promise<void> {
    const cache = await caches.open(CACHE);
    const kept = await cache.match(SHELL);
    const at = Date.parse(kept?.headers.get('date') ?? '');
    if (kept && Number.isFinite(at) && Date.now() - at < SHELL_EVERY_MS) return;
    await keepShell(cache);
}

sw.addEventListener('install', (e) => {
    e.waitUntil(precache().then(() => sw.skipWaiting()));
});

sw.addEventListener('activate', (e) => {
    e.waitUntil(
        (async () => {
            await Promise.all(staleCaches(await caches.keys(), CACHE).map((name) => caches.delete(name)));
            await sw.registration.navigationPreload?.enable().catch(() => {});
            await sw.clients.claim();
        })(),
    );
});

async function page(e: FetchEvent): Promise<Response> {
    try {
        const answer = (await e.preloadResponse) ?? (await fetch(e.request));
        if (answer.ok) e.waitUntil(refreshShell().catch(() => {}));
        return answer;
    } catch {
        const shell = await (await caches.open(CACHE)).match(SHELL);
        if (shell && offlinePage(new URL(e.request.url).pathname, await shell.clone().text())) return shell;
        // The network's failure, as the page would have met it with no worker: the browser's own error page.
        return Response.error();
    }
}

async function asset(request: Request): Promise<Response> {
    const kept = await caches.match(request.url);
    if (kept) return kept;
    let answer: Response;
    try {
        answer = await fetch(request);
    } catch {
        return Response.error();
    }
    // Into the build's cache while it is there: one a guest's page deleted (app/local.ts, `forgetServiceWorker`) stays
    // gone. That page is still this worker's until it leaves, and a chunk it loads later (the view transitions' helper,
    // asked for once the page is up) would otherwise make the cache again.
    if (cacheable(answer) && (await caches.has(CACHE))) {
        const cache = await caches.open(CACHE);
        await cache.put(request.url, answer.clone()).catch(() => {});
    }
    return answer;
}

async function worker(request: Request): Promise<Response> {
    try {
        return await fetch(request);
    } catch {
        return (await (await caches.open(CACHE)).match(WORKER)) ?? Response.error();
    }
}

sw.addEventListener('fetch', (e) => {
    switch (plan(e.request, sw.location.origin)) {
        case 'page':
            return e.respondWith(page(e));
        case 'asset':
            return e.respondWith(asset(e.request));
        case 'worker':
            return e.respondWith(worker(e.request));
    }
});
