import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardAvatar, day, Frame, ItemHeading, itemHref, mediaSrc, profileHref, type BlockProps } from './parts';
import { OrderBar, useMore } from '../lists/controls';

type Data = Schemas['Page_Post'];

export function PostList(props: BlockProps): JSX.Element {
    const { items, busy, More } = useMore<Data['items'][number]>(props);
    return (
        <Frame block={props.block} renderer="post_list" surface="canvas">
            <OrderBar {...props} />
            <ul class="card-grid" data-view={props.block.design?.view ?? undefined} aria-busy={busy() ? 'true' : undefined}>
                <For each={items()}>
                    {(p) => {
                        const href = () => itemHref('post', p.id);
                        const cover = () => mediaSrc(p.cover, 'medium');
                        const at = () => p.published_at ?? p.created_at;
                        return (
                            <li>
                                <article class="item post u-card content-card" data-id={p.id}>
                                    <a class="content-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                        <Show
                                            when={cover()}
                                            fallback={
                                                <span class="content-card-thumb-empty" aria-hidden="true">
                                                    <CardGlyph name="msg" size={24} />
                                                </span>
                                            }
                                        >
                                            {(src) => <img src={src()} alt="" loading="lazy" />}
                                        </Show>
                                    </a>
                                    <div class="content-card-body">
                                        <Show when={p.category}>
                                            {(cat) => (
                                                <div class="content-card-meta">
                                                    <span class="u-pill">{cat().name}</span>
                                                </div>
                                            )}
                                        </Show>
                                        <ItemHeading class="content-card-title" top={props.block.heading}>
                                            <a href={href()}>{p.title}</a>
                                        </ItemHeading>
                                        <Show when={p.summary}>
                                            <p class="content-card-excerpt">{p.summary}</p>
                                        </Show>
                                    </div>
                                    <div class="content-card-foot">
                                        <span class="content-card-author">
                                            <Show when={p.author}>
                                                {(a) => (
                                                    <>
                                                        <CardAvatar p={a()} />
                                                        <a class="author" href={profileHref(a())}>
                                                            {a().display_name}
                                                        </a>
                                                    </>
                                                )}
                                            </Show>
                                            <Show when={at()}>
                                                {(when) => <time datetime={when()}>{day(when())}</time>}
                                            </Show>
                                        </span>
                                        <Show when={p.stats && p.stats.comments > 0}>
                                            <span class="content-card-stat">
                                                <CardGlyph name="msg" size={14} />
                                                <span class="num">{p.stats.comments}</span>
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
