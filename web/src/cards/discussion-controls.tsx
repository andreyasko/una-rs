/**
 * Interactive browser upgrades for DiscussionList: the live score capsule, and the rows' context menu.
 * Lazy-loaded in browser so SSR snapshots stay pure and first-load/takeover stay thin.
 */
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { ContentRowArea, ContentRowsMenu, createRowMenu, type ContentRowPayload } from '../rows/content-menu';
import { ScoreCapsule } from '../social/actions';
import type { ContextMenuHandle } from '../ui/menu';

export { ScoreCapsule, createRowMenu };

/** What a row's menu acts on. */
export type DiscussionRowPayload = ContentRowPayload;

/**
 * A row's area: right-click, a long press or Shift+F10 opens the list's menu for it. A click opens the discussion, so
 * the menu has what a click doesn't: copying its link, and what the viewer may do with it.
 */
export const DiscussionRowArea = ContentRowArea;

type Row = Schemas['Discussion'];

/**
 * The rows' menu: the content lists' one (rows/content-menu.tsx), on the discussions list's rows: Copy link, then
 * what una-rs offers the viewer (`discussion_row`), the row read again after a write.
 */
export function DiscussionRowsMenu(props: { menu: ContextMenuHandle<DiscussionRowPayload>; row: (id: string) => Row | undefined; onChanged: (row: Row) => void; onRemoved: (id: string) => void }): JSX.Element {
    return (
        <ContentRowsMenu<Row>
            {...props}
            root={() => document.querySelector('.discussion-rows')}
            rowSelector=".discussion-row"
            linkSelector=".discussion-row-title a"
            kind={() => 'discussion'}
        />
    );
}
