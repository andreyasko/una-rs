/**
 * A page for a signed-in member (docs/web-member.md): the gate first, then
 * what una-rs's layout says is at the address (`GET /layout/resolve`, or
 * the copy the shell carried), with its feeds live, its item as the item
 * view, and the layout's other blocks as their components.
 *
 * - The gate: an address outside `[web] member_routes` isn't answered here
 *   (elsewhere.tsx sends the member to the other client, or says so).
 * - A page reached by Back is the one this tab held, with its feeds as they
 *   were left, and the scroll is put back (scroll.ts). One a link leads back
 *   to is drawn from that copy too, and asked for again behind it: its feeds
 *   take what is new behind "N new posts", and a page that changed
 *   otherwise is drawn anew. A page this tab doesn't hold is asked for.
 * - A profile's and a group's sections are their page's, which stays with
 *   its header while the address moves between them.
 * - While a page is asked for, the one being left stays, up to `READY_MS`,
 *   and then its room is shown, with an item's way back in its header; an item
 *   a feed held is shown from the feed's copy at once. An item's page is
 *   asked for as its link is pointed at (ahead.ts).
 * - An item shown a moment was viewed, and a discussion read (seen.ts).
 * - A page is drawn once the chunks its first view needs are in
 *   (`prepare`), so none of its parts comes in later, in a fallback's
 *   place, and moves what is under it (docs/web-member.md, "What the page
 *   draws first").
 * - An item the stream says is gone, and one the API no longer answers
 *   that this tab had shown, are "no longer available"; one it never
 *   answered is the not-found page.
 *
 * A lazy chunk: guests never load it, nor the first load.
 */
import { createEffect, createMemo, createSignal, flush, For, lazy, Loading, onCleanup, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Me, type ResolvedPage, type Schemas } from '../app/api';
import { pause } from '../app/boot';
import { resolveAt } from '../app/page-at';
import { pageWidth } from '../app/page-width';
import { patient } from '../app/chunks';
import { firstView, gate, rendered, takePage } from '../app/embedded';
import { answers, elsewhere } from '../app/gate';
import { offline, whenBack } from '../app/kept';
import { viaWorker } from '../app/realtime';
import { drawable, holdView, keepView, noNetwork, readView, viewNow, type Kept } from '../app/views';
import { has, loadRenderer, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrival, fromServer, useLocation, type Where } from '../app/router';
import { loadDiscussionControls } from '../blocks/discussion_list';
import { forgetLists } from '../lists/kept';
import { loadRowMenu } from '../lists/row-menu';
import { Form, forEveryone } from '../blocks/form';
import { about as blockAbout, nobodyThere } from '../blocks/refused';
import { BLOCKS } from '../blocks/registry';
import type { BlockProps } from '../blocks/parts';
import { showsSomething } from '../blocks/shows';
import { eventAt, eventPart, eventTabs, inPart, plainSubject, subjectBlock, tabAt, type Subject } from '../blocks/subject';
import { Profiles } from '../blocks/profiles';
import type { Group } from '../groups/model';
import { groupSectionAt, screenAt } from '../groups/routes';
import { messagesAt } from '../messages/routes';
import { threadsAt } from '../threads/routes';
import { searchAt } from '../search/routes';
import { settingsAt } from '../settings/routes';
import { paymentsAt } from '../payments/routes';
import { groupOf, keepGroup } from '../groups/store';
import { sectionAt } from '../profiles/address';
import { ColumnEdges } from '../frame/columns';
import { focusOn, useTitle } from '../frame/title';
import { MemberHome } from '../pages/member-home';
import { Dashboard } from './dashboard';
import { NotFound } from '../pages/not-found';
import { Elsewhere, NotHereYet } from './elsewhere';
import { Failure, whyNot } from './failure';
import { LiveFeed } from './feed';
import { eventSubject, ItemView, itemTitle } from './item';
import { fromActivity, fromBlock, ITEM_BLOCKS, itemAt, ownScreen, type Activity, type Shown } from './model';
import { askPage, dropAhead, takeAhead } from './ahead';
import { arrive, drawsLater, landed, READY_MS, refocus, settled } from './morph';
import { restore, stay } from './scroll';
import { hasNew, watchSeen } from './seen';
import { ItemComments, PostBlock, preloadThread } from './seams';
import { PageHeader } from './page-header';
import { hostedList, withCategory, type ViewsBlock } from '../lists/views';

/** A block as its views read it (lists/views.tsx). */
const asViews = (b: Block): ViewsBlock => ({ kind: b.kind, endpoint: b.endpoint, address: b.address, preset: b.preset, views: b.section_views, searchable: b.searchable, data: b.data });
import { activity, activityOfItem, claim, drawing, dropped, itemGone, itemKnown, keep, forgetPage, keepPage, pageAt, pageLike, pin, refreshed, rememberPage, subjectGone, tabPages } from './store';
import { pageIs, shape, storedAt, subjectOf } from './views-model';
import './member.css';
import { Wait } from '../ui/wait';

// The desktop layer (desktop/pane.tsx) draws an item with these, asked for from this chunk so that importing them
// there splits none of the member page's chunks (`npm run budget`).
export { ItemView, ItemComments, activityOfItem, fromActivity, fromBlock, itemAt, ITEM_BLOCKS };
export { itemPath } from './model';

// Groups (docs/web-member-groups.md): the header on a group's timeline, the list on /groups, and the group pages the app shows itself.
const GroupHeader = lazy(patient(() => import('../groups/header').then((m) => ({ default: m.GroupHeader }))));
const GroupBrowser = lazy(patient(() => import('../groups/list').then((m) => ({ default: m.GroupBrowser }))));
const GroupScreen = lazy(patient(() => import('../groups/screen').then((m) => ({ default: m.GroupScreen }))));
// A group's About, Members, Content and Settings: sections of its page, in the timeline's place under its header.
const GroupSection = lazy(patient(() => import('../groups/screen').then((m) => ({ default: m.GroupSection }))));

dropped.add(dropAhead).add(forgetLists);

/** Lists of cards whose menu (right-click) a page waits for, as the discussions' waits for its rows' controls. */
const ROW_MENUS = new Set(['posts.list', 'photos.list', 'videos.list', 'files.list', 'albums.list', 'events.list']);

/**
 * Whether this app doesn't answer the page at `at`, a path with or without its query, for members yet (the gate,
 * docs/web-member.md): what the layout has there is asked for as any page is, and nothing of it drawn but that it isn't
 * here yet, or that there is none.
 */
const outside = (at: string): boolean => {
    const g = gate();
    return !!g && !answers(g.member_routes, at.split('?')[0]!);
};
/** What a page una-rs rendered for guests at such an address says to a member: that there is one. No path is its pattern. */
const THERE = { uri: '{}', params: {}, cells: [] } as unknown as ResolvedPage;

/**
 * The layout page an address is shown by: a profile's section (`/people/12/about`) and a group's
 * (`/groups/7/members`), a tab added to either (`/people/12/tabs/3`) and an event's parts (`/events/9/attendees`) are
 * their page's, which stays as it is between its sections, header and all (docs/web-member-groups.md, "One page per
 * group"); any other is the path with the query its blocks may take.
 */
const pageFor = (at: string): string => {
    const [path, query] = at.split('?');
    if (outside(path!)) return path!;
    return groupSectionAt(path!)?.page ?? sectionAt(path!, '')?.page ?? tabAt(path!)?.page ?? eventAt(path!)?.page ?? resolveAt(path!, query ?? '');
};

// Stage 4h (docs/web-member-messenger.md): every address under /messages is the messenger's, a chunk of its own.
const messenger = () => import('../messages/messenger');
const Messenger = lazy(patient(() => messenger().then((m) => ({ default: m.Messenger }))));

