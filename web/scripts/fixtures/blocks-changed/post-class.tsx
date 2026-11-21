/** The post component with a class changed: test-blocks.mjs proves the guardrail fails for it. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../../../src/app/api';
import { Byline, Frame, Image, type BlockProps } from '../../../src/blocks/parts';

export function Post(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Post'];
    return (
        <Frame block={props.block} renderer="post">
            <article class="item post changed" data-id={d().id}>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().published_at ?? d().created_at} />
                <Show when={d().cover}>
                    <figure class="cover">
                        <Image m={d().cover} alt={d().title} />
                    </figure>
                </Show>
                <Show when={d().body_html}>
                    <div class="body" innerHTML={d().body_html ?? ''} />
                </Show>
            </article>
        </Frame>
    );
}
