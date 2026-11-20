import { render } from '@solidjs/web';
import {
    createRootRoute, createRoute, createRouter, lazyRouteComponent, Link, Outlet, RouterProvider,
} from '@tanstack/solid-router';
import { seed, signedIn } from './api';
import { Feed, Login, Post, Resolved } from './pages';
import { online, pending } from './outbox';

// una-rs rendered this page and put the data it used next to it: the client
// starts from it instead of asking again.
const data = document.getElementById('una-data');
if (data) {
    const { path, value } = JSON.parse(data.textContent!);
    seed(path, value);
}

const root = createRootRoute({
    component: () => (
        <>
            <nav class="top">
                <Link to="/">una</Link>
                <Link to="/studio">Studio</Link>
                <span class="grow" />
                <span class="net">{online() ? 'online' : 'offline'}{pending().length ? ` · ${pending().length} to send` : ''}</span>
                {signedIn() ? null : <Link to="/login">Sign in</Link>}
            </nav>
            <Outlet />
        </>
    ),
});

const routes = [
    createRoute({ getParentRoute: () => root, path: '/', component: Feed }),
    createRoute({ getParentRoute: () => root, path: '/posts/$id', component: Post }),
    createRoute({ getParentRoute: () => root, path: '/login', component: Login }),
    createRoute({ getParentRoute: () => root, path: '/studio', component: lazyRouteComponent(() => import('./studio'), 'StudioIndex') }),
    createRoute({ getParentRoute: () => root, path: '/studio/settings/$key', component: lazyRouteComponent(() => import('./studio'), 'StudioSettings') }),
    createRoute({ getParentRoute: () => root, path: '$', component: Resolved }),
];

const router = createRouter({ routeTree: root.addChildren(routes), defaultPreload: 'intent' });

declare module '@tanstack/solid-router' {
    interface Register { router: typeof router }
}

const app = document.getElementById('app')!;
app.textContent = ''; // una-rs's markup is replaced, not hydrated (see the evaluation)
render(() => <RouterProvider router={router} />, app);
void router.load().then(() => requestAnimationFrame(() => performance.mark('una-interactive')));

if ('serviceWorker' in navigator) void navigator.serviceWorker.register('/sw.js');
