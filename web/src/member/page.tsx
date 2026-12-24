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
import { createEffect, createMemo, createSignal, flush, For, lazy, Loading, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Me, type ResolvedPage, type Schemas } from '../app/api';
import { pause } from '../app/boot';
import { resolveAt, sameButWords } from '../app/page-at';
import { patient } from '../app/chunks';
import { firstView, gate, takePage } from '../app/embedded';
import { answers } from '../app/gate';
import { offline, whenBack } from '../app/kept';
import { viaWorker } from '../app/realtime';
import { drawable, holdView, keepView, noNetwork, readView, viewNow, type Kept } from '../app/views';
import { has, loadRenderer, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrival, fromServer, useLocation, type Where } from '../app/router';
import { loadDiscussionControls } from '../blocks/discussion_list';
import { forgetLists } from '../lists/kept';
import { loadRowMenu } from '../lists/row-menu';
import { BLOCKS } from '../blocks/registry';
import { showsSomething } from '../blocks/shows';
import { Profile } from '../blocks/profile';
import { Profiles } from '../blocks/profiles';
import type { Group } from '../groups/model';
import { groupSectionAt, screenAt } from '../groups/routes';
import { messagesAt } from '../messages/routes';
import { searchAt } from '../search/routes';
import { settingsAt } from '../settings/routes';
import { paymentsAt } from '../payments/routes';
import { groupOf } from '../groups/store';
import { sectionAt } from '../profiles/address';
import { ColumnEdges } from '../frame/columns';
import { focusOn, useTitle } from '../frame/title';
import { MemberHome } from '../pages/member-home';
import { Dashboard } from './dashboard';
import { NotFound } from '../pages/not-found';
import { Elsewhere } from './elsewhere';
import { LiveFeed } from './feed';
import { ItemView, itemTitle } from './item';
import { fromActivity, fromBlock, ITEM_BLOCKS, itemAt, type Activity, type Shown } from './model';
import { askPage, dropAhead, takeAhead } from './ahead';
import { arrive, drawsLater, landed, READY_MS, refocus, settled } from './morph';
import { restore } from './scroll';
import { hasNew, watchSeen } from './seen';
import { ItemComments, PostBlock, preloadThread } from './seams';
import { PageHeader } from './page-header';
import { hasViews, withCategory, type ViewsBlock } from '../lists/views';

/** A block as its views read it (lists/views.tsx). */
const asViews = (b: Block): ViewsBlock => ({ kind: b.kind, endpoint: b.endpoint, address: b.address, preset: b.preset, views: b.section_views, searchable: b.searchable, data: b.data });
import { activity, activityOfItem, claim, drawing, dropped, itemGone, itemKnown, keep, keepPage, pageAt, pageLike, pin, refreshed, rememberPage, subjectGone } from './store';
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

/**
 * The layout page an address is shown by: a profile's section (`/people/12/about`) and a group's
 * (`/groups/7/members`) are their page's, which stays as it is between its sections, header and all
 * (docs/web-member-groups.md, "One page per group").
 */
const isDiscussionsBrowse = (path: string) =>
    path === '/discussions' || path === '/discussions/popular' || path === '/discussions/unanswered';

dropped.add(dropAhead).add(forgetLists);

/** Lists of cards whose menu (right-click) a page waits for, as the discussions' waits for its rows' controls. */
const ROW_MENUS = new Set(['posts.list', 'photos.list', 'videos.list', 'files.list', 'albums.list', 'events.list']);

/** The page asked for at `at`: a section's entity page, else the path with the query its blocks may take (`resolveAt`). */
const pageFor = (at: string): string => {
    const [path, query] = at.split('?');
    return groupSectionAt(path!)?.page ?? sectionAt(path!, '')?.page ?? resolveAt(path!, query ?? '');
};

// Stage 4h (docs/web-member-messenger.md): every address under /messages is the messenger's, a chunk of its own.
const messenger = () => import('../messages/messenger');
const Messenger = lazy(patient(() => messenger().then((m) => ({ default: m.Messenger }))));

/**
 * The chunk of the app's own screen at `at` that this page draws in a lazy component: the messenger's. A lazy component
 * whose own chunk came is drawn in the same task as what holds it, and one whose chunk is still asked for a task or more
 * later; a page drawn from the store asks for it first, so its list is drawn with the frame (app/offline.tsx's `firstView`).
 */
