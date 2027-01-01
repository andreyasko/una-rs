/**
 * Every group's threads (docs/web-member-threads.md, "Every group's
 * threads"): the threads of all the viewer's groups in one list, the last
 * answered first, with an unread mark on those that have something new for
 * them, and the open one beside it (thread.tsx). `/threads` is the list and
 * `/threads/{id}` the list with that message's thread open; its filters are
 * in the address of both, so opening a thread leaves the list as it was.
 *
 * On wide screens nothing is opened by itself: opening a thread reads it.
 */
import { createEffect, createMemo, createSignal, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { badges } from '../app/live';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate, useLocation } from '../app/router';
import { createTop } from '../frame/fill';
import { Icon } from '../frame/icon';
import { useTitle } from '../frame/title';
import * as groups from '../groups/api';
import type { Group } from '../groups/model';
import { shortTime } from '../messages/parts';
import { Glyph } from '../ui/glyphs';
import { Menu, type MenuEntry } from '../ui/menu';
import { Wait } from '../ui/wait';
import { createAll } from './all-store';
import * as api from './api';
import { allPath, FILTERS, queryOf, type Channel, type Query, type Summary } from './model';
import { threadPath } from './routes';
import { createThreads } from './store';
import { ThreadPane } from './thread';

export function AllThreads(props: { profile: string; message: string | null; me: Me }): JSX.Element {
    const location = useLocation();
    const query = createMemo(() => queryOf(location.search), { equals: (a, b) => a.filter === b.filter && a.group === b.group });
    const threads = createThreads('');
    const all = createAll(props.profile);
    onCleanup(all.close);
    createEffect(query, (q) => all.choose(q));

    /** The thread whose message is open, however deep the message is in it. */
    const open = () => (props.message === null ? null : (threads.message(props.message)?.root_id ?? props.message));
    const row = (thread: string | null): Summary | undefined => {
        const s = all.list()?.state();
        return s?.kind === 'ready' ? s.items.find((x) => x.id === thread) : undefined;
    };
    useTitle(() => {
        const name = row(open())?.channel.name;
        return props.message === null || !name ? t('web.threads.title') : t('web.threads.thread_in', { name });
    });
    const place = (c: Channel) => {
        const group = row(open())?.group.display_name;
        return (
            <a href={threadPath(c.context_id, c.id, open() ?? '')} data-ui="thread-channel">
                {group ? `${group} · ${c.name}` : c.name}
            </a>
        );
    };
    const { ref, top } = createTop();
    return (
        // As tall as the window: no footer under it (frame/footer.tsx).
        <div class="threads-room" data-ui="threads-room" data-footer="off">
            <div class="threads threads-all" data-ui="threads" data-pane={props.message === null ? 'channels' : 'thread'} style={{ '--threads-top': top() }} ref={ref}>
                <section class="threads-channels" aria-labelledby="threads-heading">
                    <List all={all} query={query()} open={open()} heading={props.message === null} me={props.profile} />
                </section>
                <section class="threads-thread" aria-label={t('web.threads.thread')}>
                    <Show
                        when={props.message}
                        keyed
                        fallback={
                            <p class="tpane-empty muted" data-ui="thread-none">
                                {t('web.threads.choose')}
                            </p>
                        }
                    >
                        {(id) => <ThreadPane id={id} channel={null} me={props.me} threads={threads} where={{ of: (m) => allPath(query(), m), close: allPath(query()), channel: place }} onRead={all.read} />}
                    </Show>
                </section>
            </div>
        </div>
    );
}

function List(props: { all: ReturnType<typeof createAll>; query: Query; open: string | null; heading: boolean; me: string }): JSX.Element {
    const list = () => props.all.list();
    const state = () => list()?.state() ?? { kind: 'loading' as const };
    const ready = () => {
        const s = state();
        return s.kind === 'ready' ? s : null;
    };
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
    return (
        <div class="tall" data-ui="threads-all" data-filter={props.query.filter}>
            {/* The sections' header (member/page-header.tsx) at the column's width. */}
            <div class="tall-head page-head-row">
                <div class="page-head-lead">
                    <span class="page-head-icon" aria-hidden="true">
                        <Icon name="spool" />
                    </span>
                    {/* The page's heading while the list is the page; beside a thread, the thread's is. */}
                    <Show when={props.heading} fallback={<h2 id="threads-heading" class="page-head-title">{t('web.threads.title')}</h2>}>
                        <h1 id="threads-heading" class="page-head-title">{t('web.threads.title')}</h1>
                    </Show>
                </div>
                <span class="page-head-actions">
                    {/* aria-disabled, not disabled: a disabled button drops focus as the last one is read. */}
                    <button type="button" class="button ghost icon small" data-ui="threads-read-all" aria-disabled={unread() ? undefined : 'true'} aria-label={t('web.threads.read_all')} title={t('web.threads.read_all')} onClick={() => void readAll()}>
                        <Icon name="circle-check" />
                    </button>
                </span>
            </div>
            <div class="tall-filters">
                <nav class="u-tabs" data-variant="capsule" data-size="sm" aria-label={t('web.threads.filters')} data-ui="threads-filters">
                    <For each={FILTERS}>
                        {(f) => (
                            <a class="u-tab" href={allPath({ ...props.query, filter: f })} data-filter={f} aria-current={props.query.filter === f ? 'page' : undefined}>
                                {t(`web.threads.filter.${f}`)}
                            </a>
                        )}
                    </For>
                </nav>
                <GroupChoice query={props.query} />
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
                        {t(`web.threads.all.empty.${props.query.filter}`)}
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

/** Which group's threads are listed. One who is in a single group has nothing to choose. */
function GroupChoice(props: { query: Query }): JSX.Element {
    const [mine, setMine] = createSignal<readonly Group[]>([]);
    groups.mine().then(setMine, () => {});
    const name = () => mine().find((g) => g.id === props.query.group)?.display_name ?? t('web.threads.any_group');
    const entries = (): MenuEntry[] => [
        {
            kind: 'choice',
            name: 'group',
            label: t('web.threads.group'),
            value: props.query.group ?? '',
            options: [{ value: '', label: t('web.threads.any_group') }, ...mine().map((g) => ({ value: g.id, label: g.display_name }))],
            close: true,
        },
    ];
    return (
        <Show when={mine().length > 1 || props.query.group !== null}>
            <Menu
                trigger={
                    <>
                        <span class="tall-group">{name()}</span>
                        <Glyph name="chevron-down" />
                    </>
                }
                triggerClass="button ghost small"
                entries={entries()}
                onChoice={(_, group) => navigate(allPath({ ...props.query, group: group || null }), { scroll: false })}
                pendingLabel={t('web.pending')}
                align="end"
            />
        </Show>
    );
}

function Row(props: { thread: Summary; href: string; open: boolean; me: string }): JSX.Element {
    const words = (said: Summary['message']) => said?.text || t(said ? 'web.messages.attachment' : 'web.threads.deleted');
    /** Who spoke last and what they said, or who is waiting for the first reply. */
    const latest = () => {
        const { last_reply: last, message } = props.thread;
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
                <span class="trow-text trow-small" data-ui="thread-row-latest">
                    {latest()}
                </span>
            </a>
        </li>
    );
}
