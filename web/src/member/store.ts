/**
 * What the member app holds while the tab lives (docs/web-member.md,
 * "What the page keeps"): activities by id, stored once however many feeds
 * show them; the feeds read so far, by endpoint, so Back finds a feed as it
 * was left; and the pages una-rs resolved.
 *
 * The change stream keeps it current (app/live.ts's `stream`, which the
 * socket in app/realtime.ts drives; docs/sync-design.md, section 2): every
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
import { createSignal, type Accessor, type Setter } from 'solid-js';
import type { ResolvedPage } from '../app/api';
import { stream, type Held, type SyncData } from '../app/live';
import { append, arrive, belongs, firstPage, head, newer, reveal, streamList, without, type Activity, type FeedSource, type FeedState } from './model';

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

let toHold: Held[] = [];
/** A list's head changed (a feed opened, or started over): said with the next holds, and the server then looks above it. */
let headsChanged = false;
let holdTimer: ReturnType<typeof setTimeout> | undefined;
const soon = () => (holdTimer ??= setTimeout(flushHolds, 50));
/** One `hold` for everything a page brought, not one for each activity. While the socket is closed nothing is sent: its next hello says it all. */
function flushHolds() {
    holdTimer = undefined;
    const holds = toHold;
    toHold = [];
    if (holds.length || headsChanged) stream.send?.({ type: 'hold', holds, ...(headsChanged ? { heads: heads() } : {}) });
    headsChanged = false;
}

/** Keeps an activity as the API answered it, and tells the stream it is held. One it already has at that version is left alone. */
export function keep(a: Activity): void {
    const known = activities.get(a.id);
    if (known) {
        if (known.now.version === a.version) return;
        known.now = a;
        known.set(() => a);
    } else {
        if (activities.size >= MAX_HOLDS) return;
        const [get, set] = createSignal<Activity>(a, { equals: false });
        activities.set(a.id, { now: a, get, set });
    }
    byItem.set(a.object.id, a.id);
    everShown.add(a.object.id);
    if (goneNow.delete(a.object.id)) setGone((n) => n + 1);
    toHold.push({ type: TYPE, id: a.id, version: a.version });
    soon();
}

/** The viewer may no longer see it: out of every feed, and its item marked gone. */
function drop(id: string): void {
    const known = activities.get(id);
    if (!known) return;
    const item = known.now.object.id;
    activities.delete(id);
    if (byItem.get(item) === id) {
        byItem.delete(item);
        goneNow.add(item);
        setGone((n) => n + 1);
    }
    for (const feed of feeds.values()) put(feed, without(feed.now, id));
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
    headsChanged = true;
    soon();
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
        put(feed, firstPage(page));
        feed.setFailed(null);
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
 * shown at once (`now`, for the viewer's own) or held with what arrived. The composer's seam (4c).
 */
export function arrived(a: Activity, now = false): void {
    keep(a);
    for (const feed of feeds.values()) {
        if (!belongs(feed.source, a)) continue;
        put(feed, arrive(feed.now, [a.id]));
        if (now) showFresh(feed);
    }
}

/** Forgets an activity the viewer deleted, without waiting for its tombstone. The item menu's seam (4c). */
export const removed = (id: string): void => drop(id);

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
    const released: Held[] = [];
    for (const [id, kept] of activities) {
        if (shown.has(id)) continue;
        released.push({ type: TYPE, id, version: kept.now.version });
        activities.delete(id);
        if (byItem.get(kept.now.object.id) === id) byItem.delete(kept.now.object.id);
    }
    if (released.length) stream.send?.({ type: 'release', holds: released });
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

stream.holding = () => ({
    holds: [...activities.values()].map((k) => ({ type: TYPE, id: k.now.id, version: k.now.version })),
    heads: heads(),
});

stream.frame = (data: SyncData) => {
    for (const change of data.changes ?? []) {
        if (change.type !== TYPE) continue;
        if (change.gone || !change.data) drop(change.id);
        else if (activities.has(change.id)) keep(change.data as Activity);
    }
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
};

// ---------- Pages ----------

const pages = new Map<string, ResolvedPage>();
/** The page una-rs resolved at `path` earlier in this tab. */
export const pageAt = (path: string): ResolvedPage | undefined => pages.get(path);
export function keepPage(path: string, page: ResolvedPage): void {
    pages.delete(path);
    pages.set(path, page);
    while (pages.size > MAX_PAGES) pages.delete(pages.keys().next().value as string);
}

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
    activities.clear();
    byItem.clear();
    feeds.clear();
    pages.clear();
    pinned.clear();
    everShown.clear();
    goneNow.clear();
    toHold = [];
    headsChanged = false;
    setGone((n) => n + 1);
}
