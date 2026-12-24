/**
 * What every list block shares (docs/list-navigation.md): the orders each kind can be read in, and the next page:
 * read as the list's end comes into view when the list is the main column's last block, else by "Show more", and kept
 * for the history entry (kept.ts), so Back to the list shows the same rows and the scroll lands where it was.
 */
import { createEffect, createMemo, createSignal, onSettled, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { arrival } from '../app/router';
import type { BlockProps } from '../blocks/parts';
import { dropPages, keepPages, keptPages, listsEra, readAt, rowsNow, type Paged } from './kept';

/** The orders a list of each kind can be read in, as its module's `sort`s; the first is the list's own. */
export const ORDERS: Record<string, readonly string[]> = {
    'discussions.list': ['activity', 'recent', 'top', 'popular'],
    'posts.list': ['recent', 'top', 'popular', 'updated'],
    'photos.list': ['recent', 'top', 'popular'],
    'videos.list': ['recent', 'top', 'popular'],
    'albums.list': ['recent', 'updated', 'top', 'popular'],
    'files.list': ['recent', 'updated', 'top', 'popular'],
};

const entry = (): number => (typeof history === 'undefined' ? 0 : ((history.state as { i?: number } | null)?.i ?? 0));
const NONE: Paged<never> = { items: [] };

/** The rows of `was` a newer first page pushed off its end: with later pages read, they would be in neither. */
function pushedOff<T extends { id: string }>(was: Paged<T>, now: Paged<T>): Paged<T> | null {
    const last = now.items.at(-1)?.id;
    const at = was.items.findIndex((x) => x.id === last);
    if (at < 0 || at === was.items.length - 1) return null;
    const rest = { items: was.items.slice(at + 1), next_cursor: was.next_cursor };
    readAt(rest, was);
    return rest;
}

/**
 * A list's rows: its first page, then those "Show more" read, kept for the history entry, each as it stands now
 * (kept.ts) and each once, so an item published since a page was read isn't shown twice. `named`, for a list whose rows
 * have no id of their own (who is going to an event), gives each one.
 */
export function useMore<T extends { id: string }>(props: BlockProps, named?: (row: T) => T) {
    const given = (page: Paged<T>): Paged<T> => (named ? { ...page, items: page.items.map(named) } : page);
    const first = createMemo(() => given((props.block.data as Paged<T> | null) ?? (NONE as Paged<T>)));
    const keyNow = () => `${entry()}|${props.block.endpoint ?? ''}`;
    /** The list shown: its entry and endpoint, and its first page as last read. */
    let key = untrack(keyNow);
    let head = untrack(first);
    // Kept pages come back only on Back or Forward to the entry: a new visit that lands on the same entry index (Back
    // to the page before, then a link to the list again) starts from the first page.
    if (!arrival.back) dropPages(key);
    const [read, setRead] = createSignal<{ endpoint: string | null | undefined; pages: Paged<T>[] }>({ endpoint: untrack(() => props.block.endpoint), pages: keptPages<T>(key) });
    const [busy, setBusy] = createSignal(false);
    const [failed, setFailed] = createSignal(false);
    const [said, setSaid] = createSignal('');
    /** Which list a page was asked for: an answer that comes after the list has changed is another list's. */
    let turn = 0;
    /** Whether a page is asked for: said at once, where the signal waits for the next flush. */
    let asking = false;
    /** Looks at the list's end again: a page that left it in view asks for the next. */
    let rewatch = () => {};

    createEffect(
        () => first(),
        (now) => {
            if (now === head) return;
            const was = head;
            const same = keyNow() === key;
            head = now;
            key = keyNow();
            // The tab stays on the page while its tabs, filters and order change: each of those is a new visit too.
            if (!same && !arrival.back) dropPages(key);
            let pages = keptPages<T>(key);
            const rest = same && pages.length ? pushedOff(was, now) : null;
            if (rest) keepPages(key, (pages = [rest, ...pages]));
            turn++;
            asking = false;
            setRead({ endpoint: props.block.endpoint, pages });
            setBusy(false);
            setFailed(false);
            setSaid('');
            rewatch();
        },
    );

    /** The pages after the first: none while the ones read are another order's or tab's. */
    const later = () => (read().endpoint === props.block.endpoint ? read().pages : []);
    const next = createMemo(() => (later().at(-1) ?? first()).next_cursor ?? null);
    const items = createMemo(() => {
        const ids = new Set<string>();
        return [first(), ...later()].flatMap((page) => rowsNow(page)).filter((x) => !ids.has(x.id) && !!ids.add(x.id));
    });
    /** How many rows the list has for its reader: none only once there are no more to read either. */
    const count = () => items().length || (next() ? 1 : 0);

    /** The next page. By the button, focus moves to its first row (the button has moved below); by scrolling, nothing moves. */
    const load = async (pressed: boolean) => {
        const cursor = next();
        if (!cursor || asking || (failed() && !pressed)) return;
        const mine = turn;
        const era = listsEra();
        const endpoint = props.block.endpoint;
        asking = true;
        setBusy(true);
        setFailed(false);
        const { morePage } = await import('./more-page');
        const answer = await morePage<T>(endpoint, cursor);
        if (mine !== turn) return;
        asking = false;
        setBusy(false);
        if (era !== listsEra()) return;
        // A page that failed stops reading by scrolling: the button says to try again.
        if (!answer) return void setFailed(true);
        const page = given(answer);
        readAt(page);
        const shown = new Set(items().map((x) => x.id));
        const pages = [...read().pages, page];
        keepPages(key, pages);
        setRead({ endpoint, pages });
        setSaid(t('web.lists.loaded', { count: page.items.length }));
        const firstNew = page.items.find((x) => !shown.has(x.id))?.id;
        if (pressed && firstNew)
            queueMicrotask(() =>
                requestAnimationFrame(() =>
                    document.querySelector<HTMLElement>(`[data-id="${CSS.escape(firstNew)}"]`)?.querySelector<HTMLElement>('a[href]:not([tabindex="-1"])')?.focus(),
                ),
            );
        else rewatch();
    };

    /** The button under the list, on a page (not in a snapshot), while there is more; the main column's last list also reads on as it is scrolled. */
    const More = (): JSX.Element => (
        <>
            <Show when={props.search !== undefined}>
                <p class="visually-hidden" role="status" aria-live="polite" data-ui="list-status">
                    {said()}
                </p>
            </Show>
            <Show when={props.search !== undefined && next()}>
                <MoreButton />
            </Show>
        </>
    );

    function MoreButton(): JSX.Element {
        let at: HTMLDivElement | undefined;
        // The next page is asked for as the list's end comes within a screen of the view; the button stays for keyboards.
        onSettled(() => {
            if (!props.block.endless || !at || typeof IntersectionObserver === 'undefined') return;
            const watch = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && void load(false), { rootMargin: '600px 0px' });
            watch.observe(at);
            rewatch = () => at && (watch.unobserve(at), watch.observe(at));
            return () => {
                watch.disconnect();
                rewatch = () => {};
            };
        });
        // While the list reads on by itself the site's footer steps aside (frame/footer.tsx): it comes at the list's end.
        return (
            <div class="list-more" ref={(el) => (at = el)} data-endless={props.block.endless ? '' : undefined}>
                {/* aria-disabled, not disabled, while loading: a disabled button drops focus. */}
                <button type="button" class="button ghost small" aria-disabled={busy() ? 'true' : undefined} onClick={() => void load(true)} data-ui="list-more">
                    {busy() ? t('web.feed.loading') : failed() ? t('web.retry') : t('web.lists.more')}
                </button>
            </div>
        );
    }

    return { items, count, next, busy, More };
}
