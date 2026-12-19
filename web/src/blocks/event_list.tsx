import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardAvatar, day, Frame, ItemHeading, itemHref, mediaSrc, profileHref, type BlockProps } from './parts';
import { OrderBar, useMore } from '../lists/controls';

type Data = Schemas['Page_Event'];

export function EventList(props: BlockProps): JSX.Element {
    const { items, busy, More } = useMore<Data['items'][number]>(props);
    return (
        <Frame block={props.block} renderer="event_list" surface="canvas">
            <OrderBar {...props} />
            <ul class="card-grid" data-view={props.block.design?.view ?? undefined} aria-busy={busy() ? 'true' : undefined}>
                <For each={items()}>
                    {(e) => {
                        const href = () => itemHref('event', e.id);
                        const cover = () => mediaSrc(e.cover, 'medium');
                        return (
                            <li>
                                <article class="item event u-card content-card" data-id={e.id}>
                                    <a class="content-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                        <Show
                                            when={cover()}
                                            fallback={
                                                <span class="content-card-thumb-empty" aria-hidden="true">
                                                    <CardGlyph name="cal" size={24} />
                                                </span>
                                            }
                                        >
                                            {(url) => <img src={url()} alt="" loading="lazy" />}
                                        </Show>
                                    </a>
                                    <div class="content-card-body">
                                        <div class="content-card-meta">
                                            <span class="content-card-stat">
                                                <CardGlyph name="cal" size={14} />
                                                <time datetime={e.starts_at}>{day(e.starts_at)}</time>
                                            </span>
                                            <Show when={e.location}>
                                                {(loc) => (
                                                    <span class="content-card-stat">
                                                        <CardGlyph name="map" size={14} />
                                                        <span>{loc()}</span>
                                                    </span>
                                                )}
                                            </Show>
                                        </div>
                                        <ItemHeading class="content-card-title" top={props.block.heading}>
                                            <a href={href()}>{e.title}</a>
                                        </ItemHeading>
                                        <Show when={e.summary}>
                                            <p class="content-card-excerpt">{e.summary}</p>
                                        </Show>
                                    </div>
                                    <div class="content-card-foot">
                                        <span class="content-card-author">
                                            <Show when={e.author}>
                                                {(author) => (
                                                    <>
                                                        <CardAvatar p={author()} />
                                                        <a class="author" href={profileHref(author())}>
                                                            {author().display_name}
                                                        </a>
                                                    </>
                                                )}
                                            </Show>
                                        </span>
                                        <Show when={e.going_count > 0}>
                                            <span class="content-card-stat">
                                                <CardGlyph name="users" size={14} />
                                                <span class="num">{e.going_count}</span>
                                            </span>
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
    );
}
