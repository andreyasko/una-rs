/**
 * What the tabs of one browser and the sync worker say to each other (docs/web-offline.md, "The worker"). The
 * tab holding the leader's Web Lock starts the worker, which owns the store and the one realtime socket; every tab,
 * the leader's own included, talks to it over a `BroadcastChannel` with these messages. The page that started the
 * worker also speaks to it directly (`Start`, `Close`, and what the worker answers it), as `postMessage` does.
 *
 * The names carry a version: tabs of another build that speak another version find no leader of theirs on this
 * channel, and fall back to a socket of their own.
 */

/** The protocol between tabs and worker; in the lock's and the channel's names. */
export const VERSION = 1;
/** The Web Lock the leader holds for as long as its tab lives. */
export const LEADER_LOCK = `una-sync-v${VERSION}`;
/** The channel every tab and the worker share. */
export const CHANNEL = `una-sync-v${VERSION}`;
/** A tab's own lock, held while it lives: the worker queues on it to learn the tab is gone. */
export const tabLock = (tab: string) => `una-sync-v${VERSION}:tab:${tab}`;

/** An entity a page shows, as the socket's `hold` names it. */
export type Held = { type: string; id: string; version: string };

/** Who a worker streams for: the account (its store) and the profile the session acts as (the store's owner). */
export type Who = { account: string; profile: string };
/** The key frames and announcements carry, so a tab of someone else never takes them. */
export const whoKey = (who: Who) => `${who.account}/${who.profile}`;

/** A tab to the worker, over the channel. */
export type ToWorker =
    /** Everything the tab holds and shows, sent at its start and each time a leader announces itself. */
    | { t: 'join'; tab: string; k: string; holds: Held[]; heads: Record<string, string> }
    /** What changed since: held, let go, and the heads of the lists it shows when they moved. */
    | { t: 'holds'; tab: string; k: string; hold: Held[]; release: Held[]; heads?: Record<string, string> }
    /** The tab stops (sign-out, another profile, its page goes): what it held is let go. */
    | { t: 'leave'; tab: string; k: string }
    /** A round now: the tab came back to the foreground, or the browser went online. */
    | { t: 'sync'; tab: string; k: string }
    /** What the tab's page read from the API, for the store to keep (docs/web-offline.md, "What the store keeps"). */
    | { t: 'keep'; tab: string; k: string; keep: Keep }
    /** What the store kept, asked for by a tab: the answer comes as `answer` with the same `id`. */
    | { t: 'read'; tab: string; k: string; id: number; what: 'kit' };

/**
 * What a page hands the store: a list's page (`fresh`: its first, which starts the list over; else an older one,
 * at its bottom), or a document kept whole (`me`, `navigation`, `page:/`: the core's `Config::docs`).
 */
export type Keep =
    | { list: KeptList; entities: { type: string; id: string; version: string; data: unknown }[]; fresh: boolean }
    | { doc: string; json: string };
/** The lists the store keeps: the home feed, the notifications and the inbox, each at most the core's `max_list`. */
export type KeptList = 'home' | 'notifications' | 'inbox';

/** The socket's state, as live.ts shows it. */
export type Status = 'off' | 'connecting' | 'live' | 'waiting';

/** The worker (or the leader's page, while its worker boots) to the tabs, over the channel. */
export type ToTabs =
    /** A worker (`w`, its id) is ready for `k`: every tab of it joins, again if it had. */
    | { t: 'leader'; k: string; w: string }
    /** The leader's page has the lock and starts the worker: wait for it. */
    | { t: 'starting'; k: string }
    /** A tab's join was taken; `frame`, when the socket is live already, is what the first frame after a `hello` would have said (`protocol` and the badges), so the tab reads again what it read before it joined. */
    | { t: 'joined'; k: string; w: string; to: string; frame?: string }
    /** A frame of the socket, as the server sent it. */
    | { t: 'frame'; k: string; text: string }
    | { t: 'status'; k: string; status: Status }
    /** The socket closed for the session (4401: it ended; 4403: it acts as another profile). The worker closed the store and stays closed; the tabs ask who is signed in, and the leader's starts a worker for them. */
    | { t: 'ended'; k: string; code: number }
    /** No worker can run here (it failed to load or to open the store): every tab opens a socket of its own. */
    | { t: 'unavailable' }
    /** The leader's worker `w` stops: its tab closed, or stopped streaming. The next tab in line takes the lock. A
     * tab that joined another worker since (messages of two senders may come in either order) ignores it. */
    | { t: 'gone'; k: string; w: string }
    /** The store's answer to a tab's `read`: JSON text, or null when the store can't answer. */
    | { t: 'answer'; k: string; to: string; id: number; data: string | null };

/** What the page sends the worker it started; it ends the worker with `terminate()`. */
export type Start = {
    t: 'start';
    /** Its id, in what it announces. */
    w: string;
    who: Who;
    /**
     * Say the stored cursor in `hello`, so nothing between is missed: taking over from a leader that went, or for
     * a page drawn from the store (opened offline), which then hears what changed since. A first start says
     * none, as a page's own socket does, and catches the store up by itself; it also asks `GET /me` before its
     * first opening, as a page drawn from the store never asked.
     */
    resume: boolean;
    /** The socket's URL. */
    url: string;
    /** `GET /me`'s, asked before each opening: the worker keeps the socket for `who` alone. */
    me: string;
    /** `POST /sync`'s, which the worker catches its store up with when its socket started a cursor of its own. */
    sync: string;
    /** The session's CSRF token, which `POST /sync` is sent with (a worker can't read the cookie). */
    csrf: string | null;
};
export type ToPage =
    | { t: 'ready'; info: unknown; times: Record<string, number> }
    | { t: 'failed'; error: string }
    /** The store caught up from its kept cursor (`POST /sync`), in `ms`: what the browser check measures. */
    | { t: 'caught'; ms: number; error?: string }
    /** A CSP refusal in the worker, for the page to report as its own are. */
    | { t: 'refused'; what: string };
