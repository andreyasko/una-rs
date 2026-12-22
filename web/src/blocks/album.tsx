/** The `album` block, the twin of crates/una-web/templates/blocks/album.html: one album's description; its photos and videos are the `albums.items` block's. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { CardGlyph } from '../cards/glyphs';
import { Byline, Frame, type BlockProps } from './parts';

export function Album(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Album'];
    return (
        <Frame block={props.block} renderer="album">
            <article class="item album" data-id={d().id}>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().published_at ?? d().created_at} />
                <Show when={d().stats.items > 0}>
                    <p class="content-card-meta">
                        <span class="content-card-stat">
                            <CardGlyph name="imgs" size={16} />
                            <span class="num">{d().stats.items}</span>
                        </span>
                    </p>
                </Show>
                <Show when={d().text_html}>
                    <div class="body prose" innerHTML={d().text_html ?? ''} />
                </Show>
            </article>
        </Frame>
    );
}
