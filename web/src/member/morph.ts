/**
 * What a member's navigation morphs (docs/web-transitions.md, "Card to
 * item" and "Person to profile"), given to the transition helper
 * (app/transition.ts) as `morphs.plan`. Names go only on the one card or row
 * a link was followed from, and on the item view or the header it leads
 * to, while the transition runs.
 *
 * - A feed card's link to its item: the card's first picture, its title and
 *   its author line become the item view's.
 * - A list row's or card's title (a discussion, a post, a photo, an album):
 *   its picture and title become the item view's.
 * - A link to a person or a group from a row that shows them, which opts in
 *   with `data-vt-row` (a card's author line, People, a group's members,
 *   search, who reacted): the row's picture and name become the header's (a
 *   group's card with its cover: the cover and the name).
 *
 * Each history entry remembers what it was opened from (the activity's id,
 * or the row's own `data-ui` and `data-id`), so Back morphs the item or the
 * header into the same card or row, found again in the page drawn for it,
 * and Forward does it again. A card or row that isn't there exactly once is
 * left out: the move is the route's alone.
 *
 * Each entry also remembers the link followed from it, morphed or not, so
 * Back gives that link focus again (`refocus`).
 */
import { morphs, tag, type Plan } from '../app/transition';
import { focusOn } from '../frame/title';
import { itemPath } from './model';

export { arrive, drawsLater, landed, READY_MS, settled } from '../app/transition';

/** `card`: a feed's card by its activity. `entry`: a list's row or card by its item. `row`: one showing a person or a group. */
type Opened = { card: string; item: string } | { entry: string } | { row: string | null; path: string };

/** What each history entry was opened from, by its index (the router's, in each entry's state). */
const opened = new Map<number, Opened>();

const FACE = '.face, .avatar, .group-mark, .person-row-avatar, .profile-card-media';
/** The element `selector` names in the page, when it names exactly one. */
const one = (selector: string): Element | null => {
    const all = document.querySelectorAll(`main ${selector}`);
    return all.length === 1 ? all[0]! : null;
};
/** An activity as a feed draws it: its card, or its row in the list view. */
const CARD = ':is([data-ui="feed-card"], [data-ui="feed-row"])';
const card = (id: string) => one(`${CARD}[data-id="${CSS.escape(id)}"]`);
/** An item as a list draws it: a discussion's row, or a post's, photo's, album's or event's card. The feed's own rows are CARD's. */
const ENTRY = ':is(.discussion-row:not(.feed-row), .content-card)[data-id]';
const entry = (id: string) => one(`${ENTRY}[data-id="${CSS.escape(id)}"]`);
const view = (id: string) => one(`[data-ui="item-view"][data-id="${CSS.escape(id)}"]`);
const header = () => one('.page-head[data-subject]');

/** A card's or an item view's parts; `cover` is the item's picture where the page's header has it. */
function item(el: Element | null, cover?: Element | null): boolean {
    if (!el) return false;
    tag(cover ?? el.querySelector('.pictures img, .feed-row-thumb img, .content-card-media img'), 'media');
    tag(el.querySelector('.card-title, .feed-row-title, .discussion-row-title, .content-card-title, h1.item-title'), 'title');
    tag(el.querySelector('.who-line'), 'who');
    return true;
}

/** An item's own page: its view, and its name and cover in the page's header where they are there (an event's). */
function page(id: string): boolean {
    const el = view(id);
    const top = el && !el.querySelector('h1.item-title') ? header() : null;
    tag(top?.querySelector('h1'), 'title');
    return item(el, top?.querySelector('.page-cover img'));
}

/** A row's picture and the link to the person or group in it. */
function row(el: Element | null, path: string): boolean {
    if (!el) return false;
    // A card that shows a group's cover has no face to move: the cover is the header's.
    const cover = el.querySelector('.profile-card-cover');
    if (cover?.checkVisibility()) tag(cover, 'media');
    else tag(el.querySelector(FACE), 'face');
    tag([...el.querySelectorAll('a')].find((a) => a.getAttribute('aria-hidden') !== 'true' && a.pathname === path && a.textContent?.trim()), 'name');
    return true;
}

