/**
 * A content list's rows' menu, for the lists of posts, photos, videos, files, albums, an album's items and events
 * (rows/content-menu.tsx): its code comes once the page is idle, as the discussions list's controls do, so a guest's
 * first view carries none of it. Until then a row is itself; then it is an area a right-click, a long press or
 * Shift+F10 opens the menu on. A write's row is put over the list's (`useMore`'s `patch`), so it survives Back.
 */
import { createMemo, createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { ContentRow, ContentRowsMenuProps } from '../rows/content-menu';

type Mod = typeof import('../rows/content-menu');

let cached: Mod | null = null;
let loading: Promise<Mod> | null = null;

const load = (): Promise<Mod> => {
    if (cached) return Promise.resolve(cached);
    loading ??= import('../rows/content-menu').then((m) => (cached = m));
    return loading;
};

/** Where a list's rows are and what of each the menu needs. */
export type RowMenuOptions<T extends ContentRow> = {
    /** The list's element: where its rows are looked for. */
    root: () => Element | null | undefined;
    /** A row in the list (`[data-id]` is added), and its title's link in it. */
    rowSelector: string;
    linkSelector: string;
    /** The item's kind (a media list mixes them). */
    kind: (row: T) => string;
    /** The row as the list has it now. */
    row: (id: string) => T | undefined;
    /** A write's row (null: deleted) over the list's. */
    patch: (id: string, row: T | null) => void;
};

export function useRowMenu<T extends ContentRow>(o: RowMenuOptions<T>) {
    const [mod, setMod] = createSignal<Mod | null>(cached);
    if (typeof document !== 'undefined' && !cached) queueMicrotask(() => void load().then((m) => setMod(() => m)));
    // The rows' one context menu, once its code has come.
    const menu = createMemo(() => mod()?.createRowMenu() ?? null);

    /** A row: drawn by `render`, with what opens the menu on it once the menu has come. */
    const Row = (p: { id: string; href: string; render: (area: JSX.HTMLAttributes<HTMLElement>) => JSX.Element }): JSX.Element => (
        <Show when={mod() && menu()} fallback={p.render({})}>
            {(m) => {
                const Area = mod()!.ContentRowArea;
                return <Area menu={m()} id={p.id} href={p.href} render={p.render} />;
            }}
        </Show>
    );

    /** The menu itself, once, after the list. */
    const Menu = (): JSX.Element => (
        <Show when={mod() && menu()}>
            {(m) => {
                const RowsMenu = mod()!.ContentRowsMenu as (p: ContentRowsMenuProps<T>) => JSX.Element;
                return (
                    <RowsMenu
                        menu={m()}
                        root={o.root}
                        rowSelector={o.rowSelector}
                        linkSelector={o.linkSelector}
                        kind={(id) => {
                            const x = o.row(id);
                            return x ? o.kind(x) : '';
                        }}
                        row={o.row}
                        onChanged={(row) => o.patch(row.id, row)}
                        onRemoved={(id) => o.patch(id, null)}
                    />
                );
            }}
        </Show>
    );

    return { Row, Menu };
}
