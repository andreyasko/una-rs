/**
 * What the notification views decide without the page: each kind's words
 * and target, how a list takes a change, and what a read does to the count.
 * No imports but types, so Node runs it as it is (scripts/test-notifications.mjs).
 *
 * **Kinds.** `KINDS` has one entry per member of the API document's
 * `Notification` union (tagged by `kind`), typed by it: a kind a module
 * declares later fails `npm run typecheck` here until it has words and a
 * target. One this build doesn't know (the server is newer than the page)
 * renders as a plain line naming it (`describe`'s fallback), never as
 * nothing. The words are the catalog's, `web.notifications.kind.<kind>`,
 * with `{actor}` (and `{title}` where the notification carries one).
 *
 * **Targets.** A person's notification leads to the actor's profile, a
 * group's to the group (`data.group_id`). One about an item leads to the
 * item's page as the API names it (`item.path`, resolved when the list is
 * read, so it is null once the reader may no longer see the item), with
 * the comment it is about in view: `#comment-{id}`, or
 * `#comment-{id}-in-{parent}` for a reply, so the thread can open the
 * replies it is among (`anchor`, `commentAt`). An item it can't name leads
 * nowhere: the row is plain. One about the reader's own subscription
 * leads to Settings > Payments.
 *
 * **Grouping** is the API's: unread notifications about the same thing are
 * one row whose `actors` counts who it stands for and whose `actor` is the
 * latest. `who` words that row's people.
 */
import type { Schemas } from '../app/api';
import { profilePath } from '../app/embedded';

export type Notification = Schemas['Notification'];
export type Kind = Notification['kind'];
type Of<K extends Kind> = Extract<Notification, { kind: K }>;

/**
 * A notification in words: a catalog key with its arguments besides `{actor}`, and where it leads. `worded` names
 * arguments the catalog may have words for (a reaction's name, `reaction.like`); without them the argument stays as
 * the API sent it. `icon` stands where a person's picture would, for a notice of the site's own.
 */
export type Line = { key: string; args?: Record<string, string>; worded?: Record<string, string>; href: string | null; icon?: string };
/** A line as a view words it: `worded` holds only keys the catalog has; `known` is false for the plain line; `icon` is a gone person's or the app's bell where the kind has none. */
export type Described = Line & { known: boolean; icon: string };

