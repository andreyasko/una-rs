/**
 * The app's entry. It asks, at once and together, for the site's languages,
 * its branding, who is signed in (only when a session cookie is there) and
 * the catalog the browser saw last; then shows the app in the member's
 * language, or the one picked for a guest, and starts the router.
 *
 * Routes load lazily except the home, which a first visit usually needs.
 * Studio is behind its gate (frame/studio-gate.tsx), which loads Studio's
 * own chunk only for those who may open it.
 * Nothing here or in what it imports statically may import src/studio/ or
 * @ui-sdk: scripts/check-build.mjs fails the build if it does.
 */
import { lazy } from 'solid-js';
import { render } from '@solidjs/web';
import { createRouter, intentPreload } from '@solidjs/router';
import { get, type ResolvedPage } from './app/api';
import { holdPage, renderedAt, takeBranding } from './app/embedded';
import { applyLocale, guestLocale, loadLanguages, prefetchRemembered } from './app/i18n';
import { loadMe } from './app/session';
import { loadBranding } from './app/site';
import { Frame } from './frame/frame';
import { Home } from './pages/home';
import './styles/tokens.css';
import './app.css';
import './blocks/blocks.css';

const SignIn = lazy(() => import('./pages/sign-in').then((m) => ({ default: m.SignIn })));
const StudioGate = lazy(() => import('./frame/studio-gate').then((m) => ({ default: m.StudioGate })));
const Resolved = lazy(() => import('./pages/resolved').then((m) => ({ default: m.Resolved })));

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

async function boot(app: HTMLElement) {
    prefetchRemembered();
    // A page una-rs rendered: its components load beside the rest, so its markup is replaced at once.
    const at = renderedAt();
    const page = at !== null && import('./pages/resolved');
    const branding = loadBranding(takeBranding());
    const [site, me] = await Promise.all([loadLanguages(), loadMe().catch(() => null)]);
    // A member on guests' HTML (a CDN's copy): their own page is asked for while it is still shown, so the page
    // goes from the guests' view to theirs with nothing in between.
    const own =
        me && at !== null
            ? get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(at)}`).then(
                  (p) => holdPage(at, p),
                  () => {},
              )
            : null;
    await applyLocale(me ? me.account.locale : guestLocale(site));
    await branding;
    await page;
    await own;
    app.textContent = '';
    render(() => <Router>{(props) => <Frame>{props.children}</Frame>}</Router>, app);
    document.documentElement.dataset.ready = '';
}

const app = document.getElementById('app');
if (app) {
    boot(app).catch(() => {
        // The server didn't answer, so there is no catalog to word this from: a retry
        // button alone, whose accessible name is the app's one English string.
        const retry = document.createElement('button');
        retry.className = 'button boot-retry';
        retry.textContent = '↻';
        retry.setAttribute('aria-label', 'Retry');
        retry.addEventListener('click', () => location.reload());
        app.replaceChildren(retry);
    });
}
