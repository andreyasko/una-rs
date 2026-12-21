/**
 * What every list block shares (docs/list-navigation.md): the order chips, as the server's `order_bar` macro
 * (crates/una-web/templates/macros.html) draws them, and "Show more", which reads the next page in place and keeps
 * the pages read for the history entry, so Back to the list shows the same rows and the scroll lands where it was.
 */
import { createEffect, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { arrival } from '../app/router';
import type { BlockProps } from '../blocks/parts';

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

/** The pages read after a list's first, by history entry and endpoint: what Back to the entry shows again. */
const kept = new Map<string, Kept>();
const entry = (): number => (history.state as { i?: number } | null)?.i ?? 0;

/**
 * A list's rows: its first page, then those "Show more" read, kept for the history entry. Rows the first page now
 * holds are left out of the kept ones, so an item published since isn't shown twice.
 */
export function useMore<T extends { id: string }>(props: BlockProps) {
    const first = () => props.block.data as Paged<T>;
    const key = () => `${typeof history === 'undefined' ? 0 : entry()}|${props.block.endpoint ?? ''}`;
    const [more, setMore] = createSignal<T[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);

    // Kept pages come back only on Back or Forward to the entry: a new visit that lands on the same entry index (Back
    // to the page before, then a link to the list again) starts from the first page.
    if (typeof history !== 'undefined' && !arrival.back) kept.delete(key());
    createEffect(
        () => props.block.data,
        () => {
            const was = typeof history === 'undefined' ? undefined : kept.get(key());
            setMore(() => (was ? (was.items as T[]) : []));
            setNext(was ? was.next : (first().next_cursor ?? null));
        },
    );

    const items = () => {
        const head = first().items;
        const ids = new Set(head.map((x) => x.id));
        return [...head, ...more().filter((x) => !ids.has(x.id))];
    };

    const load = async () => {
        const cursor = next();
        if (!cursor || busy()) return;
        setBusy(true);
        const { morePage } = await import('./more-page');
        const page = await morePage<T>(props.block.endpoint, cursor);
        setBusy(false);
        if (!page) return;
        // Kept from what was read, not from the signals: a write isn't read back before the next flush.
        const rows = [...(kept.get(key())?.items ?? more()), ...page.items] as T[];
        const after = page.next_cursor ?? null;
        kept.set(key(), { items: rows, next: after });
        setMore(() => rows);
        setNext(after);
    };

    /** The button under the list, on a page (not in a snapshot), while there is more. */
    const More = (): JSX.Element => (
        <Show when={props.search !== undefined && next()}>
            <div class="list-more">
                <button type="button" class="button ghost small" disabled={busy()} onClick={() => void load()} data-ui="list-more">
                    {t('web.lists.more')}
                </button>
            </div>
        </Show>
    );

    return { items, busy, More };
}
