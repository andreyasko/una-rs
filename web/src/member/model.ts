/**
 * The member app's pure logic (docs/web-member.md): a feed as a list of
 * activity ids with what arrived since it was read, and an item as its page
 * shows it, whichever answer it came in. No Solid and no DOM, and type-only
 * imports: scripts/test-member.mjs runs it in Node.
 */
import type { Schemas } from '../app/api';

export type Activity = Schemas['Activity'];
export type Media = Schemas['Media'];
export type Poll = Schemas['Poll'];
export type LinkPreview = Schemas['LinkPreview'];
export type Profile = Schemas['Profile'];
export type RowAction = Schemas['RowAction'];

// ---------- Feeds ----------

/**
 * A feed as the page keeps it: the activities shown, oldest last; the cursor of the next older page (null at the
 * end); what arrived since, newest first, not yet shown; and whether more arrived than the stream carries, so
 * the feed is read again from its top when the reader asks.
 */
export type FeedState = { ids: string[]; next: string | null; fresh: string[]; gap: boolean };

export const emptyFeed = (): FeedState => ({ ids: [], next: null, fresh: [], gap: false });

/** Ids are decimal strings of 64-bit numbers: compared by length, then by text. */
export const newer = (a: string, b: string): boolean => a.length > b.length || (a.length === b.length && a > b);

/** A feed's first page. */
export function firstPage(page: { items: { id: string }[]; next_cursor: string | null }): FeedState {
    return { ids: unique(page.items.map((a) => a.id)), next: page.next_cursor, fresh: [], gap: false };
}

/** An older page after what is shown: an activity already shown (it moved while pages were read) isn't shown twice. */
export function append(state: FeedState, page: { items: { id: string }[]; next_cursor: string | null }): FeedState {
    const seen = new Set([...state.ids, ...state.fresh]);
    return { ...state, ids: [...state.ids, ...unique(page.items.map((a) => a.id)).filter((id) => !seen.has(id))], next: page.next_cursor };
}

/** Activities that arrived (newest first): held aside, not shown, so what is being read doesn't move. */
export function arrive(state: FeedState, ids: string[], gap = false): FeedState {
    const seen = new Set([...state.ids, ...state.fresh]);
    const added = unique(ids).filter((id) => !seen.has(id));
    if (added.length === 0 && (!gap || state.gap)) return state;
    return { ...state, fresh: [...added, ...state.fresh].sort((a, b) => (newer(a, b) ? -1 : 1)), gap: state.gap || gap };
}

/**
 * Shows what arrived: above the feed, but under the activities its top keeps in place (`kept` says which:
 * pinned, sticky and promoted ones lead a first page).
 */
export function reveal(state: FeedState, kept: (id: string) => boolean = () => false): FeedState {
    if (state.fresh.length === 0) return state;
    let lead = 0;
    while (lead < state.ids.length && kept(state.ids[lead])) lead++;
    return { ...state, ids: [...state.ids.slice(0, lead), ...state.fresh, ...state.ids.slice(lead)], fresh: [] };
}

/**
 * One activity put at the top of what is shown (under the activities its top keeps in place), and nothing else
 * that waits behind "N new posts": the member's own post the outbox sent, taking its pending card's place.
 */
export function placeOwn(state: FeedState, id: string, kept: (id: string) => boolean = () => false): FeedState {
    if (state.ids.includes(id)) return state;
    let lead = 0;
    while (lead < state.ids.length && kept(state.ids[lead])) lead++;
    return { ...state, ids: [...state.ids.slice(0, lead), id, ...state.ids.slice(lead)], fresh: state.fresh.filter((x) => x !== id) };
}

/** The feed without an activity the viewer may no longer see. */
export function without(state: FeedState, id: string): FeedState {
    if (!state.ids.includes(id) && !state.fresh.includes(id)) return state;
    return { ...state, ids: state.ids.filter((x) => x !== id), fresh: state.fresh.filter((x) => x !== id) };
}

/** The newest activity a feed has, shown or waiting: the head it tells the stream. `1` for an empty feed: every activity is newer. */
export function head(state: FeedState): string {
    let top = '1';
    for (const id of [...state.fresh, ...state.ids]) if (newer(id, top)) top = id;
    return top;
}

function unique(ids: string[]): string[] {
    return [...new Set(ids)];
}

/** What a feed block shows, from its kind and the endpoint it reads. */
export type FeedSource = { kind: string; owner: string | null };

