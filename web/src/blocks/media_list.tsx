import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { CardAvatar, day, formatDuration, Frame, ItemHeading, itemHref, mediaSrc, profileHref, type BlockProps } from './parts';

type Data = Schemas['Page_FileItem'];

export function MediaList(props: BlockProps): JSX.Element {
    const data = () => props.block.data as Data;
    return (
        <Frame block={props.block} renderer="media_list" surface="canvas">
            <ul class="card-grid" data-view={props.block.design?.view ?? undefined}>
                <For each={data().items}>
                    {(f) => {
                        const href = () => itemHref(f.kind, f.id);
                        const src = () => mediaSrc(f.media, 'medium');
                        const dur = () => (f.kind === 'video' ? formatDuration(f.media?.duration_ms) : '');
                        const at = () => f.published_at ?? f.created_at;
                        return (
                            <li>
                                <article class="item media-item u-card content-card" data-id={f.id} data-kind={f.kind}>
                                    <a class="content-card-media u-media-well" href={href()} tabindex="-1" aria-hidden="true">
                                        <Show
                                            when={src()}
                                            fallback={
                                                <span class="content-card-thumb-empty" aria-hidden="true">
                                                    <CardGlyph name={f.kind === 'video' ? 'play' : f.kind === 'file' ? 'clip' : 'imgs'} size={24} />
                                                </span>
                                            }
                                        >
                                            {(url) => <img src={url()} alt="" loading="lazy" />}
                                        </Show>
                                        <Show when={dur()}>
                                            {(d) => <span class="u-duration-badge">{d()}</span>}
                                        </Show>
                                    </a>
                                    <div class="content-card-body">
                                        <ItemHeading class="content-card-title" top={props.block.heading}>
                                            <a href={href()}>{f.title}</a>
                                        </ItemHeading>
                                        <Show when={f.excerpt}>
                                            <p class="content-card-excerpt">{f.excerpt}</p>
                                        </Show>
                                    </div>
                                    <div class="content-card-foot">
                                        <span class="content-card-author">
                                            <Show when={f.author}>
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
                                        <Show when={f.stats && f.stats.comments > 0}>
                                            <span class="content-card-stat">
                                                <CardGlyph name="msg" size={14} />
                                                <span class="num">{f.stats.comments}</span>
                                            </span>
                                        </Show>
                                    </div>
                                </article>
                            </li>
                        );
                    }}
                </For>
            </ul>
        </Frame>
    );
}
