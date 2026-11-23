/**
 * A page for a signed-in member (docs/web-member.md): the gate first, then
 * what una-rs's layout says is at the address (`GET /layout/resolve`, or
 * the copy the shell carried), with its feeds live, its item as the item
 * view, and the layout's other blocks as their components.
 *
 * - The gate: an address outside `[web] member_routes` isn't answered here
 *   (elsewhere.tsx sends the member to the other client, or says so).
 * - A page reached by Back is the one this tab held, with its feeds as they
 *   were left, and the scroll is put back (scroll.ts). A page reached by a
 *   link is asked for again.
 * - While an item's page loads, what a feed held of the item is shown in
 *   its place, never a blank frame.
 * - An item the stream says is gone, and one the API no longer answers
 *   that this tab had shown, are "no longer available"; one it never
 *   answered is the not-found page.
 *
 * A lazy chunk: guests never load it, nor the first load.
 */
import { createEffect, createMemo, createSignal, flush, For, lazy, Loading, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Me, type ResolvedPage, type Schemas } from '../app/api';
import { patient } from '../app/chunks';
import { gate, takePage } from '../app/embedded';
import { answers } from '../app/gate';
import { has, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrival, fromServer, useLocation } from '../app/router';
import { BLOCKS } from '../blocks/registry';
import { Profile } from '../blocks/profile';
import { Profiles } from '../blocks/profiles';
import type { Group } from '../groups/model';
import { screenAt } from '../groups/routes';
import { messagesAt } from '../messages/routes';
import { searchAt } from '../search/routes';
import { settingsAt } from '../settings/routes';
import { groupOf } from '../groups/store';
import { pageOf, sectionAt } from '../profiles/address';
import { useTitle } from '../frame/title';
import { MemberHome } from '../pages/member-home';
import { NotFound } from '../pages/not-found';
import { Elsewhere } from './elsewhere';
import { LiveFeed } from './feed';
import { ItemView, itemTitle } from './item';
import { fromActivity, fromBlock, ITEM_BLOCKS, itemAt, type Activity, type Posting, type Shown } from './model';
import { restore } from './scroll';
import { ItemComments } from './seams';
import { activity, activityOfItem, claim, itemGone, itemKnown, keep, keepPage, pageAt, pin } from './store';
import './member.css';

// Groups (docs/web-member-groups.md): the header on a group's timeline, the list on /groups, and the group pages the app shows itself.
const GroupHeader = lazy(patient(() => import('../groups/header').then((m) => ({ default: m.GroupHeader }))));
const GroupBrowser = lazy(patient(() => import('../groups/list').then((m) => ({ default: m.GroupBrowser }))));
const GroupScreen = lazy(patient(() => import('../groups/screen').then((m) => ({ default: m.GroupScreen }))));

// Stage 4h (docs/web-member-messenger.md): every address under /messages is the messenger's, a chunk of its own.
const messenger = () => import('../messages/messenger');
const Messenger = lazy(patient(() => messenger().then((m) => ({ default: m.Messenger }))));
// Its chunk on intent (stage 4i): when the pointer or focus first reaches a link under /messages, as the rail's and
// the phone bar's Messages are; once, by one listener on the document, so the frame's code doesn't change.
const warmMessenger = (e: Event) => {
    if (!(e.target instanceof Element) || !e.target.closest('a[href^="/messages"]')) return;
    document.removeEventListener('pointerover', warmMessenger);
    document.removeEventListener('focusin', warmMessenger);
    void messenger().catch(() => {});
};
if (typeof document !== 'undefined') {
    document.addEventListener('pointerover', warmMessenger, { passive: true });
    document.addEventListener('focusin', warmMessenger);
}

