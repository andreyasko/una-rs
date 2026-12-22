import { createEffect, createSignal, For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { CardGlyph, categoryGlyph } from '../cards/glyphs';
import { CardAvatar, day, Frame, ItemHeading, itemHref, profileHref, ScoreStatic, type BlockProps } from './parts';
import { useMore } from '../lists/controls';
import { ListBar } from '../lists/bar';
import { ListEmpty } from '../lists/empty';
import { loadRowMenu, useRowMenu } from '../lists/row-menu';

type Row = Schemas['Page_Discussion']['items'][number];
type ControlsMod = typeof import('../cards/discussion-controls');

let cachedControls: ControlsMod | null = null;
let loadingControls: Promise<ControlsMod> | null = null;

/** The code a member's list draws its rows with, the live votes' and the menu's, for a page that would rather wait for it than draw them twice (member/page.tsx). */
export const loadDiscussionControls = (): Promise<unknown> => Promise.all([loadVotes(), loadRowMenu()]);

function loadVotes(): Promise<ControlsMod> {
    if (cachedControls) return Promise.resolve(cachedControls);
    loadingControls ??= import('../cards/discussion-controls').then(
        (m) => (cachedControls = m),
        (e) => {
            loadingControls = null;
            throw e;
        },
    );
    return loadingControls;
}

export function DiscussionList(props: BlockProps): JSX.Element {
    const isCards = () => props.block.design?.view === 'row';
    const [controls, setControls] = createSignal<ControlsMod | null>(cachedControls);
    const { items, count, busy, More } = useMore<Row>(props);
    let list: HTMLUListElement | undefined;
    const rows = useRowMenu<Row>({
        root: () => list,
        rowSelector: '.discussion-row',
        linkSelector: '.discussion-row-title a',
        kind: () => 'discussion',
        items,
        wanted: untrack(() => !props.block.compact && !isCards()),
    });

    // Only a viewer's votes are live: a guest's rows and a side column's ask for nothing.
    createEffect(
        () => !props.block.compact && items().some((x) => x.viewer),
        (wanted) => {
            if (wanted && !cachedControls) void loadVotes().then((m) => setControls(() => m), () => {});
        },
    );

    const Score = (p: { x: Row }): JSX.Element => (
        <Show when={p.x.viewer && controls()} fallback={<ScoreStatic score={p.x.stats?.score ?? 0} />}>
            {(m) => {
                const Capsule = m().ScoreCapsule;
                return <Capsule id={p.x.id} score={p.x.stats?.score ?? 0} vote={p.x.viewer?.vote ?? null} canReact={p.x.viewer?.can_react} />;
            }}
        </Show>
    );

    return (
        <Show
            when={!props.block.compact}
            fallback={
                <Frame block={props.block} renderer="discussion_list" surface="card" count={count()} empty={<ListEmpty {...props} />}>
                    <ul class="sidebar-rows">
                        <For each={items()} keyed={(x) => x.id}>
                            {(x) => (
                                <li>
                                    <a class="sidebar-row" href={itemHref('discussion', x().id)}>
                                        <span class="sidebar-row-icon" aria-hidden="true">
                                            <CardGlyph name={x().resolved ? 'check' : x().pinned ? 'pin' : 'msg'} size={16} />
                                        </span>
                                        <span class="sidebar-row-body">
                                            <span class="sidebar-row-title">{x().title}</span>
                                            <Show when={x().author || (x().stats && x().stats.replies > 0)}>
                                                <span class="sidebar-row-sub">
                                                    <Show when={x().author}>{(a) => a().display_name}</Show>
                                                    <Show when={x().author && x().stats && x().stats.replies > 0}>{' · '}</Show>
                                                    <Show when={x().stats && x().stats.replies > 0}>{x().stats.replies}</Show>
                                                </span>
                                            </Show>
                                        </span>
                                    </a>
                                </li>
                            )}
                        </For>
                    </ul>
                </Frame>
            }
        >
            <Show
                when={!isCards()}
                fallback={
                    <Frame block={props.block} renderer="discussion_list" surface="canvas" count={count()} empty={<ListEmpty {...props} />}>
                        <ul class="card-grid" data-view="row">
                            <For each={items()} keyed={(x) => x.id}>
                                {(x) => {
                                    const href = () => itemHref('discussion', x().id);
                                    return (
                                        <li>
                                            <article class="item discussion u-card content-card discussion-card" data-id={x().id} data-kind="discussion">
                                                <div class="discussion-card-top">
                                                    <Show when={x().category}>
                                                        {(cat) => <span class="u-pill">{cat().name}</span>}
                                                    </Show>
                                                    <Show when={x().pinned || x().resolved || x().locked}>
                                                        <span class="discussion-badges">
                                                            <Show when={x().pinned}>
                                                                <span class="disc-badge" title={t('web.discussions.pinned')}>
                                                                    <CardGlyph name="pin" size={16} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x().resolved}>
                                                                <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                                    <CardGlyph name="check" size={16} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x().locked}>
                                                                <span class="disc-badge" title={t('web.discussions.locked')}>
                                                                    <CardGlyph name="lock" size={16} />
                                                                </span>
                                                            </Show>
                                                        </span>
                                                    </Show>
                                                    <time class="discussion-when" datetime={x().created_at}>
                                                        {day(x().created_at)}
                                                    </time>
                                                </div>
                                                <div class="content-card-body">
                                                    <ItemHeading class="content-card-title" top={props.block.heading}>
                                                        <a href={href()}>{x().title}</a>
                                                    </ItemHeading>
                                                    <Show when={x().excerpt}>
                                                        <p class="content-card-excerpt">{x().excerpt}</p>
                                                    </Show>
                                                </div>
                                                <div class="content-card-foot">
                                                    <span class="content-card-author">
                                                        <Show when={x().author}>
                                                            {(a) => (
                                                                <>
                                                                    <CardAvatar p={a()} />
                                                                    <a class="author" href={profileHref(a())}>
                                                                        {a().display_name}
                                                                    </a>
                                                                </>
                                                            )}
                                                        </Show>
                                                    </span>
                                                    <span class="discussion-foot-actions">
                                                        <Score x={x()} />
                                                        <span class="content-card-stat">
                                                            <CardGlyph name="msg" size={16} />
                                                            <span class="num">{x().stats.replies}</span>
                                                        </span>
                                                    </span>
                                                </div>
                                            </article>
                                        </li>
                                    );
                                }}
                            </For>
                        </ul>
                        <More />
                    </Frame>
                }
            >
                <Frame block={props.block} renderer="discussion_list" surface="card" count={count()} empty={<ListEmpty {...props} />}>
                    <ListBar {...props} />
                    <ul class="discussion-rows" aria-busy={busy() ? 'true' : undefined} ref={(el: HTMLUListElement) => (list = el)}>
                        <For each={items()} keyed={(x) => x.id}>
                            {(x) => {
                                const href = () => itemHref('discussion', x().id);
                                const at = () => x().last_activity_at || x().created_at;
                                const row = (area: JSX.HTMLAttributes<HTMLElement>) => (
                                    <article {...area} class="item discussion discussion-row" data-id={x().id}>
                                        <div class="discussion-row-main">
                                            <Show when={x().author}>
                                                {(a) => (
                                                    <span class="discussion-row-avatar">
                                                        <CardAvatar p={a()} />
                                                    </span>
                                                )}
                                            </Show>
                                            <div class="discussion-row-body">
                                                <div class="discussion-row-top">
                                                    <Show when={x().pinned}>
                                                        <span class="disc-badge" title={t('web.discussions.pinned')}>
                                                            <CardGlyph name="pin" size={16} />
                                                        </span>
                                                    </Show>
                                                    <Show when={x().resolved}>
                                                        <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                            <CardGlyph name="check" size={16} />
                                                        </span>
                                                    </Show>
                                                    <Show when={x().locked}>
                                                        <span class="disc-badge" title={t('web.discussions.locked')}>
                                                            <CardGlyph name="lock" size={16} />
                                                        </span>
                                                    </Show>
                                                    <ItemHeading class="discussion-row-title" top={props.block.heading}>
                                                        <Show when={x().last_reply}>
                                                            <span class="disc-reply-mark" aria-hidden="true">
                                                                <CardGlyph name="reply" size={16} />
                                                            </span>
                                                        </Show>
                                                        <a href={href()}>{x().title}</a>
                                                    </ItemHeading>
                                                </div>
                                                <div class="discussion-row-meta">
                                                    <Show when={x().author}>
                                                        {(a) => (
                                                            <a class="author" href={profileHref(a())}>
                                                                {a().display_name}
                                                            </a>
                                                        )}
                                                    </Show>
                                                    <time datetime={at()}>{day(at())}</time>
                                                    <Show when={x().category}>
                                                        {(cat) => (
                                                            <span class="discussion-row-category">
                                                                <CardGlyph name={categoryGlyph(cat().icon)} size={16} />
                                                                {cat().name}
                                                            </span>
                                                        )}
                                                    </Show>
                                                </div>
                                            </div>
                                        </div>
                                        <div class="discussion-row-aside">
                                            <Score x={x()} />
                                            <a class="button bordered mini pill" data-ui="discussion-replies" href={`${href()}#comments`}>
                                                <CardGlyph name="msg" size={16} />
                                                <span class="visually-hidden">{t('web.discussions.replies_label')} </span>
                                                <span class="num">{x().stats.replies}</span>
                                            </a>
                                        </div>
                                    </article>
                                );
                                return (
                                    <li>
                                        <rows.Row id={x().id} href={href()} render={row} />
                                    </li>
                                );
                            }}
                        </For>
                    </ul>
                    <rows.Menu />
                    <More />
                </Frame>
            </Show>
        </Show>
    );
}
