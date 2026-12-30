/**
 * What a row action does (docs/web-frame.md, "Row actions"), pure so
 * scripts/test-rows.mjs runs it in Node. una-rs says which actions a row
 * offers and where each stands (`RowAction`: `action`, `state`, its words);
 * this says what a press of each sends and what it shows meanwhile:
 *
 * - `step(action, state, id)`: the write (`method`, `path`, `body`), the
 *   state shown at once (`guess`: a state, `null` when the action leaves
 *   the row, `'gone'` when the row leaves the list) and the one the answer
 *   settles (`settle`). `ask` marks a press that asks first. `null` for an
 *   action or a state this client doesn't know: it isn't drawn.
 * - `shown(action, state, pressed)`: an action in a state the client made
 *   up before una-rs answered, worded as una-rs words it
 *   (`row_action.<action>.<state>`, and `.named`).
 * - `split(actions)`: which are buttons on the row and which are in its
 *   menu: two at most on the row; three or more, the first on the row and
 *   the rest in the menu.
 * - `offered(action, state, may)`: whether una-rs would take the press.
 *   Taking something back leaves an action some can't do again: someone
 *   suspended doesn't join again.
 * - `LOCAL`: actions on content a client does itself rather than by one
 *   write: edit opens the item's edit page, delete and report ask first.
 */
import type { Schemas } from '../app/api';

export type RowAction = Schemas['RowAction'];
/** A state, `null` when the action leaves the row, `'gone'` when the row leaves the list. */
export type After = string | null | 'gone';

export type Step = {
    method: 'POST' | 'PUT' | 'DELETE';
    path: string;
    body?: unknown;
    guess: After;
    settle: (answer: unknown) => After;
    /** Asks before it's done: it undoes something the other person shares in. */
    ask?: 'unfriend';
};

const id = encodeURIComponent;
const status = (answer: unknown) => (answer && typeof answer === 'object' ? (answer as { status?: unknown }).status : undefined);

/** Actions on content the client does itself: not a write of their own (`step` has none for them). */
export const LOCAL: readonly string[] = ['social.edit', 'social.delete', 'social.report'];

