/**
 * Pages seen before open offline in the browser: a service worker
 * (`apps/next/public/una-rs-offline.js`) keeps the pages and the app's
 * assets as they load. The app's data has its own store (`./store`).
 *
 * Not where OneSignal's worker holds the site's root (one worker a scope),
 * and not in development, where built chunks change on every edit.
 */
import { appSetting } from 'app/lib/util';

const WORKER = '/una-rs-offline.js';
const PAGES = 'una-rs-pages-v1';

export function keepPagesOffline(): void {
    if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return;
    if (process.env.NODE_ENV !== 'production') return;
    if (appSetting('config', 'api_keys', 'onesignal')) return;
    navigator.serviceWorker.register(WORKER).catch(() => undefined);
}

/** Forgets the kept pages: sign-out, or another viewer. */
export function forgetOfflinePages(): void {
    if (typeof caches !== 'undefined') void caches.delete(PAGES).catch(() => undefined);
    if (typeof navigator !== 'undefined' && 'serviceWorker' in navigator) {
        navigator.serviceWorker.controller?.postMessage({ type: 'clear' });
    }
}
