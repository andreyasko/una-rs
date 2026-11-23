/**
 * Where the member app's writes go (docs/web-member.md, "Seams"). Stage 4a
 * reads; the composer, comments and reactions are 4c's, which fills these
 * components and nothing else of this folder's has to change:
 *
 * - `ComposerSlot`, above a feed the viewer may post to;
 * - `ItemActions`, an item's action row, on its card and on its page: it
 *   gets the item with what the API said the viewer may do
 *   (`shown.may`, from `can_edit`, `can_delete`, `can_comment`,
 *   `can_react`) and the activity when a feed holds one (for reposts);
 * - `ItemComments`, under an item on its page: today the comments the
 *   page's `social.comments` block answered, read-only.
 *
 * What a write changes reaches the lists through member/store.ts:
 * `arrived(activity, true)` puts the viewer's own new activity at the top
 * of the feeds it belongs in, `keep(activity)` replaces one that changed,
 * `removed(id)` takes a deleted one out; everything else comes back by the
 * change stream.
 */
import type { JSX } from '@solidjs/web';
import { Comments } from '../blocks/comments';
import type { Block } from '../blocks/parts';
import type { Activity, FeedSource, Shown } from './model';

/** The composer's place above a feed. Nothing yet. */
export function ComposerSlot(props: { source: FeedSource }): JSX.Element {
    return <div class="composer-slot" data-ui="composer-slot" data-feed={props.source.kind} hidden />;
}

/**
 * An item's actions: react, comment, repost, save, and its menu (edit, delete, report). Nothing yet but the row
 * itself, which says what the API allows this viewer, so 4c's controls show by the same answers.
 */
export function ItemActions(props: { shown: Shown; activity?: Activity; where: 'card' | 'page' }): JSX.Element {
    return (
        <div
            class="item-actions"
            data-ui="item-actions"
            data-where={props.where}
            data-can-edit={props.shown.may?.edit ? '' : undefined}
            data-can-delete={props.shown.may?.remove ? '' : undefined}
            data-can-comment={props.shown.may?.comment ? '' : undefined}
            data-can-react={props.shown.may?.react ? '' : undefined}
            data-can-repost={props.activity?.viewer?.can_repost ? '' : undefined}
            hidden
        />
    );
}

/** The comments under an item on its page: the page's `social.comments` block, as it answered. */
export function ItemComments(props: { block: Block; item: string }): JSX.Element {
    return (
        <div data-ui="item-comments" data-item={props.item}>
            <Comments block={props.block} />
        </div>
    );
}
