import { render } from '@solidjs/web';
import { createRouter, intentPreload } from '@solidjs/router';
import { Home, Resolved } from './pages';

const Router = createRouter({
    routes: [
        { path: '/', component: Home },
        { path: '*path', component: Resolved },
    ],
    preloadLinks: intentPreload(),
});

const app = document.getElementById('app');
if (app) {
    render(
        () => (
            <Router>
                {(props) => (
                    <>
                        <nav class="top">
                            <a href="/">una</a>
                            <span class="grow" />
                            <span class="stage">una-rs web (stage 1)</span>
                        </nav>
                        {props.children}
                    </>
                )}
            </Router>
        ),
        app,
    );
}
