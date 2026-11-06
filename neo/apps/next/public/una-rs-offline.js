/*
 * NEO on una-rs: pages seen before open without a connection.
 *
 * Pages are fetched from the network first; what comes back is kept, and
 * kept copies answer only when the network can't. The app's built assets
 * are kept as they're used. Data (`/api/...`) isn't touched here: the app
 * keeps it in its own store (lib/una-rs/store) and reads it from there.
 * The app asks for the pages to be forgotten on sign-out ({type: 'clear'}).
 */
const PAGES = 'una-rs-pages-v1';
const ASSETS = 'una-rs-assets-v1';
const MAX_PAGES = 60;

self.addEventListener('install', () => self.skipWaiting());

self.addEventListener('activate', (event) => {
    event.waitUntil(
        caches
            .keys()
            .then((names) => Promise.all(names.filter((n) => n.startsWith('una-rs-') && n !== PAGES && n !== ASSETS).map((n) => caches.delete(n))))
            .then(() => self.clients.claim()),
    );
});

self.addEventListener('message', (event) => {
    if (event.data && event.data.type === 'clear') event.waitUntil(caches.delete(PAGES));
});

async function keepPage(request, response) {
    const cache = await caches.open(PAGES);
    await cache.put(request, response);
    const keys = await cache.keys();
    for (const old of keys.slice(0, Math.max(0, keys.length - MAX_PAGES))) await cache.delete(old);
}

self.addEventListener('fetch', (event) => {
    const request = event.request;
    if (request.method !== 'GET') return;
    const url = new URL(request.url);
    if (url.origin !== self.location.origin || url.pathname.startsWith('/api/')) return;

    if (request.mode === 'navigate') {
        event.respondWith(
            fetch(request)
                .then((response) => {
                    if (response.ok && response.type === 'basic') event.waitUntil(keepPage(request, response.clone()));
                    return response;
                })
                .catch(async () => {
                    const kept = await caches.match(request, { cacheName: PAGES, ignoreVary: true });
                    return kept || (await caches.match('/', { cacheName: PAGES, ignoreVary: true })) || Response.error();
                }),
        );
        return;
    }

    // Built assets have content hashes in their names: kept for good.
    if (url.pathname.startsWith('/_next/static/') || url.pathname.startsWith('/lucide/')) {
        event.respondWith(
            caches.match(request, { cacheName: ASSETS }).then(
                (kept) =>
                    kept ||
                    fetch(request).then((response) => {
                        if (response.ok) {
                            const copy = response.clone();
                            event.waitUntil(caches.open(ASSETS).then((cache) => cache.put(request, copy)));
                        }
                        return response;
                    }),
            ),
        );
    }
});