// Stage 4k (docs/web-member-settings.md): /settings and its sections are the settings screen's, and /confirm (the mailed
// confirmation's link) a page of its own, each a chunk; the screen's chunk on intent too, from any link under /settings
// (the account menu's Settings), as the messenger's.
const settings = () => import('../settings/settings');
const SettingsScreen = lazy(patient(() => settings().then((m) => ({ default: m.SettingsScreen }))));
const ConfirmPage = lazy(patient(() => import('../pages/confirm').then((m) => ({ default: m.ConfirmPage }))));
const warmSettings = (e: Event) => {
    if (!(e.target instanceof Element) || !e.target.closest('a[href^="/settings"]')) return;
    document.removeEventListener('pointerover', warmSettings);
    document.removeEventListener('focusin', warmSettings);
    void settings().catch(() => {});
};
if (typeof document !== 'undefined') {
    document.addEventListener('pointerover', warmSettings, { passive: true });
    document.addEventListener('focusin', warmSettings);
}

// Stage 4j (docs/web-member-search.md): /search is the search page's, a chunk of its own, the guests' too.
const Search = lazy(patient(() => import('../search/screen').then((m) => ({ default: m.Search }))));

// Stage 4d (docs/web-member-profiles.md): a profile's header and sections, and People, each a chunk of its own.
const ProfileHeader = lazy(patient(() => import('../profiles/header').then((m) => ({ default: m.ProfileHeader }))));
const ProfileSection = lazy(patient(() => import('../profiles/sections').then((m) => ({ default: m.ProfileSection }))));
const People = lazy(patient(() => import('../profiles/people').then((m) => ({ default: m.People }))));

type ResolvedBlock = Schemas['ResolvedBlock'];
type Block = { kind: string; title: string; title_key?: string | null; endpoint?: string | null; data?: unknown; error?: { status?: number; code?: string } | null };

