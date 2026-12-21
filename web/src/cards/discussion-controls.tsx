/**
 * Interactive browser upgrades for DiscussionList: the live score capsule, and the rows' context menu.
 * Lazy-loaded in browser so SSR snapshots stay pure and first-load/takeover stay thin.
 */
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { ScoreCapsule } from '../social/actions';
import { ContextArea, ContextMenu, createContextMenu, type ContextMenuHandle, type MenuEntry } from '../ui/menu';

export { ScoreCapsule };

/** What a row's menu acts on. */
export type DiscussionRowPayload = { id: string; href: string };

/** The one menu a list's rows share: each row is an area that opens it (`DiscussionRowArea`). */
export function createRowMenu(): ContextMenuHandle<DiscussionRowPayload> {
    return createContextMenu<DiscussionRowPayload>();
}

/**
 * A row's area: right-click, a long press or Shift+F10 opens the list's menu for it. A click opens the discussion, so
 * the menu has what a click doesn't: copying its link.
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

export function DiscussionRowsMenu(props: { menu: ContextMenuHandle<DiscussionRowPayload> }): JSX.Element {
    const entries = (): MenuEntry[] => [{ kind: 'action', value: 'copy', icon: LinkIcon, label: t('web.discussions.copy_link') }];
    const act = (value: string, row: DiscussionRowPayload) => {
        if (value !== 'copy') return;
        void navigator.clipboard?.writeText(`${window.location.origin}${row.href}`).then(
            () => notify({ title: t('web.groups.copied'), kind: 'success' }),
            () => {},
        );
    };
    return <ContextMenu menu={props.menu} entries={entries} onAction={act} pendingLabel={t('web.pending')} />;
}
