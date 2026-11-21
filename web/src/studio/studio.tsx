/**
 * Studio, a section of the app under `/studio` with the same session (review.md,
 * stage 2, "One app, one session"). This is the skeleton: a rail of the admin
 * areas and a placeholder for each. Settings has one real form, the site's
 * name, which is an admin change and so asks for `/me/confirm`; Accounts has
 * the people search. Everything here is a lazy chunk the member entry never
 * imports (scripts/check-build.mjs).
 */
import { createMemo, For, lazy, Loading, Match, Show, Switch } from 'solid-js';
import { useLocation } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { NotFound } from '../pages/not-found';
import { useTitle } from '../frame/title';
import { AREAS } from './areas';
import './studio.css';

const Settings = lazy(() => import('./settings').then((m) => ({ default: m.Settings })));
const Accounts = lazy(() => import('./accounts').then((m) => ({ default: m.Accounts })));

export function Studio(): JSX.Element {
    const location = useLocation();
    const slug = createMemo(() => location.pathname.replace(/^\/studio\/?/, '').split('/')[0] || 'dashboard');
    const area = () => AREAS.find((a) => a.slug === slug());
    // An unknown area is the not-found page, which names itself.
    useTitle(() => (area() ? t(`web.studio.area.${slug()}`) : null));
    return (
        <div class="studio" data-ui="studio">
            <nav class="studio-rail" aria-label={t('menu.studio')}>
                <p class="studio-rail-title">{t('menu.studio')}</p>
                <ul>
                    <For each={AREAS}>
                        {(a) => (
                            <li>
                                <a href={a.slug === 'dashboard' ? '/studio' : `/studio/${a.slug}`} aria-current={slug() === a.slug ? 'page' : undefined} data-ui="studio-area">
                                    {t(`web.studio.area.${a.slug}`)}
                                </a>
                            </li>
                        )}
                    </For>
                </ul>
            </nav>
            <div class="studio-main">
                <Show when={area()} fallback={<NotFound />}>
                    {(a) => (
                        <>
                            <header class="studio-head">
                                <h1>{t(`web.studio.area.${a().slug}`)}</h1>
                                <p class="muted">{t(`web.studio.area.${a().slug}.about`)}</p>
                            </header>
                            <Loading fallback={<div aria-busy="true" />}>
                                <Switch fallback={<Placeholder api={a().api} />}>
                                    <Match when={a().slug === 'settings'}>
                                        <Settings />
                                    </Match>
                                    <Match when={a().slug === 'accounts'}>
                                        <Accounts api={a().api} />
                                    </Match>
                                </Switch>
                            </Loading>
                        </>
                    )}
                </Show>
            </div>
        </div>
    );
}

export function Placeholder(props: { api: string[] }): JSX.Element {
    return (
        <section class="card placeholder" data-ui="placeholder">
            <p>
                <span class="chip">{t('web.studio.placeholder')}</span>
            </p>
            <p class="muted">{t('web.studio.placeholder.api')}</p>
            <ul class="api-list">
                <For each={props.api}>
                    {(route) => (
                        <li>
                            <code>{route}</code>
                        </li>
                    )}
                </For>
            </ul>
        </section>
    );
}
