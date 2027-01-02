/**
 * What the member app holds while the tab lives (docs/web-member.md,
 * "What the page keeps"): activities by id, stored once however many feeds
 * show them; the feeds read so far, by endpoint, so Back finds a feed as it
 * was left; and the pages una-rs resolved.
 *
 * The change stream keeps it current (app/realtime.ts's `hold`, `keepList`,
 * `onChange` and `onFrame`; docs/sync-design.md, section 2): every
 * activity here is told to the server as held, with its version, so the
 * server answers the ones that changed and tombstones for the ones the
 * viewer may no longer see; and the home feed's newest entry is its head,
 * so what is posted after it arrives by itself. A tombstone takes the
 * activity out of every feed and marks its item gone, which an item's page
 * shows as "no longer available".
 *
 * Each thing is kept twice: as it is now (`now`, which this module's own
 * logic reads) and as a signal the page reads. A signal written in Solid 2
 * reads as before until the next flush, so two changes in a row (a post
 * arrives and is shown at once) would each start from the old value.
 *
 * Nothing here is asked for on a timer.
 */
import { createSignal, getOwner, type Accessor, type Setter } from 'solid-js';
import type { ResolvedPage } from '../app/api';
import { offline } from '../app/kept';
import { hold, keepList, onChange, onFrame, storeDoc, storeList } from '../app/realtime';
import { splitHome } from '../app/stored';
import { onItems } from '../social/bus';
import { current, onAnswer, ownNow } from '../app/outbox';
import { forgetViews, keepView, onViewGone, recheckView, viewNow } from '../app/views';
import { subjectOf } from './views-model';
import { append, arrive, belongs, firstPage, head, newer, placeOwn, reveal, streamList, without, type Activity, type FeedSource, type FeedState } from './model';

const TYPE = 'activity';
/** The server takes this many holds from one client (`MAX_HOLDS`). */
const MAX_HOLDS = 2000;
/** Feeds and pages kept for Back; the least recently opened go first. */
const MAX_FEEDS = 8;
const MAX_PAGES = 24;

type Page = { items: Activity[]; next_cursor: string | null };

// ---------- Activities ----------

type Kept = { now: Activity; get: Accessor<Activity>; set: Setter<Activity> };
const activities = new Map<string, Kept>();
/** By item id, the activity that holds it: an item's page starts from it. */
const byItem = new Map<string, string>();
/** Items the stream took away, by id. */
const goneNow = new Set<string>();
const [gone, setGone] = createSignal(0);
/** Items this tab has shown, by id: one the API no longer answers is "no longer available", not "not found". */
const everShown = new Set<string>();
export const itemKnown = (id: string): boolean => everShown.has(id);

/** The activity `id`, read reactively; undefined once it is gone or was never held. */
export const activity = (id: string): Activity | undefined => activities.get(id)?.get();

/** The activity a feed held of the item `id`, if any. */
export const activityOfItem = (id: string): Activity | undefined => {
    const held = byItem.get(id);
    return held === undefined ? undefined : activity(held);
};

/** Whether the stream said the item `id` is no longer the viewer's to see; read reactively. */
export const itemGone = (id: string): boolean => (gone(), goneNow.has(id));

/** How to let go of each activity held on the socket, by id. The socket says what a page brought as one `hold`, not one for each. */
const releases = new Map<string, () => void>();
/** Holds `a` at the version it has now; one held at another version is told anew before the old hold is let go, so it is never dropped in between. */
function held(a: Activity): void {
    const release = hold({ type: TYPE, id: a.id, version: a.version });
    releases.get(a.id)?.();
    releases.set(a.id, release);
}
function letGo(id: string): void {
    releases.get(id)?.();
    releases.delete(id);
}

/** Keeps an activity as the API answered it, and tells the stream it is held. One it already has at that version is left alone. */
export function keep(a: Activity): void {
    const known = activities.get(a.id);
    if (known) {
        if (known.now.version === a.version) return;
        known.now = a;
        if (getOwner()) queueMicrotask(() => known.set(() => a));
        else known.set(() => a);
    } else {
        if (activities.size >= MAX_HOLDS) return;
        const [get, set] = createSignal<Activity>(a, { equals: false });
        activities.set(a.id, { now: a, get, set });
    }
    byItem.set(a.object.id, a.id);
    everShown.add(a.object.id);
    if (goneNow.delete(a.object.id)) setGone((n) => n + 1);
    held(a);
}