/** A header's picture and heading. */
function head(el: Element | null): boolean {
    if (!el) return false;
    tag(el.querySelector('.page-cover img'), 'media');
    tag(el.querySelector('.page-head-face'), 'face');
    tag(el.querySelector('h1'), 'name');
    return true;
}

/** How a row is found again: by its own `data-ui` and `data-id`, or by those of what holds it (a card's author line). */
function rowKey(el: Element): string | null {
    const scope = el.closest('[data-ui][data-id]');
    if (!scope) return null;
    const key = `[data-ui="${CSS.escape(scope.getAttribute('data-ui')!)}"][data-id="${CSS.escape(scope.getAttribute('data-id')!)}"]`;
    return scope === el ? key : `${key} [data-vt-row]`;
}

/** What `link` was followed from: a card it is the item's link of, or a row with a picture. */
function from(link: HTMLAnchorElement): Opened | undefined {
    const c = link.closest<HTMLElement>(CARD);
    if (c && c.dataset.kind && c.dataset.item && itemPath(c.dataset.kind, c.dataset.item) === link.pathname) return { card: c.dataset.id!, item: c.dataset.item };
    // The title's own link: the count of replies beside it leads to the same item, further down it.
    const e = link.closest<HTMLElement>(ENTRY);
    if (e && !link.hash && (e.querySelector('.discussion-row-title a, .content-card-title a') as HTMLAnchorElement | null)?.pathname === link.pathname) return { entry: e.dataset.id! };
    const r = link.closest('[data-vt-row]');
    if (r?.querySelector(FACE) && link.textContent?.trim()) return { row: rowKey(r), path: link.pathname };
    return undefined;
}

/**
 * Leaving the card or row (`out`), or coming back to it. The coming side is named only when the leaving side was
 * there to be: a history entry the app's code reused since keeps no record of what it was opened from.
 */
function plan(o: Opened, out: boolean, link?: Element): Plan {
    const source = () =>
        'card' in o ? (link?.closest(CARD) ?? card(o.card)) : 'entry' in o ? (link?.closest(ENTRY) ?? entry(o.entry)) : (link?.closest('[data-vt-row]') ?? (o.row ? one(o.row) : null));
    const side = () => ('row' in o ? row(source(), o.path) : item(source()));
    const target = () => ('row' in o ? head(header()) : page('card' in o ? o.item : o.entry));
    let named = false;
    return { old: () => void (named = out ? side() : target()), new: () => void (named && (out ? target() : side())) };
}

/** The link followed from each history entry: where it leads, and which of the page's links there it was. */
const followed = new Map<number, { href: string; nth: number }>();
/** The page's links to `href` that Tab reaches: a picture's link beside its title's is hidden from it. */
const linksTo = (href: string) => [...document.querySelectorAll<HTMLAnchorElement>('main a[href]')].filter((a) => a.href === href && a.tabIndex >= 0);

/** After Back: gives focus to the link this entry was left by, when the page still has it. */
export function refocus(): void {
    const it = followed.get((history.state as { i?: number } | null)?.i ?? 0);
    const all = it ? linksTo(it.href) : [];
    const link = all[it?.nth ?? 0] ?? all[0];
    if (link) focusOn(link);
}

morphs.plan = (motion, was, now, link) => {
    if (link instanceof HTMLAnchorElement && link.closest('main')) followed.set(was, { href: link.href, nth: linksTo(link.href).indexOf(link) });
    else if (link) followed.delete(was);
    // A new entry, by a link: what it was opened from replaces what that index had.
    if (link) {
        const o = link instanceof HTMLAnchorElement && motion !== 'section' ? from(link) : undefined;
        if (o) opened.set(now, o);
        else opened.delete(now);
        return o && plan(o, true, link);
    }
    // Through history: Back from the entry that was opened, Forward to it again.
    const o = motion === 'back' ? opened.get(was) : motion === 'forward' ? opened.get(now) : undefined;
    return o && plan(o, motion === 'forward');
};
