/**
 * Every other path: what una-rs's layout says is there
 * (`GET /layout/resolve`), listed by block until stage 3 and 4 render them;
 * the not-found page when nothing is. A lazy route.
 */
import { createMemo, Errored, For, Loading } from 'solid-js';
import { useLocation } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage } from '../app/api';
import { has, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { NotFound } from './not-found';
import { useTitle } from '../frame/title';

/** Errored hands its fallback the error, or an accessor of it. */
const unwrap = (e: unknown) => (typeof e === 'function' ? (e as () => unknown)() : e);

export function Resolved(): JSX.Element {
    const location = useLocation();
    const page = createMemo(() => get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(location.pathname)}`));
    return (
        <Errored
            fallback={(e: unknown) => {
                const err = unwrap(e);
                return err instanceof Problem && (err.status === 404 || err.code === 'not_resolvable') ? (
                    <NotFound />
                ) : (
                    <div class="page narrow">
                        <p class="form-error" role="alert">
                            {problemText(err)}
                        </p>
                    </div>
                );
            }}
        >
            <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                <Page page={page()} />
            </Loading>
        </Errored>
    );
}

/** The page una-rs resolved: inside the boundary, so its title is known when it names itself. */
function Page(props: { page: ResolvedPage }): JSX.Element {
    const title = () => props.page.title || (props.page.title_key && has(props.page.title_key) ? t(props.page.title_key) : props.page.title_key) || '';
    useTitle(title);
    return (
        <div class="page narrow">
            <h1>{title()}</h1>
            <p class="muted">{t('web.resolved.note')}</p>
            <For each={props.page.cells}>
                {(cell) => (
                    <section class="card">
                        <h2>{cell.name}</h2>
                        <ul class="rows">
                            <For each={cell.blocks}>
                                {(b) => (
                                    <li class="row">
                                        <code>{b.kind}</code>
                                        <span>{b.title || (b.title_key && has(b.title_key) ? t(b.title_key) : b.title_key)}</span>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </section>
                )}
            </For>
        </div>
    );
}
