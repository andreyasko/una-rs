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
import { createEffect, createMemo, createSignal, For, lazy, Loading, Show } from 'solid-js';
import { fromServer, useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage, type Schemas } from '../app/api';
import { takePage } from '../app/embedded';
import { has, t } from '../app/i18n';
import { me } from '../app/session';
import { Activity } from '../blocks/activity';
import { Album } from '../blocks/album';
import { Discussion } from '../blocks/discussion';
import { Event } from '../blocks/event';
import { Group } from '../blocks/group';
import { Intro } from '../blocks/intro';
import { Media } from '../blocks/media';
import { Post } from '../blocks/post';
import { Profile } from '../blocks/profile';
import { BLOCKS, SPLASH } from '../blocks/registry';
import { showsSomething } from '../blocks/shows';
import { ColumnEdges } from '../frame/columns';
import { resolveAt } from '../app/page-at';
import { PageHeader } from '../member/page-header';
import { restore } from '../member/scroll';
import { hasViews, withCategory, type ViewsBlock } from '../lists/views';
import { useTitle, welcome } from '../frame/title';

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
    const at = () => resolveAt(location.pathname, location.search);
    const initialPath = at();
    const initialEmbedded = takePage(initialPath, !!me()) ?? null;
    const [shown, setShown] = createSignal<ResolvedPage | null>(initialEmbedded);
    const [err, setErr] = createSignal<unknown>(null);
    let turn = 0;

    createEffect(
        () => at(),
        (path) => {
            if (initialEmbedded && path === initialPath && shown() === initialEmbedded) {
                // Back on it before another's answer came (a search typed and cleared): that one is dropped.
                turn++;
                setErr(null);
                restore();
                return;
            }
            const mine = ++turn;
            const embedded = takePage(path, !!me());
            if (embedded) {
                setErr(null);
                setShown(embedded);
                restore();
                return;
            }
            const cur = shown();
            const targetPath = path.split('?')[0]?.replace(/\/+$/, '') ?? '';
            const sameSection =
                cur != null &&
                ((cur.header?.tabs ?? []).some(
                    (tab) => tab.target.type === 'route' && tab.target.path.replace(/\/+$/, '') === targetPath,
                ) ||
                    cur.uri.replace(/\/+$/, '') === targetPath);
            if (!sameSection) setShown(null);
            setErr(null);
            get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path)}`).then(
                (p) => {
                    if (mine !== turn) return;
                    setShown(p);
                    restore();
                },
                (e: unknown) => {
                    if (mine !== turn) return;
                    setErr(e);
                },
            );
        },
    );

    return (
        <Show
            when={err() === null}
            fallback={(() => {
                const e = unwrap(err());
                const unknown = e instanceof Problem && (e.status === 404 || e.code === 'not_resolvable');
                if (unknown && fromServer()) return <div class="page narrow" aria-busy="true" />;
                return (
                    <Loading>
                        {unknown ? <NotFound /> : <Failed error={e} />}
                    </Loading>
                );
            })()}
        >
            <Show when={shown()} fallback={<div class="page narrow" aria-busy="true" />}>
                {(p) => <Page page={p()} />}
            </Show>
        </Show>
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
            if (Component === Post || Component === Discussion || Component === Media || Component === Album || Component === Event) return d.title ?? '';
            if (Component === Profile || Component === Group) return d.display_name ?? '';
            if (Component === Activity) return d.object?.card?.title || clip(d.object?.card?.text ?? '', 80);
        }
    }
    return '';
}

/** Components that draw the page's own <h1>, as the server's OWN_HEADING (render.rs). */
const OWN_HEADING = new Set<unknown>([Intro, Post, Discussion, Profile, Group, Media, Album, Event]);

/** The block whose title is the page's <h1>, as the server's `public_blocks`: where no shown block draws its own, the first with a title, else the first (titled with the page's name). */
const headingBlock = (page: ResolvedPage) => {
    const shown = page.cells.flatMap((c) => c.blocks).filter((b) => !b.error && b.data != null && BLOCKS[b.kind]);
    return shown.some((b) => OWN_HEADING.has(BLOCKS[b.kind])) ? undefined : (shown.find((b) => words(b.title, b.title_key)) ?? shown[0]);
};

/** Resolve explicit or automatic container width (`auto` picks by effective column layout). */
function resolveWidth(design: Schemas['PageDesign'] | undefined, layout: string): 'narrow' | 'standard' | 'wide' | 'full' {
    const w = (design as { width?: string } | undefined)?.width;
    if (w === 'narrow' || w === 'standard' || w === 'wide' || w === 'full') return w;
    // Columns beside the content take the wide page: a list keeps its room next to them.
    return layout === 'single' ? 'narrow' : 'wide';
}

/** The page una-rs resolved: inside the boundary, so its title is known when it names itself. */
function Page(props: { page: ResolvedPage }): JSX.Element {
    // The site's front page (its splash, or a landing's intro at `/`) welcomes to the site, as UNA's home page and the
    // server's <title> do (meta.rs); a page about something, by it.
    const location = useLocation();
    const front = () => !!props.page.splash || (location.pathname === '/' && props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'layout.intro')));
    const name = () => props.page.title || (props.page.title_key && has(props.page.title_key) ? t(props.page.title_key) : props.page.title_key) || '';
    useTitle(() => (front() ? welcome() : heading(props.page) || withCategory(props.page.cells.flatMap((c) => c.blocks), name())));
    const Splash = BLOCKS[SPLASH];
    const top = createMemo(() => (props.page.header?.title_visible ? undefined : headingBlock(props.page)));
    const padHidden = () => props.page.design?.padding_hidden_on?.join(' ') || undefined;
    const gapHidden = () => props.page.design?.gap_hidden_on?.join(' ') || undefined;
    const sticky = () => ((props.page.design as { sticky_columns?: boolean } | undefined)?.sticky_columns === false ? 'false' : 'true');

    const cellBlocks = (match: (name: string) => boolean) =>
        props.page.cells
            .filter((c) => match(c.name))
            .flatMap((c) => c.blocks)
            .filter(showsSomething);

    const leftBlocks = createMemo(() => cellBlocks((n) => n === 'left'));
    const rightBlocks = createMemo(() => cellBlocks((n) => n === 'right'));
    const sideBlocks = createMemo(() => cellBlocks((n) => n === 'side' || n === 'left' || n === 'right'));
    const mainBlocks = createMemo(() => cellBlocks((n) => n !== 'side' && n !== 'left' && n !== 'right'));

    const effectiveLayout = () => {
        if (props.page.splash) return 'single';
        if (props.page.layout === 'three_columns' && (leftBlocks().length || rightBlocks().length)) return 'three_columns';
        if ((props.page.layout === 'sidebar_left' || props.page.layout === 'sidebar_right') && sideBlocks().length) return props.page.layout;
        if (props.page.layout === 'three_columns' && sideBlocks().length) return 'sidebar_right';
        return 'single';
    };
    const width = () => resolveWidth(props.page.design, effectiveLayout());
    const fullMain = () => effectiveLayout() === 'single';

    // The page's list that shows as views (lists/views.tsx): the header draws its Display menu.
    // A list a guest may not read as its address asks (`?filter=unread`) still shows its views, so Reset takes it back.
    const hostedOf = () => mainBlocks().find((b) => 'address' in b && hasViews({ kind: b.kind, address: b.address }));
    const viewsList = (): ViewsBlock | undefined => {
        const b = hostedOf();
        return b && 'address' in b ? { kind: b.kind, endpoint: b.endpoint, address: b.address, preset: b.preset, views: b.section_views, searchable: b.searchable, data: b.data } : undefined;
    };
    const header = createMemo(() => (!props.page.splash ? (props.page.header ?? null) : null), {
        equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    });
    const up = () => (!props.page.splash && props.page.up?.length ? props.page.up : null);

    return (
        <div
            class="page layout-page public-page"
            data-layout={effectiveLayout()}
            data-width={width()}
            data-sticky={sticky()}
            data-pad-hidden={padHidden()}
            data-gap-hidden={gapHidden()}
        >
            <Show when={header() || up()}>
                <PageHeader header={header()} up={up()} list={viewsList()} submenu={props.page.submenu} />
            </Show>
            {/* The splash stands for the home page's blocks: what's left of them (its sign-in form) it has a way to. */}
            <Show
                when={props.page.splash}
                fallback={
                    <>
                        <Show when={effectiveLayout() === 'three_columns' && leftBlocks().length}>
                            <aside class="layout-left">
                                <For each={leftBlocks()}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} full={false} compact />}</For>
                            </aside>
                        </Show>
                        <div class="layout-main">
                            <For each={effectiveLayout() === 'single' ? props.page.cells.flatMap((c) => c.blocks) : mainBlocks()}>
                                {(b) => <Shown block={b} top={b === top() ? name() : undefined} full={fullMain()} hosted={!!header() && b === hostedOf()} />}
                            </For>
                        </div>
                        <Show when={(effectiveLayout() === 'sidebar_left' || effectiveLayout() === 'sidebar_right') && sideBlocks().length}>
                            <aside class="layout-side">
                                <For each={sideBlocks()}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} full={false} compact />}</For>
                            </aside>
                        </Show>
                        <Show when={effectiveLayout() === 'three_columns' && (rightBlocks().length || cellBlocks((n) => n === 'side').length)}>
                            <aside class="layout-right">
                                <For each={cellBlocks((n) => n === 'right' || n === 'side')}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} full={false} compact />}</For>
                            </aside>
                        </Show>
                    </>
                }
            >
                {(s) => (
                    <div class="layout-main">
                        <Splash block={{ kind: SPLASH, title: '', data: s() }} />
                    </div>
                )}
            </Show>
            <ColumnEdges layout={effectiveLayout()} />
        </div>
    );
}

/** A block by its component; a failed one not at all; one of a kind with no component yet as a row naming it. */
/** `top`, the page's name, when the block's title is the page's <h1>: the name stands in for a title it lacks. */
function Shown(props: { block: ResolvedBlock; top?: string; full?: boolean; compact?: boolean; hosted?: boolean }): JSX.Element {
    const location = useLocation();
    const Component = BLOCKS[props.block.kind];
    const title = () => words(props.block.title, props.block.title_key) || props.top || '';
    if (props.block.error || props.block.data == null) return null;
    const design = 'design' in props.block ? props.block.design : undefined;
    const endpoint = 'endpoint' in props.block ? props.block.endpoint : undefined;
    const target = 'target' in props.block ? props.block.target : undefined;
    const address = 'address' in props.block ? props.block.address : undefined;
    const preset = 'preset' in props.block ? props.block.preset : undefined;
    const views = 'section_views' in props.block ? props.block.section_views : undefined;
    const searchable = 'searchable' in props.block && props.block.searchable;
    const hosted = !!props.hosted;
    if (Component) return <Component block={{ kind: props.block.kind, title: title(), data: props.block.data, heading: props.top != null, design, endpoint, target, address, preset, views, searchable, hosted, full: props.full ?? true, compact: props.compact }} search={location.search} basePath={location.pathname} />;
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