/** The viewer may no longer see it: out of every feed, and its item marked gone. */
function drop(id: string): void {
    const known = activities.get(id);
    if (!known) return;
    const item = known.now.object.id;
    activities.delete(id);
    letGo(id);
    if (byItem.get(item) === id) {
        byItem.delete(item);
        goneNow.add(item);
        setGone((n) => n + 1);
        goneFromStore(item);
    }
    for (const feed of feeds.values()) put(feed, without(feed.now, id));
}

/**
 * An item the stream took away (its activity's tombstone) or the viewer deleted: where its page is kept, the stream
 * checks it again now, so its own tombstone takes it out of the store and makes void the writes about it there
 * (docs/web-offline.md, "Writes to what is gone, again"). In every tab that held the activity.
 */
function goneFromStore(item: string): void {
    // Where its page may be kept (this tab read it) or a write about it waits: a block can take a feed's worth of
    // cards away at once, which mustn't become as many pages to resolve.
    const kept = !!viewNow('page', item) || [...pages.values()].some((p) => subjectOf(p) === item);
    if (kept || current().some((e) => e.target === item)) recheckView('page', item);
}

// ---------- Feeds ----------

export type Feed = {
    endpoint: string;
    source: FeedSource;
    /** The feed as it is; `state` is the same, for the page to read. */
    now: FeedState;
    state: Accessor<FeedState>;
    setState: Setter<FeedState>;
    /** Asking for an older page. */
    loading: Accessor<boolean>;
    setLoading: Setter<boolean>;
    /** The last request for it failed; cleared by the next try. */
    failed: Accessor<unknown>;
    setFailed: Setter<unknown>;
};

const feeds = new Map<string, Feed>();

function put(feed: Feed, next: FeedState): void {
    if (next === feed.now) return;
    feed.now = next;
    feed.setState(() => next);
}

function headChanged(source: FeedSource) {
    if (!streamList(source) && source.kind !== 'timeline.public' && source.kind !== 'timeline.profile') return;
    home.moved();
}

/**
 * Opens a feed with the first page the API answered. `again` (a visit by a link, not by Back) starts it over
 * from that page; otherwise a feed already read stays as it was left: its older pages, what waits, where it
 * was.
 */
export function openFeed(endpoint: string, source: FeedSource, page: Page, again: boolean): Feed {
    let feed = feeds.get(endpoint);
    feeds.delete(endpoint);
    if (feed && !again) {
        feeds.set(endpoint, feed);
        return feed;
    }
    page.items.forEach(keep);
    if (feed) {
        const next = firstPage(page);
        if (getOwner()) {
            feed.now = next;
            const target = feed;
            queueMicrotask(() => {
                target.setState(() => next);
                target.setFailed(null);
            });
        } else {
            put(feed, next);
            feed.setFailed(null);
        }
    } else {
        const now = firstPage(page);
        const [state, setState] = createSignal<FeedState>(now);
        const [loading, setLoading] = createSignal(false);
        const [failed, setFailed] = createSignal<unknown>(null);
        feed = { endpoint, source, now, state, setState, loading, setLoading, failed, setFailed };
    }
    feeds.set(endpoint, feed);
    trim();
    headChanged(source);
    return feed;
}

/** An older page, as the API answered it. Answers the first activity it added, if any, and how many. */
export function older(feed: Feed, page: Page): { first: string | undefined; added: number } {
    page.items.forEach(keep);
    const before = feed.now.ids.length;
    put(feed, append(feed.now, page));
    return { first: feed.now.ids[before], added: feed.now.ids.length - before };
}

/** Shows what arrived at the top of `feed`; answers the first of them, where focus goes, and how many. */
export function showFresh(feed: Feed): { first: string | undefined; shown: number } {
    const fresh = feed.now.fresh;
    put(
        feed,
        reveal(feed.now, (id) => {
            const a = activities.get(id)?.now;
            return !!a && (a.pinned || a.sticky || a.promoted);
        }),
    );
    return { first: fresh[0], shown: fresh.length };
}

/** Starts a feed over from a first page read again: after a gap, when more arrived than the stream carries. Answers its first activity. */
export function restart(feed: Feed, page: Page): string | undefined {
    page.items.forEach(keep);
    put(feed, firstPage(page));
    headChanged(feed.source);
    return feed.now.ids[0];
}

/**
 * An activity the viewer made, or one that arrived another way: at the top of every open feed it belongs in,
 * shown at once (`now`, for the viewer's own: what the composer posted) or held with what arrived.
 */
export function arrived(a: Activity, now = false): void {
    keep(a);
    for (const feed of feeds.values()) {
        if (!belongs(feed.source, a)) continue;
        put(feed, arrive(feed.now, [a.id]));
        if (now) showFresh(feed);
    }
}

