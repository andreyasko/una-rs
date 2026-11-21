import { lazy } from 'solid-js';
import { render } from '@solidjs/web';
import { createRouter, intentPreload } from '@solidjs/router';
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

const studio = () => import('./studio');
const Router = createRouter({
    routes: [
        { path: '/', component: Feed },
        { path: '/posts/:id', component: Post },
        { path: '/login', component: Login },
        { path: '/studio', component: lazy(() => studio().then((m) => ({ default: m.StudioIndex }))) },
        { path: '/studio/settings/:key', component: lazy(() => studio().then((m) => ({ default: m.StudioSettings }))) },
        // UI SDK adds 66 KB gzipped: it loads with the route that uses it (docs/web-ui-sdk.md).
        { path: '/ui', component: lazy(() => import('./ui-demo').then((m) => ({ default: m.UiCheck }))) },
        { path: '*path', component: Resolved },
    ],
    preloadLinks: intentPreload(),
});

const app = document.getElementById('app')!;
app.textContent = ''; // una-rs's markup is replaced, not hydrated (see the evaluation)
render(
    () => (
        <Router>
            {(props) => (
                <>
                    <nav class="top">
                        <a href="/">una</a>
                        <a href="/studio">Studio</a>
                        <span class="grow" />
                        <span class="net">{online() ? 'online' : 'offline'}{pending().length ? ` · ${pending().length} to send` : ''}</span>
                        {signedIn() ? null : <a href="/login">Sign in</a>}
                    </nav>
                    {props.children}
                </>
            )}
        </Router>
    ),
    app,
);
requestAnimationFrame(() => requestAnimationFrame(() => performance.mark('una-interactive')));

if ('serviceWorker' in navigator) void navigator.serviceWorker.register('/sw.js');
