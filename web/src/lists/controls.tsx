/**
 * What every list block shares (docs/list-navigation.md): the order chips, as the server's `order_bar` macro
 * (crates/una-web/templates/macros.html) draws them, and the next page: read as the list's end comes into view when
 * the list is the main column's last block, else by "Show more", and kept for the history entry, so Back to the list
 * shows the same rows and the scroll lands where it was.
 */
import { createEffect, createSignal, For, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { arrival } from '../app/router';
import type { BlockProps } from '../blocks/parts';
import { onItems } from '../social/bus';

/** The orders a list of each kind can be read in, as its module's `sort`s; the first is the list's own. */
export const ORDERS: Record<string, readonly string[]> = {
    'discussions.list': ['activity', 'recent', 'top', 'popular'],
    'posts.list': ['recent', 'top', 'popular', 'updated'],
    'photos.list': ['recent', 'top', 'popular'],
    'videos.list': ['recent', 'top', 'popular'],
    'albums.list': ['recent', 'updated', 'top', 'popular'],
    'files.list': ['recent', 'updated', 'top', 'popular'],
};

/** The value of `name` in `url`'s query string, as the server template's `query_value`. */
export const queryValue = (url: string | null | undefined, name: string): string => new URLSearchParams(url?.split('?')[1] ?? '').get(name) ?? '';

/**
 * The order chips: shown when the page's address sets the list's order (`block.address`), starting from the order
 * the block was read in. On the page a chip keeps the address's other values (a category); in place, with no view
 * transition (docs/web-transitions.md, "A list's filters in the address").
 */
export function OrderBar(props: BlockProps): JSX.Element {
    const orders = () => (props.block.address?.includes('sort') ? (ORDERS[props.block.kind] ?? []) : []);
    const sort = () => queryValue(props.block.endpoint, 'sort') || orders()[0];
    const href = (value: string) => {
        // As the server draws it: the order, and the category the list shows.
        if (props.basePath === undefined) {
            const category = queryValue(props.block.endpoint, 'category');
            return `?sort=${value}${category ? `&category=${encodeURIComponent(category)}` : ''}`;
        }
        const query = new URLSearchParams(props.search ?? '');
        query.delete('cursor');
        query.set('sort', value);
        return `${props.basePath}?${query}`;
    };
    return (
        <Show when={orders().length > 0}>
            <nav
                class="list-order"
                aria-label={t('web.lists.order')}
                data-ui="list-order"
                data-vt-nav={props.basePath !== undefined ? '' : undefined}
                data-vt-indicator={props.basePath !== undefined ? 'none' : undefined}
                data-vt-skip={props.basePath !== undefined ? '' : undefined}
            >
                <For each={orders()}>
                    {(value) => (
                        <a class="button chip mini" href={href(value)} {...IN_PLACE} aria-current={sort() === value ? 'true' : undefined}>
                            {t(`web.lists.sort.${value}`)}
                        </a>
                    )}
                </For>
            </nav>
        </Show>
    );
}

/**
 * An order replaces the history entry and keeps the scroll (app/router.tsx reads the attributes), so Back leaves the
 * list rather than stepping through the orders it was read in. Spread: they aren't attributes JSX knows.
 */
const IN_PLACE = { replace: '', noscroll: '' } as object;

type Paged<T> = { items: T[]; next_cursor?: string | null };
type Kept = { items: unknown[]; next: string | null };

/** Items this tab deleted (social/bus.ts): a page held for Back, drawn as it was, still has them. */
const deleted = new Set<string>();
onItems((event) => event.type === 'deleted' && deleted.add(event.item));

/** The pages read after a list's first, by history entry and endpoint: what Back to the entry shows again. */
const kept = new Map<string, Kept>();
const entry = (): number => (history.state as { i?: number } | null)?.i ?? 0;

/**
 * A list's rows: its first page, then those "Show more" read, kept for the history entry. Rows the first page now
 * holds are left out of the kept ones, so an item published since isn't shown twice. `patch` puts a row as una-rs
 * answered it after a write (null: deleted) over them, and into the kept pages, until the list is read again.
 */
export function useMore<T extends { id: string }>(props: BlockProps) {
    const first = () => props.block.data as Paged<T>;
    const key = () => `${typeof history === 'undefined' ? 0 : entry()}|${props.block.endpoint ?? ''}`;
    const [more, setMore] = createSignal<T[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [failed, setFailed] = createSignal(false);
    const [said, setSaid] = createSignal('');
    const [changed, setChanged] = createSignal<ReadonlyMap<string, T | null>>(new Map());
    /** Looks at the list's end again: a page that left it in view asks for the next. */
    let rewatch = () => {};

    // Kept pages come back only on Back or Forward to the entry: a new visit that lands on the same entry index (Back
    // to the page before, then a link to the list again) starts from the first page.
    if (typeof history !== 'undefined' && !arrival.back) kept.delete(key());
    createEffect(
        () => props.block.data,
        () => {
            const was = typeof history === 'undefined' ? undefined : kept.get(key());
            setMore(() => (was ? (was.items as T[]) : []));
            setNext(was ? was.next : (first().next_cursor ?? null));
            // The list as read now already says what a write from it changed.
            setChanged(new Map());
        },
    );

    const items = () => {
        const head = first().items;
        const ids = new Set(head.map((x) => x.id));
        const over = changed();
        return [...head, ...more().filter((x) => !ids.has(x.id))].map((x) => (over.has(x.id) ? over.get(x.id) : x)).filter((x): x is T => !!x && !deleted.has(x.id));
    };

    const patch = (id: string, row: T | null) => {
        setChanged((was) => new Map(was).set(id, row));
        const was = typeof history === 'undefined' ? undefined : kept.get(key());
        if (was) kept.set(key(), { ...was, items: (was.items as T[]).flatMap((x) => (x.id !== id ? [x] : row ? [row] : [])) });
    };

    /** The next page. By the button, focus moves to its first row (the button has moved below); by scrolling, nothing moves. */
    const load = async (pressed: boolean) => {
        const cursor = next();
        if (!cursor || busy() || (failed() && !pressed)) return;
        setBusy(true);
        setFailed(false);
        const { morePage } = await import('./more-page');
        const page = await morePage<T>(props.block.endpoint, cursor);
        setBusy(false);
        // A page that failed stops reading by scrolling: the button says to try again.
        if (!page) return void setFailed(true);
        // Kept from what was read, not from the signals: a write isn't read back before the next flush.
        const rows = [...(kept.get(key())?.items ?? more()), ...page.items] as T[];
        const after = page.next_cursor ?? null;
        kept.set(key(), { items: rows, next: after });
        setMore(() => rows);
        setNext(after);
        setSaid(t('web.lists.loaded', { count: page.items.length }));
        const firstNew = page.items[0]?.id;
        if (pressed && firstNew)
            queueMicrotask(() =>
                requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-id="${CSS.escape(firstNew)}"]`)?.querySelector<HTMLElement>('a[href]')?.focus()),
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

    return { items, busy, More, patch };
}
