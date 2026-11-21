/** The media component with the video's poster left out: test-blocks.mjs proves the guardrail fails for it, on a branch only the video fixture reaches. */
import { Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../../../src/app/api';
import { Byline, Frame, Image, mediaSrc, type BlockProps } from '../../../src/blocks/parts';

export function Media(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['FileItem'];
    return (
        <Frame block={props.block} renderer="media">
            <article class={`item media ${d().kind}`} data-id={d().id}>
                <h1>{d().title}</h1>
                <Byline p={d().author} at={d().published_at ?? d().created_at} />
                <Show when={d().media}>
                    {(m) => (
                        <Switch fallback={
                            <p class="file">
                                <a href={m().download_url}>{m().original_name}</a>
                            </p>
                        }>
                            <Match when={d().kind === 'video'}>
                                <video controls preload="none" src={mediaSrc(m(), 'mp4')} />
                            </Match>
                            <Match when={d().kind === 'photo'}>
                                <figure>
                                    <Image m={m()} alt={d().title} />
                                </figure>
                            </Match>
                        </Switch>
                    )}
                </Show>
                <Show when={d().text_html}>
                    <div class="body" innerHTML={d().text_html ?? ''} />
                </Show>
            </article>
        </Frame>
    );
}