/**
 * The chunk of the app's own screen at `at` that this page draws in a lazy component: the messenger's, or the threads'.
 * A lazy component whose own chunk came is drawn in the same task as what holds it, and one whose chunk is still asked
 * for a task or more later; a page drawn from the store asks for it first, so its list is drawn with the frame
 * (app/offline.tsx's `firstView`).
 */
export const preloadScreen = (at: string, search: string): Promise<unknown> | undefined => (messagesAt(at, search) ? Messenger.preload() : threadsAt(at) ? ThreadsScreen.preload() : undefined);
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
// Threads (docs/web-member-threads.md): a chunk of their own, on intent too, from the menu's Threads and a group's.
const threads = () => import('../threads/screen');
const ThreadsScreen = lazy(patient(() => threads().then((m) => ({ default: m.ThreadsScreen }))));
const warmThreads = (e: Event) => {
    if (!(e.target instanceof Element) || !e.target.closest('a[href^="/groups/"][href$="/threads"], a[href^="/threads"]')) return;
    document.removeEventListener('pointerover', warmThreads);
    document.removeEventListener('focusin', warmThreads);
    void threads().catch(() => {});
};
if (typeof document !== 'undefined') {
    document.addEventListener('pointerover', warmThreads, { passive: true });
    document.addEventListener('focusin', warmThreads);
}

// Stage 4k (docs/web-member-settings.md): /settings and its sections are the settings screen's, and /confirm (the mailed
// confirmation's link) a page of its own, each a chunk; the screen's chunk on intent too, from any link under /settings
// (the account menu's Settings), as the messenger's.
const settings = () => import('../settings/settings');
const SettingsScreen = lazy(patient(() => settings().then((m) => m.prepare().then(() => ({ default: m.SettingsScreen })))));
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

// The roles on sale and an order (docs/payments.md, "The pages"), a chunk of their own.
const Payments = lazy(patient(() => import('../payments/screen').then((m) => ({ default: m.PaymentsScreen }))));

// Stage 4j (docs/web-member-search.md): /search is the search page's, a chunk of its own, the guests' too.
const Search = lazy(patient(() => import('../search/screen').then((m) => ({ default: m.Search }))));

// Stage 4d (docs/web-member-profiles.md): a profile's header and sections, and People, each a chunk of its own.
const ProfileHeader = lazy(patient(() => import('../profiles/header').then((m) => ({ default: m.ProfileHeader }))));
const ProfileSection = lazy(patient(() => import('../profiles/sections').then((m) => ({ default: m.ProfileSection }))));
// A tab added to a profile's or a group's page (profiles/added-tabs.tsx).
const AddedList = lazy(patient(() => import('../profiles/added-list').then((m) => ({ default: m.AddedList }))));
const ProfileEditor = lazy(patient(() => import('../profiles/edit').then((m) => ({ default: m.ProfileEditor }))));
const People = lazy(patient(() => import('../profiles/people').then((m) => ({ default: m.People }))));
// A form una-rs describes (`layout.form`): a new post's, event's, album's… page (forms/form.tsx).
const LayoutForm = lazy(patient(() => import('../forms/form').then((m) => ({ default: m.LayoutForm }))));
const InviteForm = lazy(patient(() => import('../invites/invite').then((m) => ({ default: m.InviteForm }))));
/** What draws a form in the main column: Invite friends shows the link it made, and a form open to guests is the block guests have, which is loaded with the page. */
const formBy = (b: Block) => {
    const name = (b.data as Schemas['Form']).name;
    return forEveryone(name) ? null : name === 'invites.invite' ? InviteForm : LayoutForm;
};

/** The longest a page waits for what its first view needs; past it, it is drawn with their fallbacks. */
const PREPARE_MS = 3000;
/**
 * How long a page waits for the store's copy (docs/web-offline.md, "Pages from the store") before asking the network
 * as it did: a read is a few milliseconds once the tab has joined the worker. With no network there is no other
 * way, so it waits longer.
 */
const STORE_READ_MS = 100;
/** How long the store is asked alone before the network is asked too: the first to answer is drawn. */
const STORE_ALONE_MS = 15;
const OFFLINE_READ_MS = 4000;

/** A profile's connections (its counts, the viewer's relation) asked for with its header's chunk, until the header takes them. */
const primed = new Map<string, Schemas['Connections']>();

/**
 * What the page at `at` needs for its first view: the message renderer (every count on it is a plural, which
 * is empty until it comes), the chunks of the headers, lists and thread its blocks are shown by, and a profile's
 * connections, which its header shows in its first line. Settles once they are in, or after `PREPARE_MS` (a
 * chunk that is slow to come is asked for again meanwhile).
 */
function prepare(page: ResolvedPage, at: string): Promise<unknown> {
    if (outside(at)) return Promise.resolve();
    const wait: Promise<unknown>[] = [loadRenderer()];
    if (tabAt(at)) wait.push(AddedList.preload(), loadDiscussionControls().catch(() => {}), loadRowMenu().catch(() => {}));
    for (const cell of page.cells) {
        const main = !/^(side|left|right)/.test(cell.name);
        for (const b of cell.blocks as Block[]) {
            if (b.error || b.data == null) continue;
            if (b.kind === 'groups.view') {
                wait.push(GroupHeader.preload());
                if (groupSectionAt(at)) wait.push(GroupSection.preload());
            }
            else if (b.kind === 'discussions.list' && main) wait.push(loadDiscussionControls().catch(() => {}));
            else if (ROW_MENUS.has(b.kind) && main) wait.push(loadRowMenu().catch(() => {}));
            else if (b.kind === 'groups.list') wait.push(GroupBrowser.preload());
            else if (b.kind === 'identity.people') wait.push(People.preload());
            else if (b.kind === 'social.comments') wait.push(preloadThread());
            else if (b.kind === 'layout.form' && main) wait.push(formBy(b)?.preload() ?? Promise.resolve());
            else if (b.kind === 'identity.profile' && main) {
                // Never an older answer: the header asks itself when this one hasn't come. Kept (a view the stream
                // checks once the header holds it): drawn from that, with no request.
                const id = (b.data as Schemas['Profile']).id;
                primed.delete(id);
                wait.push(ProfileHeader.preload());
                const kept = viaWorker() && drawable() ? viewNow<Schemas['Connections']>('connections', id) : undefined;
                if (kept) primed.set(id, kept.data);
                else
                    wait.push(
                        (viaWorker() ? readView<Schemas['Connections']>('connections', id, STORE_READ_MS) : Promise.resolve(undefined)).then((stored) =>
                            stored
                                ? void primed.set(id, stored.data)
                                : get<Schemas['Connections']>(`/profiles/${encodeURIComponent(id)}/connections`).then(
                                      (c) => {
                                          primed.set(id, c);
                                          if (viaWorker()) keepView('connections', id, c);
                                      },
                                      () => {},
                                  ),
                        ),
                    );
                if (sectionAt(at, '')) wait.push(ProfileSection.preload());
            }
        }
    }
    return Promise.race([Promise.allSettled(wait), pause(PREPARE_MS)]);
}

/**
 * The page the first view is of, prepared before the server's markup goes (main.tsx), so nothing is blank between the
 * two; `draw` takes it from here, and asks for nothing twice.
 */
let ahead: { page: ResolvedPage; done: Promise<unknown> } | undefined;
firstView.ready = (page, at) => (ahead = { page, done: prepare(page, at) }).done;

type ResolvedBlock = Schemas['ResolvedBlock'];
type Block = { kind: string; title: string; from_path?: boolean; title_key?: string | null; endpoint?: string | null; target?: string | null; address?: string[]; preset?: Record<string, unknown>; searchable?: boolean; section_views?: { path: string; params: Record<string, unknown> }[]; design?: Schemas['BlockDesign'] | null; data?: unknown; error?: { status?: number; code?: string } | null };

