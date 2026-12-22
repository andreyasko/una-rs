/**
 * A content list's rows' menu, for the lists of discussions, posts, photos, videos, files, albums, an album's items
 * and events (rows/content-menu.tsx). Its code is a chunk of its own: a member's page asks for it before the list is
 * drawn (`loadRowMenu`, member/page.tsx), and elsewhere it comes once the page is idle, so a guest's first view
 * carries none of it. Until then a row is itself; then it is an area a right-click, a long press or Shift+F10 opens
 * the menu on. A list in a side column has no menu and asks for nothing.
 */
import { createMemo, createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { ContentRow, ContentRowsMenuProps } from '../rows/content-menu';
import { changeRow } from './kept';

type Mod = typeof import('../rows/content-menu');

let cached: Mod | null = null;
let loading: Promise<Mod> | null = null;

/** The menu's code, for a page that would rather wait for it than draw its rows twice. */
export function loadRowMenu(): Promise<Mod> {
    if (cached) return Promise.resolve(cached);
    loading ??= import('../rows/content-menu').then(
        (m) => (cached = m),
        (e) => {
            loading = null;
            throw e;
        },
    );
    return loading;
}

/** Where a list's rows are and what of each the menu needs. */
export type RowMenuOptions<T extends ContentRow> = {
    /** The list's element: where its rows are looked for. */
    root: () => Element | null | undefined;
    /** A row in the list (`[data-id]` is added), and its title's link in it. */
    rowSelector: string;
    linkSelector: string;
    /** The item's kind (a media list mixes them). */
    kind: (row: T) => string;
    /** The list's rows as it has them now. */
    items: () => T[];
    /** Whether the rows have a menu at all: read once, as the list is made. */
    wanted: boolean;
};

export function useRowMenu<T extends ContentRow>(o: RowMenuOptions<T>) {
    const [mod, setMod] = createSignal<Mod | null>(o.wanted ? cached : null);
    onSettled(() => {
        if (!o.wanted || cached) return;
        const load = () => void loadRowMenu().then((m) => setMod(() => m), () => {});
        if (typeof requestIdleCallback === 'function') requestIdleCallback(load, { timeout: 3000 });
        else setTimeout(load, 500);
    });
    // The rows' one context menu, once its code has come.
    const menu = createMemo(() => mod()?.createRowMenu() ?? null);
    const row = (id: string) => o.items().find((x) => x.id === id);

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
                            const x = row(id);
                            return x ? o.kind(x) : '';
                        }}
                        row={row}
                        onChanged={changeRow}
                    />
                );
            }}
        </Show>
    );

    return { Row, Menu };
}