/**
 * Forgets an item the viewer deleted, without waiting for its tombstone: every activity that shows it (its own,
 * and reposts of it) leaves every feed, and its page says it is gone.
 */
export function removed(item: string): void {
    for (const [id, kept] of [...activities]) if (kept.now.object.id === item) drop(id);
    if (!goneNow.has(item)) {
        goneNow.add(item);
        setGone((n) => n + 1);
        goneFromStore(item);
    }
}

// What the viewer's own writes change (social/bus.ts): at once, in every open list. The stream says the same later, and changes nothing more.
onItems((event) => {
    if (event.type === 'posted') arrived(event.activity, true);
    else if (event.type === 'changed') activities.has(event.activity.id) && keep(event.activity);
    else if (event.type === 'deleted') removed(event.item);
});

// A post the outbox sent (docs/web-offline.md, "The outbox"), here or in another tab, after a reload: the server's
// card takes the pending one's place in the same moment, at the top of the feeds it belongs in. One the composer is
// waiting on is the composer's to put in place.
// What else waits behind "N new posts" stays there, as it would for a post the stream brings.
onAnswer((answer) => {
    if (answer.status < 200 || answer.status >= 300 || ownNow(answer.key)) return;
    const e = current().find((x) => x.key === answer.key);
    if (e?.kind !== 'post' || !answer.data) return;
    const a = answer.data as Activity;
    keep(a);
    for (const feed of feeds.values()) {
        if (!belongs(feed.source, a)) continue;
        put(
            feed,
            placeOwn(feed.now, a.id, (id) => {
                const kept = activities.get(id)?.now;
                return !!kept && (kept.pinned || kept.sticky || kept.promoted);
            }),
        );
    }
});

/** Activities an open item page shows: kept while it is open, whatever the feeds hold. */
const pinned = new Set<string>();
export function pin(id: string): () => void {
    pinned.add(id);
    return () => pinned.delete(id);
}

/** Lets go of the feeds past the ones kept, and of the activities no feed and no open page shows. */
function trim() {
    while (feeds.size > MAX_FEEDS) feeds.delete(feeds.keys().next().value as string);
    const shown = new Set<string>(pinned);
    for (const feed of feeds.values()) for (const id of [...feed.now.ids, ...feed.now.fresh]) shown.add(id);
    for (const [id, kept] of activities) {
        if (shown.has(id)) continue;
        activities.delete(id);
        letGo(id);
        if (byItem.get(kept.now.object.id) === id) byItem.delete(kept.now.object.id);
    }
}

// ---------- The stream ----------

/**
 * The newest entry of each list the stream feeds. `home` is the home feed's newest when it is open; with only a
 * profile's timeline or the public feed open, the newest activity held, so what the people the viewer follows
 * post from then on reaches those too (`belongs`).
 */
function heads(): Record<string, string> {
    let home: string | null = null;
    let other = false;
    for (const feed of feeds.values()) {
        if (streamList(feed.source)) home = home && newer(home, head(feed.now)) ? home : head(feed.now);
        else if (feed.source.kind === 'timeline.public' || feed.source.kind === 'timeline.profile') other = true;
    }
    if (home === null && other) {
        home = '1';
        for (const id of activities.keys()) if (newer(id, home)) home = id;
    }
    return home === null ? {} : { home };
}

/** A list's head changed (a feed opened, or started over): `home.moved()` says so with the next holds, and the server then looks above it. */
const home = keepList('home', () => heads().home ?? null);

onChange((change) => {
    if (change.type !== TYPE) return;
    if (change.gone || !change.data) drop(change.id);
    else if (activities.has(change.id)) keep(change.data as Activity);
});

onFrame((frame) => {
    const data = frame.type === 'sync' ? frame.data : undefined;
    if (!data) return;
    for (const [list, update] of Object.entries(data.lists ?? {})) {
        const entries = update.entries.filter((e) => e.type === TYPE && e.data).map((e) => e.data as Activity);
        for (const feed of feeds.values()) {
            const own = streamList(feed.source) === list;
            // Another feed takes only what is newer than all it has: an older entry is further down it, not new.
            const top = head(feed.now);
            const taken = entries.filter((a) => (own ? true : list === 'home' && belongs(feed.source, a) && newer(a.id, top)));
            taken.forEach(keep);
            put(feed, arrive(feed.now, taken.map((a) => a.id), own && update.gap));
        }
    }
    // The cursor was another profile's, or too old: a list the stream feeds reads again from its top when asked.
    if (data.reset) for (const feed of feeds.values()) if (streamList(feed.source)) put(feed, arrive(feed.now, [], true));
});