export function MemberPage(props: { me: Me }): JSX.Element {
    const location = useLocation();
    const here = () => !outside(location.pathname);
    // Another client answers it (`neo_url`): the member goes there. Without one, `Answered` says what is there.
    const away = () => !here() && elsewhere(gate()?.neo_url ?? '', location) !== null;
    // A group's sections, its invite link and a new group are the app's own pages, not the layout's; so is the messenger.
    const screen = createMemo(() => (here() ? screenAt(location.pathname) : null));
    const messages = createMemo(() => (here() ? messagesAt(location.pathname, location.search) : null));
    const thread = createMemo(() => (here() ? threadsAt(location.pathname) : null));
    const search = createMemo(() => here() && searchAt(location.pathname) !== null);
    const payment = createMemo(() => (here() ? paymentsAt(location.pathname, location.search) : null), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
    const setting = createMemo(() => (here() ? settingsAt(location.pathname, location.search) : null), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
    return (
        <Show when={!away()} fallback={<Elsewhere neoUrl={gate()?.neo_url ?? ''} />}>
            <Show
                when={!setting()}
                fallback={
                    <Loading fallback={<Wait class="page narrow" ui="settings-wait" />}>
                        <Show when={setting()?.kind === 'confirm'} fallback={<SettingsScreen screen={setting() as Exclude<NonNullable<ReturnType<typeof settingsAt>>, { kind: 'confirm' }>} me={props.me} />}>
                            <ConfirmPage token={(setting() as { token: string }).token} />
                        </Show>
                    </Loading>
                }
            >
            <Show
                when={!payment()}
                fallback={
                    <Loading fallback={<Wait class="page layout-page" ui="payments-wait" />}>
                        <Payments screen={payment()!} me={props.me} />
                    </Loading>
                }
            >
            <Show
                when={!search()}
                fallback={
                    <Loading fallback={<Wait class="page narrow" />}>
                        <Search />
                    </Loading>
                }
            >
            <Show
                when={!thread()}
                fallback={
                    <Loading fallback={<Wait class="page narrow" ui="threads-wait" />}>
                        <ThreadsScreen screen={thread()!} me={props.me} />
                    </Loading>
                }
            >
            <Show
                when={messages()}
                fallback={
                    <Show when={screen()} fallback={<Answered me={props.me} />}>
                        {(s) => (
                            <Loading fallback={<Wait class="page narrow" />}>
                                <GroupScreen screen={s()} />
                            </Loading>
                        )}
                    </Show>
                }
            >
                {(m) => (
                    <Loading fallback={<Wait class="page narrow" ui="messenger-wait" />}>
                        <Messenger screen={m()} me={props.me} />
                    </Loading>
                )}
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
        </Show>
    );
}

/** `held`: a copy this tab kept, reached by a link, drawn at once and asked for again behind it. */
type State = { path: string; page?: ResolvedPage; error?: unknown; held?: boolean; back?: boolean };

const trimmed = (path: string) => path.replace(/\/+$/, '');
/** Whether `at` is another list of the section `page` is: its header and its columns stay while its rows are asked for. */
const sameSection = (page: ResolvedPage | undefined, at: string): boolean => {
    const path = at.split('?')[0]!;
    return (
        !!page &&
        !outside(path) &&
        (trimmed(page.uri) === trimmed(path) ||
            (page.header?.tabs ?? []).some((tab) => tab.target.type === 'route' && trimmed(tab.target.path) === trimmed(path)))
    );
};
/** Whether the layout answers `at`, rather than one of the app's own screens. */
const ours = (at: string): boolean => {
    const p = at.split('?')[0]!;
    if (outside(p)) return !ownScreen(p);
    return !screenAt(p) && !messagesAt(p) && !threadsAt(p) && !searchAt(p) && !settingsAt(p) && !paymentsAt(p);
};
/** The entry whose `#fragment` was gone to: once for each, not when its page is drawn anew. */
let aimed = '';

const isFeed = (b: Block) => b.kind.startsWith('timeline.') && Array.isArray((b.data as { items?: unknown } | null)?.items);

const sameSlots = (a: ResolvedPage, b: ResolvedPage) =>
    a.layout === b.layout &&
    a.cells.length === b.cells.length &&
    a.cells.every((ca, ci) => {
        const cb = b.cells[ci]!;
        return (
            ca.name === cb.name &&
            ca.blocks.length === cb.blocks.length &&
            ca.blocks.every((ba, bi) => {
                const bb = cb.blocks[bi]!;
                return ba.kind === bb.kind && (ba.error ?? null) === (bb.error ?? null);
            })
        );
    });

/** Whether the page has a list its address may search (`?q=`, lists/search.tsx). */
const searched = (page: ResolvedPage): boolean => page.cells.some((c) => (c.blocks as Block[]).some((b) => b.searchable));

function Answered(props: { me: Me }): JSX.Element {
    const location = useLocation();
    let turn = 0;
    /**
     * What is at the address `at`, at once when this tab holds it, and what to ask for otherwise: the layout's page
     * it is, a profile's or a group's for a section of one, which the server's copy was resolved for too. A page
     * this tab held and a link leads back to is drawn at once too, and asked for again behind it (`revalidate`).
     */
    const start = (at: string): State => {
        const path = pageFor(at);
        if (outside(path)) return { path, page: takePage(at, true) ?? takePage(path, true) ?? (rendered(path) ? THERE : undefined) };
        // The server's copy for a section's address is the entity's page only when it says which section, or which
        // added tab, it was resolved for: a group's settings have a layout page of their own (`/groups/{id}/edit`), not the group's.
        const shell = takePage(at, true);
        const came = (shell && (at === path || shell.section || shell.profile_tabs?.shown) ? shell : undefined) ?? (at === path ? undefined : takePage(path, true));
        // Kept as the page itself, for every one of its tabs: the list it came with is the one tab's.
        const added = came?.profile_tabs;
        if (added?.shown) {
            const tab = added.items.find((i) => i.id === added.shown);
            if (tab && added.list?.data != null) tabPages.set(tab.endpoint, added.list.data);
            added.shown = added.list = null;
        }
        if (came) hold(path, came);
        const page = came ?? pageAt(path);
        return { path, page, held: !came && !!page && !arrival.back, back: !came && !!page && arrival.back };
    };
    const [state, setState] = createSignal<State>({ path: pageFor(location.pathname + location.search) });
    /** The page on its way, or shown when none is: a press on it again asks for nothing, one on the page shown drops it. */
    let going = state().path;
    /** The turn whose page, or whose failure, is ready to be drawn: what it is drawn over isn't taken away any more. */
    let comes = 0;
    const address = () => location.pathname + location.search;
    /** Whether the page the address names isn't drawn yet: the one shown is being left. */
    const leaving = createMemo(() => ours(address()) && !!state().page && pageFor(address()) !== state().path);
    /**
     * The address of the page shown: the browser's, but while that page is being left for one still asked for, the one
     * it had, so nothing on it (its tabs, its Display menu) follows an address that isn't its own.
     */
    const at = createMemo((was?: Where): Where => {
        const now = { pathname: location.pathname, search: location.search, hash: location.hash };
        return was && (!ours(address()) || (leaving() && !sameSection(state().page, address()))) ? was : now;
    });
    /**
     * A page is drawn that a navigation led to: its scroll and focus. A link's starts at its top, or at the part its
     * address names; Back's where its reader left it, on the link it was left by.
     */
    const landing = () => {
        const put = landed();
        if (arrival.back) {
            restore();
            return refocus();
        }
        const entry = `${(history.state as { i?: number } | null)?.i ?? 0}${location.hash}`;
        // The thread goes to a comment the address names itself, once it is there (social/thread.tsx).
        if (location.hash !== '#comments' || aimed === entry) return;
        aimed = entry;
        const part = document.getElementById('comments');
        // Not when the reader has scrolled on, while the page they saw was still the feed's copy of the item.
        if (!part || (!put && scrollY > 0)) return;
        // An event's are a tab of its page, which starts with them.
        if (!eventAt(location.pathname)) part.scrollIntoView();
        part.tabIndex = -1;
        focusOn(part);
    };
    /** The newest copy of the page shown, of the same shape, as the stream or a revalidation brought it. */
    const [latest, setLatest] = createSignal<ResolvedPage | undefined>(undefined);
    /**
     * Shows `next` once the chunks its page needs are in, unless another turn has begun meanwhile. `done` is called
     * once it is drawn, or once it is known not to be.
     */
    const draw = (next: State, mine: number, then?: () => void, done?: () => void) => {
        if (!next.page) {
            setState(next);
            return done?.();
        }
        // Drawn in a navigation's view transition when it comes in time (morph.ts, docs/web-transitions.md).
        const prepared = ahead?.page === next.page ? ahead.done : prepare(next.page, location.pathname);
        ahead = undefined;
        void prepared.then(() => void (comes = mine));
        arrive(prepared, () => {
            if (mine !== turn) return done?.();
            // Begun to be edited while this was on its way: drawn once that is over.
            if (next.path === state().path && state().page && editor()) {
                behind = next;
                return done?.();
            }
            behind = null;
            // A held copy's feeds open as they were left: drawn now, while the flag says so.
            drawing.held = !!next.held;
            drawing.back = !!next.back;
            const cur = state();
            // When switching tabs or categories within the same section and matching block slots, keep <View>
            // mounted so the page header, categories sidebar, and sort controls stay motionless while rows update.
            const stays =
                cur.page &&
                !outside(cur.path) &&
                !outside(next.path) &&
                // The same page searched for other words, in no section: its field is being typed in.
                ((cur.path.split('?')[0] === next.path.split('?')[0] && searched(cur.page)) ||
                    (!!cur.page.header?.section && cur.page.header.section === next.page!.header?.section));
            if (stays && sameSlots(cur.page!, next.page!)) {
                setLatest(next.page);
                setState({ ...cur, path: next.path, held: next.held });
            } else {
                setLatest(next.page);
                setState(next);
            }
            flush();
            drawing.held = drawing.back = false;
            then?.();
            done?.();
        });
    };
    /**
     * The page `held` drew from this tab's copy, asked for again: a page made of the same blocks has its feeds'
     * new posts put behind "N new posts" and stays as it is; one Studio changed meanwhile is drawn anew.
     */
    const revalidate = (held: State, mine: number) => {
        // Where the worker keeps the store, the page shown holds its view, and the stream answers it when it changed
        // (`followed`): nothing to ask.
        if (viaWorker() && drawable() && subjectOf(held.page)) return;
        askPage(held.path).then(
            (page) => {
                if (mine !== turn) return;
                hold(held.path, page);
                anew(held, page, mine);
            },
            () => {},
        );
    };
    /** Whether a cover is being chosen, placed or uploaded on itself (profiles/cover-button.tsx). */
    const placing = () => !!document.querySelector('main [data-ui="cover-change"][data-changing]');
    /**
     * Whether the profile or the group the page is about is being edited on it: drawn anew, it would take the form and
     * what is written in it, or the cover being changed (`placing`). Its own change of a picture is one the stream
     * answers with a newer copy, too.
     */
    const editor = () => placing() || !!document.querySelector('main :is([data-ui="profile-editor"], [data-ui="group-form"])');
    /** What came for the page shown while it was edited, drawn once that is over (`catchUp`). */
    let behind: State | null = null;
    /**
     * The editor is closed: the page as it is by now. Whether there was a newer one; `then` is called once it is drawn.
     * It waits on for a cover being changed, which calls it again (`freed`).
     */
    const catchUp = (then?: () => void): boolean => {
        if (placing()) return false;
        const next = behind;
        behind = null;
        if (!next || next.path !== state().path || going !== next.path) return false;
        // What has focus (the tab that closed it, or the heading of what it shows) is drawn anew with the page: it keeps it.
        const on = document.activeElement?.closest('main') ? document.activeElement : null;
        const href = on?.getAttribute('href');
        const after = () => {
            then?.();
            if (!on || document.activeElement !== document.body) return;
            const again = (href && document.querySelector<HTMLElement>(`main a[href="${CSS.escape(href)}"]`)) || document.querySelector<HTMLElement>('main h1');
            if (!again) return;
            if (again.localName === 'h1') again.tabIndex = -1;
            again.focus({ preventScroll: true });
        };
        if (viaWorker()) draw(next, turn, after);
        else {
            // No stream kept it current: what was saved since it came isn't in it. It is read again, and drawn itself only
            // when that fails.
            const mine = turn;
            askPage(next.path).then(
                (page) => {
                    if (mine !== turn) return;
                    hold(next.path, page);
                    if (editor()) behind = { path: next.path, page };
                    else draw({ path: next.path, page }, mine, after);
                },
                () => {
                    if (mine !== turn) return;
                    if (editor()) behind = next;
                    else draw(next, mine, after);
                },
            );
        }
        return true;
    };
    /** A cover is no longer being changed: the page as it is by now, unless it is still being edited. */
    const freed = (then?: () => void) => void (editor() || catchUp(then));
    /** A newer copy of the page `held` shows: drawn anew when its blocks changed, unless it is being edited, else put in place. `done` as `draw`'s. */
    const anew = (held: State, page: ResolvedPage, mine: number, done?: () => void) => {
        const other = !held.page || shape(page) !== shape(held.page);
        if (other && !editor()) return draw({ path: held.path, page }, mine, undefined, done);
        behind = other ? { path: held.path, page } : null;
        // A block reads its newest answer by its place: a page whose blocks moved has it once it is drawn.
        if (held.page && !sameSlots(held.page, page)) return done?.();
        setLatest(page);
        for (const cell of page.cells) {
            for (const b of cell.blocks as Block[]) {
                if (isFeed(b)) refreshed(b.endpoint ?? b.kind, b.data as Schemas['Page_Activity']);
            }
        }
        done?.();
    };
    /** The page shown, read again after a change made on it, and put in its place: settles once it is drawn. */
    const reread = async () => {
        const shown = state();
        const page = await askPage(shown.path);
        if (state().path !== shown.path) return;
        hold(shown.path, page);
        await new Promise<void>((done) => anew(shown, page, turn, done));
        flush();
    };
    /**
     * What the stream says of the page shown, held as a view (View): a newer copy goes where revalidate's would, and
     * one the viewer may no longer see says so (`subjectGone`).
     */
    const followed = (now: Kept<ResolvedPage> | null) => {
        const shown = state();
        const subject = subjectOf(shown.page);
        if (!subject) return;
        if (!now) return subjectGone(subject);
        if (!pageIs(now.data, shown.path)) return;
        rememberPage(shown.path, now.data);
        anew(shown, now.data, turn);
    };
    /** The page at `path` couldn't be asked for: drawn over the one being left as its answer would be. */
    const refused = (path: string, error: unknown, mine: number, then?: () => void) => {
        if (mine !== turn) return;
        comes = mine;
        arrive(Promise.resolve(), () => {
            if (mine !== turn) return;
            setState({ path, error: whyNot(error) });
            flush();
            landed();
            then?.();
        });
    };
    /** Asks for the page at `path` again, where it is the page shown: another profile's, a retry, a write that changed it. */
    const ask = (path: string, then?: () => void, inPlace = false) => {
        const mine = ++turn;
        going = path;
        behind = null;
        askPage(path).then(
            (page) => {
                if (mine !== turn) return;
                hold(path, page);
                // An editor opened while it was on its way stays open.
                if (inPlace && editor()) return anew(state(), page, mine, then);
                draw({ path, page }, mine, then);
            },
            (error: unknown) => refused(path, error, mine, inPlace ? undefined : toHeading),
        );
    };
    /**
     * Opens a page this tab doesn't hold: from the store when it keeps it (another tab read it, or this one before a
     * reload), held as a view so the stream answers what changed since, or from the network, asked a moment after it;
     * the first to answer is drawn, once `after` settles. An answer that comes behind the store's copy is put in it.
     */
    const open = (path: string, after: Promise<void> = Promise.resolve()) => {
        const mine = ++turn;
        going = path;
        let stored: Promise<State> | undefined;
        let asked = false;
        let answered = false;
        const network = () => {
            if (asked || mine !== turn) return;
            asked = true;
            (takeAhead(path) ?? askPage(path)).then(
                async (page) => {
                    if (mine !== turn) return;
                    answered = true;
                    hold(path, page);
                    if (stored) return anew(await stored, page, mine);
                    await after;
                    draw({ path, page }, mine, landing);
                },
                (error: unknown) => !stored && refused(path, error, mine),
            );
        };
        const id = storedAt(path);
        if (!id || !viaWorker() || !drawable() || outside(path)) return network();
        const alone = noNetwork() ? OFFLINE_READ_MS : STORE_ALONE_MS;
        const timer = setTimeout(network, alone);
        void readView<ResolvedPage>('page', id, noNetwork() ? OFFLINE_READ_MS : STORE_READ_MS).then(async (kept) => {
            if (mine !== turn || answered) return;
            const page = kept && pageIs(kept.data, path) ? kept.data : undefined;
            if (!page) return network();
            // The store has it: the network isn't asked while the page waits its turn to be drawn.
            clearTimeout(timer);
            await after;
            if (mine !== turn || answered) return;
            rememberPage(path, page);
            const next: State = { path, page, held: true, back: arrival.back };
            stored = new Promise((drawn) => draw(next, mine, () => (landing(), drawn(next))));
        });
    };
    const show = (at: string) => {
        // The home as the store kept it, the network gone (app/offline.tsx): asked for again once it is back.
        const kept = offline();
        const next = start(at);
        going = next.path;
        if (next.page) {
            const mine = ++turn;
            return draw(next, mine, () => {
                landing();
                if (next.held) revalidate(next, mine);
                else if (kept) whenBack(() => mine === turn && revalidate(next, mine));
            });
        }
        // An item a feed held is drawn at once from the feed's copy (`Pending`), whose transition runs with the
        // click (drawsLater says so), and then from the store's page or the network's: after that transition, since
        // drawn sooner the page would skip it for one of its own.
        if (copyAt(next.path)) {
            setState(next);
            return open(next.path, settled());
        }
        // Any other page: the one being left stays until its answer has come, for as long as a page drawn late has its
        // transition, and then its room (`Pending`). Another list of the same section stays longer: its tabs are there.
        if (!state().page && state().error === undefined) setState(next);
        else if (!sameSection(state().page, at)) {
            const mine = turn + 1;
            setTimeout(() => {
                if (mine !== turn || comes === mine || state().path === next.path) return;
                setState(next);
                landed();
            }, READY_MS);
        }
        open(next.path);
    };
    // Before anything held is read: what another viewer was answered in this tab is forgotten,
    // then the initial address is shown outside this component's owned scope (Solid 2 dev mode).
    queueMicrotask(() => {
        claim(props.me.active_profile_id);
        show(location.pathname + location.search);
    });
    // Between a profile's sections the page stays: only what its main column shows changes.
    const shows = (at: string) => ours(at) && pageFor(at) !== state().path;
    // A page is drawn once `prepare` settles, after its placeholder when this tab doesn't hold it: a navigation to it
    // starts its transition then (morph.ts). Not an item a feed held, which `Pending` draws at once.
    onCleanup(drawsLater((at) => shows(at) && (!!pageAt(pageFor(at)) || !copyAt(pageFor(at).split('?')[0]!))));
    createEffect(
        () => location.pathname + location.search,
        (at) => {
            if (!ours(at)) return;
            // Another part of the page shown: nothing is drawn that would put a scroll back, so none is waited for.
            if (pageFor(at) === state().path) stay();
            if (pageFor(at) === going) return;
            if (shows(at)) return void show(at);
            // Back on the page shown before the one asked for came: that one is dropped.
            turn++;
            going = state().path;
        },
    );
    // Another profile, another viewer: nothing held is theirs. The page stays as it is until theirs has come,
    // and focus, which was on what is replaced (the switch), goes to what the page marks for it (the home's
    // list of profiles, whose row now says Active), else to its heading.
    createEffect(
        () => props.me.active_profile_id,
        (now) => {
            if (!claim(now)) return;
            ask(pageFor(location.pathname + location.search), toHeading);
        },
    );
    return (
        <Show
            when={state().error === undefined}
            fallback={
                <Show when={state().error !== undefined && state()} keyed>
                    {(failed) => (
                        <Failure
                            error={failed.error}
                            retry={() => {
                                // It is being left: what is asked for by now is the page that comes.
                                if (going !== failed.path) return;
                                setState({ path: failed.path });
                                ask(failed.path, toHeading);
                            }}
                        />
                    )}
                </Show>
            }
        >
            <Show when={state().page} keyed fallback={<Show when={state().path} keyed>{(path) => <Pending path={path} />}</Show>}>
                {(page) => untrack(() => outside(state().path)) ? <Unanswered page={page} /> : <View page={page} at={at} busy={leaving()} latest={latest} follow={followed} reread={reread} me={props.me} refresh={(then) =>
                            // The page is being left: the one coming is as the write left it.
                            leaving() ? then?.() : ask(state().path, () => {
                                // The page asked for again is drawn before `then` looks for what is on it.
                                flush();
                                then?.();
                            }, true)
                        } catchUp={catchUp} freed={freed} />}
            </Show>
        </Show>
    );
}

/** What a page this app doesn't answer says: that it isn't here yet, or that nothing is there. */
const Unanswered = (props: { page: ResolvedPage }): JSX.Element => (untrack(() => nobodyThere(props.page)) ? <NotFound /> : <NotHereYet />);

/**
 * The copy a feed holds of the item at `path`, to draw until its page comes. Not an event's: a card has neither its
 * cover nor its day, so its page's header would grow by them under the reader. The page left stays until it comes.
 */
const copyAt = (path: string): Activity | undefined => {
    const item = outside(path) ? null : itemAt(path);
    return item && item.kind !== 'event' ? activityOfItem(item.id) : undefined;
};

/**
 * While the page is asked for: an item's with what a feed held of it, or with its room; any other page's room.
 */
function Pending(props: { path: string }): JSX.Element {
    const item = () => (outside(props.path) ? null : itemAt(props.path));
    const held = () => copyAt(props.path);
    // As the page itself will be: its header with the way back, its columns and its width, so nothing moves when it
    // comes. From the last page of its kind this tab showed, else as una-rs lays out that kind unless a site changed it.
    const like = () => pageLike(props.path);
    const base = () => `/${props.path.split('/')[1] ?? ''}`;
    const up = () => like()?.up?.slice(0, 1) ?? [{ label: '', label_key: null, path: base(), icon: null }];
    // An event's header has its parts as tabs, as its page will.
    const event = () => (item()?.kind === 'event' ? eventSubject(item()!.id, () => null, () => eventTabs(like() ?? null, { page: props.path, part: 'details' })) : null);
    const subject = event();
    const layout = () => like()?.layout ?? (base() === '/discussions' ? 'sidebar_right' : 'single');
    return (
        <Show when={item()} fallback={<Wait class="page narrow" ui="member-pending" />}>
            <div class="page layout-page member-page" data-ui="member-page" data-pending data-layout={layout()} data-width={pageWidth(like()?.design, layout())}>
                <PageHeader header={null} up={up()} subject={subject} />
                <div class="layout-main member-main">
                    <Show when={held()} fallback={<Wait ui="member-pending" />}>
                        {(a) => <ItemView shown={fromActivity(a())} activity={a()} headed={!!subject} />}
                    </Show>
                </div>
            </div>
        </Show>
    );
}

const blocksOf = (page: ResolvedPage, side: boolean): Block[] =>
    page.cells.filter((c) => /^(side|left|right)/.test(c.name) === side).flatMap((c) => c.blocks as ResolvedBlock[] as Block[]);

/**
 * The item an item page is about, as it answered or as it failed: the one the address names (blocks/refused.ts), none
 * where the address names something else. On a page about nothing, the first an admin put there that answered; a copy
 * kept from before una-rs said which is which (`from_path`) goes by its first.
 */
function subject(page: ResolvedPage): { block: Block; shown: Shown | null } | null {
    const items = (page.cells.flatMap((c) => c.blocks) as ResolvedBlock[] as Block[]).filter((b) => b.kind in ITEM_BLOCKS);
    const theirs = blockAbout(page) as Block | undefined;
    const block = theirs ? items.find((b) => b === theirs) : items.find((b) => b.from_path !== false || (!b.error && b.data != null));
    return block ? { block, shown: block.error || block.data == null ? null : fromBlock(block.kind, block.data) } : null;
}

/** Whether the page is a form alone (`/photos/{id}/edit`) that una-rs refused: what it edits isn't there. */
const noForm = (page: ResolvedPage): boolean => {
    const main = blocksOf(page, false);
    return !main.some(showsSomething) && main.some((b) => b.kind === 'layout.form' && b.error?.status === 404);
};

/**
 * Keeps the page at `path` for the next time it is opened. Not one with nothing there, which may be there by then (an
 * item published, a group opened), and which would first be drawn as not found; nor one this app doesn't answer.
 */
const hold = (path: string, page: ResolvedPage): void => (outside(path) || nobodyThere(page) || noForm(page) ? forgetPage(path) : keepPage(path, page));

/** Focus goes to what the page drawn marks for it, else to its heading, when what had it is gone. */
function toHeading(): void {
    flush();
    const heading = document.querySelector<HTMLElement>('main [data-switch-focus]') ?? document.querySelector<HTMLElement>('main h1');
    if (document.activeElement !== document.body || !heading) return;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
}

/** Whether the page's main column lists items with pages of their own. */
const hostsItems = (page: ResolvedPage) => blocksOf(page, false).some((b) => b.kind.endsWith('.list') || isFeed(b));

const words = (b: Block) => b.title || (b.title_key && has(b.title_key) ? t(b.title_key) : '');

function View(props: { page: ResolvedPage; at: () => Where; busy: boolean; latest: () => ResolvedPage | undefined; follow: (now: Kept<ResolvedPage> | null) => void; reread: () => Promise<void>; me: Me; refresh: (then?: () => void) => void; catchUp: (then?: () => void) => boolean; freed: (then?: () => void) => void }): JSX.Element {
    /** Where the page is shown, which isn't yet the browser's address while the page is being left (`Answered`). */
    const location: Where = {
        get pathname() {
            return props.at().pathname;
        },
        get search() {
            return props.at().search;
        },
        get hash() {
            return props.at().hash;
        },
    };
    const about = subject(props.page);
    // An item's, a profile's or a group's page is a view the stream checks while it is shown: it answers what
    // changed since the copy drawn, and says when the viewer may no longer see it.
    const held = subjectOf(props.page);
    if (held && viaWorker()) onCleanup(holdView<ResolvedPage>('page', held, props.follow));
    /** The newest answer of a block of this page, by its place in it: what the stream or a revalidation brought. */
    const newest = (b: Block): Block => {
        const now = props.latest();
        if (!now || now === props.page) return b;
        for (const [ci, cell] of props.page.cells.entries()) {
            const bi = (cell.blocks as Block[]).indexOf(b);
            if (bi >= 0) return ((now.cells[ci]?.blocks as Block[] | undefined)?.[bi] as Block | undefined) ?? b;
        }
        return b;
    };
    const id = about ? (props.page.params.id ?? about.shown?.id ?? '') : '';
    if (id && about?.shown) onCleanup(watchSeen(id, () => hasNew(about.block.kind, newest(about.block).data)));
    // A list of items opens a thread next, whose code is asked for while the list is read.
    else if (hostsItems(props.page)) (self.requestIdleCallback ?? setTimeout)(() => void preloadThread()?.catch?.(() => {}));
    // `/` is whichever page the site gives members there (the dashboard, the feed or the landing): the home, named by
    // who is signed in, with the account beside it. At its own address the page is only itself.
    const home = location.pathname === '/';
    // A feed post's page is its activity, which the stream keeps current and may take away.
    const live = about?.block.kind === 'timeline.feed_post' && about.shown ? (about.block.data as Activity) : undefined;
    if (live) {
        // The activity as this tab holds it (a feed's, the stream keeping it current) over the page's copy of it,
        // which may be older: a page drawn from what is kept.
        if (!activity(live.id)) keep(live);
        onCleanup(pin(live.id));
    }
    const shown = createMemo((): Shown | null => {
        if (!about?.shown) return null;
        const now = live && activity(live.id);
        if (now) return fromActivity(now, true);
        const block = newest(about.block);
        return (block !== about.block && !block.error && block.data != null && fromBlock(block.kind, block.data)) || about.shown;
    });
    const formless = !about && noForm(props.page);
    // Nor is a person, an organization or a group whose block answered `404`: an item is `about`, and says so below.
    const nobody = !about && nobodyThere(props.page);
    const missing = () => formless || nobody || (!!about && about.block.from_path !== false && (!shown() || itemGone(id))) || (!!held && !about && itemGone(held));
    const currentPage = () => props.latest() ?? props.page;
    const named = () => {
        const p = currentPage();
        return p.title || (p.title_key && has(p.title_key) ? t(p.title_key) : '');
    };
    const header = createMemo(() => currentPage().header ?? null, {
        equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    });
    // The page's list the header is about: its Display menu (lists/views.tsx) and its Search are there.
    // A list a guest may not read as its address asks (`?filter=unread`) still shows its views, so Reset takes it back.
    const hostedBlock = hostedList(blocksOf(props.page, false), props.page.header?.search_scope);
    const viewsList = () => (hostedBlock ? asViews(newest(hostedBlock)) : undefined);
    // A page about somebody or something: who or what it is stands in the page's header, with its sections as the tabs.
    const head = subjectBlock(props.page);
    const person = head?.kind === 'profile' ? (head.block.data as Schemas['Profile']) : null;
    const group = head?.kind === 'group' ? (head.block.data as Group) : null;
    const groupNow = () => (group && groupOf(group.id)) ?? group!;
    const [profile, setProfile] = createSignal(person!);
    // What a newer copy of the page says of it: in the header and the sections, which stay as they are.
    createEffect(
        () => (group || person) && newest(head!.block as unknown as Block),
        (now) => {
            if (!now || now === (head!.block as unknown as Block) || (now.data as { id?: string } | null)?.id !== (group ?? person)!.id) return;
            if (group) keepGroup(now.data as Group);
            else setProfile(now.data as Schemas['Profile']);
        },
    );
    // Its section the address names is shown in the timeline's place, under the header, which stays.
    const groupSection = createMemo(() => (group ? (groupSectionAt(location.pathname)?.section ?? null) : null));
    const section = () => (person && (!person.restricted || props.me.profiles.some((p) => p.id === person.id)) ? sectionAt(location.pathname, location.search) : null);
    /** The added tab the address names, with what the page says of it: nothing, once it is taken away. */
    const tab = createMemo(() => {
        const named = person || group ? tabAt(location.pathname) : null;
        return named && { shown: currentPage().profile_tabs?.items.find((i) => i.id === named.tab) };
    });
    const part = createMemo(() => (head?.kind === 'event' ? eventPart(currentPage(), location) : null));
    /** One's own profile being edited: its editor is in the main column until it is done. */
    const [editing, setEditing] = createSignal(false);
    const stopEdit = (saved: boolean) => {
        setEditing(false);
        const back = () => queueMicrotask(() => editing() || document.querySelector<HTMLElement>('[data-ui="profile-edit"]')?.focus());
        if (saved) props.refresh(back);
        else if (!props.catchUp(back)) back();
    };
    // Another of its tabs, or Back to one, shows what it leads to: the editor is left as by Cancel (a picture it changed
    // is there already, `onProfile`).
    createEffect(
        () => location.pathname + location.search,
        (now, was) => {
            if (was !== undefined && was !== now) setEditing(false);
        },
    );
    // Whatever closed it (a tab, Back), and a group's settings left: what came meanwhile is drawn.
    createEffect(
        () => editing() || groupSection() === 'settings',
        (now, was) => {
            if (was && !now) props.catchUp();
        },
    );
    // An event's comments shown in place, by a link on its page: the page starts with them, as their tab's does. The
    // link pressed is gone with the part it was in, so focus goes to them.
    createEffect(part, (now, was) => {
        if (was === undefined || was === now || now !== 'comments' || location.hash !== '#comments') return;
        const comments = document.getElementById('comments');
        if (!comments) return;
        scrollTo(0, 0);
        comments.tabIndex = -1;
        focusOn(comments);
    });
    // Its connections as `prepare` asked for them, taken once.
    const connections = person && primed.get(person.id);
    if (person) primed.delete(person.id);
    const subjectTitle = () => {
        const name = group ? groupNow().display_name : profile().display_name;
        const at = tab()?.shown?.name ?? (section() && t(`web.profile.section.${section()}`));
        return at ? t('web.groups.title', { section: at, name }) : name;
    };
    // A group's section names the tab itself (groups/screen.tsx).
    const title = () => (groupSection() ? null : missing() ? null : shown() ? itemTitle(shown() as Shown) : person || group ? subjectTitle() : withCategory(currentPage().cells.flatMap((c) => c.blocks as Block[]), named()));
    // The home is named by who is signed in (member-home.tsx), as before.
    if (!home) useTitle(title);
    const headed = () =>
        !!about ||
        home ||
        hasForm ||
        !!header()?.title_visible ||
        !!head ||
        props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'identity.profile' || b.kind === 'groups.view'));
    const side = blocksOf(props.page, true).filter(showsSomething);
    // A list that is the page's one block is where a member browses (searches, filters, creates); among others, as on
    // Explore, it is a shelf of what it lists.
    const browsing = blocksOf(props.page, false).length === 1;
    const hasSide = side.length > 0 || home;
    // A form's page: the form draws the page's name as its heading.
    const hasForm = !header() && blocksOf(props.page, false).some((b) => b.kind === 'layout.form' && !b.error && b.data != null);
    // Its About lists the profile's fields, unless the page shows them already.
    const infoShown = props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'fields.profile_info' && !b.error));
    // The main column's last block that shows: a list there reads on as it is scrolled; one with blocks under it keeps its button.
    const lastMain = () => blocksOf(props.page, false).filter((b) => !b.error && b.data != null).at(-1);
    const blockView = (b: Block, main: boolean) => (
        <BlockView block={b} newest={() => newest(b)} main={main} endless={main && b === lastMain()} hosted={!!header() && b === hostedBlock} at={location} browsing={browsing} heading={hasForm ? named() : undefined} item={id} shown={b === about?.block ? shown() : null} about={shown()} live={live} headed={!!head} />
    );
    const render = (b: Block, main: boolean) => {
        if (!main || !head) return blockView(b, main);
        // A part of an event stays as it was left while another is shown.
        if (head.kind === 'event') return <div class="event-part" hidden={!inPart(b.kind, part()!)}>{blockView(b, main)}</div>;
        // The page's header is it.
        if (b === (head.block as unknown as Block)) return null;
        // So does the timeline while a section is, so coming back to it finds the same place.
        return <div class={`${head.kind}-timeline`} hidden={!!groupSection() || !!section() || !!tab() || editing()}>{blockView(b, main)}</div>;
    };
    /** What is shown in the timeline's place: the editor, a section, or an added tab's list. */
    const Instead = () => (
        <>
            <Show when={editing()}>
                <Loading fallback={<Wait class="profile-editing" />}>
                    <ProfileEditor profile={profile()} onClose={stopEdit} onProfile={setProfile} />
                </Loading>
            </Show>
            <div class="page-section" hidden={editing() || !(groupSection() || section() || tab())}>
                <Show when={groupSection()} keyed>
                    {(s) => (
                        <Loading fallback={<Wait class="group-section-place" />}>
                            <GroupSection group={groupNow()} section={s} />
                        </Loading>
                    )}
                </Show>
                <Show when={section()} keyed>
                    {(s) => (
                        <Loading fallback={<Wait class="profile-section" />}>
                            <ProfileSection profile={profile()} section={s.section} kind={s.kind} path={s.page} fields={!infoShown} />
                        </Loading>
                    )}
                </Show>
                <Show when={tab()}>
                    {(at) => (
                        // Drawn anew when what it lists changes, not when it is renamed.
                        <Show
                            when={at().shown?.endpoint}
                            keyed
                            fallback={
                                <p class="muted" data-ui="profile-tab-gone">
                                    {t('web.profile.tab.gone')}
                                </p>
                            }
                        >
                            {(endpoint) => {
                                const first = at().shown!;
                                return (
                                    <Loading fallback={<Wait class="profile-section" />}>
                                        <AddedList tab={at()?.shown?.endpoint === endpoint ? at().shown! : first} name={group ? groupNow().display_name : profile().display_name} />
                                    </Loading>
                                );
                            }}
                        </Show>
                    )}
                </Show>
            </div>
        </>
    );
    const drawHead = (subject: Subject | null) => (
        <PageHeader header={header()} up={currentPage().up} list={viewsList()} submenu={props.page.submenu} at={props.at} refresh={(then?: () => void) => props.refresh(then)} subject={subject} />
    );
    /** The header of a page about somebody or something: what a member may do there is a chunk of its own; until it has come, what a guest sees. */
    const subjectHeader = () => {
        const plain = () => drawHead(plainSubject(currentPage, location));
        if (group)
            return (
                <Loading fallback={plain()}>
                    <GroupHeader group={group} section={() => (tab() ? null : (groupSection() ?? 'timeline'))} refresh={props.refresh} at={location} page={currentPage} changed={props.reread} catchUp={props.freed} draw={drawHead} />
                </Loading>
            );
        if (person)
            return (
                <Loading fallback={plain()}>
                    <ProfileHeader profile={profile()} me={props.me} refresh={props.refresh} connections={connections} at={location} page={currentPage} onProfile={setProfile} onEdit={() => setEditing(true)} changed={props.reread} catchUp={props.freed} draw={drawHead} />
                </Loading>
            );
        return drawHead(eventSubject(id, shown, () => eventTabs(currentPage(), { page: eventAt(location.pathname)?.page ?? location.pathname, part: part()! })));
    };
    const padHidden = () => currentPage().design?.padding_hidden_on?.join(' ') || undefined;
    const gapHidden = () => currentPage().design?.gap_hidden_on?.join(' ') || undefined;
    const leftBlocks = props.page.cells.filter((c) => c.name === 'left').flatMap((c) => c.blocks as Block[]).filter((b) => !b.error && b.data != null);
    const rightBlocks = props.page.cells.filter((c) => c.name === 'right').flatMap((c) => c.blocks as Block[]).filter((b) => !b.error && b.data != null);
    const effectiveLayout = () => {
        if (props.page.layout === 'three_columns' && (leftBlocks.length || rightBlocks.length)) return 'three_columns';
        if (hasSide) return props.page.layout === 'sidebar_left' ? 'sidebar_left' : 'sidebar_right';
        return 'single';
    };
    const sticky = () => ((currentPage().design as { sticky_columns?: boolean } | undefined)?.sticky_columns === false ? 'false' : 'true');
    return (
        <Show when={!missing()} fallback={<Missing known={itemGone(id) || itemKnown(id) || !!about?.shown} />}>
            <div
                class="page layout-page member-page"
                data-ui="member-page"
                data-uri={props.page.uri}
                data-layout={effectiveLayout()}
                data-width={pageWidth(currentPage().design, effectiveLayout())}
                data-sticky={sticky()}
                data-pad-hidden={padHidden()}
                data-gap-hidden={gapHidden()}
                aria-busy={props.busy ? 'true' : undefined}
            >
                {head ? subjectHeader() : <Show when={header() || currentPage().up?.length}>{drawHead(null)}</Show>}
                <Show when={!headed()}>
                    <h1 class="visually-hidden">{named()}</h1>
                </Show>
                <Show when={home}>
                    <div class="member-top">
                        <MemberHome me={props.me} />
                    </div>
                </Show>
                <Show when={effectiveLayout() === 'three_columns' && leftBlocks.length}>
                    <aside class="layout-left member-side">
                        <For each={leftBlocks}>{(b) => render(b, false)}</For>
                    </aside>
                </Show>
                <div class="layout-main member-main">
                    <Show when={person || group}>
                        <Instead />
                    </Show>
                    <For each={blocksOf(props.page, false)}>{(b) => render(b, true)}</For>
                </div>
                <Show when={effectiveLayout() !== 'three_columns' && side.length}>
                    <aside class="layout-side member-side">
                        <For each={side}>{(b) => render(b, false)}</For>
                    </aside>
                </Show>
                <Show when={effectiveLayout() === 'three_columns' && rightBlocks.length}>
                    <aside class="layout-right member-side">
                        <For each={rightBlocks}>{(b) => render(b, false)}</For>
                    </aside>
                </Show>
                <ColumnEdges layout={effectiveLayout()} />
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

/** A block by what shows it: a feed live, the composer as its line, an item as its view, comments in their seam, the rest by the layout's components; a failed one not at all, but a form, which says why it isn't there. */
function BlockView(props: {
    block: Block;
    /** The block's newest answer, for what a page puts in place (its comments). */
    newest: () => Block;
    main: boolean;
    /** The main column's last block (lists read on as they are scrolled). */
    endless?: boolean;
    /** The block is the list whose views the page's header shows. */
    hosted?: boolean;
    /** Where the page is shown (`View`). */
    at: Where;
    browsing: boolean;
    /** The page's name, which a form's page shows as the form's heading. */
    heading?: string;
    item: string;
    shown: Shown | null;
    about: Shown | null;
    live?: Activity;
    /** The page's header has the item's name (an event's page). */
    headed: boolean;
}): JSX.Element {
    const location = props.at;
    const b = props.block;
    if (b.error && b.kind === 'layout.form' && props.main) {
        return (
            <p class="form-error" role="alert" data-ui="form-failed">
                {problemText(new Problem(b.error.status ?? 0, b.error.code ?? ''))}
            </p>
        );
    }
    if (b.error || b.data == null) return null;
    const title = words(b);
    const compact = !props.main;
    const Stage3 = BLOCKS[b.kind];
    /** The block as the layout's components take it, by its newest answer. */
    const shownNow = createMemo(() => {
        const now = props.newest();
        return {
            kind: b.kind,
            title: words(now),
            data: now.data,
            design: b.design,
            endpoint: now.endpoint ?? b.endpoint,
            target: now.target ?? b.target,
            searchable: b.searchable,
            address: now.address ?? b.address,
            preset: now.preset ?? b.preset,
            views: now.section_views ?? b.section_views,
            hosted: props.hosted,
            compact,
            endless: props.endless,
        };
    });
    const Own = (own: { by: (p: BlockProps) => JSX.Element }): JSX.Element => {
        const By = own.by;
        return <By block={shownNow()} search={location.search} basePath={location.pathname} member />;
    };
    // The list of groups that is a page's one block is where a member finds groups and their own.
    if (b.kind === 'groups.list' && props.main && props.browsing) {
        return (
            <Loading fallback={<Profiles block={shownNow()} />}>
                <Own by={GroupBrowser} />
            </Loading>
        );
    }
    if (b.kind === 'identity.people' && Array.isArray((b.data as { items?: unknown }).items)) {
        return (
            <Loading fallback={<Profiles block={shownNow()} />}>
                <Own by={People} />
            </Loading>
        );
    }
    if (b.kind.startsWith('timeline.') && Array.isArray((b.data as { items?: unknown }).items)) {
        return <LiveFeed kind={b.kind} title={title} endpoint={b.endpoint ?? null} design={b.design} data={b.data as Schemas['Page_Activity']} main={props.main} />;
    }
    // The composer, where the API said a post written on this page goes; not into a group the stream has since
    // said the viewer may no longer post into (joining and leaving ask for the page again).
    if (b.kind === 'timeline.post') {
        const into = (b.data as Schemas['Composer']).context_id ?? null;
        return (
            <Show when={!into || !groupOf(into) || groupOf(into)?.viewer?.can_post === true}>
                <PostBlock into={into} open={groupOf(into ?? '')?.visibility === 'public'} />
            </Show>
        );
    }
    // A form in the main column; its own words for a site's page that puts one beside it.
    if (b.kind === 'layout.form' && props.main) {
        const heading = title || props.heading;
        const Drawn = formBy(b);
        if (!Drawn) return <Form block={{ ...shownNow(), title: heading ?? '', heading: !!props.heading }} search={location.search} />;
        return (
            <Loading fallback={<Wait class="layout-form-place" />}>
                <Drawn form={b.data as Schemas['Form']} heading={heading} />
            </Loading>
        );
    }
    if (b.kind in ITEM_BLOCKS) {
        return <Show when={props.shown}>{(shown) => <ItemView shown={shown()} activity={props.live && (activity(props.live.id) ?? props.live)} headed={props.headed} />}</Show>;
    }
    if (b.kind === 'social.comments') {
        return (
            <div id="comments">
                {/* The activity that shows the item, when this tab holds one (its own page's, or a feed's card): the thread hears of new comments by it. */}
                <ItemComments block={{ kind: b.kind, title, data: b.data }} newest={() => props.newest().data as Schemas['Page_Comment'] | undefined} item={props.item} canComment={props.about?.may?.comment} activity={(props.live && activity(props.live.id)) ?? props.live ?? activityOfItem(props.item)} />
            </div>
        );
    }
    if (b.kind === 'identity.dashboard') return <Dashboard block={shownNow()} />;
    return Stage3 ? <Own by={Stage3} /> : null;
}
