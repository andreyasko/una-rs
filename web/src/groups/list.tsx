/**
 * Groups for a member (docs/web-member-groups.md, "Finding groups"): the
 * layout's `groups.list` block in a page's main column (`/groups`) as one
 * place to find a group and to see one's own. Its first page is the
 * block's, which came with the page; search asks `GET /groups?q=` once
 * typing pauses; "Your groups" is `GET /me/groups`, the viewer's with their
 * role in each; Create a group leads to `/groups/new`. A card says whether
 * the viewer is in the group (by the same `/me/groups`, asked once), and
 * otherwise offers Join or Ask to join, by the group's policy.
 *
 * Which list is shown is the address's (`?show=mine`, `?q=`), so Back and a
 * shared link find it.
 */
import { createEffect, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate, useLocation, useSearchParams } from '../app/router';
import { olderPath } from '../member/model';
import * as api from './api';
import { GroupMark, visibilityWords } from './header';
import { addPage, groupMay, joined, type Group, type Paged } from './model';
import { keepGroup } from './store';
import './groups.css';

type Block = { kind: string; title: string; data: unknown; endpoint?: string | null };

export function GroupBrowser(props: { block: Block }): JSX.Element {
    const [params] = useSearchParams();
    const location = useLocation();
    const mineShown = () => params.show === 'mine';
    const q = () => (params.q ?? '').trim();
    const [list, setList] = createSignal<Paged<Group> | null>(null);
    const [mine, setMine] = createSignal<Record<string, Group> | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [loading, setLoading] = createSignal(false);
    const [said, setSaid] = createSignal('');
    let root: HTMLUListElement | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let turn = 0;
    onCleanup(() => clearTimeout(timer));

    const first = props.block.data as Schemas['Page_Group'];
    // What the field starts with; afterwards it is what is typed, which the address follows, not the other way.
    const typed = q();
    const byId = (groups: Group[]) => Object.fromEntries(groups.map((g) => [g.id, g]));
    const loadMine = () =>
        api.mine().then(
            (groups) => (setMine(byId(groups)), groups),
            (e: unknown) => {
                setFailed(e);
                return [] as Group[];
            },
        );
    void loadMine();

    /** The list the address names, from its first page. */
    async function show() {
        const mineNow = mineShown();
        const query = q();
        const ticket = ++turn;
        setFailed(null);
        if (!mineNow && !query) {
            setList({ items: first.items, next: first.next_cursor });
            return;
        }
        setLoading(true);
        try {
            const next: Paged<Group> = mineNow ? { items: await loadMine(), next: null } : addPage({ items: [], next: null }, await api.browse(query, null), (g) => g.id);
            if (ticket !== turn) return;
            setList(next);
            setSaid(t('web.groups.list.found', { count: next.items.length }));
        } catch (e) {
            if (ticket === turn) setFailed(e);
        } finally {
            if (ticket === turn) setLoading(false);
        }
    }
    // The list follows the address: a tab, a search, Back.
    createEffect(
        () => `${mineShown()}|${q()}`,
        () => void show(),
    );

    async function more() {
        const l = list();
        if (!l?.next || loading()) return;
        setLoading(true);
        try {
            // The block's own list goes on by its own endpoint (a site's block may list the featured ones); a search by the search.
            const path = !q() && props.block.endpoint ? olderPath(props.block.endpoint, l.next) : null;
            const page = path ? await get<Schemas['Page_Group']>(path) : await api.browse(q(), l.next);
            const before = l.items.length;
            setList(addPage(l, page, (g) => g.id));
            setSaid(t('web.groups.list.loaded', { count: page.items.length }));
            queueMicrotask(() => root?.querySelectorAll<HTMLElement>('[data-ui="group-card"] a.name')[before]?.focus());
        } catch (e) {
            setFailed(e);
        } finally {
            setLoading(false);
        }
    }

    const search = (value: string, now = false) => {
        clearTimeout(timer);
        const query = value.trim();
        // una-rs finds by two characters at least; fewer is the whole list.
        if (query.length === 1) return;
        const go = () => navigate(`${location.pathname}${query ? `?q=${encodeURIComponent(query)}` : ''}`, { replace: true, scroll: false });
        if (now) go();
        else timer = setTimeout(go, 300);
    };

    async function join(g: Group) {
        try {
            const r = await api.join(g.id);
            const now = keepGroup(joined(g, r.status));
            setList((l) => l && { ...l, items: l.items.map((x) => (x.id === g.id ? now : x)) });
            setMine((m) => ({ ...(m ?? {}), [g.id]: now }));
            notify({ title: r.status === 'pending' ? t('web.groups.requested') : t('web.groups.joined'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    }

    return (
        <section class="group-browser" data-ui="group-browser" data-show={mineShown() ? 'mine' : 'all'}>
            <div class="group-browser-top">
                <form
                    role="search"
                    class="group-search"
                    onSubmit={(e) => {
                        e.preventDefault();
                        search(String(new FormData(e.currentTarget).get('q') ?? ''), true);
                    }}
                >
                    <label class="visually-hidden" for="group-search">
                        {t('web.groups.list.search')}
                    </label>
                    <input class="ui-input" id="group-search" name="q" type="search" data-ui="group-search" placeholder={t('web.groups.list.search')} value={typed} onInput={(e) => search(e.currentTarget.value)} />
                </form>
                <a class="button primary" href="/groups/new" data-ui="group-create">
                    {t('menu.new_group')}
                </a>
            </div>
            <nav class="group-tabs" aria-label={t('web.groups.list.lists')} data-ui="group-list-tabs">
                <a href="/groups" data-show="all" aria-current={mineShown() ? undefined : 'page'}>
                    {t('web.groups.list.all')}
                </a>
                <a href="/groups?show=mine" data-show="mine" aria-current={mineShown() ? 'page' : undefined}>
                    {t('web.groups.list.mine')}
                </a>
            </nav>
            <p class="visually-hidden" role="status" aria-live="polite">
                {said()}
            </p>
            <Show when={list()}>
                {(l) => (
                    <Show
                        when={l().items.length}
                        fallback={
                            <p class="muted" data-ui="group-list-empty">
                                {mineShown() ? t('web.groups.list.mine_empty') : t('web.groups.list.empty')}
                            </p>
                        }
                    >
                        <ul class="group-cards" ref={(el) => (root = el)} aria-busy={loading() ? 'true' : undefined}>
                            <For each={l().items}>{(g) => <GroupCard group={mine()?.[g.id] ?? g} known={mine() !== null} onJoin={() => join(g)} />}</For>
                        </ul>
                    </Show>
                )}
            </Show>
            <Show when={failed()}>
                <p class="form-error" role="alert" data-ui="group-list-error">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={!mineShown() && list()?.next}>
                <div class="feed-more">
                    <button type="button" class="button" data-ui="group-list-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => void more()}>
                        {loading() ? t('web.feed.loading') : t('web.groups.more')}
                    </button>
                </div>
            </Show>
        </section>
    );
}

/** A group as a card: its name as the link, how many are in it, who may see it, the start of its description, and the viewer's place in it or a way in. */
function GroupCard(props: { group: Group; known: boolean; onJoin: () => Promise<void> }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const g = () => props.group;
    const may = () => groupMay(g());
    const press = async () => {
        if (busy()) return;
        setBusy(true);
        await props.onJoin();
        setBusy(false);
    };
    return (
        <li class="group-card" data-ui="group-card" data-id={g().id}>
            <GroupMark name={g().display_name} />
            <div class="group-card-words">
                <a class="name" href={`/groups/${g().id}`}>
                    {g().display_name}
                </a>
                <span class="muted small">
                    {t('web.groups.members', { count: g().member_count })} · {visibilityWords(g())}
                </span>
                <Show when={g().about}>
                    <p class="group-card-about">{g().about}</p>
                </Show>
            </div>
            <span class="group-card-side">
                <Show
                    when={g().viewer}
                    fallback={
                        <Show when={props.known && may().join}>
                            <button type="button" class="button small" data-ui="group-card-join" aria-label={t(`web.groups.${may().join === 'ask' ? 'ask' : 'join'}_named`, { name: g().display_name })} aria-disabled={busy() ? 'true' : undefined} onClick={() => void press()}>
                                {may().join === 'ask' ? t('web.groups.ask') : t('web.groups.join')}
                            </button>
                        </Show>
                    }
                >
                    {(v) => (
                        <span class="chip" data-ui="group-card-standing" data-status={v().status}>
                            {v().status === 'active' ? t(`web.groups.role.${v().role}`) : t(`web.groups.status.${v().status}`)}
                        </span>
                    )}
                </Show>
            </span>
        </li>
    );
}
