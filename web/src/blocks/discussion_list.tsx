import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { CardGlyph, categoryGlyph } from '../cards/glyphs';
import { CardAvatar, day, Frame, ItemHeading, itemHref, profileHref, ScoreStatic, type BlockProps } from './parts';
import { OrderBar, useMore } from '../lists/controls';
import { ListBar } from '../lists/bar';
import { ListEmpty } from '../lists/empty';

type Data = Schemas['Page_Discussion'];
type ControlsMod = typeof import('../cards/discussion-controls');

let cachedControls: ControlsMod | null = null;
let loadingControls: Promise<ControlsMod> | null = null;

/** Preloads discussion sort/vote controls so first paint never shifts when SortBar mounts. */
export function loadDiscussionControls(): Promise<ControlsMod> {
    if (cachedControls) return Promise.resolve(cachedControls);
    loadingControls ??= import('../cards/discussion-controls').then((m) => (cachedControls = m));
    return loadingControls;
}

export function DiscussionList(props: BlockProps): JSX.Element {
    const isCards = () => props.block.design?.view === 'row';
    const [controls, setControls] = createSignal<ControlsMod | null>(cachedControls);
    const { items: read, busy, More } = useMore<Data['items'][number]>(props);
    // Rows as una-rs answered them after a write from their menu (null: deleted), over the pages read.
    const [changed, setChanged] = createSignal<ReadonlyMap<string, Data['items'][number] | null>>(new Map());
    const change = (id: string, row: Data['items'][number] | null) => setChanged((was) => new Map(was).set(id, row));
    const items = () =>
        read()
            .map((x) => (changed().has(x.id) ? changed().get(x.id) : x))
            .filter((x): x is Data['items'][number] => !!x);

    if (typeof document !== 'undefined' && !cachedControls) {
        queueMicrotask(() => {
            void loadDiscussionControls().then((m) => setControls(() => m));
        });
    }

    // The rows' one context menu, once the controls have come.
    const rowMenu = createMemo(() => controls()?.createRowMenu() ?? null);

    const ScoreFor = (x: Data['items'][number]) => {
        const mod = controls();
        const itemVote = (x.viewer as { vote?: number | null } | null | undefined)?.vote ?? null;
        return (
            <Show when={mod} fallback={<ScoreStatic score={x.stats?.score ?? 0} />}>
                {(m) => {
                    const Capsule = m().ScoreCapsule;
                    return <Capsule id={x.id} score={x.stats?.score ?? 0} vote={itemVote} size="compact" />;
                }}
            </Show>
        );
    };

    return (
        <Show
            when={!props.block.compact}
            fallback={
                <Frame block={props.block} renderer="discussion_list" surface="card">
                    <ul class="sidebar-rows">
                        <For each={items()}>
                            {(x) => (
                                <li>
                                    <a class="sidebar-row" href={itemHref('discussion', x.id)}>
                                        <span class="sidebar-row-icon" aria-hidden="true">
                                            <CardGlyph name={x.resolved ? 'check' : x.pinned ? 'pin' : 'msg'} size={16} />
                                        </span>
                                        <span class="sidebar-row-body">
                                            <span class="sidebar-row-title">{x.title}</span>
                                            <Show when={x.author || (x.stats && x.stats.replies > 0)}>
                                                <span class="sidebar-row-sub">
                                                    <Show when={x.author}>{(a) => a().display_name}</Show>
                                                    <Show when={x.author && x.stats && x.stats.replies > 0}>{' · '}</Show>
                                                    <Show when={x.stats && x.stats.replies > 0}>{x.stats.replies}</Show>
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
                    <Frame block={props.block} renderer="discussion_list" surface="canvas" empty={<ListEmpty {...props} noun="discussions" />}>
                        <ul class="card-grid" data-view="row">
                            <For each={items()}>
                                {(x) => {
                                    const href = () => itemHref('discussion', x.id);
                                    return (
                                        <li>
                                            <article class="item discussion u-card content-card discussion-card" data-id={x.id}>
                                                <div class="discussion-card-top">
                                                    <Show when={x.category}>
                                                        {(cat) => <span class="u-pill">{cat().name}</span>}
                                                    </Show>
                                                    <Show when={x.pinned || x.resolved || x.locked}>
                                                        <span class="discussion-badges">
                                                            <Show when={x.pinned}>
                                                                <span class="disc-badge" title={t('web.discussions.pinned')}>
                                                                    <CardGlyph name="pin" size={16} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x.resolved}>
                                                                <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                                    <CardGlyph name="check" size={16} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x.locked}>
                                                                <span class="disc-badge" title={t('web.discussions.locked')}>
                                                                    <CardGlyph name="lock" size={16} />
                                                                </span>
                                                            </Show>
                                                        </span>
                                                    </Show>
                                                    <time class="discussion-when" datetime={x.created_at}>
                                                        {day(x.created_at)}
                                                    </time>
                                                </div>
                                                <div class="content-card-body">
                                                    <ItemHeading class="content-card-title" top={props.block.heading}>
                                                        <a href={href()}>{x.title}</a>
                                                    </ItemHeading>
                                                    <Show when={x.excerpt}>
                                                        <p class="content-card-excerpt">{x.excerpt}</p>
                                                    </Show>
                                                </div>
                                                <div class="content-card-foot">
                                                    <span class="content-card-author">
                                                        <Show when={x.author}>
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
                                                        {ScoreFor(x)}
                                                        <span class="content-card-stat">
                                                            <CardGlyph name="msg" size={16} />
                                                            <span class="num">{x.stats.replies}</span>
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
                <Frame block={props.block} renderer="discussion_list" surface="card" empty={<ListEmpty {...props} noun="discussions" />}>
                    <Show when={!props.block.hosted}>
                        <ListBar {...props} fallback={<OrderBar {...props} />} />
                    </Show>
                    <ul class="discussion-rows" aria-busy={busy() ? 'true' : undefined}>
                        <For each={items()}>
                            {(x) => {
                                const href = () => itemHref('discussion', x.id);
                                const at = () => x.last_activity_at || x.created_at;
                                const row = (area: JSX.HTMLAttributes<HTMLElement> = {}) => (
                                    <article {...area} class="item discussion discussion-row" data-id={x.id}>
                                        <div class="discussion-row-main">
                                            <Show when={x.author}>
                                                {(a) => (
                                                    <span class="discussion-row-avatar">
                                                        <CardAvatar p={a()} />
                                                    </span>
                                                )}
                                            </Show>
                                            <div class="discussion-row-body">
                                                <div class="discussion-row-top">
                                                    <Show when={x.pinned}>
                                                        <span class="disc-badge" title={t('web.discussions.pinned')}>
                                                            <CardGlyph name="pin" size={16} />
                                                        </span>
                                                    </Show>
                                                    <Show when={x.resolved}>
                                                        <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                            <CardGlyph name="check" size={16} />
                                                        </span>
                                                    </Show>
                                                    <Show when={x.locked}>
                                                        <span class="disc-badge" title={t('web.discussions.locked')}>
                                                            <CardGlyph name="lock" size={16} />
                                                        </span>
                                                    </Show>
                                                    <ItemHeading class="discussion-row-title" top={props.block.heading}>
                                                        <Show when={x.last_reply}>
                                                            <span class="disc-reply-mark" aria-hidden="true">
                                                                <CardGlyph name="reply" size={16} />
                                                            </span>
                                                        </Show>
                                                        <a href={href()}>{x.title}</a>
                                                    </ItemHeading>
                                                </div>
                                                <div class="discussion-row-meta">
                                                    <Show when={x.author}>
                                                        {(a) => (
                                                            <a class="author" href={profileHref(a())}>
                                                                {a().display_name}
                                                            </a>
                                                        )}
                                                    </Show>
                                                    <time datetime={at()}>{day(at())}</time>
                                                    <Show when={x.category}>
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
                                            {ScoreFor(x)}
                                            <a class="button ghost mini" data-ui="discussion-replies" href={`${href()}#comments`}>
                                                <CardGlyph name="msg" size={16} />
                                                <span class="visually-hidden">{t('web.discussions.replies_label')} </span>
                                                <span class="num">{x.stats.replies}</span>
                                            </a>
                                        </div>
                                    </article>
                                );
                                return (
                                    <li>
                                        {/* Right-click (a long press, Shift+F10) opens the row's menu, once the list's controls have come. */}
                                        <Show when={controls() && rowMenu()} fallback={row()}>
                                            {(menu) => {
                                                const Area = controls()!.DiscussionRowArea;
                                                return <Area menu={menu()} id={x.id} href={href()} render={row} />;
                                            }}
                                        </Show>
                                    </li>
                                );
                            }}
                        </For>
                    </ul>
                    <Show when={controls() && rowMenu()}>
                        {(menu) => {
                            const RowsMenu = controls()!.DiscussionRowsMenu;
                            return <RowsMenu menu={menu()} row={(id) => items().find((x) => x.id === id)} onChanged={(row) => change(row.id, row)} onRemoved={(id) => change(id, null)} />;
                        }}
                    </Show>
                    <More />
                </Frame>
            </Show>
        </Show>
    );
}
