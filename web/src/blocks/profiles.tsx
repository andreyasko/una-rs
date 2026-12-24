import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { GroupCover, type GroupPicture } from './group-cover';
import { Frame, initial, profileHref, type BlockProps } from './parts';
import { useMore } from '../lists/controls';
import { ListEmpty } from '../lists/empty';

type Entry = GroupPicture & { id: string; kind?: string; handle?: string | null; member_count?: number };
type Data = { items: Entry[] };

export function Profiles(props: BlockProps): JSX.Element {
    const data = () => props.block.data as Data;
    const { items, count, More } = useMore<Entry>(props);
    const isGroups = () => props.block.kind === 'groups.list';
    const hrefOf = (p: Entry) => (isGroups() ? `/groups/${p.id}` : profileHref({ id: p.id, kind: p.kind ?? 'person' }));
    return (
        <Show
            when={!props.block.compact}
            fallback={
                <Frame block={props.block} renderer="profiles" surface="card">
                    <ul class="sidebar-rows">
                        <For each={data().items}>
                            {(p) => (
                                <li>
                                    <a class="sidebar-row" href={hrefOf(p)}>
                                        <span class="avatar-wrap">
                                            <Show
                                                when={p.avatar}
                                                fallback={
                                                    <span class="avatar-monogram sm" aria-hidden="true">
                                                        {initial(p.display_name)}
                                                    </span>
                                                }
                                            >
                                                {(src) => <img class="avatar sm" src={`${src()}?size=thumb`} alt="" width="36" height="36" />}
                                            </Show>
                                        </span>
                                        <span class="sidebar-row-body">
                                            <span class="sidebar-row-title">{p.display_name}</span>
                                            <Show when={isGroups() ? p.member_count !== undefined : !!p.handle}>
                                                <span class="sidebar-row-sub">
                                                    {isGroups() ? p.member_count : `@${p.handle}`}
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
            <Frame block={props.block} renderer="profiles" surface="canvas" count={count()} empty={<ListEmpty {...props} />}>
                <ul class={`profile-grid${isGroups() ? ' group-cards' : ''}`} data-view={props.block.design?.view ?? undefined}>
                    <For each={items()}>
                        {(p) => {
                            const href = () => hrefOf(p);
                            return (
                                <li>
                                    <article class="u-card profile-card" data-id={p.id}>
                                        <Show
                                            when={!isGroups()}
                                            fallback={<GroupCover group={p} href={href()} />}
                                        >
                                            <a class="profile-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                                <Show
                                                    when={p.avatar}
                                                    fallback={<span class="profile-card-monogram">{initial(p.display_name)}</span>}
                                                >
                                                    {(src) => <img src={`${src()}?size=medium`} alt="" loading="lazy" />}
                                                </Show>
                                            </a>
                                        </Show>
                                        <div class="profile-card-body">
                                            <a class="name" href={href()}>
                                                {p.display_name}
                                            </a>
                                            <span class="profile-card-sub">
                                                <Show when={isGroups()} fallback={<Show when={p.handle}>@{p.handle}</Show>}>
                                                    <Show when={p.member_count !== undefined}>{p.member_count}</Show>
                                                </Show>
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
        </Show>
    );
}
