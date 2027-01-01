/**
 * Every group's threads (docs/web-member-threads.md, "Every group's
 * threads"): the threads of all the viewer's groups in one list, the last
 * answered first, with an unread mark on those that have something new for
 * them, and the open one beside it (thread.tsx). `/threads` is the list and
 * `/threads/{id}` the list with that message's thread open, or `/threads/new`
 * with one being started (new.tsx); its filters are in the address of each,
 * so opening a thread leaves the list as it was.
 *
 * On wide screens nothing is opened by itself: opening a thread reads it.
 */
import { createEffect, createMemo, createSignal, flush, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { swap } from '../app/transition';
import { t } from '../app/i18n';
import { badges } from '../app/live';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { denied } from '../app/session';
import { navigate, useLocation } from '../app/router';
import { createTop } from '../frame/fill';
import { Icon } from '../frame/icon';
import { useTitle } from '../frame/title';
import { ListSearch } from '../lists/search';
import { SearchIcon, ViewTools, type Facet, type Shown, type ViewsBlock } from '../lists/views';
import { shortTime } from '../messages/parts';
import { Wait } from '../ui/wait';
import { createAll } from './all-store';
import * as api from './api';
import { ColumnHead } from './head';
import { LIST_VIEWS, listView, setListView } from './list-view';
import { allPath, FILTERS, queryOf, sameQuery, type Channel, type Query, type Summary } from './model';
import { NewThread, type Groups } from './new';
import { threadPath, type Screen } from './routes';
import { createThreads } from './store';
import { ThreadPane } from './thread';
import { ListEdge } from './widths';

/** The screens that have the list. */
export type Listed = Extract<Screen, { kind: 'all' | 'new' | 'message' }>;

export function AllThreads(props: { profile: string; screen: Listed; me: Me }): JSX.Element {
    const message = () => (props.screen.kind === 'message' ? props.screen.message : null);
    const location = useLocation();
    const query = createMemo(() => queryOf(location.search), { equals: sameQuery });
    const threads = createThreads('');
    const all = createAll(props.profile);
    onCleanup(all.close);
    createEffect(query, (q) => all.choose(q));

    /** The thread whose message is open, however deep the message is in it. */
    const open = () => {
        const m = message();
        return m === null ? null : (threads.message(m)?.root_id ?? m);
    };
    const row = (thread: string | null): Summary | undefined => {
        const s = all.list()?.state();
        return s?.kind === 'ready' ? s.items.find((x) => x.id === thread) : undefined;
    };
    useTitle(() => {
        if (props.screen.kind === 'new') return t('web.threads.new');
        const name = row(open())?.channel.name;
        return name ? t('web.threads.thread_in', { name }) : t('web.threads.title');
    });
    const place = (c: Channel) => {
        const group = row(open())?.group.display_name;
        return (
            <a href={threadPath(c.context_id, c.id, open() ?? '')} data-ui="thread-channel">
                {group ? `${group} · ${c.name}` : c.name}
            </a>
        );
    };
    const [groups, setGroups] = createSignal<Groups>({ kind: 'loading' });
    api.groups().then((mine) => setGroups({ kind: 'ready', groups: mine }), (error: unknown) => setGroups({ kind: 'failed', error }));
    const start = async (channel: Channel, html: string, media: readonly string[]) => {
        const made = await threads.start(channel.id, html, media);
        // The list with the thread in it: as it was, unless its filters leave the thread out.
        const q = query();
        const has = q.filter === 'all' && !q.words && (q.group === null || q.group === channel.context_id);
        navigate(allPath(has ? q : { filter: 'all', group: null, words: '' }, made.id), { replace: true });
    };
    const { ref, top } = createTop();
    return (
        // As tall as the window: no footer under it (frame/footer.tsx).
        <div class="threads-room" data-ui="threads-room" data-footer="off">
            <div class="threads threads-all" data-ui="threads" data-pane={props.screen.kind === 'all' ? 'channels' : 'thread'} style={{ '--threads-top': top() }} ref={ref}>
                <section class="threads-channels" aria-labelledby="threads-heading">
                    <List all={all} query={query()} path={location.pathname} open={open()} heading={props.screen.kind === 'all'} starting={props.screen.kind === 'new'} groups={groups()} me={props.profile} />
                </section>
                <section class="threads-thread" aria-label={t(props.screen.kind === 'new' ? 'web.threads.new' : 'web.threads.thread')}>
                    <Show
                        when={message()}
                        keyed
                        fallback={
                            <Show
                                when={props.screen.kind === 'new'}
                                fallback={
                                    <p class="tpane-empty muted" data-ui="thread-none">
                                        {t('web.threads.choose')}
                                    </p>
                                }
                            >
                                <NewThread groups={groups()} group={query().group} me={props.me} back={allPath(query())} start={start} />
                            </Show>
                        }
                    >
                        {(id) => <ThreadPane id={id} channel={null} me={props.me} threads={threads} where={{ of: (m) => allPath(query(), m), back: allPath(query()), from: t('web.threads.title'), channel: place }} onRead={all.read} />}
                    </Show>
                </section>
                <ListEdge />
            </div>
        </div>
    );
}

function List(props: { all: ReturnType<typeof createAll>; query: Query; path: string; open: string | null; heading: boolean; starting: boolean; groups: Groups; me: string }): JSX.Element {
    const list = () => props.all.list();
    const state = () => list()?.state() ?? { kind: 'loading' as const };
    const ready = () => {
        const s = state();
        return s.kind === 'ready' ? s : null;
    };
    /** What the rows drawn were asked for with: the address's words are ahead of them until theirs come. */
    const asked = () => list()?.query ?? props.query;
    const byId = createMemo(() => new Map(ready()?.items.map((x) => [x.id, x])));
    const more = () => list()?.more() ?? { kind: 'idle' as const };
    const problem = () => {
        const s = state();
        const m = more();
        return s.kind === 'failed' ? problemText(s.error) : m.kind === 'failed' ? problemText(m.error) : '';
    };
    let rows: HTMLUListElement | undefined;
    const readMore = async () => {
        const first = await list()?.readMore();
        if (first) queueMicrotask(() => rows?.querySelector<HTMLElement>(`[data-id="${first}"] a`)?.focus());
    };

    const unread = () => badges().threads ?? 0;
    const readAll = async () => {
        if (!unread()) return;
        try {
            await api.markAllRead();
            props.all.refresh();
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    // ---------- Search, as a section's list has it (member/page-header.tsx) ----------
    /** Whether the reader opened the field; with words in the address it is open anyway. */
    const [opened, setOpened] = createSignal(false);
    let head: HTMLElement | undefined;
    const closeSearch = (refocus: boolean) => {
        setOpened(false);
        flush();
        if (refocus) head?.querySelector<HTMLElement>('[data-ui="threads-search"]')?.focus();
    };
    /** The list as the field reads one, to say what was found. */
    const block = (): ViewsBlock => ({ kind: 'threads', endpoint: `/threads?${new URLSearchParams({ q: asked().words })}`, data: { items: ready()?.items, next_cursor: ready()?.next } });

    return (
        <div class="tall" data-ui="threads-all" data-filter={props.query.filter} data-view={listView()} ref={(el: HTMLDivElement) => (head = el)}>
            <ColumnHead heading={props.heading}>
                <Show
                    when={opened() || props.query.words}
                    fallback={
                        <button type="button" class="button small icon" aria-label={t('web.lists.search')} title={t('web.lists.search')} data-ui="threads-search" onClick={() => setOpened(true)}>
                            <SearchIcon />
                        </button>
                    }
                >
                    <ListSearch q={props.query.words} list={block()} size="small" path={props.path} focus={opened()} open={() => setOpened(true)} close={closeSearch} />
                </Show>
                <Show when={!denied('threads.post')}>
                    {/* As an icon: the column leaves the title no room beside the words. */}
                    <a class="button small icon" href={allPath(props.query, 'new')} data-ui="thread-new" aria-label={t('web.threads.new')} title={t('web.threads.new')} aria-current={props.starting ? 'page' : undefined}>
                        <Icon name="plus" />
                    </a>
                </Show>
            </ColumnHead>
            <div class="tall-filters">
                <ViewTools views={shownBy(() => props.query, () => props.groups)} size="mini" />
                <nav class="u-tabs" data-variant="capsule" data-size="sm" aria-label={t('web.threads.filters')} data-ui="threads-filters">
                    <For each={FILTERS}>
                        {(f) => (
                            <a class="u-tab" href={allPath({ ...props.query, filter: f })} data-filter={f} aria-current={props.query.filter === f ? 'page' : undefined}>
                                {t(`web.threads.filter.${f}`)}
                            </a>
                        )}
                    </For>
                </nav>
                <Show when={props.query.filter === 'unread'}>
                    {/* aria-disabled, not disabled: a disabled button drops focus as the last one is read. */}
                    <button type="button" class="button ghost icon mini" data-ui="threads-read-all" aria-disabled={unread() ? undefined : 'true'} aria-label={t('web.threads.read_all')} title={t('web.threads.read_all')} onClick={() => void readAll()}>
                        <Icon name="circle-check" />
                    </button>
                </Show>
            </div>
            <Show when={problem()}>
                <div class="tall-failed" data-ui="threads-failed">
                    <p class="form-error" role="alert">
                        {problem()}
                    </p>
                    <Show when={state().kind === 'failed'}>
                        <button type="button" class="button small" onClick={() => void list()?.refresh()}>
                            {t('web.retry')}
                        </button>
                    </Show>
                </div>
            </Show>
            <Switch>
                <Match when={state().kind === 'loading'}>
                    <Wait part />
                </Match>
                <Match when={ready() && !byId().size}>
                    <p class="tall-empty muted" data-ui="threads-none">
                        {asked().words ? t('web.search.none_here', { query: asked().words }) : t(`web.threads.all.empty.${asked().filter}`)}
                    </p>
                </Match>
                <Match when={ready()}>
                    <ul class="tall-list" ref={(el: HTMLUListElement) => (rows = el)}>
                        <For each={[...byId().keys()]}>{(id) => <Show when={byId().get(id)}>{(x) => <Row thread={x()} href={allPath(props.query, id)} open={props.open === id} me={props.me} />}</Show>}</For>
                    </ul>
                    <Show when={ready()?.next}>
                        <button type="button" class="button wide" data-ui="threads-more" aria-busy={more().kind === 'loading' ? 'true' : undefined} onClick={() => void readMore()}>
                            {t('web.threads.more')}
                        </button>
                    </Show>
                </Match>
            </Switch>
        </div>
    );
}

/**
 * What Display offers for the list, in the menu the sections' lists have (lists/views.tsx): which group's threads, for
 * one who is in more than one group with channels, and how a thread is drawn. The group narrows the list, and is counted
 * on the button and reset; how a thread is drawn is this browser's own (list-view.ts), and is neither.
 */
function shownBy(query: () => Query, groups: () => Groups): Shown {
    const mine = () => {
        const g = groups();
        return g.kind === 'ready' ? g.groups : [];
    };
    const group: Facet = { name: 'group', where: 'filter', label: t('web.threads.group'), any: t('web.threads.any_group'), choices: () => mine().map((g) => ({ value: g.id, label: g.display_name })) };
    const view: Facet = { name: 'view', where: 'display', label: t('web.threads.view'), choices: () => LIST_VIEWS.map((v) => ({ value: v, label: t(`web.threads.view.${v}`) })) };
    const choose = (to: string | null) => navigate(allPath({ ...query(), group: to }), { replace: true, scroll: false });
    return {
        facets: () => (mine().length > 1 || query().group !== null ? [group, view] : [view]),
        now: () => ({ group: query().group ?? '', view: listView() }),
        changed: () => (query().group === null ? [] : [group]),
        offered: (f) => f.choices() ?? [],
        show: (patch) => {
            const to = LIST_VIEWS.find((v) => v === patch.view);
            if (to) void swap(() => setListView(to), 'same', undefined, 'list');
            else if (patch.group !== undefined) choose(patch.group || null);
        },
        reset: () => choose(null),
        align: 'start',
    };
}

function Row(props: { thread: Summary; href: string; open: boolean; me: string }): JSX.Element {
    const words = (said: Summary['message']) => said?.text || t(said ? 'web.messages.attachment' : 'web.threads.deleted');
    /** Who spoke last and what they said, or who is waiting for the first reply; in a search, the reply that was found. */
    const latest = () => {
        const { found, last_reply, message } = props.thread;
        const last = found ?? last_reply;
        if (last) {
            const key = last.author?.id === props.me ? 'web.messages.excerpt.you' : 'web.messages.excerpt.member';
            return t(key, { name: last.author?.display_name ?? t('web.item.anonymous'), text: words(last) });
        }
        if (props.thread.replies > 0) return t('web.threads.replies', { count: props.thread.replies });
        return message ? t('web.threads.unanswered', { name: message.author?.display_name ?? t('web.item.anonymous') }) : t('web.threads.no_replies');
    };
    // Open, it is being read: a reply that comes meanwhile isn't news here.
    const unread = () => props.thread.unread && !props.open;
    return (
        <li class="trow" data-ui="thread-row" data-id={props.thread.id} data-unread={unread() ? '' : undefined}>
            <a href={props.href} aria-current={props.open ? 'page' : undefined}>
                <span class="trow-line trow-small">
                    <span class="trow-text" data-ui="thread-row-place">
                        {props.thread.group.display_name} · {props.thread.channel.name}
                    </span>
                    <time datetime={props.thread.active_at}>{shortTime(props.thread.active_at)}</time>
                </span>
                <span class="trow-line">
                    <span class="trow-text trow-title">{words(props.thread.message)}</span>
                    <Show when={unread()}>
                        <span class="badge dot" data-ui="thread-unread" aria-hidden="true" />
                        <span class="visually-hidden">{t('web.threads.unread')}</span>
                    </Show>
                </span>
                <Show when={listView() === 'extended' || props.thread.found}>
                    <span class="trow-text trow-small" data-ui="thread-row-latest">
                        {latest()}
                    </span>
                </Show>
            </a>
        </li>
    );
}
