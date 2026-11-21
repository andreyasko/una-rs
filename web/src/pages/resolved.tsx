/**
 * Every other path: what una-rs's layout says is there
 * (`GET /layout/resolve`); the not-found page when nothing is. A lazy route.
 *
 * Blocks of the kinds una-rs renders for guests are shown by their
 * components (src/blocks/), which render what the server's templates do;
 * other kinds are listed until stage 4 gives them components. A page the
 * server rendered (docs/web-public.md) comes with its data, which this
 * starts from instead of asking: the server's markup is replaced, not
 * hydrated, by the same tree made here.
 */
import { createMemo, Errored, For, Loading, Show } from 'solid-js';
import { useLocation } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage, type Schemas } from '../app/api';
import { takePage } from '../app/embedded';
import { has, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { BLOCKS, SPLASH } from '../blocks/registry';
import { NotFound } from './not-found';
import { useTitle } from '../frame/title';

type ResolvedBlock = Schemas['ResolvedBlock'];

/** Errored hands its fallback the error, or an accessor of it. */
const unwrap = (e: unknown) => (typeof e === 'function' ? (e as () => unknown)() : e);

export function Resolved(): JSX.Element {
    const location = useLocation();
    const page = createMemo(
        () => takePage(location.pathname, !!me()) ?? get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(location.pathname)}`),
    );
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

const words = (text: string, key: string | null | undefined) => text || (key ? t(key) : '');

/** The page una-rs resolved: inside the boundary, so its title is known when it names itself. */
function Page(props: { page: ResolvedPage }): JSX.Element {
    // The guest home's splash names the site, as the app's own guest home does.
    const title = () =>
        props.page.splash ? '' : props.page.title || (props.page.title_key && has(props.page.title_key) ? t(props.page.title_key) : props.page.title_key) || '';
    useTitle(title);
    const Splash = BLOCKS[SPLASH];
    return (
        <div class="page narrow public-page">
            {/* The splash stands for the home page's blocks: what's left of them (its sign-in form) it has a way to. */}
            <Show when={props.page.splash} fallback={<For each={props.page.cells}>{(cell) => <For each={cell.blocks}>{(b) => <Shown block={b} />}</For>}</For>}>
                {(s) => <Splash block={{ kind: SPLASH, title: '', data: s() }} />}
            </Show>
        </div>
    );
}

/** A block by its component; a failed one not at all; one of a kind with no component yet as a row naming it. */
function Shown(props: { block: ResolvedBlock }): JSX.Element {
    const Component = BLOCKS[props.block.kind];
    const title = () => words(props.block.title, props.block.title_key);
    if (props.block.error || props.block.data == null) return null;
    if (Component) return <Component block={{ kind: props.block.kind, title: title(), data: props.block.data }} />;
    return (
        <section class="card">
            <ul class="rows">
                <li class="row">
                    <code>{props.block.kind}</code>
                    <span>{title()}</span>
                </li>
            </ul>
        </section>
    );
}