export const preloadScreen = (at: string, search: string): Promise<unknown> | undefined => (messagesAt(at, search) ? Messenger.preload() : undefined);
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
const People = lazy(patient(() => import('../profiles/people').then((m) => ({ default: m.People }))));
// A form una-rs describes (`layout.form`): a new post's, event's, album's… page (forms/form.tsx).
const LayoutForm = lazy(patient(() => import('../forms/form').then((m) => ({ default: m.LayoutForm }))));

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
/** A page asked for with no network that the store doesn't keep: it says it needs a connection. */
const UNSAVED = Symbol('unsaved');

/** A profile's connections (its counts, the viewer's relation) asked for with its header's chunk, until the header takes them. */
const primed = new Map<string, Schemas['Connections']>();

/**
 * What the page at `at` needs for its first view: the message renderer (every count on it is a plural, which
 * is empty until it comes), the chunks of the headers, lists and thread its blocks are shown by, and a profile's
 * connections, which its header shows in its first line. Settles once they are in, or after `PREPARE_MS` (a
 * chunk that is slow to come is asked for again meanwhile).
 */
function prepare(page: ResolvedPage, at: string): Promise<unknown> {
    const wait: Promise<unknown>[] = [loadRenderer()];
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
            else if (b.kind === 'layout.form' && main) wait.push(LayoutForm.preload());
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
type Block = { kind: string; title: string; title_key?: string | null; endpoint?: string | null; target?: string | null; address?: string[]; preset?: Record<string, unknown>; searchable?: boolean; section_views?: { path: string; params: Record<string, unknown> }[]; design?: Schemas['BlockDesign'] | null; data?: unknown; error?: { status?: number; code?: string } | null };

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
    const payment = createMemo(() => paymentsAt(location.pathname, location.search), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
    const setting = createMemo(() => settingsAt(location.pathname, location.search), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
    return (
        <Show when={here()} fallback={<Elsewhere neoUrl={gate()?.neo_url ?? ''} />}>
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
                    <Loading fallback={<Wait class="page narrow" ui="payments-wait" />}>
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
    );
}

/** `held`: a copy this tab kept, reached by a link, drawn at once and asked for again behind it. */
type State = { path: string; page?: ResolvedPage; error?: unknown; held?: boolean };

const trimmed = (path: string) => path.replace(/\/+$/, '');
/** Whether `at` is another list of the section `page` is: its header and its columns stay while its rows are asked for. */
const sameSection = (page: ResolvedPage | undefined, at: string): boolean => {
    const path = at.split('?')[0]!;
    return (
        !!page &&
        (trimmed(page.uri) === trimmed(path) ||
            (page.header?.tabs ?? []).some((tab) => tab.target.type === 'route' && trimmed(tab.target.path) === trimmed(path)) ||
            (isDiscussionsBrowse(page.uri) && isDiscussionsBrowse(path)))
    );
};
/** Whether the layout answers `at`, rather than one of the app's own screens. */
const ours = (at: string): boolean => {
    const p = at.split('?')[0]!;
    return !screenAt(p) && !messagesAt(p) && !searchAt(p) && !settingsAt(p) && !paymentsAt(p);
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
        // The server's copy for a section's address is the entity's page only when it says which section it was
        // resolved for: a group's settings have a layout page of their own (`/groups/{id}/edit`), not the group's.
        const shell = takePage(at, true);
        const came = (shell && (at === path || shell.section) ? shell : undefined) ?? (at === path ? undefined : takePage(path, true));
        if (came) keepPage(path, came);
        const page = came ?? pageAt(path);
        return { path, page, held: !came && !!page && !arrival.back };
    };
    const [state, setState] = createSignal<State>({ path: pageFor(location.pathname + location.search) });
    /** The page on its way, or shown when none is: a press on it again asks for nothing, one on the page shown drops it. */
    let going = state().path;
    const address = () => location.pathname + location.search;
    /**
     * The page the address `to` names. A list with a search box of its own (the groups') keeps its words in `?q=` on
     * whatever page it is, which stays the page shown.
     */
    const pageOf = (to: string): string => {
        const path = pageFor(to);
        const shown = state();
        return shown.page && !searched(shown.page) && sameButWords(path, shown.path) ? shown.path : path;
    };
    /** Whether the page the address names isn't drawn yet: the one shown is being left. */
    const leaving = createMemo(() => ours(address()) && !!state().page && pageOf(address()) !== state().path);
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
        part.scrollIntoView();
        part.tabIndex = -1;
        focusOn(part);
    };
    /** The newest copy of the page shown, of the same shape, as the stream or a revalidation brought it. */
    const [latest, setLatest] = createSignal<ResolvedPage | undefined>(undefined);
    /** Shows `next` once the chunks its page needs are in, unless another turn has begun meanwhile. */
    const draw = (next: State, mine: number, then?: () => void) => {
        if (!next.page) return setState(next);
        // Drawn in a navigation's view transition when it comes in time (morph.ts, docs/web-transitions.md).
        const prepared = ahead?.page === next.page ? ahead.done : prepare(next.page, location.pathname);
        ahead = undefined;
        arrive(prepared, () => {
            if (mine !== turn) return;
            // A held copy's feeds open as they were left: drawn now, while the flag says so.
            drawing.held = !!next.held;
            const cur = state();
            // When switching tabs or categories within the same section and matching block slots, keep <View>
            // mounted so the page header, categories sidebar, and sort controls stay motionless while rows update.
            const stays =
                cur.page &&
                ((cur.page.uri === next.page!.uri && isDiscussionsBrowse(cur.page.uri)) ||
                    // The same page searched for other words, in no section: its field is being typed in.
                    (cur.path.split('?')[0] === next.path.split('?')[0] && searched(cur.page)) ||
                    (!!cur.page.header?.section && cur.page.header.section === next.page!.header?.section));
            if (stays && sameSlots(cur.page!, next.page!)) {
                setLatest(next.page);
                setState({ ...cur, path: next.path, held: next.held });
            } else {
                setLatest(next.page);
                setState(next);
            }
            flush();
            drawing.held = false;
            then?.();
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
                keepPage(held.path, page);
                anew(held, page, mine);
            },
            () => {},
        );
    };
    /** A newer copy of the page `held` shows: drawn anew when its blocks changed, else put in place. */
    const anew = (held: State, page: ResolvedPage, mine: number) => {
        if (!held.page || shape(page) !== shape(held.page)) return draw({ path: held.path, page }, mine);
        setLatest(page);
        for (const cell of page.cells) {
            for (const b of cell.blocks as Block[]) {
                if (isFeed(b)) refreshed(b.endpoint ?? b.kind, b.data as Schemas['Page_Activity']);
            }
        }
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
    /** With no network, a page the store doesn't keep says plainly that it needs one. */
    const refused = (path: string, error: unknown) => {
        setState({ path, error: offline() && (!(error instanceof Problem) || error.status === 0) ? UNSAVED : error });
        landed();
    };
    /** Asks for the page at `path` again, where it is the page shown: another profile's, a retry, a write that changed it. */
    const ask = (path: string, then?: () => void) => {
        const mine = ++turn;
        going = path;
        askPage(path).then(
            (page) => {
                if (mine !== turn) return;
                keepPage(path, page);
                draw({ path, page }, mine, then);
            },
            (error: unknown) => mine === turn && refused(path, error),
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
                    keepPage(path, page);
                    if (stored) return anew(await stored, page, mine);
                    await after;
                    draw({ path, page }, mine, landing);
                },
                (error: unknown) => mine === turn && !stored && refused(path, error),
            );
        };
        const id = storedAt(path);
        if (!id || !viaWorker() || !drawable()) return network();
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
            const next: State = { path, page, held: true };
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
        if (activityOfItem(itemAt(next.path)?.id ?? '')) {
            setState(next);
            return open(next.path, settled());
        }
        // Any other page: the one being left stays until its answer has come, for as long as a page drawn late has its
        // transition, and then its room (`Pending`). Another list of the same section stays longer: its tabs are there.
        if (!state().page) setState(next);
        else if (!sameSection(state().page, at)) {
            const mine = turn + 1;
            setTimeout(() => {
                if (mine !== turn || state().path === next.path) return;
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
    const shows = (at: string) => ours(at) && pageOf(at) !== state().path;
    // A page is drawn once `prepare` settles, after its placeholder when this tab doesn't hold it: a navigation to it
    // starts its transition then (morph.ts). Not an item a feed held, which `Pending` draws at once.
    onCleanup(drawsLater((at) => shows(at) && (!!pageAt(pageFor(at)) || !activityOfItem(itemAt(at.split('?')[0])?.id ?? ''))));
    createEffect(
        () => location.pathname + location.search,
        (at) => {
            if (!ours(at) || pageOf(at) === going) return;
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
            ask(pageFor(location.pathname + location.search), () => {
                flush();
                const heading = document.querySelector<HTMLElement>('main [data-switch-focus]') ?? document.querySelector<HTMLElement>('main h1');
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
                {(page) => <View page={page} at={at} busy={leaving()} latest={latest} follow={followed} me={props.me} refresh={(then) =>
                            // The page is being left: the one coming is as the write left it.
                            leaving() ? then?.() : ask(state().path, () => {
                                // The page asked for again is drawn before `then` looks for what is on it.
                                flush();
                                then?.();
                            })
                        } />}
            </Show>
        </Show>
    );
}

/**
 * While the page is asked for: an item's with what a feed held of it, or with its room; any other page's room.
 */
function Pending(props: { path: string }): JSX.Element {
    const item = () => itemAt(props.path);
    const held = () => activityOfItem(item()?.id ?? '');
    // As the page itself will be: its header with the way back, its columns and its width, so nothing moves when it
    // comes. From the last page of its kind this tab showed, else as una-rs lays out that kind unless a site changed it.
    const like = () => pageLike(props.path);
    const base = () => `/${props.path.split('/')[1] ?? ''}`;
    const up = () => like()?.up?.slice(0, 1) ?? [{ label: '', label_key: null, path: base(), icon: null }];
    const layout = () => like()?.layout ?? (base() === '/discussions' ? 'sidebar_right' : 'single');
    const width = () => like()?.design?.width ?? (layout() === 'single' ? 'narrow' : 'wide');
    return (
        <Show when={item()} fallback={<Wait class="page narrow" ui="member-pending" />}>
            <div class="page layout-page member-page" data-ui="member-page" data-pending data-layout={layout()} data-width={width()}>
                <PageHeader header={null} up={up()} />
                <div class="layout-main member-main">
                    <Show when={held()} fallback={<Wait ui="member-pending" />}>
                        {(a) => <ItemView shown={fromActivity(a())} activity={a()} />}
                    </Show>
                </div>
            </div>
        </Show>
    );
}

function Failure(props: { error: unknown; retry: () => void }): JSX.Element {
    if (props.error === UNSAVED)
        return (
            <NotFound mark="…" ui="page-unsaved" title={t('web.offline.unsaved.title')} text={t('web.offline.unsaved.text')}>
                <button type="button" class="button primary" onClick={props.retry}>
                    {t('web.retry')}
                </button>
            </NotFound>
        );
    const unknown = () => props.error instanceof Problem && (props.error.status === 404 || props.error.code === 'not_resolvable');
    // Reached in the page, it may be an address the server answers itself (a redirect, a file).
    if (unknown() && fromServer()) return <Wait class="page narrow" />;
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

/** Whether the page's main column lists items with pages of their own. */
const hostsItems = (page: ResolvedPage) => blocksOf(page, false).some((b) => b.kind.endsWith('.list') || isFeed(b));

const words = (b: Block) => b.title || (b.title_key && has(b.title_key) ? t(b.title_key) : '');

function View(props: { page: ResolvedPage; at: () => Where; busy: boolean; latest: () => ResolvedPage | undefined; follow: (now: Kept<ResolvedPage> | null) => void; me: Me; refresh: (then?: () => void) => void }): JSX.Element {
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
    const missing = () => (!!about && (!shown() || itemGone(id))) || (!!held && !about && itemGone(held));
    const currentPage = () => props.latest() ?? props.page;
    const named = () => {
        const p = currentPage();
        return p.title || (p.title_key && has(p.title_key) ? t(p.title_key) : '');
    };
    const header = createMemo(() => currentPage().header ?? null, {
        equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    });
    const hasHeaderCreate = () =>
        (header()?.actions ?? []).some((a) => a.target.type === 'route' && a.target.path === '/groups/new');
    // The section's tabs in the header stand for a block's own (the group browser's All and Yours).
    const hasHeaderTabs = () => (header()?.tabs?.length ?? 0) > 0;
    // The page's list that shows as views (lists/views.tsx): the header draws its Display menu.
    // A list a guest may not read as its address asks (`?filter=unread`) still shows its views, so Reset takes it back.
    const hostedBlock = blocksOf(props.page, false).find((b) => hasViews(asViews(b)));
    const viewsList = () => (hostedBlock ? asViews(newest(hostedBlock)) : undefined);
    // A group's page: its sections are shown in its timeline's place, under the header, which stays.
    const groupBlock = blocksOf(props.page, false).find((b) => b.kind === 'groups.view' && !b.error && b.data != null);
    const groupSection = createMemo(() => (groupBlock ? (groupSectionAt(location.pathname)?.section ?? null) : null));
    const groupNow = () => {
        const g = groupBlock!.data as Group;
        return groupOf(g.id) ?? g;
    };
    // A section names the tab itself (groups/screen.tsx).
    const title = () => (groupSection() ? null : missing() ? null : shown() ? itemTitle(shown() as Shown) : withCategory(currentPage().cells.flatMap((c) => c.blocks as Block[]), named()));
    // The home is named by who is signed in (member-home.tsx), as before.
    if (!home) useTitle(title);
    const headed = () =>
        !!about ||
        home ||
        hasForm ||
        !!header()?.title_visible ||
        props.page.cells.some((c) => c.blocks.some((b) => b.kind === 'identity.profile' || b.kind === 'groups.view'));
    const side = blocksOf(props.page, true).filter(showsSomething);
    // A list that is the page's one block is where a member browses (searches, filters, creates); among others, as on
    // Explore, it is a shelf of what it lists.
    const browsing = blocksOf(props.page, false).length === 1;
    const hasSide = side.length > 0 || home;
    // A form's page: the form draws the page's name as its heading.
    const hasForm = !header() && blocksOf(props.page, false).some((b) => b.kind === 'layout.form' && !b.error && b.data != null);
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
    // The main column's last block that shows: a list there reads on as it is scrolled; one with blocks under it keeps its button.
    const lastMain = () => blocksOf(props.page, false).filter((b) => !b.error && b.data != null).at(-1);
    const blockView = (b: Block, main: boolean) => (
        <BlockView block={b} newest={() => newest(b)} main={main} endless={main && b === lastMain()} hasSide={hasSide} hasHeaderCreate={hasHeaderCreate()} hasHeaderTabs={hasHeaderTabs()} hosted={!!header() && b === hostedBlock} at={location} browsing={browsing} heading={hasForm ? named() : undefined} item={id} shown={b === about?.block ? shown() : null} about={shown()} live={live} me={props.me} refresh={props.refresh} />
    );
    const render = (b: Block, main: boolean) => {
        if (main && groupBlock) {
            if (b === groupBlock)
                return (
                    <>
                        {blockView(b, main)}
                        <Show when={groupSection()} keyed>
                            {(s) => (
                                <Loading fallback={<Wait class="group-section-place" />}>
                                    <GroupSection group={groupNow()} section={s} />
                                </Loading>
                            )}
                        </Show>
                    </>
                );
            // As a profile's: the timeline stays as it was left while a section is shown.
            return <div class="group-timeline" hidden={!!groupSection()}>{blockView(b, main)}</div>;
        }
        if (!main || !person) return blockView(b, main);
        if (b === person.block)
            return (
                <>
                    {blockView(b, main)}
                    <Show when={section()} keyed>
                        {(s) => (
                            <Loading fallback={<Wait class="profile-section" />}>
                                <ProfileSection profile={person.profile} section={s.section} kind={s.kind} path={s.page} fields={!infoShown} />
                            </Loading>
                        )}
                    </Show>
                </>
            );
        // The timeline stays as it was left while a section is shown, so coming back to it finds the same place.
        return <div class="profile-timeline" hidden={!!section()}>{blockView(b, main)}</div>;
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
    const effectiveWidth = () => {
        const w = (currentPage().design as { width?: string } | undefined)?.width;
        if (w === 'narrow' || w === 'standard' || w === 'wide' || w === 'full') return w;
        const l = effectiveLayout();
        return l === 'single' ? 'narrow' : 'wide';
    };
    const sticky = () => ((currentPage().design as { sticky_columns?: boolean } | undefined)?.sticky_columns === false ? 'false' : 'true');
    return (
        <Show when={!missing()} fallback={<Missing known={itemGone(id) || itemKnown(id) || !!about?.shown} />}>
            <div
                class="page layout-page member-page"
                data-ui="member-page"
                data-uri={props.page.uri}
                data-layout={effectiveLayout()}
                data-width={effectiveWidth()}
                data-sticky={sticky()}
                data-pad-hidden={padHidden()}
                data-gap-hidden={gapHidden()}
                aria-busy={props.busy ? 'true' : undefined}
            >
                <Show when={header() || currentPage().up?.length}>
                    <PageHeader header={header()} up={currentPage().up} list={viewsList()} submenu={props.page.submenu} at={props.at} refresh={(then?: () => void) => props.refresh(then)} />
                </Show>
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

/** A block by what shows it: a feed live, the composer as its line, an item as its view, comments in their seam, the rest by the layout's components; a failed one not at all. */
function BlockView(props: {
    block: Block;
    /** The block's newest answer, for what a page puts in place (its comments). */
    newest: () => Block;
    main: boolean;
    /** The main column's last block (lists read on as they are scrolled). */
    endless?: boolean;
    hasSide: boolean;
    hasHeaderCreate?: boolean;
    hasHeaderTabs?: boolean;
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
    me: Me;
    refresh: (then?: () => void) => void;
}): JSX.Element {
    const location = props.at;
    const b = props.block;
    if (b.error || b.data == null) return null;
    const title = words(b);
    const full = !props.hasSide;
    const compact = !props.main;
    const Stage3 = BLOCKS[b.kind];
    // A group's header, with what the viewer may do there; until its code comes, the header guests see.
    if (b.kind === 'groups.view') {
        return (
            <Loading fallback={Stage3 ? <Stage3 block={{ kind: b.kind, title, data: b.data, design: b.design, endpoint: b.endpoint, full, compact }} /> : null}>
                <GroupHeader group={b.data as Group} section={groupSectionAt(location.pathname)?.section ?? 'timeline'} refresh={props.refresh} />
            </Loading>
        );
    }
    // The list of groups that is a page's one block is where a member finds groups and their own.
    if (b.kind === 'groups.list' && props.main && props.browsing) {
        return (
            <Loading fallback={Stage3 ? <Stage3 block={{ kind: b.kind, title, data: b.data, design: b.design, endpoint: b.endpoint, full, compact }} /> : null}>
                <GroupBrowser block={{ kind: b.kind, title, data: b.data, endpoint: b.endpoint, design: b.design, full }} hasHeaderCreate={props.hasHeaderCreate} hasHeaderTabs={props.hasHeaderTabs} />
            </Loading>
        );
    }
    // A profile's header with what a member may do there; stage 3's header until its code has come.
    if (b.kind === 'identity.profile' && props.main) {
        const shown = { kind: b.kind, title, data: b.data, design: b.design, endpoint: b.endpoint, full, compact };
        const profile = b.data as Schemas['Profile'];
        const connections = primed.get(profile.id);
        primed.delete(profile.id);
        return (
            <Loading fallback={<Profile block={shown} />}>
                <ProfileHeader profile={profile} me={props.me} refresh={props.refresh} connections={connections} at={location} />
            </Loading>
        );
    }
    if (b.kind === 'identity.people' && Array.isArray((b.data as { items?: unknown }).items)) {
        const shown = { kind: b.kind, title, data: b.data, design: b.design, endpoint: b.endpoint, full, compact };
        return (
            <Loading fallback={<Profiles block={shown} />}>
                <People title={title} endpoint={b.endpoint ?? null} data={b.data as Schemas['Page_ProfileRow']} search={props.main && props.browsing} compact={compact} design={b.design} />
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
                <PostBlock into={into} />
            </Show>
        );
    }
    // A form in the main column; its own words for a site's page that puts one beside it.
    if (b.kind === 'layout.form' && props.main) {
        return (
            <Loading fallback={<Wait class="layout-form-place" />}>
                <LayoutForm form={b.data as Schemas['Form']} heading={title || props.heading} />
            </Loading>
        );
    }
    if (b.kind in ITEM_BLOCKS) {
        return <Show when={props.shown}>{(shown) => <ItemView shown={shown()} activity={props.live && (activity(props.live.id) ?? props.live)} />}</Show>;
    }
    if (b.kind === 'social.comments') {
        return (
            <div id="comments">
                {/* The activity that shows the item, when this tab holds one (its own page's, or a feed's card): the thread hears of new comments by it. */}
                <ItemComments block={{ kind: b.kind, title, data: b.data }} newest={() => props.newest().data as Schemas['Page_Comment'] | undefined} item={props.item} canComment={props.about?.may?.comment} activity={(props.live && activity(props.live.id)) ?? props.live ?? activityOfItem(props.item)} />
            </div>
        );
    }
    if (b.kind === 'identity.dashboard') return <Dashboard block={{ kind: b.kind, title, data: props.newest().data, design: b.design, full, compact }} />;
    const Component = BLOCKS[b.kind];
    return Component ? <Component block={{ kind: b.kind, title: words(props.newest()), data: props.newest().data, design: b.design, endpoint: props.newest().endpoint ?? b.endpoint, target: props.newest().target ?? b.target, searchable: b.searchable, address: props.newest().address ?? b.address, preset: props.newest().preset ?? b.preset, views: props.newest().section_views ?? b.section_views, hosted: props.hosted, full, compact, endless: props.endless }} search={location.search} basePath={location.pathname} /> : null;
}
