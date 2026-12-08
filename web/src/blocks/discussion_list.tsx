import { createEffect, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { CardGlyph } from '../cards/glyphs';
import type { DiscussionSort } from '../cards/discussion-controls';
import { CardAvatar, day, Frame, ItemHeading, itemHref, profileHref, ScoreStatic, type BlockProps } from './parts';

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
    const initialData = () => props.block.data as Data;
    const isCards = () => props.block.design?.view === 'row';
    const [controls, setControls] = createSignal<ControlsMod | null>(cachedControls);
    const [sort, setSort] = createSignal<DiscussionSort>('activity');
    const [overrideItems, setOverrideItems] = createSignal<Data['items'] | null>(null);
    const [busy, setBusy] = createSignal(false);

    if (typeof document !== 'undefined' && !cachedControls) {
        queueMicrotask(() => {
            void loadDiscussionControls().then((m) => setControls(() => m));
        });
    }

    createEffect(
        () => props.block.data,
        () => {
            setOverrideItems(null);
            setSort('activity');
        },
    );

    const items = () => overrideItems() ?? initialData().items;

    const changeSort = async (next: DiscussionSort) => {
        const mod = controls();
        if (!mod || next === sort() || busy()) return;
        setSort(next);
        setBusy(true);
        try {
            const loaded = await mod.fetchSortedDiscussions(props.block.endpoint, props.search, next);
            setOverrideItems(loaded);
        } catch {
            // Keep existing items if sort fetch fails.
        } finally {
            setBusy(false);
        }
    };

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
                    <Frame block={props.block} renderer="discussion_list" surface="canvas">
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
                                                                    <CardGlyph name="pin" size={14} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x.resolved}>
                                                                <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                                    <CardGlyph name="check" size={14} />
                                                                </span>
                                                            </Show>
                                                            <Show when={x.locked}>
                                                                <span class="disc-badge" title={t('web.discussions.locked')}>
                                                                    <CardGlyph name="lock" size={14} />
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
                                                            <CardGlyph name="msg" size={14} />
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
                    </Frame>
                }
            >
                <Frame block={props.block} renderer="discussion_list" surface="card">
                    <Show when={controls()}>
                        {(m) => {
                            const SortBar = m().DiscussionSortBar;
                            return <SortBar sort={sort()} onChange={(s) => void changeSort(s)} />;
                        }}
                    </Show>
                    <ul class="discussion-rows" aria-busy={busy() ? 'true' : undefined}>
                        <For each={items()}>
                            {(x) => {
                                const href = () => itemHref('discussion', x.id);
                                const at = () => x.last_activity_at || x.created_at;
                                return (
                                    <li>
                                        <article class="item discussion discussion-row" data-id={x.id}>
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
                                                                <CardGlyph name="pin" size={14} />
                                                            </span>
                                                        </Show>
                                                        <Show when={x.resolved}>
                                                            <span class="disc-badge resolved" title={t('web.discussions.resolved')}>
                                                                <CardGlyph name="check" size={14} />
                                                            </span>
                                                        </Show>
                                                        <Show when={x.locked}>
                                                            <span class="disc-badge" title={t('web.discussions.locked')}>
                                                                <CardGlyph name="lock" size={14} />
                                                            </span>
                                                        </Show>
                                                        <Show when={x.category}>
                                                            {(cat) => <span class="u-pill">{cat().name}</span>}
                                                        </Show>
                                                        <ItemHeading class="discussion-row-title" top={props.block.heading}>
                                                            <Show when={x.last_reply}>
                                                                <span class="disc-reply-mark" aria-hidden="true">
                                                                    <CardGlyph name="reply" size={14} />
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
                                                        <span class="content-card-stat">
                                                            <CardGlyph name="msg" size={14} />
                                                            <span class="num">{x.stats.replies}</span>
                                                        </span>
                                                    </div>
                                                </div>
                                            </div>
                                            <div class="discussion-row-aside">
                                                {ScoreFor(x)}
                                                <Show when={controls()}>
                                                    {(m) => {
                                                        const RowMenu = m().DiscussionRowMenu;
                                                        return <RowMenu id={x.id} title={x.title} href={href()} />;
                                                    }}
                                                </Show>
                                            </div>
                                        </article>
                                    </li>
                                );
                            }}
                        </For>
                    </ul>
                </Frame>
            </Show>
        </Show>
    );
}
