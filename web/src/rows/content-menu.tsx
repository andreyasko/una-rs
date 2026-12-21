/**
 * A content list's rows' menu (docs/web-frame.md, "Content's row actions"): right-click, a long press or Shift+F10 on
 * a row opens it. Copy link, then what una-rs offers the viewer on the row (`actions`, the kind's row menu Studio
 * edits: `discussion_row`, `post_row`, `media_row`, `album_row`, `event_row`), Delete last and apart. A write is one
 * of the row's routes (logic.ts, `step`); after it the row is read again, so what it shows and its menu say where it
 * stands, and it crossfades into that in its place (docs/web-transitions.md, "A row's menu"), focus back on its title.
 * Edit opens the item's edit page; Delete and Report ask first, in the bar's dialogs. A row deleted leaves every list
 * (social/bus.ts) and stays gone on Back (lists/controls.tsx, `patch`).
 *
 * The lists load it once the page is idle (lists/row-menu.tsx), so a guest's first view carries none of it.
 */
import { createSignal, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { needsNetwork } from '../app/online';
import { navigate } from '../app/router';
import { send } from '../app/send';
import { swap, tag } from '../app/transition';
import { deleteItem, itemUrl } from '../social/api';
import { tell } from '../social/bus';
import { ContextArea, ContextMenu, createContextMenu, type ContextMenuHandle, type MenuEntry } from '../ui/menu';
import { performed, rowEntries } from './entries';
import { step, type RowAction } from './logic';

const Ask = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

/** What a row's menu acts on. */
export type ContentRowPayload = { id: string; href: string };

/** An item as a content list has it: what its menu needs. */
export type ContentRow = { id: string; title: string; actions?: RowAction[] };

/** The one menu a list's rows share: each row is an area that opens it (`ContentRowArea`). */
export function createRowMenu(): ContextMenuHandle<ContentRowPayload> {
    return createContextMenu<ContentRowPayload>();
}

/**
 * A row's area: right-click, a long press or Shift+F10 opens the list's menu for it. A click opens the item, so the
 * menu has what a click doesn't: copying its link, and what the viewer may do with it.
 */
export function ContentRowArea(props: { menu: ContextMenuHandle<ContentRowPayload>; id: string; href: string; render: (p: JSX.HTMLAttributes<HTMLElement>) => JSX.Element }): JSX.Element {
    return <ContextArea<ContentRowPayload> menu={props.menu} payload={{ id: props.id, href: props.href }} render={props.render} />;
}

const LinkIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
        <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" />
    </svg>
);

export type ContentRowsMenuProps<T extends ContentRow> = {
    menu: ContextMenuHandle<ContentRowPayload>;
    /** The list's rows: where a row is looked for, so an item shown twice on a page is the one in this list. */
    root: () => Element | null | undefined;
    /** A row in the list (`[data-id]` is added), and its title's link in it: where focus goes back. */
    rowSelector: string;
    linkSelector: string;
    /** The item's kind: where it is read again and deleted (social/api.ts). */
    kind: (id: string) => string;
    /** The row as the list has it now. */
    row: (id: string) => T | undefined;
    /** The row as una-rs reads it after a write. */
    onChanged: (row: T) => void;
    onRemoved: (id: string) => void;
};

/** The rows' menu (see above). */
export function ContentRowsMenu<T extends ContentRow>(props: ContentRowsMenuProps<T>): JSX.Element {
    const [asking, setAsking] = createSignal<{ kind: 'delete' | 'report'; id: string } | null>(null);
    const offered = (id: string) => performed(props.row(id)?.actions ?? [], id);
    const entries = (p: ContentRowPayload): MenuEntry[] => rowEntries([{ kind: 'action', value: 'copy', icon: LinkIcon, label: t('web.rows.copy_link') }], offered(p.id));
    const rowOf = (id: string) => props.root()?.querySelector(`${props.rowSelector}[data-id="${CSS.escape(id)}"]`) ?? null;
    /** The row's title link, or the next row's once it has gone: where focus goes after the dialog. */
    const rowLink = (id: string, next = false) => {
        const li = rowOf(id)?.closest('li');
        const at = next ? (li?.nextElementSibling ?? li?.previousElementSibling) : li;
        return at?.querySelector<HTMLElement>(props.linkSelector) ?? null;
    };
    const act = async (value: string, p: ContentRowPayload) => {
        if (value === 'copy') {
            return navigator.clipboard?.writeText(`${window.location.origin}${p.href}`).then(
                () => notify({ title: t('web.groups.copied'), kind: 'success' }),
                () => {},
            );
        }
        const why = needsNetwork();
        if (why) return notify({ title: why });
        if (value === 'social.edit') return navigate(`${p.href}/edit`);
        if (value === 'social.delete' || value === 'social.report') return setAsking({ kind: value === 'social.delete' ? 'delete' : 'report', id: p.id });
        const a = offered(p.id).find((x) => x.action === value);
        const s = a && step(a.action, a.state, p.id);
        if (!a || !s) return;
        try {
            await send(s.method, s.path, s.body);
            notify({ title: t('web.rows.done', { name: props.row(p.id)?.title ?? '' }), kind: 'success' });
            const row = await get<T>(itemUrl(props.kind(p.id), p.id));
            // The row as it now stands crossfades over the one it was (docs/web-transitions.md, "A row's menu"), and
            // is drawn anew, so focus goes back to it: the menu would return it to a row that has gone.
            const named = { old: () => tag(rowOf(p.id), 'row'), new: () => tag(rowOf(p.id), 'row') };
            await swap(() => props.onChanged(row), 'same', named).catch(() => {});
            rowLink(p.id)?.focus();
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    return (
        <>
            <ContextMenu menu={props.menu} entries={entries} onAction={act} pendingLabel={t('web.pending')} />
            <Show when={asking()}>
                {(q) => (
                    <Loading>
                        <Ask
                            kind={q().kind}
                            what="item"
                            id={q().id}
                            remove={() => deleteItem(props.kind(q().id), q().id)}
                            opener={rowLink(q().id)}
                            removedFocus={() => rowLink(q().id, true)}
                            onClosed={() => setAsking(null)}
                            onRemoved={() => {
                                // Every list and the item's page learn of it, as from the item's own Delete.
                                tell({ type: 'deleted', item: q().id });
                                props.onRemoved(q().id);
                            }}
                        />
                    </Loading>
                )}
            </Show>
        </>
    );
}
