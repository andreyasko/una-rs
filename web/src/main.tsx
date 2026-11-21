/**
 * The app's entry. It asks, at once and together, for the site's languages,
 * its branding, who is signed in (only when a session cookie is there), the
 * navigation and the catalog the browser saw last; then shows the app in the
 * member's language, or the one picked for a guest, and starts the router.
 *
 * Every one of those has a time limit and is asked again until it answers
 * (app/boot.ts). Until the app shows, index.html's outline of the frame
 * (the bar, the rail's room, no words) is the page. The app shows as soon
 * as the words and the navigation are in, or as soon as one of those
 * failed once: then the frame says the site isn't answering, in the
 * bundle's few words if there is no catalog yet, and the page fills in as
 * the answers come. A first load is never blank.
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
import { createRouter, intentPreload } from '@solidjs/router';
import { ATTEMPT_MS, patiently } from './app/boot';
import { applyLocale, guestLocale, loadLanguages, prefetchRemembered } from './app/i18n';
import { loadNavigation } from './app/navigation';
import { loadMe } from './app/session';
import { loadBranding } from './app/site';
import { Frame } from './frame/frame';
import { Home } from './pages/home';
import './styles/tokens.css';
import './app.css';

const SignIn = lazy(patient(() => import('./pages/sign-in').then((m) => ({ default: m.SignIn }))));
const StudioGate = lazy(patient(() => import('./frame/studio-gate').then((m) => ({ default: m.StudioGate }))));
const Resolved = lazy(patient(() => import('./pages/resolved').then((m) => ({ default: m.Resolved }))));

const Router = createRouter({
    routes: [
        { path: '/', component: Home },
        { path: '/sign-in', component: SignIn },
        { path: '/studio', component: StudioGate },
        { path: '/studio/*area', component: StudioGate },
        { path: '*path', component: Resolved },
    ],
    preloadLinks: intentPreload(),
});

function boot(app: HTMLElement) {
    let shown = false;
    const show = () => {
        if (shown) return;
        shown = true;
        app.textContent = '';
        render(() => <Router>{(props) => <Frame>{props.children}</Frame>}</Router>, app);
        document.documentElement.dataset.ready = '';
    };
    prefetchRemembered();
    void loadBranding();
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
        const [site, m] = await Promise.all([patiently(loadLanguages, show), first]);
        await patiently((signal) => applyLocale(m ? m.account.locale : guestLocale(site), signal), show);
    })();
    void Promise.all([words, patiently(loadNavigation, show)]).then(show);
}

const app = document.getElementById('app');
if (app) boot(app);
