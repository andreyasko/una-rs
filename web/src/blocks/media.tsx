/** The `media` block, the twin of crates/una-web/templates/blocks/media.html: one photo, video or file with its description; a video on another site as a link to it. */
import { Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Byline, Frame, Image, mediaSrc, type BlockProps } from './parts';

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
                                <video controls preload="none" src={mediaSrc(m(), 'mp4')} poster={mediaSrc(m(), 'poster') || undefined} />
                            </Match>
                            <Match when={d().kind === 'photo'}>
                                <figure>
                                    <Image m={m()} alt={d().title} />
                                </figure>
                            </Match>
                        </Switch>
                    )}
                </Show>
                <Show when={!d().media && /^https?:\/\//.test(d().embed_url ?? '')}>
                    <p class="file">
                        <a href={d().embed_url ?? ''} target="_blank" rel="noopener noreferrer nofollow">
                            {d().embed_url}
                        </a>
                    </p>
                </Show>
                <Show when={d().text_html}>
                    <div class="body prose" innerHTML={d().text_html ?? ''} />
                </Show>
            </article>
        </Frame>
    );
}