export function feedSource(kind: string, endpoint: string | null | undefined): FeedSource {
    const owner = /^\/api\/v1\/profiles\/(\d+)\/timeline(?:\?|$)/.exec(endpoint ?? '')?.[1] ?? null;
    return { kind, owner };
}

/**
 * The stream's list that feeds a block (`heads` in docs/sync-design.md, section 2): `home` for the viewer's home
 * feed and the mix made of it. The stream has no list for the others.
 */
export const streamList = (source: FeedSource): 'home' | null => (source.kind === 'timeline.home' || source.kind === 'timeline.for_you' ? 'home' : null);

/**
 * Whether an activity that reached the viewer's home stream also belongs at the top of another feed they have
 * open: a profile's or a group's timeline has what it owns and what the profile posted or reposted; the public
 * feed, public items as they are posted. Feeds ranked otherwise (hot) take nothing.
 */
export function belongs(source: FeedSource, a: Pick<Activity, 'verb' | 'owner_id' | 'actor' | 'object'>): boolean {
    switch (source.kind) {
        case 'timeline.home':
        case 'timeline.for_you':
            return true;
        case 'timeline.public':
            return a.verb === 'posted' && a.object.audience === 'public';
        case 'timeline.profile':
            return source.owner !== null && (a.owner_id === source.owner || (a.actor?.id === source.owner && !a.object.anonymous));
        default:
            return false;
    }
}

/** A feed's next older page: its endpoint, as the block named it (`/api/v1/…` with its query), with the cursor. Null for one that isn't the API's. */
export function olderPath(endpoint: string, cursor: string): string | null {
    if (!endpoint.startsWith('/api/v1/')) return null;
    const path = endpoint.slice('/api/v1'.length).replace(/([?&])cursor=[^&]*&?/, '$1').replace(/[?&]$/, '');
    return `${path}${path.includes('?') ? '&' : '?'}cursor=${encodeURIComponent(cursor)}`;
}

// ---------- Items ----------

const BASES: Record<string, string> = {
    post: 'posts',
    discussion: 'discussions',
    feed_post: 'feed-posts',
    photo: 'photos',
    video: 'videos',
    file: 'files',
    album: 'albums',
    event: 'events',
};

/** Where an item's page is, by its kind; null for a kind with no page here. */
export const itemPath = (kind: string, id: string): string | null => (BASES[kind] ? `/${BASES[kind]}/${id}` : null);

/** The item a path names (`/posts/12`), if it is an item's page. */
export function itemAt(path: string): { kind: string; id: string } | null {
    const m = /^\/([a-z-]+)\/(\d+)\/?$/.exec(path);
    const kind = m && Object.keys(BASES).find((k) => BASES[k] === m[1]);
    return m && kind ? { kind, id: m[2] } : null;
}

/** The blocks that are an item's page, and the kind each shows (`null`: the data says, as a media item's `kind`). */
export const ITEM_BLOCKS: Record<string, string | null> = {
    'timeline.feed_post': 'feed_post',
    'posts.view': 'post',
    'discussions.view': 'discussion',
    'photos.view': null,
    'videos.view': null,
    'files.view': null,
    'albums.view': 'album',
    'events.view': 'event',
};

export type Counts = { reactions: number; comments: number; reposts: number | null; views: number | null; score: number | null };
export type May = { edit: boolean; remove: boolean; comment: boolean; react: boolean };

/** An item as its page and its card show it, from whichever answer carried it. */
export type Shown = {
    id: string;
    kind: string;
    title: string;
    author: Profile | null;
    anonymous: boolean;
    audience: string;
    /** When it was published, else made. */
    at: string | null;
    /** Sanitized rich text (a field named `*_html`), or null. */
    body_html: string | null;
    /** Plain text, shown when there is no rich text. */
    text: string;
    media: Media[];
    poll: Poll | null;
    links: LinkPreview[];
    /** Where a video on another site is watched, when no preview among `links` leads there. */
    embed?: string | null;
    counts: Counts;
    /** What the viewer may do, as the API answered for them; null for a guest. */
    may: May | null;
    /** What the viewer did with it: their reaction, and whether they saved it. */
    mine: Mine;
    /**
     * What its menu offers the viewer, in its order (`feed_row` on a card, its kind's row menu on its page): none for
     * a guest, or where una-rs offers nothing.
     */
    actions: RowAction[];
    /** An event's time and place, and whether the viewer is in its chat (its organizer, or going or maybe). */
    event: { starts_at: string; ends_at: string | null; all_day: boolean; timezone: string; location: string | null; online_url: string | null; capacity: number | null; going: number; cover: Media | null; chat: boolean } | null;
    /** Its state, where that isn't simply published (`draft`, `scheduled`, `hidden`), and a discussion's: `locked`, `resolved`, `pinned`. */
    marks: string[];
    /** Whether this is the whole item, or what a feed held of it while the item loads. */
    whole: boolean;
};