export function step(action: string, state: string, row: string): Step | null {
    const profile = `/profiles/${id(row)}`;
    const group = `/groups/${id(row)}/membership`;
    const discussion = `/discussions/${id(row)}`;
    const same = (s: After) => ({ guess: s, settle: () => s });
    switch (`${action}/${state}`) {
        case 'graph.follow/follow':
            return { method: 'POST', path: `${profile}/follow`, ...same('following') };
        case 'graph.follow/following':
            return { method: 'DELETE', path: `${profile}/follow`, ...same('follow') };
        // A request to someone who had asked first makes friends: the answer says which.
        case 'graph.friend/add':
            return { method: 'POST', path: `${profile}/friend`, guess: 'requested', settle: (a) => (status(a) === 'friends' ? 'friends' : 'requested') };
        case 'graph.friend/requested':
            return { method: 'DELETE', path: `${profile}/friend`, ...same('add') };
        case 'graph.friend/accept':
            return { method: 'POST', path: `${profile}/friend`, ...same('friends') };
        case 'graph.friend/friends':
            return { method: 'DELETE', path: `${profile}/friend`, ask: 'unfriend', ...same('add') };
        case 'identity.dismiss/dismiss':
            return { method: 'POST', path: `${profile}/dismiss`, ...same('gone') };
        // An open group lets in at once, and a member's row offers nothing to join.
        case 'groups.join/join':
        case 'groups.join/accept':
            return { method: 'POST', path: group, body: {}, guess: null, settle: (a) => (status(a) === 'pending' ? 'requested' : null) };
        case 'groups.join/ask':
            return { method: 'POST', path: group, body: {}, guess: 'requested', settle: (a) => (status(a) === 'active' ? null : 'requested') };
        // Only a group that approves members has requests: withdrawn, it is asked again.
        case 'groups.join/requested':
            return { method: 'DELETE', path: group, ...same('ask') };
        // Content's rows (`discussion_row`, `post_row`, `media_row`, `album_row`, `event_row`, `feed_row`).
        case 'social.favorite/favorite':
            return { method: 'PUT', path: `/content/${id(row)}/favorite`, ...same('favorited') };
        case 'social.favorite/favorited':
            return { method: 'DELETE', path: `/content/${id(row)}/favorite`, ...same('favorite') };
        case 'social.feature/feature':
            return { method: 'PUT', path: `/content/${id(row)}/featured`, ...same('featured') };
        case 'social.feature/featured':
            return { method: 'DELETE', path: `/content/${id(row)}/featured`, ...same('feature') };
        // An event's row (`event_row`): going, or taking it back. Taken back from a full or ended event, una-rs offers
        // nothing more; the row read again says so.
        case 'events.rsvp/attend':
            return { method: 'PUT', path: `/events/${id(row)}/rsvp`, body: { status: 'going' }, ...same('attending') };
        case 'events.rsvp/attending':
            return { method: 'DELETE', path: `/events/${id(row)}/rsvp`, ...same('attend') };
        case 'discussions.subscribe/subscribe':
            return { method: 'PUT', path: `${discussion}/subscription`, ...same('subscribed') };
        case 'discussions.subscribe/subscribed':
            return { method: 'DELETE', path: `${discussion}/subscription`, ...same('subscribe') };
        // Every reply read: there is nothing left to mark.
        case 'discussions.mark_read/mark_read':
            return { method: 'PUT', path: `${discussion}/read`, body: {}, ...same(null) };
        case 'discussions.resolve/resolve':
            return { method: 'POST', path: `${discussion}/resolution`, body: {}, ...same('resolved') };
        case 'discussions.resolve/resolved':
            return { method: 'DELETE', path: `${discussion}/resolution`, ...same('resolve') };
        case 'discussions.pin/pin':
            return { method: 'POST', path: `${discussion}/pin`, body: {}, ...same('pinned') };
        case 'discussions.pin/pinned':
            return { method: 'DELETE', path: `${discussion}/pin`, ...same('pin') };
        case 'discussions.lock/lock':
            return { method: 'POST', path: `${discussion}/lock`, body: {}, ...same('locked') };
        case 'discussions.lock/locked':
            return { method: 'DELETE', path: `${discussion}/lock`, ...same('lock') };
        default:
            return null;
    }
}

/** What a press needs beyond the row being there. Taking something back needs nothing. */
const NEEDS: Record<string, 'connect' | 'join'> = {
    'graph.follow/follow': 'connect',
    'graph.friend/add': 'connect',
    'graph.friend/accept': 'connect',
    'groups.join/join': 'join',
    'groups.join/ask': 'join',
    'groups.join/accept': 'join',
    'events.rsvp/attend': 'join',
};

/** Whether one who may `connect` (follow, be friends) and `join` (a group, an event) is offered `action` in `state`. */
export const offered = (action: string, state: string, may: { connect: boolean; join: boolean }): boolean => {
    const need = NEEDS[`${action}/${state}`];
    return !need || may[need];
};

/** Toggles, and whether they are on in each state. */
const PRESSED: Record<string, Record<string, boolean>> = {
    'graph.follow': { follow: false, following: true },
    'graph.friend': { requested: true, friends: true },
    'groups.join': { requested: true },
    'social.favorite': { favorite: false, favorited: true },
    'social.feature': { feature: false, featured: true },
    'events.rsvp': { attend: false, attending: true },
    'discussions.subscribe': { subscribe: false, subscribed: true },
    'discussions.resolve': { resolve: false, resolved: true },
    'discussions.pin': { pin: false, pinned: true },
    'discussions.lock': { lock: false, locked: true },
};

/** `a` in `state`, as una-rs would answer it. */
export function shown(a: RowAction, state: string): RowAction {
    const label_key = `row_action.${a.action}.${state}`;
    const toggle = PRESSED[a.action];
    return { ...a, state, label_key, named_key: `${label_key}.named`, pressed: toggle ? (toggle[state] ?? null) : null };
}

/** The actions this client can perform, as buttons on the row and entries of its menu. */
export function split(actions: RowAction[], row: string): { inline: RowAction[]; menu: RowAction[] } {
    const known = actions.filter((a) => step(a.action, a.state, row) !== null);
    return known.length <= 2 ? { inline: known, menu: [] } : { inline: known.slice(0, 1), menu: known.slice(1) };
}
