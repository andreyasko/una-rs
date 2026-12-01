/**
 * Every other path: what una-rs's layout says is there
 * (`GET /layout/resolve`); the not-found page when nothing is; the search
 * page, which is the app's own. A lazy route.
 *
 * Blocks of the kinds una-rs renders for guests are shown by their
 * components (src/blocks/), which render what the server's templates do;
 * other kinds are listed until stage 4 gives them components. A page the
 * server rendered (docs/web-public.md) comes with its data, which this
 * starts from instead of asking: the server's markup is replaced, not
 * hydrated, by the same tree made here.
 */
import { createMemo, Errored, For, lazy, Loading, Show } from 'solid-js';
import { fromServer, useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage, type Schemas } from '../app/api';
import { takePage } from '../app/embedded';
import { has, t } from '../app/i18n';
import { branding } from '../app/site';
import { me } from '../app/session';
import { Activity } from '../blocks/activity';
import { Discussion } from '../blocks/discussion';
import { Group } from '../blocks/group';
import { Media } from '../blocks/media';
import { Post } from '../blocks/post';
import { Profile } from '../blocks/profile';
import { BLOCKS, SPLASH } from '../blocks/registry';
import { useTitle } from '../frame/title';

// Only when the page failed: lazy, so a page una-rs rendered doesn't wait for them before it is taken over.
const NotFound = lazy(() => import('./not-found').then((m) => ({ default: m.NotFound })));
const Failed = lazy(() =>
    import('../app/problems').then((m) => ({
        default: (props: { error: unknown }) => (
            <div class="page narrow">
                <p class="form-error" role="alert">
                    {m.problemText(props.error)}
                </p>
            </div>
        ),
    })),
);

// The search page is the app's own, a guest's too (docs/web-member-search.md): never a layout page una-rs renders.
const Search = lazy(() => import('../search/door').then((m) => ({ default: m.Search })));

type ResolvedBlock = Schemas['ResolvedBlock'];

/** Errored hands its fallback the error, or an accessor of it. */
const unwrap = (e: unknown) => (typeof e === 'function' ? (e as () => unknown)() : e);

export function Resolved(): JSX.Element {
    const location = useLocation();
    return (
        <Show when={!/^\/search\/?$/.test(location.pathname)} fallback={<Loading fallback={<div class="page narrow" aria-busy="true" />}><Search /></Loading>}>
            <Layout />
        </Show>
    );
}

function Layout(): JSX.Element {
    const location = useLocation();
    const page = createMemo(
        () => takePage(location.pathname, !!me()) ?? get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(location.pathname)}`),
    );
    return (
        <Errored
            fallback={(e: unknown) => {
                const err = unwrap(e);
                const unknown = err instanceof Problem && (err.status === 404 || err.code === 'not_resolvable');
                // Reached in the page, it may be an address the server answers itself (a redirect, a file).
                if (unknown && fromServer()) return <div class="page narrow" aria-busy="true" />;
                return (
                    <Loading>
                        {unknown ? <NotFound /> : <Failed error={err} />}
                    </Loading>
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

type Subject = { title?: string | null; display_name?: string | null; object?: { card?: { title?: string | null; text?: string | null } | null } | null };

/** At most `max` characters, cut at a word, as crates/una-web/src/public/meta.rs cuts a heading. */
function clip(text: string, max: number): string {
    const chars = Array.from(text.split(/\s+/).filter(Boolean).join(' '));
    if (chars.length <= max) return chars.join('');
    let cut = chars.slice(0, max - 1).join('');
    const space = cut.lastIndexOf(' ');
    if (space > max / 2) cut = cut.slice(0, space);
    return `${cut.trimEnd()}…`;
}

/** What a page about something is called, as the server's `<title>` says (meta.rs): its first subject block's title or name. */
function heading(page: ResolvedPage): string {
    for (const cell of page.cells) {
        for (const b of cell.blocks) {
            const d = (b.data ?? {}) as Subject;
            const Component = BLOCKS[b.kind];
            if (Component === Post || Component === Discussion || Component === Media) return d.title ?? '';
            if (Component === Profile || Component === Group) return d.display_name ?? '';
            if (Component === Activity) return d.object?.card?.title || clip(d.object?.card?.text ?? '', 80);
        }
    }
    return '';
}

/** The page una-rs resolved: inside the boundary, so its title is known when it names itself. */
function Page(props: { page: ResolvedPage }): JSX.Element {
    // The guest home's splash welcomes to the site, as UNA's home page and the server's <title> do (meta.rs); a page about something, by it.
    const title = () =>
        props.page.splash
            ? branding()
                ? t('page.home.welcome', { site: branding()!.name })
                : ''
            : heading(props.page) || props.page.title || (props.page.title_key && has(props.page.title_key) ? t(props.page.title_key) : props.page.title_key) || '';
    useTitle(title, !!props.page.splash);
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
