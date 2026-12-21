import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardAvatar, day, Frame, ItemHeading, itemHref, mediaSrc, profileHref, type BlockProps } from './parts';
import { OrderBar, useMore } from '../lists/controls';
import { useRowMenu } from '../lists/row-menu';

type Data = Schemas['Page_Album'];

export function AlbumList(props: BlockProps): JSX.Element {
    const { items, busy, More, patch } = useMore<Data['items'][number]>(props);
    let list: HTMLUListElement | undefined;
    // Right-click (a long press, Shift+F10) on a row opens its menu (`album_row`), once its code has come.
    const rows = useRowMenu<Data['items'][number]>({
        root: () => list,
        rowSelector: '.content-card',
        linkSelector: '.content-card-title a',
        kind: () => 'album',
        row: (id) => items().find((x) => x.id === id),
        patch,
    });
    return (
        <Frame block={props.block} renderer="album_list" surface="canvas">
            <OrderBar {...props} />
            <ul class="card-grid" data-view={props.block.design?.view ?? undefined} aria-busy={busy() ? 'true' : undefined} ref={(el: HTMLUListElement) => (list = el)}>
                <For each={items()}>
                    {(a) => {
                        const href = () => itemHref('album', a.id);
                        const src = () => mediaSrc(a.preview?.[0], 'medium');
                        const at = () => a.published_at ?? a.created_at;
                        return (
                            <li>
                                <rows.Row
                                    id={a.id}
                                    href={href()}
                                    render={(area) => (
                                        <article {...area} class="item album u-card content-card" data-id={a.id}>
                                            <a class="content-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                                <Show
                                                    when={src()}
                                                    fallback={
                                                        <span class="content-card-thumb-empty" aria-hidden="true">
                                                            <CardGlyph name="imgs" size={24} />
                                                        </span>
                                                    }
                                                >
                                                    {(url) => <img src={url()} alt="" loading="lazy" />}
                                                </Show>
                                                <Show when={a.stats && a.stats.items > 0}>
                                                    <span class="u-duration-badge">
                                                        <CardGlyph name="imgs" size={16} />
                                                        <span class="num">{a.stats.items}</span>
                                                    </span>
                                                </Show>
                                            </a>
                                            <div class="content-card-body">
                                                <ItemHeading class="content-card-title" top={props.block.heading}>
                                                    <a href={href()}>{a.title}</a>
                                                </ItemHeading>
                                                <Show when={a.excerpt}>
                                                    <p class="content-card-excerpt">{a.excerpt}</p>
                                                </Show>
                                            </div>
                                            <div class="content-card-foot">
                                                <span class="content-card-author">
                                                    <Show when={a.author}>
                                                        {(author) => (
                                                            <>
                                                                <CardAvatar p={author()} />
                                                                <a class="author" href={profileHref(author())}>
                                                                    {author().display_name}
                                                                </a>
                                                            </>
                                                        )}
                                                    </Show>
                                                    <Show when={at()}>
                                                        {(when) => <time datetime={when()}>{day(when())}</time>}
                                                    </Show>
                                                </span>
                                                <Show when={a.stats && a.stats.comments > 0}>
                                                    <span class="content-card-stat">
                                                        <CardGlyph name="msg" size={16} />
                                                        <span class="num">{a.stats.comments}</span>
                                                    </span>
                                                </Show>
                                            </div>
                                        </article>
                                    )}
                                />
                            </li>
                        );
                    }}
                </For>
            </ul>
            <rows.Menu />
            <More />
        </Frame>
    );
}
