/**
 * Opening the app with no network, for a member who opened it here online before (docs/web-offline.md, "Opening
 * offline"). main.tsx comes here when `GET /me` fails for want of an answer and this browser notes who was signed
 * in for this very session (app/local.ts's pointer, tied to the session's cookie). It starts the sync worker at
 * once, asks the account's store for what it kept, and gives the frame what the boot would have asked for: who is
 * signed in, the site's languages, the catalog, the navigation and the branding, the badges, the home's page with
 * the store's feed in it (embedded.ts, as the shell's first answers would), and the kept notifications and inbox
 * (kept.ts). The page is drawn once, from that, at its final size.
 *
 * A calm line says the page is what was saved, and when, at the foot of the window where it moves nothing. When
 * who is signed in answers again (the browser goes online, or a minute's tries), the line goes and the page is the
 * network's: the worker's socket, which said the stored cursor, brings what changed meanwhile, and each list reads
 * itself again behind what it shows. Someone else's session by then reloads the page; none shows the guests' view.
 *
 * Answers false when there is nothing to draw: no pointer for this session, no store, a store that isn't theirs or
 * is over a month old. The boot then goes on as before.
 *
 * A lazy chunk: only a page that found no network loads it.
 */
import { createSignal, flush, Show } from 'solid-js';
import { render } from '@solidjs/web';
import type { Me, MessageCatalog, ResolvedPage, SiteLanguages } from './api';
import { pause, retryNow } from './boot';
import { holdPage, takePage } from './embedded';
import { adoptWords, applyLocale, catalog, loadRenderer, t } from './i18n';
import { drawnFromStore, offline, online } from './kept';
import { setBadges } from './live';
import { hasStore, pointerHere } from './local';
import { adoptNavigation, reloadNavigation, type Navigation } from './navigation';
import type { Route } from './router';
import { capable, keepNow, readKit, startRealtime, stopRealtime } from './realtime';
import { adoptMe, loadMe, me } from './session';
import { loadBranding } from './site';
import { drawable, joinHome, unversioned, type Kit } from './stored';
import type { Branding } from './api';
import './offline.css';

/** How often a page drawn from the store asks who is signed in while the browser says it is online. */
const ASK_EVERY_MS = 5000;

/** The longest the page waits for what its first view needs; past it, their fallbacks stand. */
const FIRST_VIEW_MS = 3000;

const mark = (name: string, detail?: unknown) => {
    try {
        performance.mark(name, detail === undefined ? undefined : { detail });
    } catch {
        // Only measured.
    }
};

/** `routes` are the app's (main.tsx's), whose lazy components the page's first view draws. */
export async function openOffline(routes: Route[]): Promise<boolean> {
    const who = await pointerHere();
    if (!who || !capable() || !(await hasStore(who.account))) return false;
    mark('una-offline-start');
    startRealtime({ who, fromStore: true, sessionEnded: async () => !!(await loadMe().catch(() => null)) });
    let kit: Kit | null = null;
    try {
        kit = JSON.parse((await readKit()) ?? 'null') as Kit | null;
    } catch {
        kit = null;
    }
    if (!drawable(kit, who, Date.now())) {
        stopRealtime();
        return false;
    }
    adoptMe(kit.me as unknown as Me);
    adoptWords(kit.languages as SiteLanguages, kit.catalog as MessageCatalog);
    adoptNavigation(kit.navigation as Navigation);
    if (kit.branding) void loadBranding(kit.branding as Branding);
    setBadges(kit.badges ?? {});
    if (kit.page) holdPage('/', joinHome(kit.page as ResolvedPage, kit.home));
    drawnFromStore(kit.saved?.at ?? null, { notifications: unversioned(kit.notifications), inbox: unversioned(kit.inbox) });
    // Written now, not at the next flush: who is signed in picks what the first view draws.
    flush();
    await firstView(routes);
    showMark(kit.saved?.at ?? null);
    watch();
    mark('una-offline-kit', { home: kit.home.length, notifications: kit.notifications.length, inbox: kit.inbox.length });
    return true;
}

