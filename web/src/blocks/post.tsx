/** The `post` block, the twin of crates/una-web/templates/blocks/post.html: one post with its body and its poll. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Byline, Frame, Image, Poll, type BlockProps } from './parts';

export function Post(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Post'];
    return (
        <Frame block={props.block} renderer="post">
            <article class="item post" data-id={d().id}>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().published_at ?? d().created_at} />
                <Show when={d().cover}>
                    <figure class="cover">
                        <Image m={d().cover} alt={d().title} />
                    </figure>
                </Show>
                <Show when={d().body_html}>
                    <div class="body prose" innerHTML={d().body_html ?? ''} />
                </Show>
                <Poll poll={d().poll} />
            </article>
        </Frame>
    );
}