export type Mine = { reaction: string | null; vote: number | null; favorited: boolean };
type ViewerLike = { can_edit?: boolean; can_delete?: boolean; can_comment?: boolean; can_react?: boolean; reaction?: string | null; vote?: number | null; favorited?: boolean; rsvp?: string | null } | null | undefined;
const mine = (v: ViewerLike): Mine => ({ reaction: v?.reaction ?? null, vote: typeof v?.vote === 'number' ? v.vote : null, favorited: v?.favorited === true });
const may = (v: ViewerLike): May | null => (v ? { edit: v.can_edit === true, remove: v.can_delete === true, comment: v.can_comment === true, react: v.can_react === true } : null);

type StatsLike = { reactions?: number; comments?: number; replies?: number; reposts?: number; views?: number; score?: number } | null | undefined;
const counts = (s: StatsLike): Counts => ({
    reactions: s?.reactions ?? 0,
    comments: s?.comments ?? s?.replies ?? 0,
    reposts: typeof s?.reposts === 'number' ? s.reposts : null,
    views: typeof s?.views === 'number' ? s.views : null,
    score: typeof s?.score === 'number' ? s.score : null,
});

/** What a feed holds of an item: its card. */
export function fromActivity(a: Activity, whole = false): Shown {
    const o = a.object;
    return {
        id: o.id,
        kind: o.kind,
        title: o.card.title ?? '',
        author: o.author ?? null,
        anonymous: o.anonymous,
        audience: o.audience,
        at: o.published_at ?? a.created_at,
        body_html: o.card.body_html ?? null,
        text: o.card.text,
        media: o.media,
        poll: o.poll ?? null,
        links: o.links,
        counts: counts(o.stats),
        may: may(o.viewer),
        mine: mine(o.viewer),
        actions: o.actions ?? [],
        event: null,
        marks: [],
        whole,
    };
}

type AnyItem = {
    id: string;
    kind?: string;
    title?: string;
    author?: Profile | null;
    anonymous?: boolean;
    audience?: string;
    published_at?: string | null;
    created_at?: string;
    body_html?: string | null;
    text_html?: string | null;
    summary?: string;
    excerpt?: string;
    cover?: Media | null;
    media?: Media[] | Media | null;
    preview?: Media[];
    poll?: Poll | null;
    links?: LinkPreview[];
    embed_url?: string | null;
    stats?: StatsLike;
    viewer?: ViewerLike;
    actions?: RowAction[];
    starts_at?: string;
    ends_at?: string | null;
    all_day?: boolean;
    timezone?: string;
    location?: string | null;
    online_url?: string | null;
    capacity?: number | null;
    going_count?: number;
    locked?: boolean;
    resolved?: boolean;
    pinned?: boolean;
    state?: string;
};

/** The states an item is in for those who may edit it alone, which its page says. */
const UNPUBLISHED = ['draft', 'scheduled', 'hidden'];

