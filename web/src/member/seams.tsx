/**
 * Where the member app's writes sit (docs/web-member.md, "Where the writes
 * sit"): stage 4c's parts in the places stage 4a kept for them.
 *
 * - `PostBlock`, the layout's `timeline.post` block: the composer's closed
 *   line, drawn with the page at its final size, and the composer
 *   (compose/composer.tsx) in its place once pressed. The block is on the
 *   page only where the viewer may post (`GET /feeds/composer`): the home,
 *   their own profile, a group they may post into (the post then carries
 *   the group as its context).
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
 * The composer and the thread are chunks of their own: the composer's asked
 * for on intent (the pointer over its line, focus, a touch), the thread's
 * where one is shown; the bar is on every card, so it comes with the
 * member's page.
 */
import { createEffect, createSignal, createUniqueId, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { patient } from '../app/chunks';
import { navigate, useLocation } from '../app/router';
import { t } from '../app/i18n';
import { activeProfile, me } from '../app/session';
import { Comments } from '../blocks/comments';
import { Frame, type Block } from '../blocks/parts';
import { draftKey, readDraft } from '../compose/draft';
import { Avatar } from '../frame/frame';
import { limitedWords, reveal } from '../frame/standing';
import { ItemBar } from '../social/actions';
import { PollBox } from '../social/poll';
import * as api from '../social/api';
import { tell } from '../social/bus';
import { itemPath, type Activity, type Shown } from './model';

const composer = patient(() => import('../compose/composer'));
const Composer = lazy(() => composer().then((m) => ({ default: m.Composer })));
/** The composer's code, asked for once something says it is about to be used. */
const warm = () => void composer().catch(() => {});
const Thread = lazy(patient(() => import('../social/thread').then((m) => ({ default: m.Thread }))));
/** The thread's code, which a page with comments waits for before it is drawn (page.tsx, `prepare`). */
export const preloadThread = () => Thread.preload();

/** A draft's text, plain, for the closed line: what was being written, so pressing it is plainly to go on. */
const draftText = (html: string) => (new DOMParser().parseFromString(html, 'text/html').body.textContent ?? '').replace(/\s+/g, ' ').trim();

/**
 * The `timeline.post` block: the composer closed to one line (the acting profile's avatar and "Write a post…", or
 * the start of a draft kept for this place), drawn with the page so it never comes in later and moves what is
 * under it. Its code is asked for on intent; pressed, the composer takes the line's place, and closes back to it
 * when the post is sent or discarded. `open`: the group it goes into is a public one.
 */
export function PostBlock(props: { into: string | null; open?: boolean }): JSX.Element {
    const [open, setOpen] = createSignal(false);
    // While the account's standing limits it the line stays, saying why it is off; pressed, the frame's notice says
    // what to do (frame/standing.tsx).
    const limited = () => limitedWords('compose');
    const why = createUniqueId();
    let root: HTMLDivElement | undefined;
    const who = () => activeProfile();
    // The Create menu's Update opens the feed's box itself (`#compose`); the mark goes once it has, so choosing
    // Update again while here opens it again.
    const location = useLocation();
    createEffect(
        () => location.hash,
        (hash) => {
            if (hash !== '#compose' || props.into || limited()) return;
            warm();
            setOpen(true);
            navigate(location.pathname + location.search, { replace: true, scroll: false });
        },
    );
    const close = () => {
        setOpen(false);
        queueMicrotask(() => root?.querySelector<HTMLElement>('[data-ui="compose-open"]')?.focus());
    };
    const closed = () => {
        const m = me();
        const profile = who()?.id;
        const kept = m && profile ? readDraft(draftKey(m.account.id, profile, props.into ? `new-${props.into}` : 'new')) : null;
        const text = kept ? draftText(kept.html) : '';
        return (
            <section class="composer block" data-ui="composer" aria-label={t('web.compose.title')}>
                <div class="composer-closed">
                    <Avatar name={who()?.display_name ?? ''} src={who()?.avatar} />
                    <button
                        type="button"
                        class="button composer-open"
                        data-ui="compose-open"
                        data-draft={kept ? '' : undefined}
                        aria-disabled={limited() ? 'true' : undefined}
                        aria-describedby={limited() ? why : undefined}
                        onPointerEnter={() => !limited() && warm()}
                        onPointerDown={() => !limited() && warm()}
                        onFocus={() => !limited() && warm()}
                        onClick={() => (limited() ? reveal() : setOpen(true))}
                    >
                        {text || t('web.compose.prompt')}
                    </button>
                </div>
                <Show when={limited()}>
                    {(words) => (
                        <p class="muted small composer-limited" id={why} data-ui="compose-limited">
                            {words()}
                        </p>
                    )}
                </Show>
            </section>
        );
    };
    return (
        <div class="composer-slot" data-ui="composer-slot" data-context={props.into ?? undefined} ref={(el: HTMLDivElement) => (root = el)}>
            <Show when={open() && !limited()} fallback={closed()}>
                <Loading fallback={closed()}>
                    <Composer contextId={props.into} openGroup={props.open} onDone={close} onCancel={close} />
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
            <Composer edit={{ item: props.shown.id, html: props.shown.body_html ?? '' }} onDone={props.done} onCancel={props.done} />
        </Loading>
    );
}

/**
 * An item's actions: react, vote (a discussion, on its page), comment, repost, save, and its menu: what una-rs offers
 * the viewer on it (`actions`). The row says what the API allows this viewer; the bar shows by the same answers. The
 * menu holds the actions every kind shares (`social.*`): a kind's own (an event's going, a discussion's pin) are its
 * page's own controls, which a press in the bar's menu would leave as they were.
 */
export function ItemActions(props: { shown: Shown; activity?: Activity; where: 'card' | 'page'; onEdit?: () => void }): JSX.Element {
    const viewer = (): api.ItemViewer | null => {
        const may = props.shown.may;
        return may && { reaction: props.shown.mine.reaction, vote: props.shown.mine.vote, favorited: props.shown.mine.favorited, can_react: may.react, can_comment: may.comment, can_edit: may.edit, can_delete: may.remove };
    };
    const href = () => itemPath(props.shown.kind, props.shown.id);
    // A feed update is edited where it stands; every other kind on its edit page, the layout's form.
    const edit = (): (() => void) | undefined => {
        if (props.shown.kind === 'feed_post') return props.onEdit;
        const at = href();
        return at ? () => navigate(`${at}/edit`) : undefined;
    };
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
                        stats={{ comments: props.shown.counts.comments, reactions: props.shown.counts.reactions, reposts: props.shown.counts.reposts ?? undefined, score: props.shown.counts.score }}
                        activity={props.activity?.viewer ? { id: props.activity.id, reposted: props.activity.viewer.reposted, can_repost: props.activity.viewer.can_repost } : null}
                        votes={props.where === 'page' && props.shown.kind === 'discussion'}
                        favorites
                        own={!!props.shown.author && props.shown.author.id === activeProfile()?.id}
                        commentsHref={props.where === 'page' ? '#comments' : href() ? `${href()}#comments` : undefined}
                        onEdit={edit()}
                        actions={props.shown.actions.filter((a) => a.action.startsWith('social.'))}
                        name={props.shown.title || props.shown.author?.display_name || ''}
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
export function ItemComments(props: { block: Block; item: string; canComment?: boolean; activity?: { id: string; version: string } | null; newest?: () => Schemas['Page_Comment'] | undefined }): JSX.Element {
    return (
        <div data-ui="item-comments" data-item={props.item}>
            <Loading fallback={<Comments block={props.block} />}>
                <Frame block={props.block} renderer="comments">
                    <Thread target={props.item} first={props.block.data as Schemas['Page_Comment']} newest={props.newest} canComment={props.canComment} activity={props.activity} title={props.block.title} />
                </Frame>
            </Loading>
        </div>
    );
}
