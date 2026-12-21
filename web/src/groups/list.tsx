/**
 * Groups for a member (docs/web-member-groups.md, "Finding groups"): the
 * layout's `groups.list` block in a page's main column (`/groups`) as one
 * place to find a group and to see one's own. Its first page is the
 * block's, which came with the page; search asks `GET /groups?q=` once
 * typing pauses; "Your groups" is `GET /me/groups`, the viewer's with their
 * role in each; Create a group leads to `/groups/new`. A card says whether
 * the viewer is in the group (by the same `/me/groups`, asked once), and
 * otherwise offers what una-rs says its row offers (`actions`, from the
 * `group_row` menu Studio composes: Join, Ask to join, a request to
 * withdraw, an invitation to accept; rows/actions.tsx).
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
import { initial } from '../rows/person-row';
import * as api from './api';
import { visibilityWords } from './header';
import { RowActions } from '../rows/actions';
import type { After } from '../rows/logic';
import { addPage, joined, type Group, type Paged } from './model';
import { keepGroup } from './store';
import './groups.css';
import { Busy } from '../ui/wait';

type Block = { kind: string; title: string; data: unknown; endpoint?: string | null; design?: Schemas['BlockDesign'] | null; full?: boolean };

export function GroupBrowser(props: { block: Block; hasHeaderCreate?: boolean; hasHeaderTabs?: boolean }): JSX.Element {
    const [params] = useSearchParams();
    const location = useLocation();
    const mineShown = () => params.show === 'mine';
    const q = () => (params.q ?? '').trim();
    const [list, setList] = createSignal<Paged<Group> | null>(null);
    const [mine, setMine] = createSignal<Record<string, Group> | null>(null);
    const [mineList, setMineList] = createSignal<Group[] | null>(null);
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
            (groups) => (setMine(byId(groups)), setMineList(groups), groups),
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
        if (mineNow) {
            const cached = mineList();
            if (cached !== null) {
                // Swap synchronously so the view transition captures the new list in its coming snapshot.
                setList({ items: cached, next: null });
                setSaid(t('web.groups.list.found', { count: cached.length }));
                return;
            }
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

    /** A row's Join settled: in the group, its card says so as Your groups does. */
    function settled(g: Group, action: string, after: After, answer: unknown) {
        if (action !== 'groups.join' || after !== null || !answer) return;
        const now = keepGroup(joined(g, 'active'));
        setMine((m) => ({ ...(m ?? {}), [g.id]: now }));
        setMineList((items) => (items ? [now, ...items.filter((x) => x.id !== g.id)] : [now]));
        notify({ title: t('web.groups.joined'), kind: 'success' });
    }

    return (
        <div class="group-browser" data-ui="group-browser" data-show={mineShown() ? 'mine' : 'all'}>
            <section class="block group-browser-head">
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
                    <Show when={!props.hasHeaderCreate}>
                        <a class="button primary" href="/groups/new" data-ui="group-create">
                            {t('menu.new_group')}
                        </a>
                    </Show>
                </div>
                {/* A site whose Groups section has no tabs of its own: All and Yours here instead. */}
                <Show when={!props.hasHeaderTabs}>
                    <nav class="u-tabs group-tabs" data-variant="capsule" aria-label={t('web.groups.list.lists')} data-ui="group-list-tabs" data-vt-nav data-vt-indicator="chip">
                        <a class="u-tab" href="/groups" data-show="all" aria-current={mineShown() ? undefined : 'page'}>
                            <span>{t('web.groups.list.all')}</span>
                        </a>
                        <a class="u-tab" href="/groups?show=mine" data-show="mine" aria-current={mineShown() ? 'page' : undefined}>
                            <span>{t('web.groups.list.mine')}</span>
                        </a>
                    </nav>
                </Show>
            </section>
            <section class="block group-browser-body" data-surface="canvas">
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
                            <ul class="profile-grid group-cards" data-view={props.block.design?.view ?? undefined} ref={(el) => (root = el)} aria-busy={loading() ? 'true' : undefined}>
                                <For each={l().items}>{(g) => <GroupCard group={mine()?.[g.id] ?? g} row={g} onSettled={(action, after, answer) => settled(g, action, after, answer)} />}</For>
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
                            {loading() ? <Busy>{t('web.feed.loading')}</Busy> : t('web.groups.more')}
                        </button>
                    </div>
                </Show>
            </section>
        </div>
    );
}

/** A group as an Archetype 2 card: 1:1 monogram/cover, name, member count + visibility, standing pill or stacked action buttons. */
export function GroupCard(props: { group: Group; row: Group; onSettled: (action: string, after: After, answer: unknown) => void }): JSX.Element {
    const g = () => props.group;
    return (
        <li>
            <article class="u-card profile-card" data-ui="group-card" data-id={g().id} data-vt-row>
                <a class="profile-card-media u-media-well" href={`/groups/${g().id}`} tabindex="-1" aria-hidden="true">
                    <span class="profile-card-monogram">{initial(g().display_name)}</span>
                </a>
                <div class="profile-card-body">
                    <a class="name" href={`/groups/${g().id}`}>
                        {g().display_name}
                    </a>
                    <span class="profile-card-sub">
                        {t('web.groups.members', { count: g().member_count })} · {visibilityWords(g())}
                    </span>
                    <Show when={g().about}>
                        <p class="group-card-about">{g().about}</p>
                    </Show>
                </div>
                <div class="profile-card-actions">
                    <Show
                        when={g().viewer}
                        fallback={
                            <Show when={props.row.actions?.length}>
                                <RowActions id={props.row.id} name={props.row.display_name} actions={props.row.actions} layout="card" onSettled={props.onSettled} />
                            </Show>
                        }
                    >
                        {(v) => (
                            <span class="u-pill accent group-standing" data-ui="group-card-standing" data-status={v().status}>
                                {v().status === 'active' ? t(`web.groups.role.${v().role}`) : t(`web.groups.status.${v().status}`)}
                            </span>
                        )}
                    </Show>
                </div>
            </article>
        </li>
    );
}