/** The item an item page's block answered (`ITEM_BLOCKS`), or null for another block or an answer that isn't one. */
export function fromBlock(blockKind: string, data: unknown): Shown | null {
    if (!(blockKind in ITEM_BLOCKS) || data === null || typeof data !== 'object') return null;
    if (blockKind === 'timeline.feed_post') {
        const a = data as Activity;
        return a.object && typeof a.object === 'object' ? fromActivity(a, true) : null;
    }
    const d = data as AnyItem;
    if (typeof d.id !== 'string') return null;
    const body = d.body_html ?? d.text_html ?? null;
    const attached = Array.isArray(d.media) ? d.media : d.media ? [d.media] : [];
    // An album's own page lists its items in the block beside it; a cover leads what is attached.
    const media = [...(d.cover ? [d.cover] : []), ...attached].filter((m, i, all) => all.findIndex((x) => x.id === m.id) === i);
    return {
        id: d.id,
        kind: ITEM_BLOCKS[blockKind] ?? d.kind ?? 'file',
        title: d.title ?? '',
        author: d.author ?? null,
        anonymous: d.anonymous === true,
        audience: d.audience ?? 'public',
        at: d.published_at ?? d.created_at ?? null,
        body_html: body || null,
        text: body ? '' : (d.summary ?? d.excerpt ?? ''),
        media,
        poll: d.poll ?? null,
        links: d.links ?? [],
        embed: d.media || (d.links ?? []).some((l) => l.url === d.embed_url && hasPreview(l)) ? null : safeUrl(d.embed_url),
        counts: counts(d.stats),
        may: may(d.viewer),
        mine: mine(d.viewer),
        actions: d.actions ?? [],
        event:
            typeof d.starts_at === 'string'
                ? {
                      starts_at: d.starts_at,
                      ends_at: d.ends_at ?? null,
                      all_day: d.all_day === true,
                      timezone: d.timezone ?? 'UTC',
                      location: d.location ?? null,
                      online_url: d.online_url ?? null,
                      capacity: d.capacity ?? null,
                      going: d.going_count ?? 0,
                      cover: d.cover ?? null,
                      chat: d.viewer?.can_edit === true || d.viewer?.rsvp === 'going' || d.viewer?.rsvp === 'maybe',
                  }
                : null,
        marks: [UNPUBLISHED.includes(d.state ?? '') && d.state, d.pinned && 'pinned', d.locked && 'locked', d.resolved && 'resolved'].filter((m): m is string => typeof m === 'string'),
        whole: true,
    };
}

/** An address a link may lead to: http or https, and nothing else (`javascript:`, `data:`). */
export const safeUrl = (url: string | null | undefined): string | null => (typeof url === 'string' && /^https?:\/\/[^\s]+$/i.test(url) ? url : null);

/** Whether a link's preview has something to show: one that failed, or hasn't come yet, has no words. */
export const hasPreview = (l: LinkPreview): boolean => !!safeUrl(l.url) && !!(l.title || l.description);

/** A media row's URL at `size`, with the fallbacks the server's `media_src` has (blocks/parts.tsx). */
export function mediaUrl(m: Media | null | undefined, size: 'thumb' | 'medium' | 'large' | 'mp4' | 'poster'): string {
    if (!m) return '';
    const variant = (name: string) => m.variants?.[name]?.url ?? '';
    if (size === 'mp4') return variant('mp4') || (m.kind === 'video' ? m.url : '');
    if (size === 'poster') return variant('poster');
    for (const name of [size, 'large', 'medium', 'thumb', 'poster']) if (variant(name)) return variant(name);
    return m.kind === 'image' ? m.url : '';
}

/** A file's size in words' numbers: `[12.3, 'mb']`. */
export function fileSize(bytes: number): [number, 'b' | 'kb' | 'mb' | 'gb'] {
    if (bytes < 1024) return [bytes, 'b'];
    if (bytes < 1024 ** 2) return [Math.round(bytes / 102.4) / 10, 'kb'];
    if (bytes < 1024 ** 3) return [Math.round(bytes / 1024 / 102.4) / 10, 'mb'];
    return [Math.round(bytes / 1024 ** 2 / 102.4) / 10, 'gb'];
}

/** How long ago `at` was, as `Intl.RelativeTimeFormat` takes it, for the last week; null for older (the date is shown) and for the future. */
export function ago(at: string, now: number): [number, 'second' | 'minute' | 'hour' | 'day'] | null {
    const seconds = Math.round((now - Date.parse(at)) / 1000);
    if (!Number.isFinite(seconds) || seconds < 0 || seconds >= 7 * 86400) return null;
    if (seconds < 60) return [0, 'second'];
    if (seconds < 3600) return [-Math.floor(seconds / 60), 'minute'];
    if (seconds < 86400) return [-Math.floor(seconds / 3600), 'hour'];
    return [-Math.floor(seconds / 86400), 'day'];
}

/** A poll option's share of the votes, in whole percent; 0 while results are hidden. */
export const share = (votes: number | null | undefined, voters: number): number => (votes && voters > 0 ? Math.round((votes / voters) * 100) : 0);

// ---------- Addresses ----------

/** Whether `path` is one of the screens main.tsx routes by itself, which the member's page never draws. */
export const ownScreen = (path: string): boolean =>
    /^\/(?:(?:(?:sign-in|recover-account|sign-up|forgot-password|reset-password|verify-email|notifications)\/?)?|auth\/callback\/.*|(?:studio|ui)(?:\/.*)?)$/.test(path);
