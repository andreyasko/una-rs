/**
 * The `feed` block, the twin of crates/una-web/templates/blocks/feed.html: a page of a feed, each activity as its
 * card; in a side column, as that column's narrow rows (as the member's feed draws it there, member/feed.tsx).
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { ActivityCard, CardAvatar, day, Frame, itemPath, type BlockProps } from './parts';

export function Feed(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Activity'];
    return (
        <Show
            when={props.block.compact}
            fallback={
                <Frame block={props.block} renderer="feed">
                    <ol class="feed">
                        <For each={d().items}>
                            {(a) => (
                                <li>
                                    <ActivityCard a={a} top={props.block.heading} />
                                </li>
                            )}
                        </For>
                    </ol>
                </Frame>
            }
        >
            <Frame block={props.block} renderer="feed">
                <ol class="feed-list sidebar-rows">
                    <For each={d().items}>
                        {(a) => {
                            const o = a.object;
                            const who = o.author ?? a.actor;
                            const at = o.published_at ?? a.created_at;
                            const href = itemPath(o.kind, o.id);
                            const row = () => (
                                <>
                                    <span class="sidebar-row-icon" aria-hidden="true">
                                        <CardAvatar p={who} />
                                    </span>
                                    <span class="sidebar-row-body">
                                        <span class="sidebar-row-title">{o.card.title || o.card.text || t(`web.kind.${o.kind}`)}</span>
                                        <span class="sidebar-row-sub">
                                            <Show when={who}>{(p) => `${p().display_name} · `}</Show>
                                            <time datetime={at}>{day(at)}</time>
                                        </span>
                                    </span>
                                </>
                            );
                            return (
                                <li>
                                    <Show
                                        when={href}
                                        fallback={
                                            <span class="sidebar-row" data-id={a.id}>
                                                {row()}
                                            </span>
                                        }
                                    >
                                        <a class="sidebar-row" href={href} data-id={a.id}>
                                            {row()}
                                        </a>
                                    </Show>
                                </li>
                            );
                        }}
                    </For>
                </ol>
            </Frame>
        </Show>
    );
}
