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
import { lazy, Loading, Show } from 'solid-js';
import { patient } from './app/chunks';
import { render } from '@solidjs/web';
import { get, Problem, type ResolvedPage } from './app/api';
import { ATTEMPT_MS, patiently } from './app/boot';
import { gate, heldReady, holdPage, renderedAt, takeBranding, takeNavigation } from './app/embedded';
import { answers } from './app/gate';
import { applyLocale, guestLocale, loadLanguages, loadRenderer, prefetchRemembered } from './app/i18n';
import { adoptNavigation, loadNavigation } from './app/navigation';
import { Router, type Route } from './app/router';
import { loadMe, me } from './app/session';
import { loadBranding } from './app/site';
import { recall } from './app/storage';
import { Frame, preloadNav } from './frame/frame';
// The member app (docs/web-member.md): a layout page for someone signed in, behind its gate.
import { Home, MemberPage } from './pages/home';
import './styles/tokens.css';
import './ui/controls.css';
import './app.css';
import './blocks/blocks.css';

const SignIn = lazy(patient(() => import('./pages/sign-in').then((m) => ({ default: m.SignIn }))));
// Where a provider sends the browser back after a sign-in there, and the way back in by mail (docs/sign-in-providers.md).
const ExternalCallback = lazy(patient(() => import('./pages/external').then((m) => ({ default: m.ExternalCallback }))));
const Recover = lazy(patient(() => import('./pages/recover').then((m) => ({ default: m.Recover }))));
// A new account with a password, and the pages its mail and a forgotten password's lead to.
const SignUp = lazy(patient(() => import('./pages/sign-up').then((m) => ({ default: m.SignUp }))));
const ForgotPassword = lazy(patient(() => import('./pages/account-mail').then((m) => ({ default: m.ForgotPassword }))));
const ResetPassword = lazy(patient(() => import('./pages/account-mail').then((m) => ({ default: m.ResetPassword }))));
const VerifyEmail = lazy(patient(() => import('./pages/account-mail').then((m) => ({ default: m.VerifyEmail }))));
const StudioGate = lazy(patient(() => import('./frame/studio-gate').then((m) => ({ default: m.StudioGate }))));
const Resolved = lazy(patient(() => import('./pages/resolved').then((m) => ({ default: m.Resolved }))));
// Stage 4b: a member's notifications (docs/web-member-notifications.md); how they get them is a section of settings,
// through the member's page since 4k (docs/web-member-settings.md).
const Notifications = lazy(patient(() => import('./pages/notifications').then((m) => ({ default: m.Notifications }))));
// Non-production component showcase and UI SDK / WebMCP playground (gated to 404 in production by una-web).
const UiShowcase = lazy(patient(() => import('./showcase/page').then((m) => ({ default: m.UiShowcase }))));

/** Every other path: for a guest the page as una-rs renders it, for a member the member app's. */
const Anywhere = Object.assign(
    () => (
        <Show when={me()} fallback={<Resolved />}>
            {(m) => (
                <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                    <MemberPage me={m()} />
                </Loading>
            )}
        </Show>
    ),
    { preload: () => (me() ? MemberPage : Resolved).preload() },
);

const routes: Route[] = [
    { path: '/', component: Home },
    { path: '/sign-in', component: SignIn },
    { path: '/auth/callback/*provider', component: ExternalCallback },
    { path: '/recover-account', component: Recover },
    { path: '/sign-up', component: SignUp },
    { path: '/forgot-password', component: ForgotPassword },
    { path: '/reset-password', component: ResetPassword },
    { path: '/verify-email', component: VerifyEmail },
    { path: '/notifications', component: Notifications },
    { path: '/studio', component: StudioGate },
    { path: '/studio/*area', component: StudioGate },
    { path: '/ui', component: UiShowcase },
    { path: '/ui/*section', component: UiShowcase },
    { path: '*path', component: Anywhere },
];

/** How long the first paint waits for the navigation's code. */
const NAV_WAIT_MS = 1000;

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
    // Who is signed in, once: the words wait for no more than one try. When it fails (not a 401), `me()`
    // stays unknown and it is asked again in the background, and on every navigation (frame.tsx).
    let unanswered = false;
    const first = loadMe(AbortSignal.timeout(ATTEMPT_MS)).catch((e: unknown) => void (unanswered = !(e instanceof Problem) || e.status === 0));
    // No answer at all (no network, or none in time; not an answer such as a 5xx), for a member who opened the app on
    // this browser in this session before (`una.offline`, app/local.ts): the page as the browser kept it
    // (app/offline.tsx), drawn once that is in. Nothing kept: on as before.
    const kept = first.then((m) =>
        m === undefined && unanswered && recall('una.offline') ? import('./app/offline').then((o) => o.openOffline(routes)).catch(() => false) : false,
    );
    void kept.then((drawn) => drawn && show());
    const failed = at === null ? () => void kept.then((drawn) => drawn || show()) : undefined;
    const page = at === null ? null : Promise.all([Resolved.preload(), loadRenderer()]);
    void loadBranding(takeBranding());
    // A member's pages are the member app's: its chunk is asked for beside the rest, and a page una-rs rendered
    // for guests waits for it, so their own page takes its place at once.
    const member = first.then((m) => (m ? MemberPage.preload().then(() => {}) : undefined));
    void first.then((m) => {
        if (m !== undefined) return;
        void patiently((signal) => loadMe(signal), undefined, 6).then(
            (m) => m && void applyLocale(m.account.locale).catch(() => {}),
            () => {},
        );
    });
    const words = (async () => {
        const [site, asked] = await Promise.all([patiently(loadLanguages, failed), first]);
        // One drawn from what the browser kept is a member's too (app/offline.tsx).
        const m = asked ?? me();
        await patiently((signal) => applyLocale(m ? m.account.locale : guestLocale(site), signal), failed);
    })();
    // A member on guests' HTML (a CDN's copy): their own page is asked for while it is still shown, so the page
    // goes from the guests' view to theirs with nothing in between. Not on a page the app doesn't answer for
    // members (the gate, docs/web-member.md): nothing of it is shown.
    const own =
        at === null
            ? null
            : first.then((m) =>
                  m && (!gate() || answers(gate()!.member_routes, at))
                      ? get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(at)}`, AbortSignal.timeout(ATTEMPT_MS)).then(
                            (p) => holdPage(at, p),
                            () => {},
                        )
                      : undefined,
              );
    const nav = first.then((m) => {
        const embedded = takeNavigation(!!m);
        if (embedded) {
            adoptNavigation(embedded);
            return;
        }
        return patiently(loadNavigation, failed);
    });
    // The rail comes with the page when its code is quick, but the page never waits on it longer than a moment:
    // the chunk is asked for until it comes, and during a deploy that can be minutes (the frame draws the rail then).
    const navChunk = Promise.race([preloadNav(), new Promise((done) => setTimeout(done, NAV_WAIT_MS))]);
    // The highlight that follows the pointer (app/glider.ts), before the takeover, so a row lit in the server's page
    // stays lit in the app's.
    const glider = import('./app/glider').then((m) => m.glide(), () => {});
    void Promise.all([words, nav, navChunk, page, glider, Promise.all([own, member]).then(heldReady)]).then(show);
}

const app = document.getElementById('app');
if (app) boot(app);
