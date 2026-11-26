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
    | { t: 'sync'; tab: string; k: string };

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
    | { t: 'gone'; k: string; w: string };

/** What the page sends the worker it started; it ends the worker with `terminate()`. */
export type Start = {
    t: 'start';
    /** Its id, in what it announces. */
    w: string;
    who: Who;
    /** Taking over from a leader that went: say the stored cursor in `hello`, so nothing between is missed. A first start says none, as a page's own socket does. */
    resume: boolean;
    /** The socket's URL. */
    url: string;
    /** `GET /me`'s, asked before each opening: the worker keeps the socket for `who` alone. */
    me: string;
};
export type ToPage =
    | { t: 'ready'; info: unknown; times: Record<string, number> }
    | { t: 'failed'; error: string }
    /** A CSP refusal in the worker, for the page to report as its own are. */
    | { t: 'refused'; what: string };
