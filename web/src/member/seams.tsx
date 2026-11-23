/**
 * Where the member app's writes sit (docs/web-member.md, "Where the writes
 * sit"): stage 4c's parts in the places stage 4a kept for them.
 *
 * - `ComposerSlot`, above the main column's feed: the composer
 *   (compose/composer.tsx) where a post written would show, which is the
 *   home feed, the viewer's own timeline, and the timeline of a group they
 *   may post into (the post then carries the group as its context).
 * - `ItemActions`, an item's last row on its card and on its page: the bar
 *   (social/actions.tsx) of what the API said this viewer may do, which the
 *   row also says in its `data-can-…` attributes. Edit (a feed post's text)
 *   opens the composer in the item's own place (`ItemEdit`, `editing`).
 * - `ItemPoll`, where an item's poll is: the poll to vote in
 *   (social/poll.tsx), with Remove for the item's author.
 * - `ItemComments`, under an item on its page: the thread
 *   (social/thread.tsx), started from the page's first comments, holding the
 *   item's activity when there is one so new comments arrive by the stream.
 *
 * What a write changes reaches the lists through social/bus.ts, which
 * member/store.ts hears: a post written goes on top of every open feed it
 * belongs in, an edit replaces the card, a deleted item leaves every list
 * and its page says it is gone. Everything else comes back by the change
 * stream.
 *
 * The composer and the thread are chunks of their own, asked for where one
 * is shown; the bar is on every card, so it comes with the member's page.
 */
import { createSignal, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { patient } from '../app/chunks';
import { activeProfile } from '../app/session';
import { Comments } from '../blocks/comments';
import { Frame, type Block } from '../blocks/parts';
import { ItemBar } from '../social/actions';
import { PollBox } from '../social/poll';
import * as api from '../social/api';
import { tell } from '../social/bus';
import { itemPath, postsInto, type Activity, type FeedSource, type Posting, type Shown } from './model';

const Composer = lazy(patient(() => import('../compose/composer').then((m) => ({ default: m.Composer }))));
const Thread = lazy(patient(() => import('../social/thread').then((m) => ({ default: m.Thread }))));

/** The composer's place above a feed; empty and hidden above one that takes no posts. */
export function ComposerSlot(props: { source: FeedSource; group?: Posting | null }): JSX.Element {
    const into = () => postsInto(props.source, activeProfile()?.id, props.group);
    return (
        <div class="composer-slot" data-ui="composer-slot" data-feed={props.source.kind} data-context={into() ?? undefined} hidden={into() === undefined}>
            <Show when={into() !== undefined}>
                <Loading>
                    <Composer contextId={into()} />
                </Loading>
            </Show>
        </div>
    );
}

/** Whether an item's text is being edited in its place, and how that starts and ends: ended, focus goes back to the item's menu. */
export function editing(root: () => HTMLElement | undefined): { on: () => boolean; start: () => void; stop: () => void } {
    const [on, setOn] = createSignal(false);
    return {
        on,
        start: () => setOn(true),
        stop: () => {
            setOn(false);
            queueMicrotask(() => root()?.querySelector<HTMLElement>('[data-ui="menu-trigger"]')?.focus());
        },
    };
}

/** An item's text as its composer, in the item's own place: saved, the card is what the API answered (bus.ts tells the store). */
export function ItemEdit(props: { shown: Shown; done: () => void }): JSX.Element {
    return (
        <Loading>
            <Composer edit={{ item: props.shown.id, html: props.shown.body_html ?? '' }} open onDone={props.done} onCancel={props.done} />
        </Loading>
    );
}

/**
 * An item's actions: react, vote (a discussion, on its page), comment, repost, save, and its menu (edit, delete,
 * report). The row says what the API allows this viewer; the bar shows by the same answers.
 */
export function ItemActions(props: { shown: Shown; activity?: Activity; where: 'card' | 'page'; onEdit?: () => void }): JSX.Element {
    const viewer = (): api.ItemViewer | null => {
        const may = props.shown.may;
        return may && { reaction: props.shown.mine.reaction, favorited: props.shown.mine.favorited, can_react: may.react, can_comment: may.comment, can_edit: may.edit, can_delete: may.remove };
    };
    const href = () => itemPath(props.shown.kind, props.shown.id);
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
        >
            <Show when={viewer()}>
                {(v) => (
                    <ItemBar
                        id={props.shown.id}
                        what="item"
                        viewer={v()}
                        stats={{ comments: props.shown.counts.comments, reactions: props.shown.counts.reactions, reposts: props.shown.counts.reposts ?? undefined }}
                        activity={props.activity?.viewer ? { id: props.activity.id, reposted: props.activity.viewer.reposted, can_repost: props.activity.viewer.can_repost } : null}
                        votes={props.where === 'page' && props.shown.kind === 'discussion'}
                        favorites
                        own={!!props.shown.author && props.shown.author.id === activeProfile()?.id}
                        commentsHref={props.where === 'page' ? '#comments' : href() ? `${href()}#comments` : undefined}
                        onEdit={props.onEdit && props.shown.kind === 'feed_post' ? props.onEdit : undefined}
                        remove={api.deletable(props.shown.kind) ? () => api.deleteItem(props.shown.kind, props.shown.id) : undefined}
                        onRemoved={() => tell({ type: 'deleted', item: props.shown.id })}
                    />
                )}
            </Show>
        </div>
    );
}

/** An item's poll: to vote in while the viewer may, then its results; its author may remove it. */
export function ItemPoll(props: { shown: Shown }): JSX.Element {
    const own = () => !!props.shown.author && props.shown.author.id === activeProfile()?.id;
    return <Show when={props.shown.poll}>{(poll) => <PollBox poll={poll()} own={own()} />}</Show>;
}

/**
 * The comments under an item on its page: the thread a member writes in, started from the comments the page's
 * `social.comments` block answered, which are shown as guests see them until the thread's code has come.
 */
export function ItemComments(props: { block: Block; item: string; canComment?: boolean; activity?: { id: string; version: string } | null }): JSX.Element {
    return (
        <div data-ui="item-comments" data-item={props.item}>
            <Loading fallback={<Comments block={props.block} />}>
                <Frame block={props.block} renderer="comments">
                    <Thread target={props.item} first={props.block.data as Schemas['Page_Comment']} canComment={props.canComment} activity={props.activity} title={props.block.title} />
                </Frame>
            </Loading>
        </div>
    );
}
