/**
 * Groups for a member (docs/web-member-groups.md, "Finding groups"): the
 * layout's `groups.list` block in a page's main column (`/groups`), read as
 * every other list is (lists/controls.tsx), its words, tabs and Create the
 * page's header's. "Yours" (`?show=mine`) is `GET /me/groups`, the viewer's
 * with their role in each, searched here for the header's words. A card says
 * whether the viewer is in the group (by the same `/me/groups`, asked once),
 * and otherwise offers what una-rs says its row offers (`actions`, from the
 * `group_row` menu Studio composes: Join, Ask to join, a request to
 * withdraw, an invitation to accept; rows/actions.tsx).
 */
import { createEffect, createMemo, createSignal, For, merge, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { Frame, type BlockProps } from '../blocks/parts';
import { useMore } from '../lists/controls';
import { ListEmpty } from '../lists/empty';
import { initial } from '../rows/person-row';
import { clean, searchable } from '../search/routes';
import * as api from './api';
import { visibilityWords } from './header';
import { RowActions } from '../rows/actions';
import type { After } from '../rows/logic';
import { joined, named, type Group } from './model';
import { keepGroup } from './store';
import './groups.css';

export function GroupBrowser(props: BlockProps): JSX.Element {
    const query = createMemo(() => new URLSearchParams(props.search ?? ''));
    /** Whether Yours is shown: leaving it for another page of the section, until that page's own list is there. */
    const shown = createMemo<{ mine: boolean; path?: string; data: unknown }>((was) => {
        const now = { mine: query().get('show') === 'mine', path: props.basePath, data: props.block.data };
        return was?.mine && !now.mine && was.path !== now.path && was.data === now.data ? was : now;
    });
    const mineShown = () => shown().mine;
    const words = () => (searchable(query().get('q') ?? '') ? clean(query().get('q')!) : '');
    const [mine, setMine] = createSignal<Group[] | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const standing = createMemo(() => new Map((mine() ?? []).map((g) => [g.id, g])));
    const ask = () => {
        setFailed(null);
        void api.mine().then(setMine, setFailed);
    };
    ask();
    // Asked again where it is what is shown, if the first time failed.
    createEffect(mineShown, (now) => {
        if (now && untrack(failed)) ask();
    });

    /** The viewer's own groups as a list's block, whole: as many as `/me/groups` answers. */
    const yours = createMemo(() => ({
        ...props.block,
        endpoint: `/api/v1/me/groups${words() ? `?${new URLSearchParams({ q: words() })}` : ''}`,
        data: mine() && { items: mine()!.filter((g) => named(g, words())), next_cursor: null },
    }));
    const list = merge(props, {
        get block() {
            return mineShown() ? yours() : props.block;
        },
    });
    const { items, count, busy, More } = useMore<Group>(list);

    /** A row's Join settled: in the group, its card says so as Your groups does. */
    function settled(g: Group, action: string, after: After, answer: unknown) {
        if (action !== 'groups.join' || after !== null || !answer) return;
        const now = keepGroup(joined(g, 'active'));
        setMine((groups) => [now, ...(groups ?? []).filter((x) => x.id !== g.id)]);
        notify({ title: t('web.groups.joined'), kind: 'success' });
    }

    return (
        <Frame
            block={list.block}
            renderer="profiles"
            surface="canvas"
            count={count()}
            empty={
                <Show when={mineShown() && !words()} fallback={<ListEmpty {...list} />}>
                    <div class="list-empty" data-ui="list-empty">
                        <p class="block-empty muted">{t('web.groups.list.mine_empty')}</p>
                    </div>
                </Show>
            }
        >
            {/* The header's search counts the page's list, which Yours isn't. */}
            <p class="visually-hidden" role="status" aria-live="polite" data-ui="group-list-status">
                {mineShown() && words() && mine() ? (count() ? t('web.lists.search.found', { count: count() }) : t('web.search.none_here', { query: words() })) : ''}
            </p>
            <Show when={mineShown() && failed()}>
                <p class="form-error" role="alert" data-ui="group-list-error">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={count()}>
                <ul class="profile-grid group-cards" data-ui="group-list" data-show={mineShown() ? 'mine' : 'all'} data-view={props.block.design?.view ?? undefined} aria-busy={busy() ? 'true' : undefined}>
                    {/* By row, not by id: a newer answer's row is a new card, whose actions are its own (rows/actions.tsx). */}
                    <For each={items()}>{(g) => <GroupCard group={standing().get(g.id) ?? g} row={g} onSettled={(action, after, answer) => settled(g, action, after, answer)} />}</For>
                </ul>
            </Show>
            <More />
        </Frame>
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
