// The spike's service worker. PRECACHE and VERSION are written above by the build.
const SHELL = 'shell-' + VERSION;
const PAGES = 'pages-v1';
const API = 'api-v1';

self.addEventListener('install', (e) => {
    e.waitUntil(caches.open(SHELL).then((c) => c.addAll(PRECACHE)).then(() => self.skipWaiting()));
});
self.addEventListener('activate', (e) => {
    e.waitUntil(
        caches.keys()
            .then((keys) => Promise.all(keys.filter((k) => k.startsWith('shell-') && k !== SHELL).map((k) => caches.delete(k))))
            .then(() => self.clients.claim()),
    );
});

async function networkFirst(req, cacheName) {
    const cache = await caches.open(cacheName);
    try {
        const res = await fetch(req);
        if (res.ok) cache.put(req, res.clone());
        return res;
    } catch (err) {
        const hit = await cache.match(req);
        if (hit) return hit;
        throw err;
    }
}

self.addEventListener('fetch', (e) => {
    const req = e.request;
    const url = new URL(req.url);
    if (req.method !== 'GET' || url.origin !== location.origin) return;
    if (url.pathname.startsWith('/assets/')) {
        // Content-hashed and immutable: the cache is always right.
        e.respondWith(caches.match(req).then((hit) => hit || fetch(req)));
    } else if (url.pathname.startsWith('/api/')) {
        // Last answer seen, for reading offline. Personal answers stay on this device.
        if (url.pathname.includes('/realtime')) return;
        e.respondWith(networkFirst(req, API));
    } else if (req.mode === 'navigate') {
        // Online: the page, kept as it's viewed. Offline: the current shell, which
        // reads the page's data from the API cache. A kept page is the fallback only
        // without a shell: after a deploy it names assets this worker no longer has.
        e.respondWith(
            networkFirst(req, PAGES).catch(async () =>
                (await caches.match('/app-shell')) || (await caches.match(req, { cacheName: PAGES })) || Response.error()),
        );
    }
});