/**
 * What the page's first view needs, from the service worker's cache: the message renderer, the lazy components its
 * route draws (its own, and the member app's, which the home draws too) and the member page's lazy screen there (the
 * messenger). A lazy component whose chunk came is drawn in the same task as what holds it; one still asked for, a
 * task or more later, after the frame painted. Asked for first, the frame, the page, its list and the line are drawn
 * in one task (docs/web-offline.md, "Opening offline").
 */
function firstView(routes: Route[]): Promise<unknown> {
    const at = location.pathname;
    const wait: unknown[] = [loadRenderer(), import('../member/page').then((m) => m.preloadScreen(at, location.search))];
    for (const r of routes) if (r.path === at || r.path === '*path') wait.push((r.component as { preload?: () => unknown }).preload?.());
    return Promise.race([Promise.allSettled(wait), pause(FIRST_VIEW_MS)]);
}

/** Asks who is signed in now: the line's Try again, besides the browser going online and the timer. */
let askNow = () => {};

/** Asks who is signed in until they answer: the browser going online asks at once, then every few seconds. */
function watch() {
    let asking = false;
    const ask = () => {
        if (asking || !offline()) return;
        asking = true;
        void loadMe()
            .then(
                (m) => {
                    if (!offline()) return;
                    const was = me();
                    // Someone else's session now: the page starts over for them (a fresh load wipes what isn't theirs).
                    if (m && was && (m.account.id !== was.account.id || m.active_profile_id !== was.active_profile_id)) return location.reload();
                    // The home as the store kept it, if no page drew it yet (the page opened was another): from now on
                    // the home is the network's.
                    takePage('/', true);
                    online();
                    clearInterval(timer);
                    removeEventListener('online', ask);
                    if (m) {
                        keepNow();
                        void reloadNavigation();
                        void applyLocale(m.account.locale).catch(() => {});
                    }
                    mark('una-offline-back');
                },
                () => {},
            )
            .finally(() => (asking = false));
    };
    const timer = setInterval(() => navigator.onLine !== false && ask(), ASK_EVERY_MS);
    addEventListener('online', ask);
    askNow = () => {
        retryNow();
        ask();
    };
}

/** When the store was saved, as the reader's language says a time today and a date before. */
function when(at: number): { key: string; args: Record<string, string> } {
    const locale = catalog()?.locale;
    const then = new Date(at);
    const today = new Date().toDateString() === then.toDateString();
    try {
        return today
            ? { key: 'web.offline.saved.time', args: { time: new Intl.DateTimeFormat(locale, { hour: 'numeric', minute: '2-digit' }).format(then) } }
            : { key: 'web.offline.saved.date', args: { date: new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'long' }).format(then) } };
    } catch {
        return { key: 'web.offline.saved', args: {} };
    }
}

/**
 * The line at the foot of the window: fixed, so neither its coming nor its going moves the page. Where it is drawn it
 * stays: above the outbox's line if that holds the foot as it comes (offline.css), so neither line's going moves the
 * other.
 */
function showMark(at: number | null) {
    const host = document.createElement('div');
    document.body.append(host);
    const [said] = createSignal(at === null ? { key: 'web.offline.saved', args: {} } : when(at));
    const Mark = () => {
        const above = !!document.querySelector('.offline-mark:not([data-above])');
        return (
            <div class="offline-mark" role="status" data-ui="offline-mark" data-above={above ? '' : undefined}>
                <span>{t(said().key, said().args)}</span>
                <button type="button" class="button small ghost" data-ui="offline-retry" onClick={() => askNow()}>
                    {t('web.retry')}
                </button>
            </div>
        );
    };
    render(
        () => (
            <Show when={offline()}>
                <Mark />
            </Show>
        ),
        host,
    );
}
