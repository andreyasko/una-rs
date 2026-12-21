/**
 * Interactive browser upgrades for DiscussionList: the live score capsule, and the rows' context menu.
 * Lazy-loaded in browser so SSR snapshots stay pure and first-load/takeover stay thin.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { needsNetwork } from '../app/online';
import { navigate } from '../app/router';
import { send } from '../app/send';
import { swap, tag } from '../app/transition';
import { LOCAL, step, type RowAction } from '../rows/logic';
import { ScoreCapsule } from '../social/actions';
import { deleteItem } from '../social/api';
import { tell } from '../social/bus';
import { ContextArea, ContextMenu, createContextMenu, type ContextMenuHandle, type MenuEntry } from '../ui/menu';
import { CardGlyph } from './glyphs';

const Ask = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));

export { ScoreCapsule };

/** What a row's menu acts on. */
export type DiscussionRowPayload = { id: string; href: string };

/** The one menu a list's rows share: each row is an area that opens it (`DiscussionRowArea`). */
export function createRowMenu(): ContextMenuHandle<DiscussionRowPayload> {
    return createContextMenu<DiscussionRowPayload>();
}

/**
 * A row's area: right-click, a long press or Shift+F10 opens the list's menu for it. A click opens the discussion, so
 * the menu has what a click doesn't: copying its link, and what the viewer may do with it.
 */
export function DiscussionRowArea(props: { menu: ContextMenuHandle<DiscussionRowPayload>; id: string; href: string; render: (p: JSX.HTMLAttributes<HTMLElement>) => JSX.Element }): JSX.Element {
    return <ContextArea<DiscussionRowPayload> menu={props.menu} payload={{ id: props.id, href: props.href }} render={props.render} />;
}

const LinkIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
        <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" />
    </svg>
);

type Row = Schemas['Discussion'];

/** Lucide's icons for the actions a row's menu offers, by the names una-rs sends (`RowAction.icon`). */
const ICONS: Record<string, string[]> = {
    bell: ['M10.268 21a2 2 0 0 0 3.464 0', 'M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326'],
    'check-check': ['M18 6 7 17l-5-5', 'm22 10-7.5 7.5L13 16'],
    pencil: ['M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z', 'm15 5 4 4'],
    'circle-check': ['M12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20', 'm9 12 2 2 4-4'],
    flag: ['M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.333 2q2 0 3.067-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.528'],
    'trash-2': ['M3 6h18', 'M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6', 'M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2', 'M10 11v6', 'M14 11v6'],
};

const icon = (name: string): (() => JSX.Element) | undefined => {
    if (name === 'star' || name === 'pin' || name === 'lock') return () => <CardGlyph name={name} size={16} />;
    const paths = ICONS[name];
    if (!paths) return undefined;
    return () => (
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <For each={paths}>{(d) => <path d={d} />}</For>
        </svg>
    );
};

/**
 * The rows' menu: Copy link, then what una-rs offers the viewer on the row (`actions`, the `discussion_row` menu
 * Studio edits), delete last and apart. A write is one of the row's routes (rows/logic.ts); after it the row is read
 * again, so its badges and its menu say where it stands. Edit opens the edit page; delete and report ask first.
 */
export function DiscussionRowsMenu(props: {
    menu: ContextMenuHandle<DiscussionRowPayload>;
    /** The row as the list has it now. */
    row: (id: string) => Row | undefined;
    /** The row as una-rs reads it after a write. */
    onChanged: (row: Row) => void;
    onRemoved: (id: string) => void;
}): JSX.Element {
    const [asking, setAsking] = createSignal<{ kind: 'delete' | 'report'; id: string } | null>(null);
    const offered = (id: string) => (props.row(id)?.actions ?? []).filter((a) => LOCAL.includes(a.action) || step(a.action, a.state, id) !== null);
    const entry = (a: RowAction): MenuEntry => ({ kind: 'action', value: a.action, label: t(a.label_key), icon: icon(a.icon), destructive: a.action === 'social.delete' });
    const entries = (p: DiscussionRowPayload): MenuEntry[] => {
        const actions = offered(p.id);
        const rest = actions.filter((a) => a.action !== 'social.delete');
        const remove = actions.find((a) => a.action === 'social.delete');
        return [
            { kind: 'action', value: 'copy', icon: LinkIcon, label: t('web.discussions.copy_link') },
            ...(rest.length ? [{ kind: 'separator' } as const, ...rest.map(entry)] : []),
            ...(remove ? [{ kind: 'separator' } as const, entry(remove)] : []),
        ];
    };
    const rowOf = (id: string) => document.querySelector(`.discussion-rows .discussion-row[data-id="${CSS.escape(id)}"]`);
    /** The row's title link, or the next row's once it has gone: where focus goes after the dialog. */
    const rowLink = (id: string, next = false) => {
        const li = rowOf(id)?.closest('li');
        const at = next ? (li?.nextElementSibling ?? li?.previousElementSibling) : li;
        return at?.querySelector<HTMLElement>('.discussion-row-title a') ?? null;
    };
    const act = async (value: string, p: DiscussionRowPayload) => {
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
            const row = await get<Row>(`/discussions/${encodeURIComponent(p.id)}`);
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
                            remove={() => deleteItem('discussion', q().id)}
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
