/**
 * The app's entry. It asks, at once and together, for the site's languages,
 * its branding, who is signed in (only when a session cookie is there), the
 * navigation and the catalog the browser saw last; then shows the app in the
 * member's language, or the one picked for a guest, and starts the router
 * (app/router.tsx). What the page came with is used first and not asked
 * for (app/embedded.ts).
 *
 * Every one of those has a time limit and is asked again until it answers
 * (app/boot.ts). Until the app shows, index.html's outline of the frame
 * (the bar, the rail's room, no words) is the page. The app shows as soon
 * as the words and the navigation are in, or as soon as one of those
 * failed once: then the frame says the site isn't answering, in the
 * bundle's few words if there is no catalog yet, and the page fills in as
 * the answers come. A first load is never blank.
 *
 * A page una-rs rendered (docs/web-public.md) stays as it came until all
 * of that, its own components and the message format are in, however
 * long it takes: its markup is replaced at once, and a failure never
 * takes it away.
 *
 * Routes load lazily except the home, which a first visit usually needs.
 * Studio is behind its gate (frame/studio-gate.tsx), which loads Studio's
 * own chunk only for those who may open it.
 * Nothing here or in what it imports statically may import src/studio/ or
 * @ui-sdk: scripts/check-build.mjs fails the build if it does.
 */
import { lazy } from 'solid-js';
import { patient } from './app/chunks';
import { render } from '@solidjs/web';
import { get, type ResolvedPage } from './app/api';
import { ATTEMPT_MS, patiently } from './app/boot';
import { holdPage, renderedAt, takeBranding } from './app/embedded';
import { applyLocale, guestLocale, loadLanguages, loadRenderer, prefetchRemembered } from './app/i18n';
import { loadNavigation } from './app/navigation';
import { Router, type Route } from './app/router';
import { loadMe } from './app/session';
import { loadBranding } from './app/site';
import { Frame } from './frame/frame';
import { Home } from './pages/home';
import './styles/tokens.css';
import './app.css';
import './blocks/blocks.css';

const SignIn = lazy(patient(() => import('./pages/sign-in').then((m) => ({ default: m.SignIn }))));
// Where a provider sends the browser back after a sign-in there, and the way back in by mail (docs/sign-in-providers.md).
const ExternalCallback = lazy(patient(() => import('./pages/external').then((m) => ({ default: m.ExternalCallback }))));
const Recover = lazy(patient(() => import('./pages/recover').then((m) => ({ default: m.Recover }))));
const StudioGate = lazy(patient(() => import('./frame/studio-gate').then((m) => ({ default: m.StudioGate }))));
const Resolved = lazy(patient(() => import('./pages/resolved').then((m) => ({ default: m.Resolved }))));
// Stage 4b: a member's notifications and how they get them (docs/web-member-notifications.md).
const Notifications = lazy(patient(() => import('./pages/notifications').then((m) => ({ default: m.Notifications }))));
const NotificationSettings = lazy(patient(() => import('./pages/notification-settings').then((m) => ({ default: m.NotificationSettings }))));

const routes: Route[] = [
    { path: '/', component: Home },
    { path: '/sign-in', component: SignIn },
    { path: '/auth/callback/*provider', component: ExternalCallback },
    { path: '/recover-account', component: Recover },
    { path: '/notifications', component: Notifications },
    { path: '/settings/notifications', component: NotificationSettings },
    { path: '/studio', component: StudioGate },
    { path: '/studio/*area', component: StudioGate },
    { path: '*path', component: Resolved },
];

function boot(app: HTMLElement) {
    let shown = false;
    const show = () => {
        if (shown) return;
        shown = true;
        app.textContent = '';
        render(() => <Router routes={routes} root={(props) => <Frame>{props.children}</Frame>} />, app);
        document.documentElement.dataset.ready = '';
    };
    prefetchRemembered();
    // A page una-rs rendered: its components and the message format load beside the rest, and it stays until
    // everything is in, so its markup is replaced at once and a failure doesn't swap it for the error screen.
    const at = renderedAt();
    const failed = at === null ? show : undefined;
    const page = at === null ? null : Promise.all([patient(() => import('./pages/resolved'))(), loadRenderer()]);
    void loadBranding(takeBranding());
    // Who is signed in, once: the words wait for no more than one try. When it fails (not a 401), `me()`
    // stays unknown and it is asked again in the background, and on every navigation (frame.tsx).
    const first = loadMe(AbortSignal.timeout(ATTEMPT_MS)).catch(() => undefined);
    void first.then((m) => {
        if (m !== undefined) return;
        void patiently((signal) => loadMe(signal), undefined, 6).then(
            (m) => m && void applyLocale(m.account.locale).catch(() => {}),
            () => {},
        );
    });
    const words = (async () => {
        const [site, m] = await Promise.all([patiently(loadLanguages, failed), first]);
        await patiently((signal) => applyLocale(m ? m.account.locale : guestLocale(site), signal), failed);
    })();
    // A member on guests' HTML (a CDN's copy): their own page is asked for while it is still shown, so the page
    // goes from the guests' view to theirs with nothing in between.
    const own =
        at === null
            ? null
            : first.then((m) =>
                  m
                      ? get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(at)}`, AbortSignal.timeout(ATTEMPT_MS)).then(
                            (p) => holdPage(at, p),
                            () => {},
                        )
                      : undefined,
              );
    void Promise.all([words, patiently(loadNavigation, failed), page, own]).then(show);
}

const app = document.getElementById('app');
if (app) boot(app);