const key = (kind: string) => `web.notifications.kind.${kind}`;
/** An id as a path segment: ids are digits, and nothing else an answer put there could leave the segment. */
const seg = (id: string): string => encodeURIComponent(id);
const person = (n: Notification): string | null => (n.actor ? profilePath({ id: seg(n.actor.id), kind: n.actor.kind }) : null);
const group = (id: string): string => `/groups/${seg(id)}`;
const PAYMENTS = '/settings/payments';
/** A path on this site, as an answer may name one: `/`, then no second `/` or `\`, and only a path's characters. */
const sitePath = (path: string | null | undefined): string | null => (typeof path === 'string' && /^\/(?![/\\])[A-Za-z0-9._~!$&'()*+,;=:@%/-]*$/.test(path) ? path : null);

/** Where a comment is on its item's page: `#comment-12`, or `#comment-12-in-7` for a reply to 7. The thread reads it back (social/state.ts, `commentAt`). */
export const anchor = (comment: string, parent: string | null | undefined): string => (parent ? `#comment-${seg(comment)}-in-${seg(parent)}` : `#comment-${seg(comment)}`);

/** The page of the item a notification is about, with its comment in view; null when the API names none. */
export function item(n: Pick<Notification, 'item'>): string | null {
    const about = n.item;
    const path = sitePath(about?.path);
    if (!about || !path) return null;
    return about.comment_id ? `${path}${anchor(about.comment_id, about.comment_parent_id)}` : path;
}

/** What the item is called, for a line under the sentence: null when the sentence names it already or the API says nothing. */
export const about = (n: Notification): string | null => (n.kind === 'discussions.reply' ? null : (n.item?.title ?? null));

export const KINDS: { [K in Kind]: (n: Of<K>) => Line } = {
    'graph.followed': (n) => ({ key: key(n.kind), href: person(n) }),
    'graph.friend_requested': (n) => ({ key: key(n.kind), href: person(n) }),
    'graph.befriended': (n) => ({ key: key(n.kind), href: person(n) }),
    'invites.joined': (n) => ({ key: key(n.kind), href: person(n) }),
    'groups.invited': (n) => ({ key: key(n.kind), href: group(n.data.group_id) }),
    'groups.join_requested': (n) => ({ key: key(n.kind), href: group(n.data.group_id) }),
    'groups.approved': (n) => ({ key: key(n.kind), href: group(n.data.group_id) }),
    // The title the reply was sent with, unless the API names the discussion as the reader may see it now.
    'discussions.reply': (n) => ({ key: key(n.kind), args: { title: n.item?.title ?? n.data.title }, href: item(n) }),
    'social.comment': (n) => ({ key: key(n.kind), href: item(n) }),
    'social.reply': (n) => ({ key: key(n.kind), href: item(n) }),
    'social.reacted': (n) => ({ key: key(n.kind), args: { reaction: n.data.kind }, worded: { reaction: `reaction.${n.data.kind}` }, href: item(n) }),
    'social.mentioned': (n) => ({ key: key(n.kind), href: item(n) }),
    'timeline.reposted': (n) => ({ key: key(n.kind), href: item(n) }),
    'threads.reply': (n) => ({ key: key(n.kind), href: item(n) }),
    // The channel by the name it had when the thread was started.
    'threads.started': (n) => ({ key: key(n.kind), args: { title: n.data.channel }, href: item(n) }),
    // The site's own, about the reader's subscription: where it is, with its next charge and Cancel.
    'payments.charge_failed': (n) => ({ key: key(n.kind), args: { title: n.data.title }, href: PAYMENTS, icon: 'credit-card' }),
    'payments.renewal_ahead': (n) => ({ key: key(n.kind), args: { title: n.data.title }, href: PAYMENTS, icon: 'credit-card' }),
};

/** `social.comment` → `social.notification.comment.label`, the name its module gives the kind (settings show it). */
export function labelKey(kind: string): string {
    const dot = kind.indexOf('.');
    return dot < 0 ? kind : `${kind.slice(0, dot)}.notification.${kind.slice(dot + 1)}.label`;
}

/** The catalog key of a plain line for a kind this build has no words for, which names it (`{kind}`). */
export const OTHER = 'web.notifications.kind.other';

/**
 * The notification's line. `has` says whether the catalog has a key: a
 * kind without an entry here, or whose words a catalog lacks, falls back to
 * the plain line, with the kind's own label when its module worded one.
 */
export function describe(n: Notification, has: (key: string) => boolean): Described {
    const make = (KINDS as Record<string, ((n: Notification) => Line) | undefined>)[n.kind];
    const kind: string = n.kind;
    const line: Line = make ? make(n) : { key: OTHER, href: null };
    const known = make !== undefined && has(line.key);
    const plain: Line = known ? line : { key: OTHER, args: { kind }, worded: { kind: labelKey(kind) }, href: null };
    const worded = Object.fromEntries(Object.entries(plain.worded ?? {}).filter(([, k]) => has(k)));
    return { ...plain, worded, known, icon: plain.icon ?? (known ? 'user' : 'bell') };
}

/**
 * Who a row stands for, as a catalog key and its arguments: the actor
 * alone, with one other, or with `others` more. The keys are the ones
 * una-notify words its emails and pushes with, so the app and they say it
 * the same way. Null for one actor (the name as it is) or none.
 */
export function who(actors: number): { key: string; others?: number } | null {
    if (actors <= 1) return null;
    return actors === 2 ? { key: 'notify.email.actor_and_one' } : { key: 'notify.email.actor_and_others', others: actors - 1 };
}

/** Stands for the actor's name in a rendered message, so the name can be its own element. */
export const NAME = '\u0001';

/** A message rendered with `NAME` for the actor, cut around it: the text before the name and after. */
export function around(text: string): [string, string] | null {
    const at = text.indexOf(NAME);
    return at < 0 ? null : [text.slice(0, at), text.slice(at + NAME.length)];
}

/** Newest first, as `GET /notifications` orders them: by `updated_at`, then by id (ids are numbers in strings). */
export function newerFirst(a: Notification, b: Notification): number {
    if (a.updated_at !== b.updated_at) return a.updated_at < b.updated_at ? 1 : -1;
    if (a.id === b.id) return 0;
    return a.id.length !== b.id.length ? b.id.length - a.id.length : a.id < b.id ? 1 : -1;
}

export type Held = {
    /** What the list shows, in the order it shows it. */
    shown: Notification[];
    /** New ones that came while the list was open, kept aside until asked for, so nothing being read moves. */
    waiting: Notification[];
    /** Whether older pages are still to be read: then one older than everything shown belongs to a page not yet loaded. */
    more: boolean;
};

/**
 * `held` after changes from the stream (or a fresh first page). One shown
 * already is replaced where it stands, whatever its new time: a row never
 * moves under the reader. A new unread one goes to `waiting`. A new one
 * that is read, or older than everything shown while older pages remain,
 * isn't the list's to show.
 */
export function take(held: Held, changes: Notification[]): Held {
    let shown = held.shown;
    let waiting = held.waiting;
    for (const n of changes) {
        const at = shown.findIndex((s) => s.id === n.id);
        if (at >= 0) {
            shown = shown.map((s) => (s.id === n.id ? n : s));
            continue;
        }
        const queued = waiting.findIndex((w) => w.id === n.id);
        if (queued >= 0) {
            // Read elsewhere before it was shown: no longer news.
            waiting = n.read ? waiting.filter((w) => w.id !== n.id) : waiting.map((w) => (w.id === n.id ? n : w));
            continue;
        }
        if (n.read) continue;
        const oldest = shown[shown.length - 1];
        if (held.more && oldest && newerFirst(oldest, n) < 0) continue;
        waiting = [...waiting, n];
    }
    return { shown, waiting, more: held.more };
}

/** `held` with what waited shown, in order: the reader asked for it. */
export function reveal(held: Held): Held {
    if (held.waiting.length === 0) return held;
    return { shown: [...held.shown, ...held.waiting].sort(newerFirst), waiting: [], more: held.more };
}

/**
 * `held` set against the first page as the server has it now: rows shown
 * within the page's span that the page no longer has are gone (removed
 * when one of two people blocked the other), and what it has is taken as
 * changes are. `last` says the page was the whole list.
 */
export function reconcile(held: Held, page: Notification[], last: boolean): Held {
    const ids = new Set(page.map((n) => n.id));
    const edge = page[page.length - 1];
    const within = (n: Notification) => last || (edge !== undefined && newerFirst(n, edge) <= 0);
    const kept = (list: Notification[]) => list.filter((n) => ids.has(n.id) || !within(n));
    return take({ shown: kept(held.shown), waiting: kept(held.waiting), more: held.more }, page);
}

/** `held` with these marked read (all of them when `ids` is null), as the server will have them. */
export function markRead(held: Held, ids: Set<string> | null): Held {
    const read = (n: Notification): Notification => (n.read || (ids && !ids.has(n.id)) ? n : { ...n, read: true });
    return { shown: held.shown.map(read), waiting: held.waiting.map(read), more: held.more };
}

/** The unread ones among `list`, by id: what a view marks read by showing them. */
export const unreadIds = (list: Notification[]): string[] => list.filter((n) => !n.read).map((n) => n.id);

/** The count after `marked` were read here, before the stream says so; all of them when `marked` is null. */
export const countAfter = (count: number, marked: number | null): number => (marked === null ? 0 : Math.max(0, count - marked));

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
    ['year', 31_536_000],
    ['month', 2_592_000],
    ['week', 604_800],
    ['day', 86_400],
    ['hour', 3600],
    ['minute', 60],
];

/** How long ago, as a unit and a count for `Intl.RelativeTimeFormat`; under a minute is "now" (0 seconds). */
export function ago(iso: string, now: number): { value: number; unit: Intl.RelativeTimeFormatUnit } {
    const seconds = Math.max(0, Math.floor((now - Date.parse(iso)) / 1000));
    for (const [unit, size] of UNITS) if (seconds >= size) return { value: -Math.floor(seconds / size), unit };
    return { value: 0, unit: 'second' };
}

// ---------- Settings: each kind of notification, channel by channel ----------

export type Setting = Schemas['NotificationSetting'];
export type ChannelSetting = Schemas['ChannelSetting'];
export type Channel = Schemas['Channel'];
export type SettingGroup = Schemas['NotificationGroup'];

/** The channels, in the order their columns stand, and the groups, as UNA orders its settings. */
export const CHANNELS: Channel[] = ['in_app', 'email', 'push'];
export const GROUPS: SettingGroup[] = ['personal', 'following', 'context', 'other'];

/** One switch: a kind's channel. */
export const cellKey = (kind: string, channel: Channel): string => `${kind}/${channel}`;

export const cellOf = (list: Setting[], kind: string, channel: Channel): ChannelSetting | undefined =>
    list.find((s) => s.kind === kind)?.channels.find((c) => c.channel === channel);

/** `list` with one switch as `cell`; every other one as it was. */
export function withCell(list: Setting[], kind: string, channel: Channel, cell: ChannelSetting): Setting[] {
    return list.map((s) => (s.kind !== kind ? s : { ...s, channels: s.channels.map((c) => (c.channel === channel ? cell : c)) }));
}

/** The settings as the server answers them now, but the switches still being saved, which stay as `list` shows them. */
export function mergeSaved(list: Setting[], answer: Setting[], saving: (key: string) => boolean): Setting[] {
    return answer.map((s) => ({ ...s, channels: s.channels.map((c) => (saving(cellKey(s.kind, c.channel)) ? (cellOf(list, s.kind, c.channel) ?? c) : c)) }));
}

/** The channels any kind offers, in column order. */
export const offered = (list: Setting[]): Channel[] => CHANNELS.filter((c) => list.some((s) => s.channels.some((x) => x.channel === c)));

/** The kinds of one group, each a row. A group una-rs adds later is shown after the known ones (`groupsOf`). */
export const groupsOf = (list: Setting[]): string[] => {
    const known: string[] = GROUPS.filter((g) => list.some((s) => s.group === g));
    const others = [...new Set(list.map((s) => s.group as string))].filter((g) => !known.includes(g));
    return [...known, ...others];
};