export function MemberPage(props: { me: Me }): JSX.Element {
    const location = useLocation();
    const here = () => {
        const g = gate();
        return !g || answers(g.member_routes, location.pathname);
    };
    // A group's sections, its invite link and a new group are the app's own pages, not the layout's; so is the messenger.
    const screen = createMemo(() => screenAt(location.pathname));
    const messages = createMemo(() => messagesAt(location.pathname, location.search));
    const search = createMemo(() => searchAt(location.pathname) !== null);
    const setting = createMemo(() => settingsAt(location.pathname, location.search), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
    return (
        <Show when={here()} fallback={<Elsewhere neoUrl={gate()?.neo_url ?? ''} />}>
            <Show
                when={!setting()}
                fallback={
                    <Loading fallback={<div class="page narrow" aria-busy="true" data-ui="settings-wait" />}>
                        <Show when={setting()?.kind === 'confirm'} fallback={<SettingsScreen screen={setting() as Exclude<NonNullable<ReturnType<typeof settingsAt>>, { kind: 'confirm' }>} me={props.me} />}>
                            <ConfirmPage token={(setting() as { token: string }).token} />
                        </Show>
                    </Loading>
                }
            >
            <Show
                when={!search()}
                fallback={
                    <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                        <Search />
                    </Loading>
                }
            >
            <Show
                when={messages()}
                fallback={
                    <Show when={screen()} fallback={<Answered me={props.me} />}>
                        {(s) => (
                            <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                                <GroupScreen screen={s()} />
                            </Loading>
                        )}
                    </Show>
                }
            >
                {(m) => (
                    <Loading fallback={<div class="page narrow" aria-busy="true" data-ui="messenger-wait" />}>
                        <Messenger screen={m()} me={props.me} />
                    </Loading>
                )}
            </Show>
            </Show>
            </Show>
        </Show>
    );
}

type State = { path: string; page?: ResolvedPage; error?: unknown };

function Answered(props: { me: Me }): JSX.Element {
    const location = useLocation();
    // Before anything held is read: what another viewer was answered in this tab is forgotten.
    claim(props.me.active_profile_id);
    let turn = 0;
    /**
     * What is at the address `at`, at once when this tab holds it, and what to ask for otherwise: the layout's page
     * it is, a profile's for a section of one (profiles/address.ts), which the server's copy was resolved for too.
     */
    const start = (at: string): State => {
        const path = pageOf(at);
        const came = takePage(at, true) ?? (at === path ? undefined : takePage(path, true));
        if (came) keepPage(path, came);
        const page = came ?? (arrival.back ? pageAt(path) : undefined);
        return { path, page };
    };
    const [state, setState] = createSignal<State>(start(location.pathname));
    const ask = (path: string, then?: () => void) => {
        const mine = ++turn;
        get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path)}`).then(
            (page) => {
                if (mine !== turn) return;
                keepPage(path, page);
                setState({ path, page });
                then?.();
            },
            (error: unknown) => mine === turn && setState({ path, error }),
        );
    };
    const show = (at: string) => {
        const next = start(at);
        setState(next);
        if (next.page) {
            turn++;
            restore();
        } else ask(next.path);
    };
    if (state().page) restore();
    else ask(state().path);
    createEffect(
        () => location.pathname,
        // Between a profile's sections the page stays: only what its main column shows changes.
        (at) => {
            if (pageOf(at) !== state().path && !screenAt(at) && !messagesAt(at) && !searchAt(at) && !settingsAt(at)) show(at);
        },
    );
    // Another profile, another viewer: nothing held is theirs. The page stays as it is until theirs has come,
    // and focus, which was on what is replaced (the switch), goes to the heading that names who they are now.
    createEffect(
        () => props.me.active_profile_id,
        (now) => {
            if (!claim(now)) return;
            ask(pageOf(location.pathname), () => {
                flush();
                const heading = document.querySelector<HTMLElement>('main h1');
                if (document.activeElement !== document.body || !heading) return;
                heading.tabIndex = -1;
                heading.focus({ preventScroll: true });
            });
        },
    );
    return (
        <Show
            when={state().error === undefined}
            fallback={
                <Failure
                    error={state().error}
                    retry={() => {
                        setState({ path: state().path });
                        ask(state().path);
                    }}
                />
            }
        >
            <Show when={state().page} keyed fallback={<Pending path={state().path} />}>
                {(page) => <View page={page} me={props.me} refresh={(then) =>
                            ask(state().path, () => {
                                // The page asked for again is drawn before `then` looks for what is on it.
                                flush();
                                then?.();
                            })
                        } />}
            </Show>
        </Show>
    );
}

/** While the page is asked for: what a feed held of the item the address names, else the page's room. */
function Pending(props: { path: string }): JSX.Element {
    const held = () => {
        const item = itemAt(props.path);
        return item ? activityOfItem(item.id) : undefined;
    };
    return (
        <Show when={held()} fallback={<div class="page narrow" aria-busy="true" data-ui="member-pending" />}>
            {(a) => (
                <div class="page narrow member-page" data-ui="member-page" data-pending>
                    <div class="member-main">
                        <ItemView shown={fromActivity(a())} activity={a()} />
                    </div>
                </div>
            )}
        </Show>
    );
}

function Failure(props: { error: unknown; retry: () => void }): JSX.Element {
    const unknown = () => props.error instanceof Problem && (props.error.status === 404 || props.error.code === 'not_resolvable');
    // Reached in the page, it may be an address the server answers itself (a redirect, a file).
    if (unknown() && fromServer()) return <div class="page narrow" aria-busy="true" />;
    return (
        <Show when={!unknown()} fallback={<NotFound />}>
            <div class="page narrow" data-ui="member-failed">
                <p class="form-error" role="alert">
                    {problemText(props.error)}
                </p>
                <div class="actions start">
                    <button type="button" class="button primary" onClick={props.retry}>
                        {t('web.retry')}
                    </button>
                </div>
            </div>
        </Show>
    );
}

const blocksOf = (page: ResolvedPage, side: boolean): Block[] =>
    page.cells.filter((c) => /^(side|left|right)/.test(c.name) === side).flatMap((c) => c.blocks as ResolvedBlock[] as Block[]);

/** The item an item page is about: its first item block, as it answered or as it failed. */
function subject(page: ResolvedPage): { block: Block; shown: Shown | null } | null {
    for (const cell of page.cells) {
        for (const b of cell.blocks as Block[]) {
            if (b.kind in ITEM_BLOCKS) return { block: b, shown: b.error || b.data == null ? null : fromBlock(b.kind, b.data) };
        }
    }
    return null;
}

const words = (b: Block) => b.title || (b.title_key && has(b.title_key) ? t(b.title_key) : '');

function View(props: { page: ResolvedPage; me: Me; refresh: (then?: () => void) => void }): JSX.Element {
    const location = useLocation();
    const about = subject(props.page);
    const id = about ? (props.page.params.id ?? about.shown?.id ?? '') : '';
    const home = props.page.uri === '/';
    // A feed post's page is its activity, which the stream keeps current and may take away.
    const live = about?.block.kind === 'timeline.feed_post' && about.shown ? (about.block.data as Activity) : undefined;
    if (live) {
        keep(live);
        onCleanup(pin(live.id));
    }
    const shown = createMemo((): Shown | null => {
        if (!about?.shown) return null;
        const now = live && activity(live.id);
        return now ? fromActivity(now, true) : about.shown;
    });
    const missing = () => !!about && (!shown() || itemGone(id));
    const named = props.page.title || (props.page.title_key && has(props.page.title_key) ? t(props.page.title_key) : '');
    const title = () => (missing() ? null : shown() ? itemTitle(shown() as Shown) : named);
    // The home is named by who is signed in (member-home.tsx), as before.
    if (!home) useTitle(title);
    const headed = !!about || home || props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'identity.profile' || b.kind === 'groups.view'));
    const side = blocksOf(props.page, true);
    // A group's page: its timeline takes the viewer's posts when the group says they may post there, as it
    // says now (a member who just joined may).
    const answered = (() => {
        for (const cell of props.page.cells) {
            for (const b of cell.blocks as Block[]) {
                const g = b.kind === 'groups.view' && !b.error ? (b.data as Group | null) : null;
                if (g) return g;
            }
        }
        return null;
    })();
    const group = (): Posting | null => {
        const g = answered && (groupOf(answered.id) ?? answered);
        return g ? { id: g.id, can_post: g.viewer?.can_post === true } : null;
    };
    // A profile's page: the section its address names (`/people/12/about`) is shown in place of the timeline.
    const infoShown = props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'fields.profile_info' && !b.error));
    const person = (() => {
        for (const cell of props.page.cells) {
            for (const b of cell.blocks as Block[]) {
                const p = b.kind === 'identity.profile' && !b.error ? (b.data as Schemas['Profile'] | null) : null;
                if (p && p.id === props.page.params.id) return { block: b, profile: p };
            }
        }
        return null;
    })();
    const section = () =>
        person && (!person.profile.restricted || props.me.profiles.some((p) => p.id === person.profile.id)) ? sectionAt(location.pathname, location.search) : null;
    const blockView = (b: Block, main: boolean) => (
        <BlockView block={b} main={main} item={id} shown={b === about?.block ? shown() : null} about={shown()} live={live} group={group()} me={props.me} refresh={props.refresh} />
    );
    const render = (b: Block, main: boolean) => {
        if (!main || !person) return blockView(b, main);
        if (b === person.block)
            return (
                <>
                    {blockView(b, main)}
                    <Show when={section()} keyed>
                        {(s) => (
                            <Loading fallback={<div class="profile-section" aria-busy="true" />}>
                                <ProfileSection profile={person.profile} section={s.section} kind={s.kind} path={s.page} fields={!infoShown} />
                            </Loading>
                        )}
                    </Show>
                </>
            );
        // The timeline stays as it was left while a section is shown, so coming back to it finds the same place.
        return <div class="profile-timeline" hidden={!!section()}>{blockView(b, main)}</div>;
    };
    return (
        <Show when={!missing()} fallback={<Missing known={itemGone(id) || itemKnown(id) || !!about?.shown} />}>
            <div
                class={`page member-page${side.length || home ? '' : ' narrow'}`}
                data-ui="member-page"
                data-uri={props.page.uri}
                data-layout={side.length || home ? (props.page.layout === 'sidebar_left' ? 'sidebar_left' : 'sidebar_right') : 'single'}
            >
                <Show when={!headed}>
                    <h1 class="visually-hidden">{named}</h1>
                </Show>
                <Show when={home}>
                    <div class="member-top">
                        <MemberHome me={props.me} />
                    </div>
                </Show>
                <div class="member-main">
                    <For each={blocksOf(props.page, false)}>{(b) => render(b, true)}</For>
                </div>
                <Show when={side.length}>
                    <aside class="member-side">
                        <For each={side}>{(b) => render(b, false)}</For>
                    </aside>
                </Show>
            </div>
        </Show>
    );
}

/** An item that isn't there: gone since this tab showed it, or never this viewer's to see. */
function Missing(props: { known: boolean }): JSX.Element {
    return (
        <Show when={props.known} fallback={<NotFound />}>
            <NotFound mark="…" ui="item-gone" title={t('web.item.gone.title')} text={t('web.item.gone.text')} />
        </Show>
    );
}

/** A block by what shows it: a feed live, an item as its view, comments in their seam, the rest by the layout's components; a failed one not at all. */
function BlockView(props: {
    block: Block;
    main: boolean;
    item: string;
    shown: Shown | null;
    about: Shown | null;
    live?: Activity;
    group: Posting | null;
    me: Me;
    refresh: (then?: () => void) => void;
}): JSX.Element {
    const b = props.block;
    if (b.error || b.data == null) return null;
    const title = words(b);
    const Stage3 = BLOCKS[b.kind];
    // A group's header, with what the viewer may do there; until its code comes, the header guests see.
    if (b.kind === 'groups.view') {
        return (
            <Loading fallback={Stage3 ? <Stage3 block={{ kind: b.kind, title, data: b.data }} /> : null}>
                <GroupHeader group={b.data as Group} section="timeline" refresh={props.refresh} />
            </Loading>
        );
    }
    // The list of groups in a page's main column is where a member finds groups and their own.
    if (b.kind === 'groups.list' && props.main) {
        return (
            <Loading fallback={Stage3 ? <Stage3 block={{ kind: b.kind, title, data: b.data }} /> : null}>
                <GroupBrowser block={{ kind: b.kind, title, data: b.data, endpoint: b.endpoint }} />
            </Loading>
        );
    }
    // A profile's header with what a member may do there; stage 3's header until its code has come.
    if (b.kind === 'identity.profile' && props.main) {
        const shown = { kind: b.kind, title, data: b.data };
        return (
            <Loading fallback={<Profile block={shown} />}>
                <ProfileHeader profile={b.data as Schemas['Profile']} me={props.me} refresh={props.refresh} />
            </Loading>
        );
    }
    if (b.kind === 'identity.people' && Array.isArray((b.data as { items?: unknown }).items)) {
        const shown = { kind: b.kind, title, data: b.data };
        return (
            <Loading fallback={<Profiles block={shown} />}>
                <People title={title} endpoint={b.endpoint ?? null} data={b.data as Schemas['Page_ProfileRow']} search={props.main} />
            </Loading>
        );
    }
    if (b.kind.startsWith('timeline.') && Array.isArray((b.data as { items?: unknown }).items)) {
        return <LiveFeed kind={b.kind} title={title} endpoint={b.endpoint ?? null} data={b.data as Schemas['Page_Activity']} main={props.main} group={props.group} />;
    }
    if (b.kind in ITEM_BLOCKS) {
        return <Show when={props.shown}>{(shown) => <ItemView shown={shown()} activity={props.live && (activity(props.live.id) ?? props.live)} />}</Show>;
    }
    if (b.kind === 'social.comments') {
        return (
            <div id="comments">
                {/* The activity that shows the item, when this tab holds one (its own page's, or a feed's card): the thread hears of new comments by it. */}
                <ItemComments block={{ kind: b.kind, title, data: b.data }} item={props.item} canComment={props.about?.may?.comment} activity={(props.live && activity(props.live.id)) ?? props.live ?? activityOfItem(props.item)} />
            </div>
        );
    }
    const Component = BLOCKS[b.kind];
    return Component ? <Component block={{ kind: b.kind, title, data: b.data }} /> : null;
}
