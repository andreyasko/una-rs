/**
 * What a member's navigation morphs (docs/web-transitions.md, "Card to
 * item" and "Person to profile"), given to the transition helper
 * (app/transition.ts) as `morphs.plan`. Names go only on the one card or row
 * a link was followed from, and on the item view or the header it leads
 * to, while the transition runs.
 *
 * - A feed card's link to its item: the card's first picture, its title and
 *   its author line become the item view's.
 * - A link to a person or a group from a row that shows them, which opts in
 *   with `data-vt-row` (a card's author line, People, a group's members,
 *   search, who reacted): the row's picture and name become the header's.
 *
 * Each history entry remembers what it was opened from (the activity's id,
 * or the row's own `data-ui` and `data-id`), so Back morphs the item or the
 * header into the same card or row, found again in the page drawn for it,
 * and Forward does it again. A card or row that isn't there exactly once is
 * left out: the move is the route's alone.
 */
import { morphs, tag, type Plan } from '../app/transition';
import { itemPath } from './model';

export { arrive, drawsLater, settled } from '../app/transition';

type Opened = { card: string; item: string } | { row: string | null; path: string };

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
const view = (id: string) => one(`[data-ui="item-view"][data-id="${CSS.escape(id)}"]`);
const header = () => one(':is([data-ui="profile-header"], [data-ui="group-header"])');

/** A card's or an item view's parts. */
function item(el: Element | null): boolean {
    if (!el) return false;
    tag(el.querySelector('.pictures img, .feed-row-thumb img'), 'media');
    tag(el.querySelector('.card-title, .feed-row-title, h1.item-title'), 'title');
    tag(el.querySelector('.who-line'), 'who');
    return true;
}

/** A row's picture and the link to the person or group in it. */
function row(el: Element | null, path: string): boolean {
    if (!el) return false;
    tag(el.querySelector(FACE), 'face');
    tag([...el.querySelectorAll('a')].find((a) => a.getAttribute('aria-hidden') !== 'true' && a.pathname === path && a.textContent?.trim()), 'name');
    return true;
}

/** A header's picture and heading. */
function head(el: Element | null): boolean {
    if (!el) return false;
    tag(el.querySelector('.profile-face, .group-mark'), 'face');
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
    const r = link.closest('[data-vt-row]');
    if (r?.querySelector(FACE) && link.textContent?.trim()) return { row: rowKey(r), path: link.pathname };
    return undefined;
}

/**
 * Leaving the card or row (`out`), or coming back to it. The coming side is named only when the leaving side was
 * there to be: a history entry the app's code reused since keeps no record of what it was opened from.
 */
function plan(o: Opened, out: boolean, link?: Element): Plan {
    const source = () => ('card' in o ? (link?.closest(CARD) ?? card(o.card)) : (link?.closest('[data-vt-row]') ?? (o.row ? one(o.row) : null)));
    const side = () => ('card' in o ? item(source()) : row(source(), o.path));
    const target = () => ('card' in o ? item(view(o.item)) : head(header()));
    let named = false;
    return { old: () => void (named = out ? side() : target()), new: () => void (named && (out ? target() : side())) };
}

morphs.plan = (motion, was, now, link) => {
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