/**
 * A feed's first page asked for again behind a page this tab held and drew at once (member/page.tsx): what is
 * newer than what the feed has waits behind "N new posts", as what the stream brings does, so nothing being read
 * moves; what it already has is kept as the answer has it now.
 */
export function refreshed(endpoint: string, page: Page): void {
    const feed = feeds.get(endpoint);
    if (!feed) return;
    page.items.forEach(keep);
    // A ranked feed's order isn't by time: it keeps its list, its cards made current.
    if (feed.source.kind === 'timeline.hot') return;
    const top = head(feed.now);
    put(feed, arrive(feed.now, page.items.map((a) => a.id).filter((id) => newer(id, top))));
}

// ---------- Pages ----------

/**
 * While a page this tab held is drawn because a link led back to it (not Back): its feeds open as they were left,
 * as by Back (feed.tsx), and `refreshed` brings what is new.
 *
 * `back`: while Back draws the copy kept of a page, which may be older than what was answered since of what it is about
 * (groups/header.tsx). Any other is as una-rs has it, one that comes after Back too.
 */
export const drawing = { held: false, back: false };

const pages = new Map<string, ResolvedPage>();
/** The page una-rs resolved at `path` earlier in this tab. */
export const pageAt = (path: string): ResolvedPage | undefined => pages.get(path);

/** The page of another item of the same kind this tab showed last: how one that is still asked for is laid out. */
export const pageLike = (path: string): ResolvedPage | undefined => {
    const base = path.slice(0, path.lastIndexOf('/') + 1);
    return [...pages].reverse().find(([at]) => at.startsWith(base) && /^\d+$/.test(at.slice(base.length)))?.[1];
};

/** Keeps a page in this tab only: one the store has already (drawn from it, or the stream's newer copy). */
export function rememberPage(path: string, page: ResolvedPage): void {
    pages.delete(path);
    pages.set(path, page);
    while (pages.size > MAX_PAGES) pages.delete(pages.keys().next().value as string);
}

/** Nothing was at `path` when it was asked for: a copy kept of what was there isn't it any more. */
export const forgetPage = (path: string): void => void pages.delete(path);

/** The viewer may no longer see what the page is about (its view's tombstone): it says so, and isn't kept here. */
export function subjectGone(id: string): void {
    for (const [path, page] of [...pages]) if (subjectOf(page) === id) pages.delete(path);
    if (!goneNow.has(id)) {
        goneNow.add(id);
        setGone((n) => n + 1);
    }
}
// A tombstone in any tab's frame: this tab's copies go too.
onViewGone((type, id) => type === 'page' && subjectGone(id));

export function keepPage(path: string, page: ResolvedPage): void {
    rememberPage(path, page);
    // An item's, a profile's or a group's page: in the store too, at the version it came with, for Back after a
    // reload, another tab and a page opened offline. Not one drawn from the store.
    const subject = subjectOf(page);
    if (subject && !offline()) keepView('page', subject, page, page.version ?? '');
    // The home as the API answered it, for a page opened offline (docs/web-offline.md): its layout page whole, and
    // its feed's first page on the store's `home` list, which the stream keeps current. Not one drawn from the store.
    if (path === '/' && !offline()) {
        const split = splitHome(page);
        if (split) {
            storeDoc('page:/', split.page);
            storeList('home', split.items, true);
        }
    }
}

/** The first page of each added tab's list shown (profiles/added-list.tsx), by its endpoint. */
export const tabPages = new Map<string, unknown>();

/** What else holds answers of this viewer's, dropped with the rest (member/page.tsx names them). */
export const dropped = new Set<() => void>();
let owner: string | null = null;
/**
 * Whose all of this is: the profile the session acts as. Another one (a switch, or another person signing in in
 * this tab) forgets everything first, so nothing one viewer was answered is ever shown to the next. Answers
 * whether it did.
 */
export function claim(profile: string | null): boolean {
    if (profile === owner) return false;
    const had = owner !== null;
    owner = profile;
    if (had) forget();
    return had;
}

/** Forgets everything: who is signed in changed, and none of it is theirs. */
function forget(): void {
    forgetViews();
    dropped.forEach((drop) => drop());
    activities.clear();
    byItem.clear();
    tabPages.clear();
    feeds.clear();
    pages.clear();
    pinned.clear();
    everShown.clear();
    goneNow.clear();
    for (const release of releases.values()) release();
    releases.clear();
    setGone((n) => n + 1);
}
