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
import { arrival, fromServer, useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage, type Schemas } from '../app/api';
import { takePage } from '../app/embedded';
import { nameOf, t } from '../app/i18n';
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
import { eventAt, mainBlocks as ofSubject, plainSubject, subjectBlock, tabAt } from '../blocks/subject';
import { ColumnEdges } from '../frame/columns';
import { resolveAt } from '../app/page-at';
import { pageWidth } from '../app/page-width';
import { PageHeader } from '../member/page-header';
import { restore } from '../member/scroll';
import { hostedList, withCategory, type ViewsBlock } from '../lists/views';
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

/** The address of the page itself that a tab of a person, a group or an event is on: any other address its own. */
const pageAt = (path: string) => eventAt(path)?.page ?? tabAt(path)?.page ?? path;
/** The address `page` was resolved for: its own, with what stood in its pattern's places. */
const addressOf = (page: ResolvedPage) => page.uri.replace(/\{(\w+)\}/g, (_, name: string) => (page.params as Record<string, string>)[name] ?? '').replace(/\/+$/, '');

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
                    addressOf(cur) === pageAt(targetPath));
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

    // A link to an event's comment names it after `#`, which the server never sees: the page it rendered had the
    // event's details, so the browser found nothing to scroll to. Its comments are drawn now.
    createEffect(
        () => (shown() && eventAt(location.pathname) && /^#comments?\b/.test(location.hash) ? location.hash.slice(1) : null),
        (named) => {
            if (named && !arrival.back) requestAnimationFrame(() => (document.getElementById(named) ?? document.querySelector('.block-comments'))?.scrollIntoView());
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
                {(p) => (
                    <Show when={refused(p())} fallback={<Page page={p()} />}>
                        {(e) => <Loading>{e().status === 404 ? <NotFound /> : <Failed error={e()} />}</Loading>}
                    </Show>
                )}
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

/** The components of what a page with a `{segment}` is about, as the server's SUBJECTS (render.rs). */
const SUBJECTS = new Set<unknown>([Post, Discussion, Profile, Group, Activity, Media, Album, Event]);

/**
 * Why a page has nothing to be about: what its first subject block answered, when it wasn't the item. The server sends
 * the shell for such a page (`public_blocks`), and an item a guest may not see answers as one that never was.
 */
function refused(page: ResolvedPage): Problem | null {
    if (!Object.keys(page.params).length) return null;
    const block = page.cells.flatMap((c) => c.blocks).find((b) => SUBJECTS.has(BLOCKS[b.kind]));
    return block && (block.error || block.data == null) ? new Problem(block.error?.status ?? 404, block.error?.code ?? 'not_found') : null;
}

/** Components that draw the page's own <h1>, as the server's OWN_HEADING (render.rs). */
const OWN_HEADING = new Set<unknown>([Intro, Post, Discussion, Profile, Group, Media, Album, Event]);

/** The block whose title is the page's <h1>, as the server's `public_blocks`: where no shown block draws its own, the first with a title, else the first (titled with the page's name). */
const headingBlock = (page: ResolvedPage) => {
    const shown = page.cells.flatMap((c) => c.blocks).filter((b) => !b.error && b.data != null && BLOCKS[b.kind]);
    return shown.some((b) => OWN_HEADING.has(BLOCKS[b.kind])) ? undefined : (shown.find((b) => words(b.title, b.title_key)) ?? shown[0]);
};

/** The page una-rs resolved: inside the boundary, so its title is known when it names itself. */
function Page(props: { page: ResolvedPage }): JSX.Element {
    // The site's front page (its splash, or a landing's intro at `/`) welcomes to the site, as UNA's home page and the
    // server's <title> do (meta.rs); a page about something, by it.
    const location = useLocation();
    /** The tab added to the page that the address names, which names the browser's tab too. */
    const tab = () => props.page.profile_tabs?.items.find((i) => i.id === props.page.profile_tabs?.shown);
    const about = () => (tab() ? t('web.groups.title', { section: tab()!.name, name: heading(props.page) }) : heading(props.page));
    const front = () => !!props.page.splash || (location.pathname === '/' && props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'layout.intro')));
    const name = () => nameOf(props.page.title, props.page.title_key);
    useTitle(() => (front() ? welcome() : about() || withCategory(props.page.cells.flatMap((c) => c.blocks), name())));
    const Splash = BLOCKS[SPLASH];
    const head = createMemo(() => subjectBlock(props.page));
    const top = createMemo(() => (props.page.header?.title_visible || head() ? undefined : headingBlock(props.page)));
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
    const mainBlocks = createMemo(() => ofSubject(props.page, cellBlocks((n) => n !== 'side' && n !== 'left' && n !== 'right'), location));

    const effectiveLayout = () => {
        if (props.page.splash) return 'single';
        if (props.page.layout === 'three_columns' && (leftBlocks().length || rightBlocks().length)) return 'three_columns';
        if ((props.page.layout === 'sidebar_left' || props.page.layout === 'sidebar_right') && sideBlocks().length) return props.page.layout;
        if (props.page.layout === 'three_columns' && sideBlocks().length) return 'sidebar_right';
        return 'single';
    };

    // The page's list the header is about: its Display menu (lists/views.tsx) and its Search are there.
    // A list a guest may not read as its address asks (`?filter=unread`) still shows its views, so Reset takes it back.
    const hostedOf = () => hostedList(mainBlocks(), props.page.header?.search_scope);
    const viewsList = (): ViewsBlock | undefined => {
        const b = hostedOf();
        return b ? { kind: b.kind, endpoint: b.endpoint, address: b.address, preset: b.preset, views: b.section_views, searchable: b.searchable, data: b.data } : undefined;
    };
    const header = createMemo(() => (!props.page.splash ? (props.page.header ?? null) : null), {
        equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    });
    const up = () => (!props.page.splash && props.page.up?.length ? props.page.up : null);

    return (
        <div
            class="page layout-page public-page"
            data-layout={effectiveLayout()}
            data-width={pageWidth(props.page.design, effectiveLayout())}
            data-sticky={sticky()}
            data-pad-hidden={padHidden()}
            data-gap-hidden={gapHidden()}
        >
            <Show when={header() || up() || head()}>
                <PageHeader header={header()} up={up()} list={viewsList()} submenu={props.page.submenu} subject={head() && plainSubject(() => props.page, location)} />
            </Show>
            {/* The splash stands for the home page's blocks: what's left of them (its sign-in form) it has a way to. */}
            <Show
                when={props.page.splash}
                fallback={
                    <>
                        <Show when={effectiveLayout() === 'three_columns' && leftBlocks().length}>
                            <aside class="layout-left">
                                <For each={leftBlocks()}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} compact />}</For>
                            </aside>
                        </Show>
                        <div class="layout-main">
                            <For each={effectiveLayout() !== 'single' ? mainBlocks() : head() ? [...mainBlocks(), ...sideBlocks()] : props.page.cells.flatMap((c) => c.blocks)}>
                                {(b) => <Shown block={b} top={b === top() ? name() : undefined} hosted={!!header() && b === hostedOf()} headed={b === head()?.block} />}
                            </For>
                        </div>
                        <Show when={(effectiveLayout() === 'sidebar_left' || effectiveLayout() === 'sidebar_right') && sideBlocks().length}>
                            <aside class="layout-side">
                                <For each={sideBlocks()}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} compact />}</For>
                            </aside>
                        </Show>
                        <Show when={effectiveLayout() === 'three_columns' && (rightBlocks().length || cellBlocks((n) => n === 'side').length)}>
                            <aside class="layout-right">
                                <For each={cellBlocks((n) => n === 'right' || n === 'side')}>{(b) => <Shown block={b} top={b === top() ? name() : undefined} compact />}</For>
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
function Shown(props: { block: ResolvedBlock; top?: string; compact?: boolean; hosted?: boolean; headed?: boolean }): JSX.Element {
    const location = useLocation();
    const Component = BLOCKS[props.block.kind];
    const title = () => words(props.block.title, props.block.title_key) || props.top || '';
    if (props.block.error || props.block.data == null) return null;
    const { kind, data, design, endpoint, target, address, preset, section_views: views, searchable } = props.block;
    if (Component) return <Component block={{ kind, title: title(), data, heading: props.top != null, design, endpoint, target, address, preset, views, searchable, hosted: !!props.hosted, headed: props.headed, compact: props.compact, path: location.pathname }} search={location.search} basePath={location.pathname} />;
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
