import { createEffect, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { CardGlyph } from '../cards/glyphs';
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

/** The orders a list can be read in, as the server's `discussions` sorts; `featured` is a curated list's alone. */
const SORTS = ['activity', 'recent', 'top', 'popular'] as const;

/** The value of `name` in `url`'s query string, as the server template's `query_value`. */
const queryValue = (url: string | null | undefined, name: string) => new URLSearchParams(url?.split('?')[1] ?? '').get(name) ?? '';

export function DiscussionList(props: BlockProps): JSX.Element {
    const initialData = () => props.block.data as Data;
    const isCards = () => props.block.design?.view === 'row';
    const [controls, setControls] = createSignal<ControlsMod | null>(cachedControls);
    // Pages read after the first one, and where the next starts; both start again with the block's data.
    const [more, setMore] = createSignal<Data['items']>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);

    if (typeof document !== 'undefined' && !cachedControls) {
        queueMicrotask(() => {
            void loadDiscussionControls().then((m) => setControls(() => m));
        });
    }

    createEffect(
        () => props.block.data,
        () => {
            setMore([]);
            setNext(initialData().next_cursor ?? null);
        },
    );

    const items = () => [...initialData().items, ...more()];
    // The order the block was read in (the tab's own, or the address's), which its endpoint says.
    const sort = () => queryValue(props.block.endpoint, 'sort') || 'activity';
    // On the page, an order keeps the address's other values (a category).
    const sortHref = (value: string) => {
        // As the server draws it (templates/blocks/discussion_list.html): the order, and the category the list shows.
        if (props.basePath === undefined) {
            const category = queryValue(props.block.endpoint, 'category');
            return `?sort=${value}${category ? `&category=${encodeURIComponent(category)}` : ''}`;
        }
        const query = new URLSearchParams(props.search ?? '');
        query.delete('cursor');
        query.set('sort', value);
        return `${props.basePath}?${query}`;
    };

    const loadMore = async () => {
        const cursor = next();
        const mod = controls() ?? (await loadDiscussionControls());
        if (!cursor || busy()) return;
        setBusy(true);
        const page = await mod.moreDiscussions(props.block.endpoint, cursor);
        setBusy(false);
        if (!page) return;
        setMore((items) => [...items, ...page.items]);
        setNext(page.next_cursor ?? null);
    };

    const More = () => (
        <Show when={props.search !== undefined && next()}>
            <div class="discussion-list-foot">
                <button type="button" class="button ghost small" disabled={busy()} onClick={() => void loadMore()} data-ui="discussion-more">
                    {t('web.discussions.more')}
                </button>
            </div>
        </Show>
    );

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
                        <More />
                    </Frame>
                }
            >
                <Frame block={props.block} renderer="discussion_list" surface="card">
                    <nav
                        class="discussion-sort-bar"
                        aria-label={t('web.discussions.sort.label')}
                        data-ui="discussion-sort"
                        data-vt-nav={props.basePath !== undefined ? '' : undefined}
                        data-vt-skip={props.basePath !== undefined ? '' : undefined}
                    >
                        <For each={SORTS}>
                            {(value) => (
                                <a class="button chip mini" href={sortHref(value)} aria-current={sort() === value ? 'true' : undefined}>
                                    {t(`web.discussions.sort.${value}`)}
                                </a>
                            )}
                        </For>
                    </nav>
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
                    <More />
                </Frame>
            </Show>
        </Show>
    );
}
